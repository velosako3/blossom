// SPDX-License-Identifier: AGPL-3.0-or-later
//! One song that can be paused, moved in and turned down. Its thread opens the source, decodes ahead into a ring and
//! owns the device stream; the device callback only takes from the ring. Another song can follow in the same stream,
//! without a gap, and two voices can fade into each other.

use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};
use symphonia::core::io::MediaSource;

use crate::ahead::ReadAhead;
use crate::decode::{Decoder, Error};
use crate::equalizer::{Equalizer, Filters};
use crate::http::HttpRangeReader;
use crate::note;

/// How far decoding runs ahead of the device. What comes from the network is read further ahead: [`ReadAhead`].
const AHEAD_MS: usize = 2_000;
/// Starting, stopping and volume changes take this long, so they don't click.
const RAMP_MS: f32 = 10.0;

pub enum Source {
    Remote { client: reqwest::blocking::Client, url: String, headers: Vec<(String, String)> },
    File(PathBuf),
    /// Something else that can be read from any place, opened on the voice's thread.
    Open(Opener),
}

pub type Opener = Box<dyn FnOnce() -> std::io::Result<Opened> + Send>;

pub struct Opened {
    media: Box<dyn MediaSource>,
    duration_ms: Option<i64>,
}

impl Opened {
    /// `length` in bytes. `duration_ms` is how long it plays as far as is known otherwise: the headers of a file made of
    /// parts may only know the first.
    pub fn new(inner: impl Read + Seek + Send + Sync + 'static, length: u64, duration_ms: Option<i64>) -> Self {
        Self { media: Box::new(Measured { inner, length }), duration_ms }
    }

    /// The same for what comes from the network: it is read ahead.
    pub fn remote(inner: impl Read + Seek + Send + 'static, length: u64, duration_ms: Option<i64>) -> std::io::Result<Self> {
        Ok(Self { media: Box::new(ReadAhead::new(inner, Some(length))?), duration_ms })
    }
}

struct Measured<T> {
    inner: T,
    length: u64,
}

impl<T: Read> Read for Measured<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buffer)
    }
}

impl<T: Seek> Seek for Measured<T> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

impl<T: Read + Seek + Send + Sync> MediaSource for Measured<T> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.length)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The last sample has been played.
    Ended,
    /// The song given to [`Voice::follow`] has begun.
    Followed,
    /// Nothing more will come. `status` is the HTTP answer if there was one: 403 and 410 mean the address expired.
    Failed { status: Option<u16>, message: String },
    /// There is nothing to play on.
    NoDevice(String),
}

enum Command {
    Play,
    Pause,
    Seek(i64),
    /// A song that was asked for as this one's `n`th follower, open.
    Follow(u64, Box<Decoder>),
    /// Nothing follows after all.
    Unfollow,
}

struct Place {
    /// The frame of the ring that is at `ms` of the song.
    frame: u64,
    ms: i64,
    rate: u32,
    duration_ms: i64,
    /// A seek the thread hasn't got to yet.
    seeking: Option<i64>,
}

struct Shared {
    playing: AtomicBool,
    /// Bits of an `f32`.
    gain: AtomicU32,
    /// Quiet until the thread has thrown away what was decoded before a seek.
    seeking: AtomicBool,
    /// The device has faded out and takes nothing.
    silent: AtomicBool,
    starving: AtomicBool,
    ended: AtomicBool,
    device_lost: AtomicBool,
    /// Frames the device has taken, and the frame before which everything is to be thrown away.
    taken: AtomicU64,
    skip_to: AtomicU64,
    place: Mutex<Place>,
    /// How many followers were asked for or called off: only the last one counts.
    follower: AtomicU64,
    /// Frames the sound was gone for in the middle of a song, once it is back.
    gap: AtomicU64,
    /// Frames to fade out or in over, 0 for no fade, and whether it is out for good.
    fade_out: AtomicU64,
    fade_in: AtomicU64,
    gone: AtomicBool,
    equalizer: Arc<Equalizer>,
}

/// How a voice begins.
pub struct Begin {
    pub at_ms: i64,
    pub playing: bool,
    pub volume: f32,
    /// Comes in over this long.
    pub fade_ms: u32,
    pub equalizer: Arc<Equalizer>,
}

