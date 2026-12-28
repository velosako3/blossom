// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pushing a list row out to the side to be rid of it: Material's `SwipeToDismissBox` on Compose's
//! `anchoredDraggable`, which also follows a mouse.

use std::time::Instant;

use skia_safe::Point;

use super::{Id, Tree};
use crate::motion::{Animated, Easing, Spec};

/// A press has to go this many dp to the side before it stops being a click. Compose only waits for 0.125 dp of a
/// mouse, so that a hand that isn't quite still can't click a row.
const SLOP: f32 = 4.0;
/// Let go faster than this, in dp a second, the row goes on in that direction.
const FAST: f32 = 125.0;
/// Let go slower, it goes on once it is this many dp away: `SwipeToDismissBoxDefaults.positionalThreshold`.
const FAR: f32 = 56.0;
/// `AnchoredDraggableDefaults.SnapAnimationSpec`, Compose's plain `tween()`.
const SETTLE: Spec = Spec::Tween { ms: 300, easing: Easing::FAST_OUT_SLOW_IN };
/// The hand's speed comes from this many ms before it let go, and is none if it was still for so long.
const HORIZON: f32 = 100.0;
const STILL: f32 = 40.0;

/// A press on a row that can be pushed away.
pub(super) struct Swipe {
    pub(super) id: Id,
    from: Point,
    /// Where the row was when it was taken, once the press became a push.
    start: Option<f32>,
    since: Instant,
    /// When the pointer was where, in ms and pixels.
    trail: Vec<(f32, f32)>,
}

/// How far to the side a row is, in pixels.
pub(super) struct Swiped {
    pub(super) offset: Animated<f32>,
    /// The app was told.
    gone: bool,
}

impl<M: Clone> Tree<M> {
    pub(super) fn begin_swipe(&mut self, id: Id, from: Point) {
        if self.states.get(&id).and_then(|state| state.swiped.as_ref()).is_none_or(|swiped| !swiped.gone) {
            self.swipe = Some(Swipe { id, from, start: None, since: Instant::now(), trail: vec![(0.0, from.x)] });
        }
    }

    /// The pointer moved. True if a row went with it.
    pub(super) fn swipe_to(&mut self, x: f32) -> bool {
        let (slop, now) = (SLOP * self.theme.scale, self.swiped(self.swipe.as_ref().map_or(0, |swipe| swipe.id)));
        let Some(swipe) = &mut self.swipe else { return false };
        swipe.trail.push((swipe.since.elapsed().as_secs_f32() * 1_000.0, x));
        let begins = swipe.start.is_none();
        if begins {
            let way = x - swipe.from.x;
            if way.abs() <= slop {
                return false;
            }
            swipe.start = Some(now);
            swipe.from.x += slop.copysign(way);
        }
        let (id, to) = (swipe.id, swipe.start.unwrap_or(0.0) + x - swipe.from.x);
        if begins {
            // It is no click any more.
            self.pressed = None;
            self.pressed_since = None;
        }
        let Some(width) = self.find(id).map(|(element, _)| element.rect.width()) else { return true };
        let swiped = self.states.entry(id).or_default().swiped.get_or_insert_with(|| Swiped { offset: Animated::new(0.0), gone: false });
        swiped.offset = Animated::new(to.clamp(-width, width));
        self.dirty = true;
        self.tell_swiped(id);
        true
    }

    /// The pointer was let go. True if it held a row.
    pub(super) fn end_swipe(&mut self) -> bool {
        let Some(swipe) = self.swipe.take().filter(|swipe| swipe.start.is_some()) else { return false };
        let speed = velocity(&swipe.trail, swipe.since.elapsed().as_secs_f32() * 1_000.0);
        let Some(width) = self.find(swipe.id).map(|(element, _)| element.rect.width()) else { return true };
        let scale = self.theme.scale;
        if let Some(swiped) = self.states.get_mut(&swipe.id).and_then(|state| state.swiped.as_mut()) {
            swiped.offset.animate_to(target(swiped.offset.value(), width, speed, scale), SETTLE);
        }
        self.dirty = true;
        true
    }

