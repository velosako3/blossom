// SPDX-License-Identifier: AGPL-3.0-or-later
//! `Scrollbar.kt`: a bar over the edge of what scrolls. It can be dragged, and a click beside the thumb jumps there.

use skia_safe::{Canvas, Paint, Point, RRect, Rect};

use super::{Element, Id, Place, Tree};
use crate::view::Kind;

/// The strip along the edge that takes the pointer, and the shortest thumb, in dp.
const GRIP: f32 = 20.0;
const SHORTEST: f32 = 32.0;

/// A thumb being dragged, with the place it was grabbed at in pixels.
pub(super) struct Held {
    pub(super) id: Id,
    grab: f32,
}

/// How far the view is on its way (0 to 1), and how much of the content it shows.
struct Shown {
    position: f32,
    shown: f32,
    /// How long the bar is, and along which side.
    length: f32,
    sideways: bool,
}

impl<M: Clone> Tree<M> {
    /// Nothing if all of the content is in view.
    fn bar_of(&self, element: &Element<M>) -> Option<Shown> {
        let shortest = SHORTEST * self.theme.scale;
        let bar = match &element.view.kind {
            Kind::Lazy(lazy) => {
                let list = self.list(element.id)?;
                let (average, pages) = self.pages(element.id)?;
                let moves = list.first > 0 || list.offset > 0 || !list.at_end;
                let position = if pages <= 0.0 { 0.0 } else { ((list.first as f32 + list.offset as f32 / average) / pages).clamp(0.0, 1.0) };
                let shown = if moves { (list.size.1 / average / list.count as f32).clamp(0.0, 1.0) } else { 1.0 };
                let length = (list.size.1 - lazy.bar? * self.theme.scale).max(shortest);
                Shown { position, shown, length, sideways: false }
            }
            Kind::Strip { bar: true } => {
                let strip = self.strip(element.id).filter(|strip| strip.count > 0 && strip.most() > 0.0)?;
                let pages = (strip.count as f32 - strip.view / strip.item).max(0.0);
                let step = strip.item + strip.gap;
                let first = (strip.offset / step).floor();
                let position = if pages <= 0.0 { 0.0 } else { ((first + (strip.offset - first * step) / strip.item) / pages).clamp(0.0, 1.0) };
                let shown = (strip.view / strip.item / strip.count as f32).clamp(0.0, 1.0);
                Shown { position, shown, length: strip.view.max(shortest), sideways: true }
            }
            _ => return None,
        };
        (bar.shown < 1.0).then_some(bar)
    }

    /// The average height of the rows in view, and how many rows can scroll away.
    fn pages(&self, id: Id) -> Option<(f32, f32)> {
        let list = self.list(id).filter(|list| !list.rows.is_empty())?;
        let average = (list.rows.values().map(|row| row.rect.height()).sum::<f32>() / list.rows.len() as f32).max(1.0);
        Some((average, (list.count as f32 - list.size.1 / average).max(0.0)))
    }

    pub(super) fn draw_bar(&self, canvas: &Canvas, element: &Element<M>) {
        let Some(Shown { position, shown, length, sideways }) = self.bar_of(element) else { return };
        let held = self.bar.as_ref().is_some_and(|held| held.id == element.id);
        let px = |dp: f32| dp * self.theme.scale;
        let (thickness, inset) = (px(if held { 8.0 } else { 5.0 }), px(3.0));
        let thumb = (shown * length).max(px(SHORTEST)).min(length);
        let start = position * (length - thumb);
        let (w, h) = (element.rect.width(), element.rect.height());
        let rect = if sideways { Rect::from_xywh(start, h - thickness - inset, thumb, thickness) } else { Rect::from_xywh(w - thickness - inset, start, thickness, thumb) };
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(self.theme.colors.on_surface.with_alpha(if held { 0.55 } else { 0.32 }).skia());
        canvas.draw_rrect(RRect::new_rect_xy(rect, thickness / 2.0, thickness / 2.0), &paint);
    }

    /// Where the pointer is on what scrolls: along the bar and across it.
    fn on_bar(element: &Element<M>, place: Place, point: Point, sideways: bool) -> (f32, f32) {
        let p = place.local(point);
        if sideways { (p.x, element.rect.height() - p.y) } else { (p.y, element.rect.width() - p.x) }
    }

    /// Takes hold of the bar under the pointer, if there is one.
    pub(super) fn grab_bar(&mut self, lists: &[Id], strips: &[Id]) -> bool {
        let Some(point) = self.pointer else { return false };
        let grip = GRIP * self.theme.scale;
        let held = lists.iter().chain(strips).find_map(|id| {
            let (element, place) = self.find(*id)?;
            let bar = self.bar_of(element)?;
            let (along, from_edge) = Self::on_bar(element, place, point, bar.sideways);
            if from_edge > grip {
                return None;
            }
            let thumb = (bar.shown * bar.length).max(SHORTEST * self.theme.scale);
            let start = bar.position * (bar.length - thumb).max(1.0);
            // The thumb stays under the pointer; a click beside it puts its middle there.
            let grab = if (start..=start + thumb).contains(&along) { along - start } else { thumb / 2.0 };
            Some(Held { id: *id, grab })
        });
        self.bar = held;
        if self.bar.is_some() {
            self.pull_bar();
        }
        self.bar.is_some()
    }

    /// Scrolls to where the pointer has the thumb.
    pub(super) fn pull_bar(&mut self) {
        let (Some(point), Some(held)) = (self.pointer, &self.bar) else { return };
        let (id, grab) = (held.id, held.grab);
        let Some((element, place)) = self.find(id) else { return };
        let Some(bar) = self.bar_of(element) else { return };
        let thumb = (bar.shown * bar.length).max(SHORTEST * self.theme.scale);
        let (along, _) = Self::on_bar(element, place, point, bar.sideways);
        let fraction = ((along - grab) / (bar.length - thumb).max(1.0)).clamp(0.0, 1.0);
        self.dirty = true;
        if let Some(strip) = self.states.get_mut(&id).and_then(|state| state.strip.as_mut()) {
            let exact = fraction * (strip.count as f32 - strip.view / strip.item).max(0.0);
            strip.offset = (exact.floor() * (strip.item + strip.gap) + (exact.fract() * strip.item).trunc()).clamp(0.0, strip.most());
            return;
        }
        let Some((average, pages)) = self.pages(id) else { return };
        let exact = fraction * pages;
        let Some(mut list) = self.states.get_mut(&id).and_then(|state| state.list.take()) else { return };
        (list.first, list.offset, list.rest) = (exact as usize, (exact.fract() * average) as i32, 0.0);
        if let Some(root) = self.root.take() {
            self.refill(&root, id, &mut list);
            self.root = Some(root);
        }
        self.states.entry(id).or_default().list = Some(list);
    }
}
