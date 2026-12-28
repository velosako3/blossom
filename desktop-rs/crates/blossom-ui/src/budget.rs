// SPDX-License-Identifier: AGPL-3.0-or-later
//! `FrameBudgetMonitor`: takes glass down a step where the computer can't keep up with it.

use std::collections::VecDeque;

use crate::glass::Quality;

/// All in milliseconds.
const WINDOW: i64 = 3_000;
const SLOW: f64 = 20.0;
const PERCENTILE: f64 = 0.9;
const QUIET: i64 = 10_000;
const PANIC: f64 = 250.0;
const CAPACITY: usize = 2_048;

pub struct FrameBudget {
    current: Quality,
    /// When each frame of the last seconds came and how long it took.
    frames: VecDeque<(i64, f64)>,
    window_start: Option<i64>,
    quiet_until: i64,
}

impl Default for FrameBudget {
    fn default() -> Self {
        Self { current: Quality::Full, frames: VecDeque::new(), window_start: None, quiet_until: i64::MIN }
    }
}

impl FrameBudget {
    /// The quality to go down to, if that has to be.
    pub fn frame(&mut self, took_ms: f64, now_ms: i64) -> Option<Quality> {
        if self.current == Quality::Off {
            return None;
        }
        if took_ms > PANIC {
            return self.step_down(now_ms);
        }
        if now_ms < self.quiet_until {
            return None;
        }
        let start = *self.window_start.get_or_insert(now_ms);
        if self.frames.len() == CAPACITY {
            self.frames.pop_front();
        }
        self.frames.push_back((now_ms, took_ms));
        while self.frames.front().is_some_and(|(at, _)| *at < now_ms - WINDOW) {
            self.frames.pop_front();
        }
        if now_ms - start < WINDOW {
            return None;
        }
        // At most one in ten may be slow; counting does without the sorting.
        let slow = self.frames.iter().filter(|(_, took)| *took > SLOW).count();
        let allowed = self.frames.len() - (PERCENTILE * self.frames.len() as f64).ceil() as usize;
        if slow > allowed { self.step_down(now_ms) } else { None }
    }

    fn step_down(&mut self, now_ms: i64) -> Option<Quality> {
        self.current = if self.current == Quality::Full { Quality::Reduced } else { Quality::Off };
        self.quiet_until = now_ms + QUIET;
        self.frames.clear();
        self.window_start = None;
        Some(self.current)
    }
}

/// The cases of the Kotlin `FrameBudgetMonitorTest`.
#[cfg(test)]
mod tests {
    use super::*;

    /// `count` frames of `ms` each, one after the other.
    fn feed(budget: &mut FrameBudget, count: usize, ms: f64) -> Vec<(i64, Quality)> {
        let mut at = 0.0;
        let frame = |_| {
            at += ms;
            budget.frame(ms, at as i64).map(|quality| (at as i64, quality))
        };
        (0..count).filter_map(frame).collect()
    }

    #[test]
    fn fast_frames_never_downgrade() {
        assert_eq!(feed(&mut FrameBudget::default(), 200, 16.0), []);
    }

    #[test]
    fn slow_frames_downgrade_once_then_stay_quiet() {
        let mut budget = FrameBudget::default();
        let first = feed(&mut budget, 200, 25.0);
        assert_eq!(first.iter().map(|(_, quality)| *quality).collect::<Vec<_>>(), [Quality::Reduced]);
        let end = first[0].0 + QUIET;
        assert!((5_000..end).step_by(25).all(|at| budget.frame(25.0, at).is_none()));
    }

    #[test]
    fn nothing_below_off() {
        let mut budget = FrameBudget { current: Quality::Reduced, ..FrameBudget::default() };
        let steps = feed(&mut budget, 4_000, 25.0);
        assert_eq!(steps.iter().map(|(_, quality)| *quality).collect::<Vec<_>>(), [Quality::Off]);
    }

    #[test]
    fn a_catastrophic_frame_steps_down_at_once() {
        let mut budget = FrameBudget::default();
        assert_eq!(budget.frame(2_000.0, 2_000), Some(Quality::Reduced));
        assert_eq!(budget.frame(1_500.0, 3_500), Some(Quality::Off));
        assert_eq!(budget.frame(1_500.0, 5_000), None);
    }

    #[test]
    fn one_hitch_is_not_catastrophic() {
        assert_eq!(FrameBudget::default().frame(120.0, 120), None);
    }

    #[test]
    fn a_slow_frame_now_and_then_is_let_pass() {
        let run = |slow: usize| {
            let mut budget = FrameBudget::default();
            (0..400).find_map(|i| budget.frame(if i % 12 < slow { 30.0 } else { 16.0 }, i as i64 * 16))
        };
        assert_eq!((run(1), run(2)), (None, Some(Quality::Reduced)));
    }
}
