// SPDX-License-Identifier: AGPL-3.0-or-later
//! What plays, what plays next, and what happens when a stream breaks: `core/player`.

mod core;
mod eq;
mod queue;
mod streams;

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use blossom_audio::{Begin, Equalizer, Event, Opened, Source, Voice};
use blossom_sources::{Track, TrackId, hls};

pub use crate::core::{PlaybackError, Sleep, State};
pub use crate::eq::{BANDS, EqSettings, LIMIT, Preset};
pub use crate::queue::Repeat;
pub use crate::streams::{Lookup, Media, StreamCache};

use crate::core::{Core, Engine};

/// What the player asks the outside for. Calls may take as long as the network does.
pub trait Streams: Send + Sync + 'static {
    fn resolve(&self, track: &Track) -> Lookup;
    /// Forgets the address of a stream that stopped working.
    fn invalidate(&self, id: &TrackId);
    /// Similar songs, for when the queue runs out.
    fn radio(&self, last: &Track) -> Vec<Track>;
    /// Whether there is a network. The player hears of a change through [`Command::Online`].
    fn is_online(&self) -> bool;
}

pub enum Command {
    SetQueue { tracks: Vec<Track>, index: usize },
    /// The same from the middle of the song, playing or not.
    Resume { tracks: Vec<Track>, index: usize, at_ms: i64, playing: bool },
    Play,
    Pause,
    SeekTo(i64),
    Next,
    Previous,
    SkipTo(usize),
    SetShuffle(bool),
    SetRepeat(Repeat),
    SetVolume(f32),
    /// Seconds, 0 for none.
    SetCrossfade(u32),
    SetEqualizer(EqSettings),
    SleepIn(Duration),
    SleepAtTheEnd,
    StayAwake,
    AddNext(Track),
    AddToQueue(Vec<Track>),
    Move { from: usize, to: usize },
    Remove(usize),
    /// The network is back.
    Online,
}

enum Message {
    Command(Command),
    Event(u64, Event),
}

/// Plays on its own thread; every command returns at once.
pub struct Player {
    messages: Sender<Message>,
    state: Arc<Mutex<State>>,
}

impl Player {
    /// `changed` is called from the player's thread whenever [`Player::state`] has something new.
    pub fn new(streams: Arc<dyn Streams>, http: reqwest::blocking::Client, changed: impl Fn() + Send + 'static) -> Self {
        let (messages, received) = channel();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let events = messages.clone();
        let run = move || {
            let mut core = Core::new(Voices { http, events, voice: None, fading: None, equalizer: Arc::default(), id: 0 }, streams);
            loop {
                let message = match core.wakes_in(Instant::now()) {
                    Some(wait) => received.recv_timeout(wait),
                    None => received.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match message {
                    Ok(Message::Command(command)) => core.command(command, Instant::now()),
                    Ok(Message::Event(id, event)) => core.event(id, event, Instant::now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                core.tick(Instant::now());
                let mut shared = shared.lock().unwrap();
                if *shared != *core.state() {
                    shared.clone_from(core.state());
                    drop(shared);
                    changed();
                }
            }
        };
        std::thread::Builder::new().name("player".into()).spawn(run).expect("a thread for the player");
        Self { messages, state }
    }

    pub fn send(&self, command: Command) {
        let _ = self.messages.send(Message::Command(command));
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
}

/// The real [`Engine`]: one voice, or two while songs fade into each other.
struct Voices {
    http: reqwest::blocking::Client,
    events: Sender<Message>,
    voice: Option<Voice>,
    /// The song that is on its way out.
    fading: Option<Voice>,
    equalizer: Arc<Equalizer>,
    id: u64,
}

impl Voices {
    fn source(&self, media: &Media) -> Source {
        match media {
            Media::Stream(stream) if hls::is_playlist(&stream.mime_type) => {
                let (http, stream) = (self.http.clone(), stream.clone());
                Source::Open(Box::new(move || {
                    let song = hls::Reader::open(http, &stream)?;
                    let (length, duration_ms) = (song.length(), song.duration_ms());
                    Ok(Opened::new(song, length, Some(duration_ms)))
                }))
            }
            Media::Stream(stream) => Source::Remote { client: self.http.clone(), url: stream.url.clone(), headers: stream.headers.clone() },
            Media::File(path) => Source::File(path.clone()),
            Media::Open(open) => {
                let open = open.clone();
                Source::Open(Box::new(move || open()))
            }
        }
    }

    fn start(&mut self, media: &Media, at_ms: i64, playing: bool, volume: f32, fade_ms: u32) -> u64 {
        self.id += 1;
        let (id, events) = (self.id, self.events.clone());
        let notify = move |event| {
            let _ = events.send(Message::Event(id, event));
        };
        let begin = Begin { at_ms, playing, volume, fade_ms, equalizer: self.equalizer.clone() };
        self.voice = Some(Voice::start(self.source(media), begin, notify));
        id
    }
}

impl Engine for Voices {
    fn load(&mut self, media: &Media, start_ms: i64, playing: bool, volume: f32) -> u64 {
        (self.voice, self.fading) = (None, None);
        self.start(media, start_ms, playing, volume, 0)
    }

    fn crossfade(&mut self, media: &Media, over_ms: u32, volume: f32) -> u64 {
        self.fading = self.voice.take();
        self.fading.iter().for_each(|voice| voice.fade_out(over_ms));
        self.start(media, 0, true, volume, over_ms)
    }

    fn end_fade(&mut self) {
        self.fading = None;
        self.voice.iter().for_each(Voice::end_fade);
    }

    fn follow(&mut self, media: Option<&Media>) {
        let source = media.map(|media| self.source(media));
        if let Some(voice) = &self.voice {
            voice.follow(source);
        }
    }

    fn play(&mut self) {
        self.voice.iter().for_each(Voice::play);
    }

    fn pause(&mut self) {
        self.voice.iter().for_each(Voice::pause);
    }

    fn seek(&mut self, ms: i64) {
        self.voice.iter().for_each(|voice| voice.seek(ms));
    }

    fn set_volume(&mut self, volume: f32) {
        self.voice.iter().chain(&self.fading).for_each(|voice| voice.set_volume(volume));
    }

    fn set_equalizer(&mut self, settings: EqSettings) {
        self.equalizer.set(settings.enabled.then_some((settings.preamp, settings.gains)));
    }

    fn position(&mut self) -> Option<crate::core::Position> {
        self.fading.take_if(|voice| voice.is_gone());
        let voice = self.voice.as_ref()?;
        Some(crate::core::Position { ms: voice.position_ms(), duration_ms: voice.duration_ms(), buffering: voice.buffering() })
    }
}
