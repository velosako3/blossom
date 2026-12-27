// SPDX-License-Identifier: AGPL-3.0-or-later
//! `DefaultBlossomPlayer.kt` without its threads: commands, engine events and time go in, the state comes out.
//!
//! A stream that breaks is looked up again and goes on where it was, twice; then the song is reported and skipped.
//! A lookup that fails on the way is tried again after 2, 5 and 15 seconds.

use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;
use std::time::{Duration, Instant};

use blossom_audio::Event;
use blossom_sources::{StreamInfo, Track, TrackId};

use crate::queue::{Move, Queue, Repeat};
use crate::{Command, Lookup, Streams};

const MAX_RERESOLVES: u32 = 2;
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15)];
/// How often the position is read while something plays: as often as libVLC reports it.
const TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub ms: i64,
    pub duration_ms: i64,
    pub buffering: bool,
}

pub trait Engine {
    /// Replaces what plays, and names it: events carry the name.
    fn load(&mut self, stream: &StreamInfo, start_ms: i64, playing: bool, volume: f32) -> u64;
    fn play(&mut self);
    fn pause(&mut self);
    fn seek(&mut self, ms: i64);
    fn set_volume(&mut self, volume: f32);
    fn position(&self) -> Option<Position>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackError {
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// Shared, because it is copied out on every change and can be thousands of songs long.
    pub queue: Arc<[Track]>,
    pub index: Option<usize>,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: f32,
    pub position: Position,
    /// When the position was that, and how often the song has jumped on purpose: a seek, a skip, another song.
    pub read_at: Option<Instant>,
    pub jumps: u64,
    pub error: Option<PlaybackError>,
}

impl Default for State {
    fn default() -> Self {
        let position = Position::default();
        Self { queue: Arc::new([]), index: None, playing: false, shuffle: false, repeat: Repeat::Off, volume: 1.0, position, read_at: None, jumps: 0, error: None }
    }
}

impl State {
    pub fn current(&self) -> Option<&Track> {
        self.queue.get(self.index?)
    }
}

pub struct Core<E> {
    engine: E,
    streams: Arc<dyn Streams>,
    queue: Queue,
    state: State,
    /// What the engine holds, and the name of its events.
    loaded: Option<(TrackId, u64)>,
    reresolves: u32,
    failures: u32,
    retry_at: Option<Instant>,
    next_tick: Instant,
    preloaded_for: Option<TrackId>,
}

impl<E: Engine> Core<E> {
    pub fn new(engine: E, streams: Arc<dyn Streams>) -> Self {
        Self {
            engine,
            streams,
            queue: Queue::default(),
            state: State::default(),
            loaded: None,
            reresolves: 0,
            failures: 0,
            retry_at: None,
            next_tick: Instant::now(),
            preloaded_for: None,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// How long nothing needs to happen without a command or an event.
    pub fn wakes_in(&self, now: Instant) -> Option<Duration> {
        let tick = (self.state.playing && self.loaded.is_some()).then_some(self.next_tick);
        [tick, self.retry_at].into_iter().flatten().min().map(|at| at.saturating_duration_since(now))
    }

    pub fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::SetQueue { tracks, index } => {
                self.queue.set(tracks, index);
                self.state.error = None;
                self.state.playing = true;
                self.start_over(now);
            }
            Command::Play => {
                let Some(current) = self.queue.current() else { return };
                self.state.playing = true;
                self.state.error = None;
                // It never loaded: try again instead of claiming to play.
                if self.loaded.as_ref().is_none_or(|(id, _)| *id != current.id) {
                    return self.load(self.state.position.ms, now);
                }
                self.engine.play();
                self.next_tick = now;
            }
            Command::Pause => {
                self.retry_at = None;
                self.state.playing = false;
                self.state.position.buffering = false;
                self.engine.pause();
            }
            Command::SeekTo(ms) => self.seek(ms, now),
            Command::Next => self.advance(true, false, now),
            Command::Previous => match self.queue.previous(self.state.position.ms) {
                Move::Restart => self.seek(0, now),
                Move::To(_) => self.start_over(now),
                Move::End => {}
            },
            Command::SkipTo(index) if index < self.queue.tracks().len() => {
                self.queue.jump_to(index);
                self.state.error = None;
                self.state.playing = true;
                self.start_over(now);
            }
            Command::SkipTo(_) => {}
            Command::SetShuffle(on) => {
                self.queue.set_shuffle(on, RandomState::new().hash_one(0));
                self.publish();
            }
            Command::SetRepeat(repeat) => {
                self.queue.repeat = repeat;
                self.publish();
            }
            Command::SetVolume(volume) => {
                self.state.volume = volume.clamp(0.0, 1.0);
                self.engine.set_volume(self.state.volume);
            }
            Command::AddNext(track) => {
                self.queue.add_next(track);
                self.publish();
            }
            Command::AddToQueue(tracks) => {
                self.queue.append(tracks);
                self.publish();
            }
            Command::Move { from, to } => {
                self.queue.move_track(from, to);
                self.publish();
            }
            Command::Remove(index) => {
                let was_current = self.queue.index() == Some(index);
                self.queue.remove(index);
                if was_current { self.start_over(now) } else { self.publish() }
            }
        }
    }

