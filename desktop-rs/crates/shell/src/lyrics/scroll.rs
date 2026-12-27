// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where the list of the lyrics is and how it gets elsewhere: Compose's `LazyListState`, `animateScrollBy` and
//! `animateScrollToItem`.

use blossom_ui::motion::{Animated, Spec};

use super::rows::Row;
use super::{LYRIC_EASING, List, Run};

/// `animateScrollToItem` heads for something this far off until it can see the row, and starts anew every so often, in dp.
const TARGET_DISTANCE: f32 = 2_500.0;
const BOUND_DISTANCE: f32 = 1_500.0;
const MINIMUM_DISTANCE: f32 = 50.0;
/// Compose's `spring()`.
const DEFAULT_SPRING: Spec = Spec::Spring { damping: 1.0, stiffness: 1_500.0 };

/// The list on its way.
pub struct Scroll {
    by: Animated<f32>,
    /// How much of it the list has gone.
    gone: f32,
    /// The row it is looking for, until that comes into view.
    seeks: Option<usize>,
    /// The row to end at exactly.
    lands: Option<usize>,
}

/// Lays a row out and says how high it is.
pub type Heights<'a> = &'a mut dyn FnMut(&mut Vec<Row>, usize) -> f32;

impl List {
    /// Finds the rows in view, and keeps the list within its ends.
    pub fn lay_out(&mut self, height: f32, (above, below): (f32, f32), heights: Heights) {
        let last = self.rows.len() - 1;
        let whole = if self.rest.abs() > 0.5 { self.rest.round_ties_even() } else { 0.0 };
        self.rest -= whole;
        self.offset += whole as i32;
        // From the end back, should the list be scrolled past it.
        for _ in 0..2 {
            while self.offset < 0 && self.first > 0 {
                self.first -= 1;
                self.offset += heights(&mut self.rows, self.first) as i32;
            }
            if self.offset < 0 {
                (self.offset, self.rest) = (0, 0.0);
            }
            while self.offset != 0 && self.first < last {
                let row = heights(&mut self.rows, self.first) as i32;
                if row > self.offset {
                    break;
                }
                self.offset -= row;
                self.first += 1;
            }
            let mut end = above - self.offset as f32;
            for i in self.first..=last {
                end += heights(&mut self.rows, i);
                if end >= height - below {
                    break;
                }
            }
            let missing = (height - below - end) as i32;
            if missing <= 0 || (self.first == 0 && self.offset == 0) {
                break;
            }
            self.offset -= missing;
            self.rest = 0.0;
        }
        self.shown.clear();
        let mut top = above - self.offset as f32;
        let mut before = Vec::new();
        for i in (0..self.first).rev() {
            if top <= 0.0 {
                break;
            }
            top -= heights(&mut self.rows, i);
            before.push((i, top));
        }
        self.shown.extend(before.into_iter().rev());
        let mut top = above - self.offset as f32;
        for i in self.first..=last {
            if top >= height {
                break;
            }
            self.shown.push((i, top));
            top += heights(&mut self.rows, i);
        }
    }

    /// Moves by pixels among the rows laid out already; the next frame lays out the rest.
    pub fn scroll_known(&mut self, by: f32, height: f32, padding: (f32, f32)) {
        self.rest += by;
        if by > 0.0 {
            // Not past the end, should it be in view.
            if let Some(end) = self.end().map(|end| (end + padding.1 - height).max(0.0)) {
                self.rest = self.rest.min(end);
            }
        }
    }

    /// Where the last row ends, if it is in view.
    fn end(&self) -> Option<f32> {
        let (i, top) = self.shown.last()?;
        (*i == self.rows.len() - 1).then(|| top + self.rows[*i].height())
    }

    pub fn at_end(&self, height: f32, padding: (f32, f32)) -> bool {
        self.end().is_some_and(|end| end <= height - padding.1)
    }

    /// Goes to the row that is about to be sung.
    pub fn follow(&mut self, focus: usize, lead: i64, height: f32, padding: (f32, f32), heights: Heights) {
        if !std::mem::replace(&mut self.placed, true) {
            (self.first, self.offset, self.rest, self.scroll) = (focus, 0, 0.0, None);
            // Compose places the list a frame before it knows how much room to leave after the last line.
            return self.lay_out(height, (padding.0, 0.0), heights);
        }
        let started = |to: f32, spec: Spec| {
            let mut by = Animated::new(0.0);
            by.animate_to(to, spec);
            by
        };
        if let Some((_, top)) = self.shown.iter().find(|(i, _)| *i == focus) {
            let delta = top - padding.0;
            self.run = Run { delta, ms: lead as u32 };
            self.fans_out = true;
            let by = started(delta, Spec::Tween { ms: lead as u32, easing: LYRIC_EASING });
            self.scroll = by.running().then_some(Scroll { by, gone: 0.0, seeks: None, lands: None });
            return;
        }
        let scroll = Scroll { by: Animated::new(0.0), gone: 0.0, seeks: Some(focus), lands: Some(focus) };
        self.scroll = Some(scroll);
        self.head_for(focus);
    }

    /// Points a search at where the row should be.
    fn head_for(&mut self, target: usize) {
        let (scale, average) = {
            let known: Vec<f32> = self.shown.iter().map(|(i, _)| self.rows[*i].height()).collect();
            (self.rows[self.first].scale(), known.iter().sum::<f32>() / known.len().max(1) as f32)
        };
        let forward = target > self.first;
        let distance = average * (target as f32 - self.first as f32) - self.offset as f32;
        let distance = distance.abs().max(MINIMUM_DISTANCE * scale).min(TARGET_DISTANCE * scale);
        if let Some(scroll) = &mut self.scroll {
            scroll.by.count_from(0.0);
            scroll.gone = 0.0;
            scroll.by.animate_to(if forward { distance } else { -distance }, DEFAULT_SPRING);
        }
    }

    /// Takes the list on by what its animation has moved since the last frame.
    pub fn step_scroll(&mut self, now: i64, scale: f32) {
        let Some(scroll) = &mut self.scroll else { return };
        let running = scroll.by.frame(now);
        let (value, target) = (scroll.by.value(), scroll.by.target());
        // A spring can go past its end.
        let value = if target > 0.0 { value.min(target) } else { value.max(target) };
        self.rest += value - scroll.gone;
        scroll.gone = value;
        let (seeks, lands) = (scroll.seeks, scroll.lands);
        if let Some(row) = seeks {
            let seen = self.shown.iter().find(|(i, _)| *i == row).map(|(_, top)| *top);
            if let Some(top) = seen {
                let to = top - self.above(scale) - self.rest;
                if let Some(scroll) = &mut self.scroll {
                    (scroll.seeks, scroll.gone) = (None, 0.0);
                    scroll.by.count_from(0.0);
                    scroll.by.animate_to(to, DEFAULT_SPRING);
                }
            } else if !running || value.abs() > BOUND_DISTANCE * scale {
                self.head_for(row);
            }
        } else if !running {
            self.scroll = None;
            if let Some(row) = lands {
                (self.first, self.offset, self.rest) = (row, 0, 0.0);
            }
        }
    }

    fn above(&self, scale: f32) -> f32 {
        super::px(super::TOP - super::GLOW_ROOM, scale)
    }
}
