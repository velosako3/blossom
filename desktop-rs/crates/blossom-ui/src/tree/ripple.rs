// SPDX-License-Identifier: Apache-2.0
// Copyright 2020 The Android Open Source Project
// Ported from androidx.compose.material.ripple 1.12.2 (Ripple.kt, RippleAnimation.kt).
// Modified for blossom, 2026: in Rust.
//! What Material shows on a control: a layer under the pointer or with the keyboard, and circles that grow from presses.

use skia_safe::{Canvas, Paint, Point, Rect};

use crate::color::Rgba;
use crate::motion::{Animated, Easing, NANOS_PER_MS, Spec};

const HOVERED: f32 = 0.08;
const FOCUSED: f32 = 0.1;
const PRESSED: f32 = 0.1;
/// In milliseconds.
const FADE_IN: f32 = 75.0;
const GROW: f32 = 225.0;
const FADE_OUT: f32 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Touch {
    Hover,
    Focus,
}

#[derive(Debug)]
struct Press {
    /// None for the middle: the press of a key.
    from: Option<Point>,
    began: Option<i64>,
    released: bool,
    /// Since when it goes: from the frame after the one that found it let go and fully grown.
    fades: Option<i64>,
}

#[derive(Debug)]
pub struct Ripple {
    layer: Animated<f32>,
    /// The one that came last counts.
    touches: Vec<Touch>,
    presses: Vec<Press>,
    now: i64,
}

impl Default for Ripple {
    fn default() -> Self {
        Self { layer: Animated::new(0.0), touches: Vec::new(), presses: Vec::new(), now: 0 }
    }
}

impl Ripple {
    /// A press began at this point, or with a key.
    pub fn press(&mut self, from: Option<Point>) {
        self.presses.push(Press { from, began: None, released: false, fades: None });
    }

    pub(super) fn is_held(&self) -> bool {
        self.presses.iter().any(|press| !press.released)
    }

    /// Goes on to the frame at `now`, with what is the case then.
    pub fn frame(&mut self, now: i64, hovered: bool, focused: bool, pressed: bool) {
        let last_frame = std::mem::replace(&mut self.now, now);
        self.layer.frame(now);
        let before = self.touches.last().copied();
        for (touch, on) in [(Touch::Hover, hovered), (Touch::Focus, focused)] {
            match self.touches.iter().position(|other| *other == touch) {
                Some(at) if !on => _ = self.touches.remove(at),
                None if on => self.touches.push(touch),
                _ => {}
            }
        }
        let last = self.touches.last().copied();
        if last != before {
            let (alpha, ms) = match last {
                Some(Touch::Hover) => (HOVERED, 15),
                Some(Touch::Focus) => (FOCUSED, 45),
                None => (0.0, 15),
            };
            self.layer.animate_to(alpha, Spec::Tween { ms, easing: Easing::Linear });
        }
        let newest = self.presses.len();
        for (i, press) in self.presses.iter_mut().enumerate() {
            press.began.get_or_insert(now);
            // A new press lets go of the one before.
            press.released |= !pressed || i + 1 < newest;
            if press.released && press.age(last_frame) >= GROW {
                press.fades.get_or_insert(now);
            }
        }
        self.presses.retain(|press| press.alpha(now) > 0.0 || !press.released);
    }

    pub fn running(&self) -> bool {
        let growing = |press: &Press| press.released || press.age(self.now) < GROW;
        self.layer.running() || self.presses.iter().any(growing)
    }

    /// Whether there is anything to draw.
    pub fn shows(&self) -> bool {
        self.layer.value() > 0.0 || !self.presses.is_empty()
    }

    pub fn draw(&self, canvas: &Canvas, bounds: Rect, color: Rgba, scale: f32) {
        if !self.shows() {
            return;
        }
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        canvas.save();
        canvas.clip_rect(bounds, None, false);
        if self.layer.value() > 0.0 {
            canvas.draw_rect(bounds, paint.set_color(color.with_alpha(self.layer.value()).skia()));
        }
        for press in &self.presses {
            let (center, radius) = press.circle(self.now, bounds, scale);
            canvas.draw_circle(center, radius, paint.set_color(color.with_alpha(PRESSED * press.alpha(self.now)).skia()));
        }
        canvas.restore();
    }
}

impl Press {
    fn age(&self, now: i64) -> f32 {
        (now - self.began.unwrap_or(now)) as f32 / NANOS_PER_MS as f32
    }

    /// Of the whole strength. However short a press is, its circle grows to the end before it fades.
    fn alpha(&self, now: i64) -> f32 {
        let age = self.age(now);
        match self.fades {
            Some(fades) => 1.0 - ((age - self.age(fades)) / FADE_OUT).clamp(0.0, 1.0),
            None if self.released => 1.0,
            None => (age / FADE_IN).min(1.0),
        }
    }

    fn circle(&self, now: i64, bounds: Rect, scale: f32) -> (Point, f32) {
        let gone = (self.age(now) / GROW).min(1.0);
        let (width, height) = (bounds.width(), bounds.height());
        let (middle, small, whole) = (bounds.center(), width.max(height) * 0.3, width.hypot(height) / 2.0 + 10.0 * scale);
        let from = self.from.unwrap_or(middle);
        (from + (middle - from) * gone, small + (whole - small) * Easing::FAST_OUT_SLOW_IN.at(gone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = NANOS_PER_MS;

    #[test]
    fn a_circle_grows_from_the_press_to_the_middle() {
        let press = Press { from: Some(Point::new(10.0, 20.0)), began: Some(0), released: false, fades: None };
        let bounds = Rect::from_wh(300.0, 40.0);
        assert_eq!(press.circle(0, bounds, 1.0), (Point::new(10.0, 20.0), 90.0));
        assert_eq!(press.circle(225 * MS, bounds, 1.0), (Point::new(150.0, 20.0), 300f32.hypot(40.0) / 2.0 + 10.0));
        assert_eq!((press.alpha(0), press.alpha(30 * MS), press.alpha(500 * MS)), (0.0, 0.4, 1.0));
    }

    #[test]
    fn a_short_press_is_seen_in_full() {
        let mut ripple = Ripple::default();
        ripple.press(None);
        ripple.frame(0, false, false, true);
        let alphas: Vec<f32> = (1..=20).map(|frame| {
            ripple.frame(frame * 20 * MS, false, false, frame < 2);
            ripple.presses.first().map_or(0.0, |press| (press.alpha(ripple.now) * 100.0).round())
        }).collect();
        // Grown at 240 ms; the next frame starts to fade it.
        assert_eq!(alphas[..13], [27.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0]);
        assert_eq!(alphas[13..], [87.0, 73.0, 60.0, 47.0, 33.0, 20.0, 7.0]);
        assert!(ripple.running());
        ripple.frame(420 * MS, false, false, false);
        assert!(!ripple.running() && ripple.presses.is_empty());
    }

    #[test]
    fn the_last_touch_decides_the_layer() {
        let mut ripple = Ripple::default();
        let mut settle = |hovered, focused| {
            let start = ripple.now;
            (1..20).for_each(|frame| ripple.frame(start + frame * 16 * MS, hovered, focused, false));
            assert!(!ripple.running());
            ripple.layer.value()
        };
        assert_eq!([settle(true, false), settle(true, true), settle(true, false), settle(false, false)], [HOVERED, FOCUSED, HOVERED, 0.0]);
    }
}