    pub fn event(&mut self, id: u64, event: Event, now: Instant) {
        // Still under way from the song before: a late `Ended` would skip one.
        if self.loaded.as_ref().is_none_or(|(_, current)| *current != id) {
            return;
        }
        match event {
            Event::Ended => self.advance(false, false, now),
            Event::NoDevice(message) => {
                self.loaded = None;
                self.state.playing = false;
                self.fail(message);
            }
            Event::Failed { message, .. } => {
                let Some(track) = self.queue.current().cloned() else { return };
                self.read_position(now);
                if self.reresolves < MAX_RERESOLVES {
                    self.reresolves += 1;
                    self.streams.invalidate(&track.id);
                    return self.load(self.state.position.ms, now);
                }
                self.fail(message);
                // As if by the user: even with repeat one a dead stream moves on.
                self.advance(true, true, now);
            }
        }
    }

    /// Reads the position and looks after retries, when their time has come.
    pub fn tick(&mut self, now: Instant) {
        if self.retry_at.is_some_and(|at| at <= now) {
            self.retry_at = None;
            if self.state.playing {
                self.load(self.state.position.ms, now);
            }
        }
        if !self.state.playing || self.loaded.is_none() || now < self.next_tick {
            return;
        }
        self.next_tick = now + TICK;
        self.read_position(now);
        self.preload();
    }

    fn read_position(&mut self, now: Instant) {
        let Some(position) = self.engine.position().filter(|_| self.loaded.is_some()) else { return };
        if position.ms > self.state.position.ms {
            // It plays again after a recovery: the next break starts a fresh count.
            self.reresolves = 0;
        }
        let duration_ms = if position.duration_ms > 0 { position.duration_ms } else { self.state.position.duration_ms };
        self.state.position = Position { duration_ms, ..position };
        self.state.read_at = Some(now);
    }

    /// Finds the next song's stream as soon as this one plays, so that a skip starts at once.
    fn preload(&mut self) {
        let Some(current) = self.queue.current().map(|t| t.id.clone()) else { return };
        if self.preloaded_for.as_ref() == Some(&current) || self.state.position.ms == 0 {
            return;
        }
        self.preloaded_for = Some(current);
        if let Some(next) = self.queue.up_next().cloned() {
            let streams = self.streams.clone();
            // Without a thread there is only no head start.
            let _ = std::thread::Builder::new().name("preload".into()).spawn(move || drop(streams.resolve(&next)));
        }
    }

    fn seek(&mut self, ms: i64, now: Instant) {
        self.jump(ms, now);
        self.engine.seek(ms);
    }

    fn jump(&mut self, ms: i64, now: Instant) {
        self.state.position.ms = ms;
        self.state.read_at = Some(now);
        self.state.jumps += 1;
    }