pub struct Voice {
    shared: Arc<Shared>,
    commands: Sender<Command>,
}

impl Voice {
    /// Starts opening `source` and returns at once. `notify` hears how it went, from the voice's own thread.
    pub fn start(source: Source, begin: Begin, notify: impl Fn(Event) + Send + 'static) -> Self {
        Self::start_on(source, begin, notify, open_default_device)
    }

    fn start_on(source: Source, begin: Begin, notify: impl Fn(Event) + Send + 'static, open_device: OpenDevice) -> Self {
        let start_ms = begin.at_ms;
        let shared = Arc::new(Shared {
            playing: begin.playing.into(),
            gain: gain(begin.volume).to_bits().into(),
            seeking: false.into(),
            silent: true.into(),
            starving: true.into(),
            ended: false.into(),
            device_lost: false.into(),
            taken: 0.into(),
            skip_to: 0.into(),
            place: Mutex::new(Place { frame: 0, ms: start_ms, rate: RATE, duration_ms: 0, seeking: None }),
            follower: 0.into(),
            gap: 0.into(),
            fade_out: 0.into(),
            fade_in: frames(begin.fade_ms).into(),
            gone: false.into(),
            equalizer: begin.equalizer,
        });
        let (commands, received) = channel();
        let state = shared.clone();
        let run = move || {
            if let Err(event) = run(source, start_ms, &state, &received, &notify, open_device) {
                notify(event);
            }
        };
        std::thread::Builder::new().name("audio-decode".into()).stack_size(512 * 1024).spawn(run).expect("a thread for the song");
        Self { shared, commands }
    }

    pub fn play(&self) {
        self.shared.playing.store(true, Relaxed);
        let _ = self.commands.send(Command::Play);
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Relaxed);
        let _ = self.commands.send(Command::Pause);
    }

    pub fn seek(&self, ms: i64) {
        self.shared.place.lock().unwrap().seeking = Some(ms);
        self.shared.seeking.store(true, Relaxed);
        let _ = self.commands.send(Command::Seek(ms));
    }

    /// Plays `source` right after the last sample of this song, if it can be opened by then and has the same rate;
    /// otherwise this song just ends. `None` calls it off.
    pub fn follow(&self, source: Option<Source>) {
        let follower = self.shared.follower.fetch_add(1, Relaxed) + 1;
        let Some(source) = source else {
            let _ = self.commands.send(Command::Unfollow);
            return;
        };
        let commands = self.commands.clone();
        let open = move || {
            if let Ok(decoder) = open(source) {
                let _ = commands.send(Command::Follow(follower, Box::new(decoder)));
            }
        };
        // Without a thread there is only a gap.
        let _ = std::thread::Builder::new().name("audio-open".into()).stack_size(512 * 1024).spawn(open);
    }

    /// Goes out over `ms` with the other half of a crossfade, and doesn't come back.
    pub fn fade_out(&self, ms: u32) {
        self.shared.fade_out.store(frames(ms), Relaxed);
    }

    /// At full volume from here on.
    pub fn end_fade(&self) {
        self.shared.fade_in.store(0, Relaxed);
    }

    /// Whether nothing more will be heard of a voice that was faded out.
    pub fn is_gone(&self) -> bool {
        self.shared.gone.load(Relaxed) || self.shared.ended.load(Relaxed)
    }

    /// 0 to 1.
    pub fn set_volume(&self, volume: f32) {
        self.shared.gain.store(gain(volume).to_bits(), Relaxed);
    }

    pub fn position_ms(&self) -> i64 {
        let place = self.shared.place.lock().unwrap();
        place.seeking.unwrap_or_else(|| position(&place, self.shared.taken.load(Relaxed)))
    }

    /// 0 until the source has said it.
    pub fn duration_ms(&self) -> i64 {
        self.shared.place.lock().unwrap().duration_ms
    }

    /// Wants to play, and has nothing to.
    pub fn buffering(&self) -> bool {
        self.shared.playing.load(Relaxed) && self.shared.starving.load(Relaxed) && !self.shared.ended.load(Relaxed)
    }
}

