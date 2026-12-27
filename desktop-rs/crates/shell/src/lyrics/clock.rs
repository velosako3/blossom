// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) at 21356206,
// sharedUi/src/jvmSharedMain/kotlin/com/music/bitchord/ui/player/LyricClock.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! Where the lyrics are: a clock that runs on the frames and is steered by the player's readings rather than set by them.
//!
//! 1. A reading is dated by when it was taken, not when it was seen, and compared with where the song was at that moment.
//! 2. Only an announced jump moves the words backwards. A reading that disagrees without one is held back until the next
//!    confirms it, and a confirmed gap behind the words is absorbed by running slower.
//! 3. The newest reading, carried forward at the learned rate, is where the song is; the words close in on it by running
//!    a little faster or slower.

/// How far off a dated reading may be before it is doubted, and how much more for each millisecond since the last one:
/// less once the rate has been measured.
const OUTLIER: f64 = 250.0;
const RATE_SLACK: f64 = 0.2;
const UNSETTLED_RATE_SLACK: f64 = 0.75;
/// Readings refused in a row before the next is taken whatever it says.
const MAX_REJECTIONS: u32 = 2;
/// The rate is measured across readings this far apart, or roughly from a pair until there are.
const MIN_RATE_SPAN: f64 = 900.0;
const RATE_WINDOW: f64 = 4_000.0;
const HISTORY: usize = 16;
const MIN_PAIR_SPAN: f64 = 300.0;
const PAIR_LEARNING: f64 = 0.5;
const MIN_RATE: f64 = 0.25;
const MAX_RATE: f64 = 4.0;
/// The gap closes with this time constant, at most so much faster and slower.
const CORRECTION: f64 = 600.0;
const MAX_SLEW: f64 = 0.25;
const MAX_SLOW: f64 = 0.5;
/// Behind by this much, the words catch up over [`GLIDE`] rather than by running fast.
const GLIDE_FROM: f64 = 300.0;
const GLIDE: f64 = 260.0;
/// An announced jump further than this is taken at once.
const GLIDE_MAX: f64 = 2_000.0;
/// A confirmed gap this wide is another part of the song.
const LOST: f64 = 3_000.0;

/// What the player said about where it is. Times are milliseconds of the clock of the frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub position: i64,
    pub taken_at: f64,
    /// Changes whenever the song jumps on purpose.
    pub jumps: u64,
    /// Playing, and not waiting for data.
    pub playing: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Glide {
    start: f64,
    offset: f64,
    /// Closes a gap by itself rather than following a jump.
    correction: bool,
}

pub struct LyricClock {
    shown: f64,
    last_now: Option<f64>,
    last: Option<Reading>,
    /// When playback was last seen stopped: a reading taken before then was taken standing still.
    held_at: f64,
    held_jumps: Option<u64>,
    last_jumps: Option<u64>,
    jump_pending: bool,
    /// The newest reading believed: when, and where the song was.
    anchor: (f64, f64),
    rate: f64,
    /// Readings believed since the last jump, oldest first.
    history: Vec<(f64, f64)>,
    rate_settled: bool,
    suspect: Option<(f64, f64)>,
    rejections: u32,
    glide: Option<Glide>,
}

impl LyricClock {
    pub fn new(start: i64) -> Self {
        Self {
            shown: start as f64,
            last_now: None,
            last: None,
            held_at: f64::NEG_INFINITY,
            held_jumps: None,
            last_jumps: None,
            jump_pending: false,
            anchor: (0.0, 0.0),
            rate: 1.0,
            history: Vec::with_capacity(HISTORY),
            rate_settled: false,
            suspect: None,
            rejections: 0,
            glide: None,
        }
    }

    pub fn shown(&self) -> i64 {
        self.shown as i64
    }

    /// Moves on to the frame at `now` and says where the lyrics should be drawn.
    pub fn frame(&mut self, now: f64, reading: Reading) -> i64 {
        if !reading.playing {
            self.hold(now, reading);
            return self.shown();
        }
        let first = self.last_now.is_none();
        if self.last_jumps != Some(reading.jumps) {
            self.jump_pending |= self.last_jumps.is_some() && !first;
            self.last_jumps = Some(reading.jumps);
        }
        let is_new = self.last.is_none_or(|last| last.position != reading.position || last.taken_at != reading.taken_at);
        self.last = Some(reading);
        let taken_at = reading.taken_at.min(now);
        let position = reading.position as f64;

        let Some(before) = self.last_now.replace(now) else {
            let resuming = self.held_jumps.take() == Some(reading.jumps);
            // Taken while the song stood still, it is where the song still is.
            let taken_at = if reading.taken_at <= self.held_at { now } else { taken_at };
            self.believe(taken_at, position, false);
            let target = self.target(now);
            // A newer reading can be a little behind where the lyrics stopped, without a jump.
            if !resuming || target >= self.shown {
                self.shown = target;
            }
            return self.shown();
        };

        // Carried up to this frame on what was known before it, and only then corrected by what is new.
        self.advance(now, (now - before).max(0.0));
        if is_new {
            let previous = self.target(now);
            if taken_at >= self.anchor.0 || self.jump_pending {
                self.take(now, taken_at, position);
            }
            if self.glide.is_some_and(|glide| glide.correction) && self.target(now) < previous {
                // The glide's offset belongs to its old target; a lower one would pull the next frame back.
                self.glide = None;
            }
        }
        self.shown()
    }