    fn fail(&mut self, message: String) {
        let title = self.queue.current().map(|t| t.title.clone()).unwrap_or_default();
        self.state.error = Some(PlaybackError { title, message });
    }

    fn advance(&mut self, by_user: bool, keep_error: bool, now: Instant) {
        if !keep_error {
            self.state.error = None;
        }
        if let Move::To(_) = self.queue.next(by_user) {
            return self.start_over(now);
        }
        // The queue has run out: go on with similar songs.
        let mut more = self.queue.current().map_or(Vec::new(), |last| self.streams.radio(last));
        more.retain(|t| self.queue.tracks().iter().all(|have| have.id != t.id));
        if !more.is_empty() {
            self.queue.append(more);
            self.queue.next(true);
            return self.start_over(now);
        }
        self.state.playing = false;
        self.jump(0, now);
        self.engine.pause();
        self.engine.seek(0);
        self.publish();
    }

    /// Loads the song the queue is at, from its beginning.
    fn start_over(&mut self, now: Instant) {
        self.reresolves = 0;
        self.failures = 0;
        self.load(0, now);
    }

    /// Loads the current song, and skips whatever can't be played.
    fn load(&mut self, start_ms: i64, now: Instant) {
        self.retry_at = None;
        self.loaded = None;
        for _ in 0..self.queue.tracks().len() {
            let Some(track) = self.queue.current().cloned() else { break };
            match self.streams.resolve(&track) {
                Lookup::Ready(stream) => {
                    self.failures = 0;
                    self.show(&track, start_ms, false, now);
                    let id = self.engine.load(&stream, start_ms, self.state.playing, self.state.volume);
                    self.loaded = Some((track.id, id));
                    self.next_tick = now;
                    return;
                }
                Lookup::Failed(message) => {
                    // The song before must not play on under the new one's title.
                    self.engine.pause();
                    self.show(&track, start_ms, true, now);
                    let Some(delay) = RETRY_DELAYS.get(self.failures as usize) else {
                        self.fail(message);
                        return self.advance(true, true, now);
                    };
                    self.failures += 1;
                    self.retry_at = Some(now + *delay);
                    return;
                }
                Lookup::Unavailable(message) => self.fail(message),
            }
            if !matches!(self.queue.next(true), Move::To(index) if index > 0 || self.queue.repeat != Repeat::Off) {
                break;
            }
        }
        self.engine.pause();
        self.state.playing = false;
        self.state.position.buffering = false;
        self.publish();
    }

    fn show(&mut self, track: &Track, ms: i64, buffering: bool, now: Instant) {
        self.jump(ms, now);
        self.state.position = Position { ms, duration_ms: track.duration_ms, buffering };
        self.publish();
    }

    fn publish(&mut self) {
        if *self.state.queue != *self.queue.tracks() {
            self.state.queue = self.queue.tracks().into();
        }
        self.state.index = self.queue.index();
        self.state.shuffle = self.queue.shuffled();
        self.state.repeat = self.queue.repeat;
    }
}

/// `DefaultBlossomPlayerTest.kt`, but for the cases about saved songs and being offline.
#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::*;
    use crate::queue::tests::tracks;

    #[derive(Default)]
    struct FakeEngine {
        loads: Vec<(String, i64)>,
        playing: bool,
        position: Position,
    }

    impl Engine for FakeEngine {
        fn load(&mut self, stream: &StreamInfo, start_ms: i64, playing: bool, _volume: f32) -> u64 {
            self.loads.push((stream.url.clone(), start_ms));
            (self.playing, self.position) = (playing, Position { ms: start_ms, ..Position::default() });
            self.loads.len() as u64
        }

        fn play(&mut self) {
            self.playing = true;
        }

        fn pause(&mut self) {
            self.playing = false;
        }

        fn seek(&mut self, ms: i64) {
            self.position.ms = ms;
        }

        fn set_volume(&mut self, _volume: f32) {}

        fn position(&self) -> Option<Position> {
            Some(self.position)
        }
    }

    #[derive(Default)]
    struct Counting {
        fail_next: AtomicU32,
        /// Songs whose address was found invalid.
        dropped: Mutex<Vec<String>>,
        gone: Vec<&'static str>,
        radio: Vec<Track>,
    }