/// The rate of nearly everything here. Fades are counted in it, so another rate's take a little longer.
const RATE: u32 = 48_000;

fn frames(ms: u32) -> u64 {
    u64::from(ms) * u64::from(RATE) / 1000
}

fn position(place: &Place, taken: u64) -> i64 {
    place.ms + (taken.saturating_sub(place.frame) * 1000 / u64::from(place.rate)) as i64
}

/// libVLC's curve, which the Kotlin app has: half way up the slider is an eighth of the amplitude.
fn gain(volume: f32) -> f32 {
    volume.clamp(0.0, 1.0).powi(3)
}

/// What a device takes its sound from. Only one does at a time, so nobody waits for the lock. When that device is lost,
/// the next one goes on with what is there.
#[derive(Clone)]
struct Output(Arc<Mutex<Tap>>);

impl Output {
    fn fill(&self, out: &mut [f32]) {
        match self.0.try_lock() {
            Ok(mut tap) => tap.fill(out),
            Err(_) => out.fill(0.0),
        }
    }
}

/// The device's side: no allocation, and nothing to wait for.
struct Tap {
    ring: Consumer<f32>,
    shared: Arc<Shared>,
    level: f32,
    step: f32,
    filters: Filters,
    /// How far the fades have got.
    faded_in: u64,
    faded_out: u64,
    /// Whether something was heard since the last seek, and frames for which there was nothing since.
    heard: bool,
    dry: u64,
}

/// Equal power: the two halves of a crossfade are together as loud as one song.
fn faded(done: u64, of: u64) -> (f32, f32) {
    let through = (done as f32 / of as f32).min(1.0) * std::f32::consts::FRAC_PI_2;
    (through.cos(), through.sin())
}

impl Tap {
    fn fill(&mut self, out: &mut [f32]) {
        let shared = &*self.shared;
        let taken = shared.taken.load(Relaxed);
        let old = shared.skip_to.load(Relaxed).saturating_sub(taken);
        if old > 0 {
            let old = (old as usize * 2).min(self.ring.slots());
            if let Ok(chunk) = self.ring.read_chunk(old) {
                chunk.commit_all();
            }
            shared.taken.fetch_add(old as u64 / 2, Relaxed);
            (self.heard, self.dry) = (false, 0);
        }
        let (fade_in, fade_out) = (shared.fade_in.load(Relaxed), shared.fade_out.load(Relaxed));
        let gone = fade_out > 0 && self.faded_out >= fade_out;
        let stopping = gone || !shared.playing.load(Relaxed) || shared.seeking.load(Relaxed);
        let gain = if stopping { 0.0 } else { f32::from_bits(shared.gain.load(Relaxed)) };
        // Fading out takes only what is still heard.
        let frames = out.len() / 2;
        let heard = if stopping { ((self.level / self.step).ceil() as usize).min(frames) } else { frames };
        let (now, rest) = out.split_at_mut(heard * 2);
        rest.fill(0.0);
        let (filled, missing) = self.ring.pop_partial_slice(now);
        self.filters.run(&shared.equalizer, filled);
        for frame in filled.as_chunks_mut::<2>().0 {
            let mut wanted = gain;
            if self.faded_in < fade_in {
                wanted *= faded(self.faded_in, fade_in).1;
                self.faded_in += 1;
            }
            if fade_out > 0 {
                wanted *= faded(self.faded_out, fade_out).0;
                self.faded_out += 1;
            }
            self.level = if self.level < wanted { (self.level + self.step).min(wanted) } else { (self.level - self.step).max(wanted) };
            frame[0] *= self.level;
            frame[1] *= self.level;
        }
        shared.taken.fetch_add(filled.len() as u64 / 2, Relaxed);
        if !stopping {
            shared.starving.store(!missing.is_empty(), Relaxed);
            if !filled.is_empty() {
                if self.dry > 0 {
                    shared.gap.store(std::mem::take(&mut self.dry), Relaxed);
                }
                self.heard = true;
            }
            if self.heard {
                self.dry += missing.len() as u64 / 2;
            }
        } else if !missing.is_empty() {
            self.level = 0.0;
        }
        missing.fill(0.0);
        shared.silent.store(stopping && self.level == 0.0, Relaxed);
        shared.gone.store(gone && self.level == 0.0, Relaxed);
    }
}

