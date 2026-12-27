// SPDX-License-Identifier: AGPL-3.0-or-later
//! `PlayTracker`: how long each song was really listened to. Only time in which sound came out counts. A play counts for
//! the statistics after 30 seconds, or when the song got to its end.

use blossom_sources::Track;

use crate::op::PlayEvent;

pub const COUNTS_MS: i64 = 30_000;
/// This close to the end is the end.
const END_MS: i64 = 1_500;

/// What the player does at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Now<'a> {
    /// The song and its place in the queue.
    pub song: Option<(&'a Track, usize)>,
    /// Sound comes out.
    pub sounding: bool,
    pub position_ms: i64,
    /// 0 if the player doesn't know.
    pub duration_ms: i64,
}

struct Current {
    play: PlayEvent,
    index: usize,
    sounding_since: Option<i64>,
    position_ms: i64,
    duration_ms: i64,
}

impl Current {
    fn event(&self, now: i64) -> PlayEvent {
        PlayEvent { played_ms: self.play.played_ms + self.sounding_since.map_or(0, |since| now - since), ..self.play.clone() }
    }
}

pub struct Tracker {
    device: String,
    current: Option<Current>,
}

impl Tracker {
    pub fn new(device: &str) -> Self {
        Self { device: device.into(), current: None }
    }

    /// Takes note of what the player does at `at` (milliseconds since 1970). Returns the play this ended.
    pub fn see(&mut self, now: Now, at: i64) -> Option<PlayEvent> {
        let ended = self.current.as_ref().and_then(|current| {
            let at_end = current.duration_ms > 0 && current.position_ms >= current.duration_ms - END_MS;
            let same = now.song.is_some_and(|(track, index)| track.id == current.play.track.id && index == current.index);
            // The same song from the start again is another play.
            (!same || at_end && now.position_ms < END_MS).then_some(at_end)
        });
        let finished = ended.and_then(|at_end| self.end(at_end, at));
        let (track, index) = now.song?;
        let device_id = &self.device;
        let current = self.current.get_or_insert_with(|| Current {
            play: PlayEvent { id: crate::new_id(), track: track.clone(), started_at: at, played_ms: 0, counted: false, device_id: device_id.clone() },
            index,
            sounding_since: None,
            position_ms: 0,
            duration_ms: 0,
        });
        if now.sounding {
            current.sounding_since.get_or_insert(at);
        } else if let Some(since) = current.sounding_since.take() {
            current.play.played_ms += at - since;
        }
        current.position_ms = now.position_ms;
        current.duration_ms = if now.duration_ms > 0 { now.duration_ms } else { track.duration_ms };
        finished
    }

    fn end(&mut self, at_end: bool, at: i64) -> Option<PlayEvent> {
        let play = self.current.take()?.event(at);
        let counted = play.played_ms >= COUNTS_MS || at_end;
        (play.played_ms > 0).then_some(PlayEvent { counted, ..play })
    }

    /// Ends the play that is under way, because the app is.
    pub fn finish(&mut self, at: i64) -> Option<PlayEvent> {
        self.end(false, at)
    }

    /// The play that is under way, to be kept in case the app never gets to finish it: [`recover`].
    pub fn checkpoint(&self, at: i64) -> Option<PlayEvent> {
        self.current.as_ref().map(|current| current.event(at)).filter(|play| play.played_ms > 0)
    }
}

/// A play a crash cut off, from its checkpoint.
pub fn recover(json: &str) -> Option<PlayEvent> {
    let play: PlayEvent = serde_json::from_str(json).ok()?;
    let counted = play.played_ms >= COUNTS_MS;
    (play.played_ms > 0).then_some(PlayEvent { counted, ..play })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::track;

    struct Rig {
        tracker: Tracker,
        songs: Vec<Track>,
        index: usize,
        playing: bool,
        position: i64,
        time: i64,
        recorded: Vec<PlayEvent>,
    }

    impl Rig {
        fn new(duration_ms: i64) -> Self {
            let songs = (0..3).map(|n| Track { duration_ms, ..track(n) }).collect();
            Self { tracker: Tracker::new("dev"), songs, index: 0, playing: false, position: 0, time: 1_800_000_000_000, recorded: Vec::new() }
        }
        fn see(&mut self) {
            let song = &self.songs[self.index];
            let now = Now { song: Some((song, self.index)), sounding: self.playing, position_ms: self.position, duration_ms: song.duration_ms };
            self.recorded.extend(self.tracker.see(now, self.time));
        }
        fn run(&mut self, playing: bool, ms: i64) {
            self.playing = playing;
            self.see();
            for _ in 0..ms / 250 {
                self.time += 250;
                self.position += if playing { 250 } else { 0 };
                self.see();
            }
        }
        fn next(&mut self) {
            (self.index, self.position) = (self.index + 1, 0);
            self.see();
        }
        fn plays(&self) -> Vec<(i64, bool)> {
            self.recorded.iter().map(|play| (play.played_ms, play.counted)).collect()
        }
    }

    #[test]
    fn thirty_seconds_count_and_less_does_not() {
        for (ms, counted) in [(29_000, false), (30_000, true)] {
            let mut rig = Rig::new(180_000);
            rig.run(true, ms);
            rig.next();
            assert_eq!(rig.plays(), [(ms, counted)]);
        }
    }

    #[test]
    fn a_short_song_counts_at_its_end_and_so_does_each_repeat() {
        let mut rig = Rig::new(20_000);
        rig.run(true, 20_000);
        rig.position = 0;
        rig.run(true, 20_000);
        rig.next();
        assert_eq!(rig.plays(), [(20_000, true), (20_000, true)]);
        assert_ne!(rig.recorded[0].id, rig.recorded[1].id);
    }

    #[test]
    fn neither_pauses_nor_jumps_count() {
        let mut rig = Rig::new(180_000);
        rig.run(true, 10_000);
        rig.run(false, 3_600_000);
        rig.position = 65_000;
        rig.run(true, 10_000);
        rig.next();
        assert_eq!(rig.plays(), [(20_000, false)]);
        rig.playing = false;
        rig.see();
        rig.next();
        assert_eq!(rig.recorded.len(), 1, "skipped without a sound");
    }

    #[test]
    fn a_crash_loses_little() {
        let mut rig = Rig::new(180_000);
        assert_eq!(rig.tracker.checkpoint(rig.time), None);
        rig.run(true, 40_000);
        let kept = serde_json::to_string(&rig.tracker.checkpoint(rig.time).unwrap()).unwrap();
        let play = recover(&kept).unwrap();
        assert_eq!((play.played_ms, play.counted, play.started_at), (40_000, true, 1_800_000_000_000));
        assert_eq!(rig.tracker.finish(rig.time).unwrap().id, play.id);
        assert_eq!(recover("{}"), None);
    }
}