    /// How far to the side of its place an element is.
    pub(super) fn swiped(&self, id: Id) -> f32 {
        self.states.get(&id).and_then(|state| state.swiped.as_ref()).map_or(0.0, |swiped| swiped.offset.value())
    }

    /// Moves rows that were let go on, and tells the app of those that are gone.
    pub(super) fn step_swiped(&mut self, now: i64) {
        let moving = |(id, state): (&Id, &mut super::State<M>)| {
            let offset = &mut state.swiped.as_mut()?.offset;
            offset.running().then(|| offset.frame(now)).map(|_| *id)
        };
        let moved: Vec<Id> = self.states.iter_mut().filter_map(moving).collect();
        for id in moved {
            self.dirty = true;
            self.tell_swiped(id);
        }
    }

    /// Past the middle of its way the row counts as gone, whether it is still held or not.
    fn tell_swiped(&mut self, id: Id) {
        let Some((element, _)) = self.find(id) else { return };
        let (width, message) = (element.rect.width(), element.view.more.as_ref().and_then(|more| more.on_swipe.clone()));
        let Some(swiped) = self.states.get_mut(&id).and_then(|state| state.swiped.as_mut()) else { return };
        if !swiped.gone && swiped.offset.value().abs() >= width / 2.0 {
            swiped.gone = true;
            self.messages.extend(message);
        }
    }
}

/// How fast the pointer was when it was let go at `now`, in pixels a second.
fn velocity(trail: &[(f32, f32)], now: f32) -> f32 {
    let recent: Vec<_> = trail.iter().filter(|(at, _)| now - at <= HORIZON).collect();
    if recent.len() < 2 || recent.last().is_none_or(|(at, _)| now - at > STILL) {
        return 0.0;
    }
    let count = recent.len() as f32;
    let (at, x) = recent.iter().fold((0.0, 0.0), |sum, (at, x)| (sum.0 + at / count, sum.1 + x / count));
    let (up, over) = recent.iter().fold((0.0, 0.0), |sum, (t, p)| (sum.0 + (t - at) * (p - x), sum.1 + (t - at) * (t - at)));
    if over > 0.0 { up / over * 1_000.0 } else { 0.0 }
}

/// Where a row that is let go `offset` pixels away goes: back, or out to a side. `computeTarget`.
fn target(offset: f32, width: f32, speed: f32, scale: f32) -> f32 {
    let (left, right) = if offset < 0.0 { (-width, 0.0) } else { (0.0, width) };
    let forward = speed > 0.0;
    if speed == 0.0 {
        if offset - left < right - offset { left } else { right }
    } else if speed.abs() >= FAST * scale {
        if forward { right } else { left }
    } else {
        let from = if forward { left } else { right };
        let goes_on = (from - offset).abs() >= FAR * scale;
        if goes_on == forward { right } else { left }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_goes_on_when_it_is_far_or_fast() {
        let at = |offset, speed| target(offset, 400.0, speed, 1.0);
        assert_eq!([at(30.0, 0.0), at(210.0, 0.0), at(-30.0, 0.0), at(-210.0, 0.0)], [0.0, 400.0, 0.0, -400.0], "at rest, to the nearest");
        assert_eq!([at(30.0, 200.0), at(30.0, -200.0), at(-30.0, -200.0), at(-300.0, 200.0)], [400.0, 0.0, -400.0, 0.0], "fast, on that way");
        assert_eq!([at(50.0, 60.0), at(60.0, 60.0), at(-50.0, -60.0), at(-60.0, -60.0)], [0.0, 400.0, 0.0, -400.0], "slow, once it is far");
        assert_eq!([at(380.0, -60.0), at(300.0, -60.0)], [400.0, 0.0]);
    }

    #[test]
    fn the_speed_is_that_of_the_last_moment() {
        assert_eq!(velocity(&[(0.0, 0.0), (200.0, 500.0), (210.0, 501.0), (220.0, 502.0)], 225.0).round(), 100.0);
        assert_eq!(velocity(&[(0.0, 0.0), (10.0, 50.0)], 60.0), 0.0, "it was held still");
        assert_eq!(velocity(&[(0.0, 0.0)], 1.0), 0.0);
    }
}