trait Device {
    fn play(&self);
    fn pause(&self);
}

type OpenDevice = fn(u32, Output) -> Result<Box<dyn Device>, String>;

impl Device for cpal::Stream {
    fn play(&self) {
        let _ = StreamTrait::play(self);
    }

    fn pause(&self) {
        // A device that can't pause goes on playing silence.
        let _ = StreamTrait::pause(self);
    }
}

/// Plays to nobody at the pace of a real one, for measuring on computers without a sound card.
struct Silent(Arc<AtomicBool>);

impl Device for Silent {
    fn play(&self) {}
    fn pause(&self) {}
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

fn silent_device(rate: u32, output: Output) -> Result<Box<dyn Device>, String> {
    const TURN: Duration = Duration::from_millis(10);
    let closed = Arc::<AtomicBool>::default();
    let done = closed.clone();
    let run = move || {
        let mut samples = vec![0.0; rate as usize / 100 * 2];
        let mut next = Instant::now();
        while !done.load(Relaxed) {
            output.fill(&mut samples);
            next += TURN;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    };
    std::thread::Builder::new().name("silence".into()).stack_size(128 * 1024).spawn(run).map_err(|e| e.to_string())?;
    Ok(Box::new(Silent(closed)))
}

fn open_default_device(rate: u32, output: Output) -> Result<Box<dyn Device>, String> {
    if std::env::var_os("BLOSSOM_SILENT").is_some() {
        return silent_device(rate, output);
    }
    let device = cpal::default_host().default_output_device().ok_or("no audio output device")?;
    let config = StreamConfig { channels: 2, sample_rate: rate, buffer_size: BufferSize::Default };
    let shared = output.0.lock().unwrap().shared.clone();
    let on_error = move |e: cpal::Error| {
        if matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable) {
            shared.device_lost.store(true, Relaxed);
        }
    };
    let stream = device.build_output_stream(config, move |out: &mut [f32], _: &cpal::OutputCallbackInfo| output.fill(out), on_error, None);
    Ok(Box::new(stream.map_err(|e| e.to_string())?))
}

fn failed(error: Error) -> Event {
    Event::Failed { status: error.http_status(), message: error.to_string() }
}

fn open(source: Source) -> Result<Decoder, Error> {
    let io = |e| Error::from(symphonia::core::errors::Error::IoError(e));
    match source {
        Source::Remote { client, url, headers } => {
            let song = HttpRangeReader::open(client, url, headers).map_err(io)?;
            let length = song.byte_len();
            Decoder::new(Box::new(ReadAhead::new(song, length).map_err(io)?))
        }
        Source::File(path) => Decoder::new(Box::new(std::fs::File::open(path).map_err(io)?)),
        Source::Open(open) => {
            let Opened { media, duration_ms } = open().map_err(io)?;
            let mut decoder = Decoder::new(media)?;
            decoder.at_least(duration_ms);
            Ok(decoder)
        }
    }
}

/// A ring, and what empties it.
fn ring(rate: u32, shared: &Arc<Shared>) -> (Producer<f32>, Output) {
    let (producer, ring) = RingBuffer::new(rate as usize * 2 * AHEAD_MS / 1000);
    let step = 1000.0 / (RAMP_MS * rate as f32);
    let tap = Tap { ring, shared: shared.clone(), level: 0.0, step, filters: Filters::new(rate), faded_in: 0, faded_out: 0, heard: false, dry: 0 };
    (producer, Output(Arc::new(Mutex::new(tap))))
}

fn run(source: Source, start_ms: i64, shared: &Arc<Shared>, commands: &Receiver<Command>, notify: &dyn Fn(Event), open_device: OpenDevice) -> Result<(), Event> {
    let mut decoder = open(source).map_err(failed)?;
    if start_ms > 0 {
        decoder.seek(start_ms).map_err(failed)?;
    }
    let rate = decoder.sample_rate();
    {
        let mut place = shared.place.lock().unwrap();
        place.rate = rate;
        place.duration_ms = decoder.duration_ms().unwrap_or(0);
    }
    let (mut ring, output) = ring(rate, shared);
    let mut device = open_device(rate, output.clone()).map_err(Event::NoDevice)?;
    if shared.playing.load(Relaxed) {
        device.play();
    }
    let mut running = shared.playing.load(Relaxed);
    // Frames put into the ring so far, and samples decoded that didn't fit yet.
    let mut given = 0u64;
    let mut waiting: Vec<f32> = Vec::new();
    let mut from = 0;
    let mut full = false;
    let mut over = false;
    // The song that comes next, and once its samples go into the ring, the one before with the frame where it stops.
    let mut next: Option<Box<Decoder>> = None;
    let mut before: Option<(Decoder, u64)> = None;
    // The next song broke before it could be heard.
    let mut broken = None;
    loop {
        let taken = shared.taken.load(Relaxed);
        if let Some((_, end)) = before.take_if(|(_, end)| taken >= *end) {
            {
                let mut place = shared.place.lock().unwrap();
                (place.frame, place.ms, place.duration_ms) = (end, 0, decoder.duration_ms().unwrap_or(0));
            }
            notify(Event::Followed);
            if let Some(event) = broken {
                return Err(event);
            }
        }
        let gap = shared.gap.swap(0, Relaxed);
        if gap > 0 {
            note(&format!("the sound was gone for {} ms", gap * 1000 / u64::from(rate)));
        }
        let ended = shared.ended.load(Relaxed);
        let wait = match (running, shared.playing.load(Relaxed)) {
            // Fading out: then the device can rest.
            (true, false) => Some(Duration::from_millis(10)),
            (false, _) if full || over => None,
            (true, true) if ended => None,
            (true, true) if over => Some(Duration::from_millis(20)),
            (true, true) if full => Some(Duration::from_millis(AHEAD_MS as u64 / 8)),
            _ => Some(Duration::ZERO),
        };
        // Not later than the next song begins.
        let begins = before.as_ref().map(|(_, end)| Duration::from_millis((end - taken) * 1000 / u64::from(rate) + 1));
        let wait = wait.map(|wait| begins.map_or(wait, |begins| wait.min(begins)));
        let command = match wait {
            Some(Duration::ZERO) => commands.try_recv().map_err(|e| e == TryRecvError::Disconnected),
            Some(wait) => commands.recv_timeout(wait).map_err(|e| e == RecvTimeoutError::Disconnected),
            None => commands.recv().map_err(|_| true),
        };
        let mut target = None;
        let called_off = matches!(command, Ok(Command::Unfollow));
        match command {
            Err(true) => return Ok(()),
            Ok(Command::Play) if !running => {
                device.play();
                running = true;
            }
            Ok(Command::Seek(ms)) => target = Some(ms),
            Ok(Command::Follow(follower, song)) if follower == shared.follower.load(Relaxed) && song.sample_rate() == rate && before.is_none() && !ended => {
                next = Some(song);
                over = false;
            }
            Ok(Command::Unfollow) => {
                next = None;
                if before.is_some() {
                    // Its first samples wait in the ring already: this song goes on from where it is instead.
                    target = Some(position(&shared.place.lock().unwrap(), taken));
                    shared.seeking.store(true, Relaxed);
                }
            }
            _ => {}
        }
        if running && !shared.playing.load(Relaxed) && shared.silent.load(Relaxed) {
            device.pause();
            running = false;
        }
        if shared.device_lost.swap(false, Relaxed) {
            let lost = Instant::now();
            drop(device);
            output.0.lock().unwrap().level = 0.0;
            // The system may take a moment to name another one.
            let mut opened = open_device(rate, output.clone());
            for attempt in 0..6 {
                if opened.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40 << attempt));
                opened = open_device(rate, output.clone());
            }
            device = opened.map_err(Event::NoDevice)?;
            if running {
                device.play();
            }
            note(&format!("the sound device changed, which took {} ms", lost.elapsed().as_millis()));
        }
        if let Some(ms) = target {
            if let Some((song, _)) = before.take() {
                let mut following = Box::new(std::mem::replace(&mut decoder, song));
                // Called off, or broken: then this song just ends.
                let wanted = !called_off && broken.take().is_none();
                next = (wanted && following.rewind().is_ok()).then_some(following);
            }
            shared.skip_to.store(given, Relaxed);
            {
                let mut place = shared.place.lock().unwrap();
                (place.frame, place.ms) = (given, ms);
                // Another seek may already wait behind this one.
                place.seeking.take_if(|waiting| *waiting == ms);
                shared.seeking.store(place.seeking.is_some(), Relaxed);
            }
            shared.starving.store(true, Relaxed);
            shared.ended.store(false, Relaxed);
            decoder.seek(ms).map_err(failed)?;
            waiting.clear();
            (from, full, over) = (0, false, false);
            continue;
        }
        if from < waiting.len() {
            let left = ring.push_partial_slice(&waiting[from..]).1.len();
            given += (waiting.len() - from - left) as u64 / 2;
            from = waiting.len() - left;
            full = left > 0;
        } else if over {
            if !ended && shared.taken.load(Relaxed) >= given {
                shared.ended.store(true, Relaxed);
                notify(Event::Ended);
            }
        } else {
            waiting.clear();
            from = 0;
            match decoder.next_block().map_err(failed) {
                Ok(Some(pcm)) => waiting.extend_from_slice(pcm),
                Ok(None) => match next.take() {
                    Some(song) if before.is_none() => before = Some((std::mem::replace(&mut decoder, *song), given)),
                    _ => over = true,
                },
                Err(event) if before.is_some() => (broken, over) = (Some(event), true),
                Err(event) => return Err(event),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// A device that asks for 10 ms every millisecond, and keeps nothing.
    struct Fast(Arc<AtomicBool>, Arc<AtomicBool>);

    impl Device for Fast {
        fn play(&self) {
            self.0.store(true, Relaxed);
        }

        fn pause(&self) {
            self.0.store(false, Relaxed);
        }
    }

    impl Drop for Fast {
        fn drop(&mut self) {
            self.1.store(true, Relaxed);
        }
    }

    fn fast(rate: u32, output: Output) -> Result<Box<dyn Device>, String> {
        let device = Fast(Arc::default(), Arc::default());
        let (on, gone) = (device.0.clone(), device.1.clone());
        std::thread::spawn(move || {
            let mut out = vec![0.0; rate as usize / 100 * 2];
            while !gone.load(Relaxed) {
                if on.load(Relaxed) {
                    output.fill(&mut out);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Ok(Box::new(device))
    }

    /// Twelve seconds long.
    fn ramp() -> Source {
        Source::File(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/ramp1.webm").into())
    }

    fn voice(source: Source, start_ms: i64, playing: bool) -> (Voice, Receiver<Event>) {
        let (sender, events) = channel();
        let begin = Begin { at_ms: start_ms, playing, volume: 1.0, fade_ms: 0, equalizer: Arc::default() };
        // A test may be over before the song is.
        (Voice::start_on(source, begin, move |e| _ = sender.send(e), fast), events)
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn plays_to_the_end_once_and_again_after_a_seek() {
        let (voice, events) = voice(ramp(), 0, true);
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Ended));
        assert!((11_900..12_100).contains(&voice.position_ms()), "{}", voice.position_ms());
        assert!((11_900..12_100).contains(&voice.duration_ms()));
        assert!(!voice.buffering());
        voice.seek(11_000);
        assert!((11_000..12_100).contains(&voice.position_ms()));
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Ended));
        assert!((11_900..12_100).contains(&voice.position_ms()), "{}", voice.position_ms());
        assert!(events.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn a_pause_holds_and_a_seek_moves_while_paused() {
        let (voice, _events) = voice(ramp(), 2_000, true);
        until("starts at two seconds and moves on", || voice.position_ms() > 2_100);
        voice.pause();
        until("falls silent", || voice.shared.silent.load(Relaxed));
        let held = voice.position_ms();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(voice.position_ms(), held);
        voice.seek(9_000);
        assert_eq!(voice.position_ms(), 9_000);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(voice.position_ms(), 9_000);
        voice.play();
        until("goes on from there", || voice.position_ms() > 9_100);
    }

    #[test]
    fn a_lost_device_is_replaced_where_it_was() {
        let (voice, events) = voice(ramp(), 0, true);
        until("plays", || voice.position_ms() > 1_000);
        let before = voice.position_ms();
        voice.shared.device_lost.store(true, Relaxed);
        until("goes on", || voice.position_ms() > before + 1_000);
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Ended));
        assert!((11_900..12_100).contains(&voice.position_ms()), "{}", voice.position_ms());
    }

    #[test]
    fn what_cannot_be_opened_says_so() {
        let (_voice, events) = voice(Source::File("/nowhere".into()), 0, true);
        assert!(matches!(events.recv_timeout(Duration::from_secs(5)), Ok(Event::Failed { status: None, .. })));
    }

    fn output(ring: Consumer<f32>, voice: &Voice) -> Output {
        Output(Arc::new(Mutex::new(Tap { ring, shared: voice.shared.clone(), level: 0.0, step: 1.0 / 480.0, filters: Filters::new(RATE), faded_in: 0, faded_out: 0, heard: false, dry: 0 })))
    }

    #[test]
    fn the_next_song_follows_and_can_be_called_off() {
        let (voice, events) = voice(ramp(), 9_000, true);
        voice.follow(Some(ramp()));
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Followed));
        // This device plays ten times as fast as the thread expects, which looks after it late.
        assert!(voice.position_ms() < 3_000, "{}", voice.position_ms());
        assert!((11_900..12_100).contains(&voice.duration_ms()));
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Ended));

        voice.seek(8_000);
        voice.follow(Some(ramp()));
        until("its samples wait in the ring", || voice.position_ms() > 11_000);
        voice.follow(None);
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Ended));
        assert!((11_900..12_100).contains(&voice.position_ms()), "{}", voice.position_ms());
    }

    #[test]
    fn a_seek_back_at_the_end_keeps_the_next_song() {
        let (voice, events) = voice(ramp(), 9_000, true);
        voice.follow(Some(ramp()));
        until("its samples wait in the ring", || voice.position_ms() > 11_000);
        voice.seek(10_000);
        assert!((10_000..11_500).contains(&voice.position_ms()), "{}", voice.position_ms());
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Followed));
        // This device plays ten times as fast as the thread expects, which looks after it late.
        assert!(voice.position_ms() < 3_000, "{}", voice.position_ms());
    }

    #[test]
    fn songs_follow_each_other_to_the_sample() {
        // What the device is given is the first song's samples and then the second's, with nothing in between.
        fn record(_: u32, output: Output) -> Result<Box<dyn Device>, String> {
            let device = Fast(Arc::default(), Arc::default());
            let gone = device.1.clone();
            output.0.lock().unwrap().step = f32::MAX;
            std::thread::spawn(move || {
                let mut out = [0.0; 960];
                while !gone.load(Relaxed) {
                    let ready = {
                        let tap = output.0.lock().unwrap();
                        tap.ring.slots() >= 960 || tap.shared.ended.load(Relaxed)
                    };
                    if ready {
                        output.fill(&mut out);
                        HEARD.lock().unwrap().extend_from_slice(&out);
                    }
                    std::thread::sleep(Duration::from_micros(100));
                }
            });
            Ok(Box::new(device))
        }
        static HEARD: Mutex<Vec<f32>> = Mutex::new(Vec::new());
        let mut song = Vec::new();
        let mut decoder = open(ramp()).unwrap();
        while let Some(pcm) = decoder.next_block().unwrap() {
            song.extend_from_slice(pcm);
        }
        let begin = Begin { at_ms: 0, playing: true, volume: 1.0, fade_ms: 0, equalizer: Arc::default() };
        let (sender, events) = channel();
        let voice = Voice::start_on(ramp(), begin, move |e| _ = sender.send(e), record);
        voice.follow(Some(ramp()));
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Followed));
        until("enough of the second song", || HEARD.lock().unwrap().len() > song.len() + 96_000);
        drop(voice);
        let heard = HEARD.lock().unwrap();
        assert!(heard[..song.len()] == song[..] && heard[song.len()..][..96_000] == song[..96_000]);
    }

    #[test]
    fn a_crossfade_keeps_the_power() {
        let begin = |fade_ms| Begin { at_ms: 0, playing: true, volume: 1.0, fade_ms, equalizer: Arc::default() };
        let mut faded = [0, 100].map(|fade_ms| {
            let (mut ring, consumer) = RingBuffer::new(96_000);
            ring.push_entire_slice(&[1.0; 96_000]).unwrap();
            let voice = Voice::start_on(Source::File("/nowhere".into()), begin(fade_ms), |_| {}, fast);
            let output = output(consumer, &voice);
            let mut out = vec![0.0; 960];
            if fade_ms == 0 {
                output.fill(&mut out);
                voice.fade_out(100);
            }
            let heard: Vec<f32> = (0..12).flat_map(|_| { output.fill(&mut out); out.iter().step_by(2).copied().collect::<Vec<_>>() }).collect();
            (voice, heard)
        });
        let [(old, down), (new, up)] = &mut faded;
        assert!(down.iter().zip(up.iter()).take(4_700).all(|(a, b)| (a * a + b * b - 1.0).abs() < 0.01));
        assert!(old.is_gone() && !new.is_gone());
        assert_eq!((down[5_700], up[5_700]), (0.0, 1.0));
    }

    #[test]
    fn stopping_and_starting_fade() {
        let (mut ring, consumer) = RingBuffer::new(96_000);
        ring.push_entire_slice(&[1.0; 96_000]).unwrap();
        let (voice, _events) = voice(Source::File("/nowhere".into()), 0, true);
        let output = output(consumer, &voice);
        let mut heard = Vec::new();
        let mut out = [0.0; 960];
        for playing in [true, true, false, false, true, true] {
            voice.shared.playing.store(playing, Relaxed);
            output.fill(&mut out);
            heard.extend(out.iter().step_by(2).copied());
        }
        assert!(heard.windows(2).all(|w| (w[1] - w[0]).abs() < 0.0022), "no step is louder than the ramp's");
        assert_eq!((heard[959], heard[1_919], heard[2_879]), (1.0, 0.0, 1.0));
        assert_eq!(voice.shared.taken.load(Relaxed), 480 * 5, "nothing is lost while it is silent");
    }

    /// A server that takes longer for the third part than what is decoded lasts.
    #[test]
    fn a_slow_server_in_the_middle_of_a_song_is_not_heard() {
        use std::io::{BufRead, BufReader, Write};
        let samples = 48_000 * 2 * 6;
        let mut song = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
        song.extend([48_000u32, 192_000].map(u32::to_le_bytes).concat());
        song.extend(*b"\x04\0\x10\0data");
        song.extend((samples * 2u32).to_le_bytes());
        song.extend((0..samples).flat_map(|i| (i as i16).to_le_bytes()));
        let length = song.len() as u32 - 8;
        song[4..8].copy_from_slice(&length.to_le_bytes());

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let lines: Vec<String> = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|line| !line.is_empty()).collect();
                let range = lines.iter().find_map(|line| line.to_lowercase().strip_prefix("range: bytes=").map(str::to_owned)).unwrap();
                let (from, to) = range.split_once('-').unwrap();
                let (from, to) = (from.parse::<usize>().unwrap(), to.parse::<usize>().unwrap().min(song.len() - 1));
                if n == 2 {
                    std::thread::sleep(Duration::from_millis(2_600));
                }
                let _ = write!(stream, "HTTP/1.1 206 OK\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", song.len(), to - from + 1);
                let _ = stream.write_all(&song[from..=to]);
            }
        });
        let source = Source::Remote { client: HttpRangeReader::client().unwrap(), url, headers: Vec::new() };
        let (sender, events) = channel();
        let begin = Begin { at_ms: 0, playing: true, volume: 1.0, fade_ms: 0, equalizer: Arc::default() };
        let voice = Voice::start_on(source, begin, move |event| _ = sender.send(event), silent_device);
        until("it plays", || voice.position_ms() > 100);
        loop {
            if let Ok(event) = events.try_recv() {
                assert_eq!(event, Event::Ended);
                return;
            }
            assert!(!voice.buffering() || voice.position_ms() > 5_900, "nothing to play at {} ms", voice.position_ms());
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}