    impl Streams for Counting {
        fn resolve(&self, track: &Track) -> Lookup {
            let id = track.id.source_id();
            if self.gone.contains(&id) {
                return Lookup::Unavailable("gone".into());
            }
            if self.fail_next.try_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok() {
                return Lookup::Failed("no connection".into());
            }
            let n = self.dropped.lock().unwrap().iter().filter(|d| *d == id).count() + 1;
            Lookup::Ready(StreamInfo { url: format!("{id}#{n}"), headers: Vec::new(), mime_type: String::new(), bitrate_kbps: None, expires_at: None })
        }

        fn invalidate(&self, id: &TrackId) {
            self.dropped.lock().unwrap().push(id.source_id().into());
        }

        fn radio(&self, _last: &Track) -> Vec<Track> {
            self.radio.clone()
        }
    }

    struct Test {
        core: Core<FakeEngine>,
        streams: Arc<Counting>,
        now: Instant,
    }

    impl Test {
        fn new(streams: Counting, count: usize) -> Self {
            let streams = Arc::new(streams);
            let mut test = Self { core: Core::new(FakeEngine::default(), streams.clone()), streams, now: Instant::now() };
            test.command(Command::SetQueue { tracks: tracks(count), index: 0 });
            test
        }

        fn command(&mut self, command: Command) {
            self.core.command(command, self.now);
            self.core.tick(self.now);
        }

        fn event(&mut self, event: Event) {
            self.core.event(self.core.engine.loads.len() as u64, event, self.now);
            self.core.tick(self.now);
        }

        fn expired(&mut self) {
            self.event(Event::Failed { status: Some(403), message: "HTTP 403".into() });
        }

        fn at(&mut self, ms: i64) {
            self.core.engine.position = Position { ms, duration_ms: 200_000, buffering: false };
            self.wait(TICK);
        }

        /// Lets time pass, waking the player when it asks to be.
        fn wait(&mut self, time: Duration) {
            let end = self.now + time;
            while let Some(wait) = self.core.wakes_in(self.now).filter(|w| self.now + *w <= end) {
                self.now += wait;
                self.core.tick(self.now);
            }
            self.now = end;
        }

        fn last(&self) -> (&str, i64) {
            let (url, start) = self.core.engine.loads.last().unwrap();
            (url, *start)
        }
    }

    #[test]
    fn an_expired_stream_is_found_again_at_the_same_place() {
        let mut t = Test::new(Counting::default(), 3);
        t.at(95_000);
        t.expired();
        assert_eq!(t.last(), ("t0#2", 95_000));
        assert!(t.core.state().playing && t.core.state().error.is_none());
    }

    #[test]
    fn three_failures_in_a_row_say_so_and_skip() {
        for repeat in [Repeat::Off, Repeat::One] {
            let mut t = Test::new(Counting::default(), 3);
            t.command(Command::SetRepeat(repeat));
            (0..3).for_each(|_| t.expired());
            assert_eq!(t.core.state().error.as_ref().unwrap().title, "Song 0");
            assert_eq!((t.core.state().index, t.last()), (Some(1), ("t1#1", 0)));
        }
    }

    #[test]
    fn failures_with_music_in_between_do_not_add_up() {
        let mut t = Test::new(Counting::default(), 3);
        for i in 1..5 {
            t.expired();
            t.at(10_000 * i);
        }
        assert_eq!((t.core.state().index, &t.core.state().error), (Some(0), &None));
    }

    #[test]
    fn late_events_of_the_song_before_are_ignored() {
        let mut t = Test::new(Counting::default(), 3);
        t.command(Command::Next);
        t.core.event(1, Event::Ended, t.now);
        assert_eq!((t.core.state().index, t.core.state().position.ms), (Some(1), 0));
    }