    /// The song isn't moving. The lyrics stay where they are unless it jumped.
    fn hold(&mut self, now: f64, reading: Reading) {
        if self.last == Some(reading) {
            return;
        }
        let stays = self.held_jumps.or(self.last_jumps) == Some(reading.jumps);
        self.last = Some(reading);
        self.restart();
        if !stays {
            self.shown = reading.position as f64;
        }
        self.held_at = now;
        self.held_jumps = Some(reading.jumps);
    }

    /// Forgets the run so far: the next frame starts a new one.
    fn restart(&mut self) {
        self.last_now = None;
        self.jump_pending = false;
        self.glide = None;
        self.clear_suspect();
    }

    /// Takes a new reading in, or holds it back if it disagrees with the song so far.
    fn take(&mut self, now: f64, at: f64, position: f64) {
        if std::mem::take(&mut self.jump_pending) {
            self.clear_suspect();
            self.believe(at, position, false);
            return self.jump_to(now);
        }
        let elapsed = at - self.anchor.0;
        if (position - (self.anchor.1 + elapsed * self.rate)).abs() <= self.tolerance(elapsed) {
            self.clear_suspect();
            return self.believe(at, position, true);
        }
        // One reading like that is a bad reading; a second that agrees with it is the song somewhere else. And a run of
        // them, however they disagree, means the picture so far is what is wrong.
        let agrees = self.suspect.filter(|(when, place)| {
            let since = at - when;
            since >= 0.0 && (position - (place + since * self.rate)).abs() <= self.tolerance(since)
        });
        self.rejections += 1;
        if let Some((when, place)) = agrees {
            self.clear_suspect();
            self.believe(when, place, false);
            self.believe(at, position, true);
        } else if self.rejections > MAX_REJECTIONS {
            self.clear_suspect();
            self.believe(at, position, false);
        } else {
            self.suspect = Some((at, position));
        }
    }

    fn tolerance(&self, elapsed: f64) -> f64 {
        OUTLIER + elapsed.abs() * if self.rate_settled { RATE_SLACK } else { UNSETTLED_RATE_SLACK }
    }

    /// `continues`: the song has not jumped since the last one, so the two can measure the rate.
    fn believe(&mut self, at: f64, position: f64, continues: bool) {
        self.anchor = (at, position);
        if !continues {
            self.history.clear();
        }
        if self.history.len() == HISTORY {
            self.history.remove(0);
        }
        self.history.push(self.anchor);
        self.learn_rate();
    }

    fn learn_rate(&mut self) {
        let [older @ .., newest] = &self.history[..] else { return };
        let Some(previous) = older.last() else { return };
        let slope = |from: &(f64, f64)| ((newest.1 - from.1) / (newest.0 - from.0)).clamp(MIN_RATE, MAX_RATE);
        if let Some(oldest) = older.iter().find(|r| newest.0 - r.0 <= RATE_WINDOW).filter(|r| newest.0 - r.0 >= MIN_RATE_SPAN) {
            self.rate = slope(oldest);
            self.rate_settled = true;
        } else if !self.rate_settled && newest.0 - previous.0 >= MIN_PAIR_SPAN {
            self.rate += (slope(previous) - self.rate) * PAIR_LEARNING;
        }
    }

    fn clear_suspect(&mut self) {
        self.suspect = None;
        self.rejections = 0;
    }

    fn advance(&mut self, now: f64, dt: f64) {
        let target = self.target(now);
        let step = dt * self.rate;
        let error = target - (self.shown + step);
        if let Some(glide) = self.glide {
            let progress = (now - glide.start) / GLIDE;
            if progress >= 1.0 {
                self.shown = target;
                self.glide = None;
            } else {
                // The offset eases out while the target keeps moving.
                self.shown = target + glide.offset * (1.0 - smoothstep(progress));
            }
        } else if error.abs() >= LOST {
            self.shown = target;
        } else if error >= GLIDE_FROM {
            let offset = self.shown - (target - step);
            self.glide = Some(Glide { start: now - dt, offset, correction: true });
            self.shown = target + offset * (1.0 - smoothstep(dt / GLIDE));
        } else {
            let closing = error * (dt / (dt + CORRECTION));
            self.shown += step + closing.clamp(-MAX_SLOW * step, MAX_SLEW * step);
        }
    }

