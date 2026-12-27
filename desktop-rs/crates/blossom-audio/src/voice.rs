// SPDX-License-Identifier: AGPL-3.0-or-later
//! One song that can be paused, moved in and turned down. Its thread opens the source, decodes ahead into a ring and
//! owns the device stream; the device callback only takes from the ring.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::decode::{Decoder, Error};
use crate::http::HttpRangeReader;

/// How far decoding runs ahead of the device: enough for a slow new request in the middle of a song.
const AHEAD_MS: usize = 2_000;
/// Starting, stopping and volume changes take this long, so they don't click.
const RAMP_MS: f32 = 10.0;

pub enum Source {
    Remote { client: reqwest::blocking::Client, url: String, headers: Vec<(String, String)> },
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The last sample has been played.
    Ended,
    /// Nothing more will come. `status` is the HTTP answer if there was one: 403 and 410 mean the address expired.
    Failed { status: Option<u16>, message: String },
    /// There is nothing to play on.
    NoDevice(String),
}

enum Command {
    Play,
    Pause,
    Seek(i64),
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
}

pub struct Voice {
    shared: Arc<Shared>,
    commands: Sender<Command>,
}

impl Voice {
    /// Starts opening `source` and returns at once. `notify` hears how it went, from the voice's own thread.
    pub fn start(source: Source, start_ms: i64, playing: bool, volume: f32, notify: impl Fn(Event) + Send + 'static) -> Self {
        Self::start_on(source, start_ms, playing, volume, notify, open_default_device)
    }

    fn start_on(source: Source, start_ms: i64, playing: bool, volume: f32, notify: impl Fn(Event) + Send + 'static, open_device: OpenDevice) -> Self {
        let shared = Arc::new(Shared {
            playing: playing.into(),
            gain: gain(volume).to_bits().into(),
            seeking: false.into(),
            silent: true.into(),
            starving: true.into(),
            ended: false.into(),
            device_lost: false.into(),
            taken: 0.into(),
            skip_to: 0.into(),
            place: Mutex::new(Place { frame: 0, ms: start_ms, rate: 48_000, duration_ms: 0, seeking: None }),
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

fn position(place: &Place, taken: u64) -> i64 {
    place.ms + (taken.saturating_sub(place.frame) * 1000 / u64::from(place.rate)) as i64
}

/// libVLC's curve, which the Kotlin app has: half way up the slider is an eighth of the amplitude.
fn gain(volume: f32) -> f32 {
    volume.clamp(0.0, 1.0).powi(3)
}

/// The device's side: no locks, no allocation.
struct Output {
    ring: Consumer<f32>,
    shared: Arc<Shared>,
    level: f32,
    step: f32,
}

impl Output {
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
        }
        let wanted = if shared.playing.load(Relaxed) && !shared.seeking.load(Relaxed) { f32::from_bits(shared.gain.load(Relaxed)) } else { 0.0 };
        let stopping = !shared.playing.load(Relaxed) || shared.seeking.load(Relaxed);
        // Fading out takes only what is still heard.
        let frames = out.len() / 2;
        let heard = if stopping { ((self.level / self.step).ceil() as usize).min(frames) } else { frames };
        let (now, rest) = out.split_at_mut(heard * 2);
        rest.fill(0.0);
        let (filled, missing) = self.ring.pop_partial_slice(now);
        for frame in filled.as_chunks_mut::<2>().0 {
            self.level = if self.level < wanted { (self.level + self.step).min(wanted) } else { (self.level - self.step).max(wanted) };
            frame[0] *= self.level;
            frame[1] *= self.level;
        }
        shared.taken.fetch_add(filled.len() as u64 / 2, Relaxed);
        if !stopping {
            shared.starving.store(!missing.is_empty(), Relaxed);
        } else if !missing.is_empty() {
            self.level = 0.0;
        }
        missing.fill(0.0);
        shared.silent.store(stopping && self.level == 0.0, Relaxed);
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

fn open_default_device(rate: u32, mut output: Output) -> Result<Box<dyn Device>, String> {
    let device = cpal::default_host().default_output_device().ok_or("no audio output device")?;
    let config = StreamConfig { channels: 2, sample_rate: rate, buffer_size: BufferSize::Default };
    let shared = output.shared.clone();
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
        Source::Remote { client, url, headers } => Decoder::new(Box::new(HttpRangeReader::open(client, url, headers).map_err(io)?)),
        Source::File(path) => Decoder::new(Box::new(std::fs::File::open(path).map_err(io)?)),
    }
}

/// A ring and the device that empties it.
fn connect(rate: u32, shared: &Arc<Shared>, open_device: OpenDevice) -> Result<(Producer<f32>, Box<dyn Device>), String> {
    let (producer, ring) = RingBuffer::new(rate as usize * 2 * AHEAD_MS / 1000);
    let output = Output { ring, shared: shared.clone(), level: 0.0, step: 1000.0 / (RAMP_MS * rate as f32) };
    Ok((producer, open_device(rate, output)?))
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
    let (mut ring, mut device) = connect(rate, shared, open_device).map_err(Event::NoDevice)?;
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
    loop {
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
        let command = match wait {
            Some(Duration::ZERO) => commands.try_recv().map_err(|e| e == TryRecvError::Disconnected),
            Some(wait) => commands.recv_timeout(wait).map_err(|e| e == RecvTimeoutError::Disconnected),
            None => commands.recv().map_err(|_| true),
        };
        let mut target = None;
        match command {
            Err(true) => return Ok(()),
            Ok(Command::Play) if !running => {
                device.play();
                running = true;
            }
            Ok(Command::Seek(ms)) => target = Some(ms),
            _ => {}
        }
        if running && !shared.playing.load(Relaxed) && shared.silent.load(Relaxed) {
            device.pause();
            running = false;
        }
        if shared.device_lost.swap(false, Relaxed) {
            target.get_or_insert_with(|| position(&shared.place.lock().unwrap(), shared.taken.load(Relaxed)));
            given = shared.taken.load(Relaxed);
            drop(device);
            // The system may take a moment to name another one.
            let mut opened = connect(rate, shared, open_device);
            for _ in 0..5 {
                if opened.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
                opened = connect(rate, shared, open_device);
            }
            (ring, device) = opened.map_err(Event::NoDevice)?;
            if running {
                device.play();
            }
        }
        if let Some(ms) = target {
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
            match decoder.next_block().map_err(failed)? {
                Some(pcm) => waiting.extend_from_slice(pcm),
                None => over = true,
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

    fn fast(rate: u32, mut output: Output) -> Result<Box<dyn Device>, String> {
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
        (Voice::start_on(source, start_ms, playing, 1.0, move |e| sender.send(e).unwrap(), fast), events)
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

    #[test]
    fn stopping_and_starting_fade() {
        let (mut ring, consumer) = RingBuffer::new(96_000);
        ring.push_entire_slice(&[1.0; 96_000]).unwrap();
        let (voice, _events) = voice(Source::File("/nowhere".into()), 0, true);
        let mut output = Output { ring: consumer, shared: voice.shared.clone(), level: 0.0, step: 1.0 / 480.0 };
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
}