    #[test]
    fn a_seek_shows_at_once_and_a_late_previous_starts_the_song_again() {
        let mut t = Test::new(Counting::default(), 3);
        t.command(Command::Next);
        t.at(10_000);
        assert_eq!(t.core.state().position.duration_ms, 200_000);
        t.command(Command::SeekTo(50_000));
        assert_eq!(t.core.state().position.ms, 50_000);
        t.command(Command::Previous);
        assert_eq!((t.core.state().index, t.core.state().position.ms), (Some(1), 0));
        t.command(Command::Previous);
        assert_eq!(t.core.state().index, Some(0));
    }

    #[test]
    fn removing_the_only_song_stops() {
        let mut t = Test::new(Counting::default(), 1);
        t.command(Command::Remove(0));
        assert!(!t.core.engine.playing && !t.core.state().playing);
        assert_eq!((t.core.state().index, t.core.wakes_in(t.now)), (None, None));
    }

    #[test]
    fn a_broken_lookup_tries_the_same_song_again() {
        for ended in [true, false] {
            let mut t = Test::new(Counting::default(), 3);
            t.streams.fail_next.store(1, Relaxed);
            if ended { t.event(Event::Ended) } else { t.command(Command::Next) }
            assert_eq!(t.core.state().index, Some(1));
            assert!(t.core.state().playing && t.core.state().position.buffering && !t.core.engine.playing);
            t.wait(Duration::from_secs(10));
            assert_eq!(t.last(), ("t1#1", 0));
            assert!(t.core.engine.playing && t.core.state().error.is_none());
        }
    }

    #[test]
    fn a_song_that_keeps_failing_is_skipped_with_an_error() {
        let mut t = Test::new(Counting::default(), 3);
        t.streams.fail_next.store(4, Relaxed);
        t.event(Event::Ended);
        t.wait(Duration::from_secs(120));
        assert_eq!((t.core.state().index, t.last()), (Some(2), ("t2#1", 0)));
        assert_eq!(t.core.state().error.as_ref().unwrap().title, "Song 1");
        assert!(t.core.engine.playing);
    }

    #[test]
    fn a_pause_calls_off_the_retry_and_play_asks_again() {
        let mut t = Test::new(Counting::default(), 3);
        t.streams.fail_next.store(1, Relaxed);
        t.event(Event::Ended);
        t.command(Command::Pause);
        t.wait(Duration::from_secs(60));
        assert_eq!((t.core.engine.loads.len(), t.core.engine.playing), (1, false));
        t.command(Command::Play);
        assert_eq!(t.last(), ("t1#1", 0));
        assert!(t.core.engine.playing);
    }

    #[test]
    fn what_cannot_be_played_is_passed_over() {
        let mut t = Test::new(Counting { gone: vec!["t1"], ..Default::default() }, 3);
        t.command(Command::Next);
        assert_eq!((t.core.state().index, t.last()), (Some(2), ("t2#1", 0)));
        assert_eq!(t.core.state().error.as_ref().unwrap().title, "Song 1");
        let t = Test::new(Counting { gone: vec!["t0", "t1"], ..Default::default() }, 2);
        assert!(!t.core.state().playing && t.core.engine.loads.is_empty());
    }

    #[test]
    fn similar_songs_follow_the_last_one() {
        let radio = || tracks(3);
        let mut t = Test::new(Counting { radio: radio(), ..Default::default() }, 1);
        t.event(Event::Ended);
        assert_eq!((t.core.state().queue.len(), t.core.state().index), (3, Some(1)), "without the one that was there");
        let mut t = Test::new(Counting::default(), 1);
        t.at(199_000);
        t.event(Event::Ended);
        assert!(!t.core.state().playing);
        assert_eq!((t.core.state().index, t.core.state().position.ms), (Some(0), 0));
    }

    #[test]
    fn no_sound_device_stops_and_play_tries_again() {
        let mut t = Test::new(Counting::default(), 2);
        t.event(Event::NoDevice("no audio output device".into()));
        assert!(!t.core.state().playing && t.core.state().error.is_some());
        t.command(Command::Play);
        assert_eq!(t.core.engine.loads.len(), 2);
        assert!(t.core.state().playing && t.core.state().error.is_none());
    }
}