    /// An announced jump: rolled to when it is near, taken at once when it is not.
    fn jump_to(&mut self, now: f64) {
        let offset = self.shown - self.target(now);
        self.glide = (offset.abs() <= GLIDE_MAX).then_some(Glide { start: now, offset, correction: false });
        if self.glide.is_none() {
            self.shown = self.target(now);
        }
    }

    /// Where the song is at `at`: the newest reading believed, carried forward.
    fn target(&self, at: f64) -> f64 {
        self.anchor.1 + (at - self.anchor.0) * self.rate
    }
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1_000.0 / 60.0;

    fn reading(position: f64, taken_at: f64, jumps: u64) -> Reading {
        Reading { position: position as i64, taken_at, jumps, playing: true }
    }

    /// Runs from `from` to `to` with a reading of `song` every 250 ms, and returns what was shown at each frame.
    fn run(clock: &mut LyricClock, from: f64, to: f64, jumps: u64, song: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
        let mut shown = Vec::new();
        let mut now = from;
        while now < to {
            let taken = from + ((now - from) / 250.0).floor() * 250.0;
            clock.frame(now, reading(song(taken), taken, jumps));
            shown.push((now, clock.shown));
            now += FRAME;
        }
        shown
    }

    fn forward(shown: &[(f64, f64)]) -> bool {
        shown.is_sorted_by(|a, b| a.1 <= b.1)
    }

    #[test]
    fn it_runs_between_readings() {
        let mut clock = LyricClock::new(0);
        let shown = run(&mut clock, 1_000.0, 6_000.0, 0, |t| t + 500.0);
        assert!(forward(&shown) && shown.iter().all(|(now, at)| (at - now - 500.0).abs() < 2.0));
    }

    #[test]
    fn it_learns_the_speed_of_the_song() {
        let mut clock = LyricClock::new(0);
        let shown = run(&mut clock, 0.0, 8_000.0, 0, |t| t * 1.5);
        assert!(forward(&shown) && (clock.rate - 1.5).abs() < 0.01);
        assert!(shown.iter().filter(|(now, _)| *now > 3_000.0).all(|(now, at)| (at - now * 1.5).abs() < 20.0));
    }

    #[test]
    fn a_late_reading_moves_nothing() {
        let mut clock = LyricClock::new(0);
        run(&mut clock, 0.0, 3_000.0, 0, |t| t);
        // The thread stood still for half a second: the reading is old, but dated.
        clock.frame(3_500.0, reading(3_000.0, 3_000.0, 0));
        assert!((clock.shown - 3_500.0).abs() < 5.0, "{}", clock.shown);
    }

    #[test]
    fn one_wrong_reading_is_ignored_and_two_that_agree_are_not() {
        let mut clock = LyricClock::new(0);
        run(&mut clock, 0.0, 3_000.0, 0, |t| t);
        clock.frame(3_016.0, reading(8_000.0, 3_016.0, 0));
        assert!((clock.shown - 3_016.0).abs() < 20.0);
        clock.frame(3_266.0, reading(8_250.0, 3_266.0, 0));
        clock.frame(3_282.0, reading(8_250.0, 3_266.0, 0));
        assert!((clock.shown - 8_266.0).abs() < 20.0, "{}", clock.shown);
    }

    #[test]
    fn it_goes_back_only_for_a_jump() {
        let mut clock = LyricClock::new(0);
        run(&mut clock, 0.0, 3_000.0, 0, |t| t);
        // The song turns out to be 400 ms further back than it said.
        let slow = run(&mut clock, 3_000.0, 9_000.0, 0, |t| t - 400.0);
        assert!(forward(&slow) && (clock.shown - (slow.last().unwrap().0 - 400.0)).abs() < 10.0);
        // Near: it rolls there in 260 ms. Far: at once.
        let near = run(&mut clock, 9_000.0, 10_000.0, 1, |t| t - 1_400.0);
        assert!(!forward(&near) && near[2].1 > near[2].0 - 1_300.0 && (near[20].1 - (near[20].0 - 1_400.0)).abs() < 5.0);
        let far = run(&mut clock, 10_000.0, 10_100.0, 2, |t| t - 9_000.0);
        assert!((far[1].1 - (far[1].0 - 9_000.0)).abs() < 5.0);
    }

    #[test]
    fn a_pause_holds_the_words_still() {
        let mut clock = LyricClock::new(0);
        run(&mut clock, 0.0, 3_000.0, 0, |t| t);
        let before = clock.shown;
        let paused = Reading { playing: false, ..reading(2_950.0, 3_000.0, 0) };
        assert_eq!((clock.frame(3_010.0, paused), clock.frame(9_000.0, paused)), (before as i64, before as i64));
        // On with it: from where it stood, not from where it would be had it played on.
        clock.frame(9_016.0, reading(2_950.0, 3_000.0, 0));
        assert_eq!(clock.shown, before);
        // A jump while paused shows at once.
        clock.frame(9_032.0, Reading { playing: false, ..reading(60_000.0, 9_030.0, 1) });
        assert_eq!(clock.shown(), 60_000);
    }
}
