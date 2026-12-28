// SPDX-License-Identifier: Apache-2.0
// Copyright 2023 The Android Open Source Project
// Ported from androidx.compose.foundation 1.12.2 (BasicMarquee.kt).
// Modified for blossom, 2026: in Rust.
//! `basicMarquee`: a line that is too long passes by three times.

use crate::motion::NANOS_PER_MS;

const TIMES: i64 = 3;
/// Before each time, in milliseconds.
const REST: f32 = 1_200.0;
/// In dp a millisecond.
const SPEED: f32 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Marquee {
    began: i64,
    /// Of the text and its frame, in pixels.
    widths: (f32, f32),
    /// How far the text has gone to the left, in pixels.
    pub at: f32,
    pub running: bool,
}

impl Marquee {
    /// Goes on, or starts again with a text of another width.
    pub fn frame(before: Option<Self>, widths: (f32, f32), scale: f32, now: i64) -> Self {
        let began = before.filter(|marquee| marquee.widths == widths).map_or(now, |marquee| marquee.began);
        let length = (Self::next(widths) / (SPEED * scale)).ceil();
        let once = REST + length;
        let gone = (now - began) as f32 / NANOS_PER_MS as f32;
        let running = gone < once * TIMES as f32;
        let at = if running { ((gone % once - REST) / length).max(0.0) * Self::next(widths) } else { 0.0 };
        Self { began, widths, at, running }
    }

    /// How far behind the text it comes again: a third of the frame after its end.
    pub fn next((text, frame): (f32, f32)) -> f32 {
        text + (frame / 3.0).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rests_and_goes_by_three_times() {
        let widths = (360.0, 270.0);
        let at = |ms: i64| {
            let start = Marquee::frame(None, widths, 1.0, 0);
            let marquee = Marquee::frame(Some(start), widths, 1.0, ms * NANOS_PER_MS);
            (marquee.at.round(), marquee.running)
        };
        // 450 px at 30 a second take 15 s.
        assert_eq!([0, 1_200, 8_700, 16_190, 16_201, 24_900].map(at), [0.0, 0.0, 225.0, 450.0, 0.0, 225.0].map(|at| (at, true)));
        assert_eq!(at(48_600), (0.0, false));
    }
}
