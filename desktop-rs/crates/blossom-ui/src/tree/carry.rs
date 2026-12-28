// SPDX-License-Identifier: AGPL-3.0-or-later
//! Dragging a list row to another place: `sh.calvin.reorderable`, which blossom's playlists and queue use. The row
//! follows the pointer, the others make room, and near the edge the list scrolls.

use std::ops::Range;
use std::rc::Rc;

use super::input::find_view;
use super::{Id, PLACEMENT, Tree};
use crate::motion::{Animated, NANOS_PER_MS};
use crate::view::Kind;

/// This close to the edge, in dp, the list scrolls, by up to so many dp a second.
const EDGE: f32 = 48.0;
const SPEED: f32 = 600.0;

pub(super) struct Carry<M> {
    list: Id,
    row: usize,
    pub(super) row_id: Id,
    rows: Range<usize>,
    /// Where in the row the pointer took it, and where the row's top edge is in the list now, in pixels.
    grab: f32,
    pub(super) top: f32,
    on_move: Rc<dyn Fn(usize, usize) -> M>,
    on_drop: M,
    /// The app was told of a move and hasn't shown the list again yet.
    moved: bool,
}

impl<M: Clone> Tree<M> {
    /// Takes the row whose handle this is. The rows need keys.
    pub(super) fn pick_up(&mut self, handle: Id) -> bool {
        let Some(point) = self.pointer else { return false };
        let within = |(id, state): (&Id, &super::State<M>)| {
            let list = state.list.as_ref()?;
            list.rows.iter().find(|(_, row)| find_view(row, handle).is_some()).map(|(n, row)| (*id, *n, row.id, row.rect.top))
        };
        let Some((list, row, row_id, top)) = self.states.iter().find_map(within) else { return false };
        let Some((_, place)) = self.find(list) else { return false };
        let Some(control) = self.find(handle).and_then(|(element, _)| element.view.more.as_ref()?.handle.as_ref()) else { return false };
        let (rows, on_move, on_drop) = (control.rows.clone(), control.on_move.clone(), control.on_drop.clone());
        self.carry = Some(Carry { list, row, row_id, rows, grab: place.local(point).y - top, top, on_move, on_drop, moved: false });
        true
    }

    pub(super) fn put_down(&mut self) -> bool {
        let Some(carry) = self.carry.take() else { return false };
        let place = self.list(carry.list).and_then(|list| list.rows.get(&carry.row)).map(|row| row.rect.top);
        if let Some(top) = place {
            self.slide_from(carry.row_id, carry.top - top);
        }
        self.messages.push(carry.on_drop);
        self.dirty = true;
        true
    }

    /// Lets a row slide to its place from this far below it.
    pub(super) fn slide_from(&mut self, id: Id, pixels: f32) {
        let slide = self.states.entry(id).or_default().slide.insert(Animated::new(pixels));
        slide.animate_to(0.0, PLACEMENT.or_snap(self.theme.reduce_motion));
    }

    /// The row goes where the pointer is, and trades places with the rows whose middle its own has passed.
    pub(super) fn carry_on(&mut self) {
        let (Some(point), Some(carry)) = (self.pointer, &self.carry) else { return };
        let Some((_, place)) = self.find(carry.list) else { return };
        let top = place.local(point).y - carry.grab;
        let Some(list) = self.list(carry.list) else { return };
        let height = list.rows.get(&carry.row).map_or(0.0, |row| row.rect.height());
        let middle = top + height / 2.0;
        let from = carry.row;
        let passed = |(n, row): &(&usize, &super::Element<M>)| {
            let other = row.rect.center_y();
            carry.rows.contains(n) && (**n > from && middle > other || **n < from && middle < other)
        };
        let to = list.rows.iter().filter(passed).map(|(n, _)| *n).max_by_key(|n| n.abs_diff(from)).filter(|_| !carry.moved);
        let Some(carry) = &mut self.carry else { return };
        carry.top = top;
        if let Some(to) = to {
            // The others slide once the app shows the new order.
            (carry.row, carry.moved) = (to, true);
            self.messages.push((carry.on_move)(from, to));
        }
        self.dirty = true;
    }

    pub(super) fn relaid_carry(&mut self) {
        if let Some(carry) = &mut self.carry {
            carry.moved = false;
        }
    }

    /// Scrolls while the row is held near an edge. True while something is carried.
    pub(super) fn step_carry(&mut self, now: i64) -> bool {
        let (Some(point), Some(carry)) = (self.pointer, &self.carry) else { return false };
        let id = carry.list;
        let Some((element, place)) = self.find(id) else { return false };
        let Kind::Lazy(lazy) = &element.view.kind else { return false };
        let edge = EDGE * self.theme.scale;
        let (y, bottom) = (place.local(point).y, element.rect.height() - lazy.bar.unwrap_or(0.0) * self.theme.scale);
        let into = if y < edge { (y - edge) / edge } else { ((y - bottom + edge) / edge).max(0.0) };
        let seconds = ((now - self.now) as f32 / (1_000 * NANOS_PER_MS) as f32).clamp(0.0, 0.05);
        if into != 0.0 && !carry.moved {
            self.scroll(id, into.clamp(-1.0, 1.0) * SPEED * self.theme.scale * seconds);
            self.carry_on();
        }
        true
    }
}
