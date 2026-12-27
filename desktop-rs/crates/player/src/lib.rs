// SPDX-License-Identifier: AGPL-3.0-or-later
//! What plays, what plays next, and what happens when a stream breaks: `core/player`.

mod core;
mod queue;
mod streams;

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use blossom_audio::{Event, Source, Voice};
use blossom_sources::{StreamInfo, Track, TrackId};

pub use crate::core::{PlaybackError, State};
pub use crate::queue::Repeat;
pub use crate::streams::{Lookup, StreamCache};

use crate::core::{Core, Engine};

/// What the player asks the outside for. Calls may take as long as the network does.
pub trait Streams: Send + Sync + 'static {
    fn resolve(&self, track: &Track) -> Lookup;
    /// Forgets the address of a stream that stopped working.
    fn invalidate(&self, id: &TrackId);
    /// Similar songs, for when the queue runs out.
    fn radio(&self, last: &Track) -> Vec<Track>;
}

pub enum Command {
    SetQueue { tracks: Vec<Track>, index: usize },
    Play,
    Pause,
    SeekTo(i64),
    Next,
    Previous,
    SkipTo(usize),
    SetShuffle(bool),
    SetRepeat(Repeat),
    SetVolume(f32),
    AddNext(Track),
    AddToQueue(Vec<Track>),
    Move { from: usize, to: usize },
    Remove(usize),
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
            let mut core = Core::new(Voices { http, events, voice: None, id: 0 }, streams);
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

/// The real [`Engine`]: one voice at a time.
struct Voices {
    http: reqwest::blocking::Client,
    events: Sender<Message>,
    voice: Option<Voice>,
    id: u64,
}

impl Engine for Voices {
    fn load(&mut self, stream: &StreamInfo, start_ms: i64, playing: bool, volume: f32) -> u64 {
        self.voice = None;
        self.id += 1;
        let (id, events) = (self.id, self.events.clone());
        let source = Source::Remote { client: self.http.clone(), url: stream.url.clone(), headers: stream.headers.clone() };
        let notify = move |event| {
            let _ = events.send(Message::Event(id, event));
        };
        self.voice = Some(Voice::start(source, start_ms, playing, volume, notify));
        id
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
        self.voice.iter().for_each(|voice| voice.set_volume(volume));
    }

    fn position(&self) -> Option<crate::core::Position> {
        let voice = self.voice.as_ref()?;
        Some(crate::core::Position { ms: voice.position_ms(), duration_ms: voice.duration_ms(), buffering: voice.buffering() })
    }
}
