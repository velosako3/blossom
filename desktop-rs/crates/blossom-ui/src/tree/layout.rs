// SPDX-License-Identifier: AGPL-3.0-or-later
//! Views to elements: taffy does the flexbox, and every place and size is rounded where Compose rounds it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use skia_safe::Rect;
use taffy::compute_leaf_layout;
use taffy::prelude::*;

use super::{Element, Ghost, Id, List, PLACEMENT, Place, Strip, Theme, Tree, child_id};
use crate::color::Rgba;
use crate::glass::{Glass, tint_alpha};
use crate::motion::Animated;
use crate::text::Type;
use crate::view::{self, Direction, How, Kind, Length, View};

/// Text, size and weight in bits, colour, width in bits, lines, whether centred.
pub(super) type LabelKey = (Rc<str>, [u32; 5], Rgba, u32, usize, bool);

/// Text taffy asks the size of.
struct Text {
    text: Rc<str>,
    kind: Type,
    color: Rgba,
    max_lines: usize,
    center: bool,
    /// As long as it is, however wide its frame is.
    whole: bool,
}

/// Asked for an unlimited number of lines, Skia would cut the text off after one.
pub(crate) const MANY: usize = 1_000;

/// Half up, as Kotlin's `roundToInt`, forgiving what taffy's additions lose.
fn round(v: f32) -> f32 {
    (v + 0.5 + 1.0 / 1024.0).floor()
}

impl<M: Clone> Tree<M> {
    /// Lays `view` out in `size` pixels; a height of infinity means as high as the content.
    pub(super) fn lay_out(&mut self, view: View<M>, id: Id, size: (f32, f32)) -> Element<M> {
        let mut taffy: TaffyTree<Text> = TaffyTree::new();
        taffy.disable_rounding();
        let root = self.build(&mut taffy, &view, None);
        self.compute(&mut taffy, root, size);
        self.element(&mut taffy, root, view, id, None)
    }

    fn compute(&mut self, taffy: &mut TaffyTree<Text>, root: NodeId, size: (f32, f32)) {
        let mut style = taffy.style(root).expect("node").clone();
        style.size.width = length(size.0);
        if size.1.is_finite() {
            style.size.height = length(size.1);
        }
        taffy.set_style(root, style).expect("node");
        let space = Size { width: AvailableSpace::Definite(size.0), height: if size.1.is_finite() { AvailableSpace::Definite(size.1) } else { AvailableSpace::MaxContent } };
        taffy
            .compute_layout_with_measure(root, space, |input, _, text, style| {
                compute_leaf_layout(input, style, |_, _| 0.0, |known, available| {
                let Some(text) = &text else { return Size::ZERO };
                let max_width = known.width.unwrap_or(match available.width {
                    AvailableSpace::Definite(width) => width.max(0.0),
                    AvailableSpace::MaxContent | AvailableSpace::MinContent => f32::INFINITY,
                });
                let label = self.label(text, max_width);
                Size { width: known.width.unwrap_or(label.width.min(max_width)), height: known.height.unwrap_or(label.height) }
                })
            })
            .expect("layout");
    }

    fn build(&self, taffy: &mut TaffyTree<Text>, view: &View<M>, parent: Option<Direction>) -> NodeId {
        let style = style(&self.theme, &view.layout, parent);
        if let Kind::Input(input) = &view.kind {
            // As high as its line, however long the text is.
            let (text, max_lines) = if input.wrap { (input.value.clone(), MANY) } else { ("".into(), 1) };
            let text = Text { text, kind: input.kind, color: input.color, max_lines, center: input.center, whole: false };
            return taffy.new_leaf_with_context(style, text).expect("node");
        }
        if let Kind::Text { text, kind, color, max_lines, center } = &view.kind {
            let text = Text { text: text.clone(), kind: *kind, color: *color, max_lines: *max_lines, center: *center, whole: view.look.marquee };
            return taffy.new_leaf_with_context(style, text).expect("node");
        }
        let children: Vec<NodeId> = view.children.iter().map(|child| self.build(taffy, child, Some(view.layout.direction))).collect();
        taffy.new_with_children(style, &children).expect("node")
    }

    fn label(&mut self, text: &Text, max_width: f32) -> Rc<crate::text::Label> {
        let Text { text, kind, color, max_lines, center, whole } = text;
        let max_width = if *whole { f32::INFINITY } else { max_width };
        let style = [kind.weight as u32, kind.size.to_bits(), kind.line.to_bits(), kind.tracking.to_bits(), kind.face as u32];
        let key = (text.clone(), style, *color, max_width.to_bits(), *max_lines, *center);
        let (fonts, scale) = (&self.fonts, self.theme.scale);
        self.labels.entry(key).or_insert_with(|| Rc::new(fonts.lay_out(text, *kind, *color, scale, max_width, *max_lines, *center))).clone()
    }

    fn element(&mut self, taffy: &mut TaffyTree<Text>, node: NodeId, mut view: View<M>, id: Id, cell: Option<(f32, f32)>) -> Element<M> {
        let layout = *taffy.layout(node).expect("layout");
        let mut rect = Rect::from_xywh(round(layout.location.x), round(layout.location.y), round(layout.size.width), round(layout.size.height));
        if let Some((left, width)) = cell {
            if (width - layout.size.width).abs() > 0.01 {
                // What is in it goes by the whole pixels too.
                self.compute(taffy, node, (width, layout.size.height));
            }
            rect = Rect::from_xywh(left, rect.top, width, rect.height());
        }
        if let Some(most) = view.layout.square {
            let side = rect.width().min(rect.height()).min(self.theme.px(most));
            rect = Rect::from_xywh(rect.left + round((rect.width() - side) / 2.0), rect.top + round((rect.height() - side) / 2.0), side, side);
        }
        let label = taffy.get_node_context(node).map(|text| self.label(text, rect.width()));
        let glass = view.look.glass.map(|_| self.glass(rect, view.look.radius.unwrap_or(0.0), view.look.top_only));
        let nodes = taffy.children(node).expect("node");
        let children = std::mem::take(&mut view.children);
        let cells = self.cells(&view.layout, &children, rect.width());
        let children = children.into_iter().zip(nodes).enumerate().map(|(i, (child, node))| {
            let id = child_id(id, child.key, i);
            self.element(taffy, node, child, id, cells.get(i).copied())
        });
        let children = children.collect();
        let element = Element { id, rect, view, label, glass, children };
        match &element.view.kind {
            Kind::Lazy(_) => self.open_list(&element),
            Kind::Strip { .. } => self.open_strip(&element),
            Kind::Input(input) => self.open_input(element.id, input, element.rect.width()),
            _ => {}
        }
        element
    }

    /// Where the children of a row are that share all of it out, from left to right with their widths. `Row` gives each
    /// a whole number of pixels, and what that leaves over or lacks to the first ones, a pixel each.
    fn cells(&self, layout: &crate::view::Layout, children: &[View<M>], width: f32) -> Vec<(f32, f32)> {
        let shares = |child: &View<M>| child.layout.weight > 0.0 && child.layout.max_width.is_none() && child.layout.overlay.is_none();
        if layout.direction != Direction::Row || layout.wrap || children.len() < 2 || !children.iter().all(shares) {
            return Vec::new();
        }
        let (gap, start) = (round(self.theme.px(layout.gap)), round(self.theme.px(layout.padding.left)));
        let room = width - start - round(self.theme.px(layout.padding.right)) - gap * (children.len() - 1) as f32;
        let each = room.max(0.0) / children.iter().map(|child| child.layout.weight).sum::<f32>();
        let mut over = room - children.iter().map(|child| round(each * child.layout.weight)).sum::<f32>();
        let mut left = start;
        let cell = |child: &View<M>| {
            let one = if over == 0.0 { 0.0 } else { over.signum() };
            over -= one;
            let cell = (left, (round(each * child.layout.weight) + one).max(0.0));
            left += cell.1 + gap;
            cell
        };
        children.iter().map(cell).collect()
    }

    /// The panel from before if it still fits, else a new one.
    fn glass(&mut self, rect: Rect, radius: f32, top_only: bool) -> Glass {
        let Theme { colors, palette, quality, scale, .. } = self.theme;
        let tint = colors.surface.with_alpha(tint_alpha(quality, colors.is_dark, colors.surface, colors.on_surface, palette.dominant));
        let size = (rect.width(), rect.height());
        match self.glasses.iter().position(|glass| glass.fits(size, radius * scale, top_only, quality, tint)) {
            Some(old) => self.glasses.swap_remove(old),
            None => Glass::new(size, radius * scale, top_only, scale, quality, tint),
        }
    }

    fn open_strip(&mut self, element: &Element<M>) {
        let layout = &element.view.layout;
        let (gap, right) = (self.theme.px(layout.gap), self.theme.px(layout.padding.right));
        let content = element.children.last().map_or(0.0, |last| last.rect.right + right);
        let item = element.children.first().map_or(0.0, |first| first.rect.width());
        let list = self.row_of;
        let strip = self.states.entry(element.id).or_default().strip.get_or_insert_with(Strip::default);
        *strip = Strip { list, item, gap, count: element.children.len(), view: element.rect.width(), content, ..*strip };
        strip.offset = strip.offset.min(strip.most()).max(0.0);
    }

    fn open_list(&mut self, element: &Element<M>) {
        let Kind::Lazy(lazy) = &element.view.kind else { return };
        let size = (element.rect.width(), element.rect.height());
        let old = self.states.get_mut(&element.id).and_then(|state| state.list.take());
        let mut list = old.unwrap_or_else(|| List { version: lazy.version, first: 0, offset: 0, rest: 0.0, size, count: 0, at_end: false, rows: BTreeMap::new() });
        let arranged = (list.version != lazy.version && !list.rows.is_empty()).then_some(list.count);
        let old = if arranged.is_some() || list.size.0 != size.0 { std::mem::take(&mut list.rows) } else { BTreeMap::new() };
        list.version = lazy.version;
        list.size = size;
        list.count = (lazy.count)(size.0 / self.theme.scale);
        list.first = list.first.min(list.count.saturating_sub(1));
        self.fill_list(element.id, lazy, &mut list);
        if let Some(count) = arranged {
            self.rearrange(element.id, old, count, &mut list);
        }
        self.states.entry(element.id).or_default().list = Some(list);
    }

    /// Rows with a key slide to their new places, new ones fade in and those that are gone fade out: `animateItem`.
    fn rearrange(&mut self, id: Id, old: BTreeMap<usize, Element<M>>, count: usize, list: &mut List<M>) {
        let carried = self.carry.as_ref().map(|carry| carry.row_id);
        let seen: HashMap<Id, (f32, f32)> = old.values().filter(|row| row.view.key.is_some()).map(|row| (row.id, (row.rect.top, row.rect.top + self.shift(row)))).collect();
        let there: HashSet<Id> = list.rows.values().map(|row| row.id).collect();
        self.ghosts.retain(|ghost| !there.contains(&ghost.element.id));
        if seen.is_empty() || !list.rows.values().any(|row| row.view.key.is_some()) {
            return;
        }
        let first_known = list.rows.values().position(|row| seen.contains_key(&row.id));
        let is_new = first_known.is_none() || list.count > count;
        let above: f32 = list.rows.values().take(first_known.unwrap_or(0)).filter(|row| row.view.key.is_some()).map(|row| row.rect.height()).sum();
        let (mut above, mut below) = (-above, list.size.1);
        let fade = view::Appear { how: How::Fade, enter: PLACEMENT, exit: PLACEMENT, replaces: false };
        for (i, row) in list.rows.values_mut().enumerate().filter(|(_, row)| row.view.key.is_some() && Some(row.id) != carried) {
            match seen.get(&row.id) {
                Some((top, _)) if *top == row.rect.top => {
                    // One that is still fading in goes on with it.
                    if self.states.get(&row.id).and_then(|state| state.appear.as_ref()).is_some_and(|appear| appear.running()) {
                        row.view.look.appear = Some(fade);
                    }
                }
                Some((_, shown)) => self.slide_from(row.id, shown - row.rect.top),
                None if is_new => {
                    row.view.look.appear = Some(fade);
                    self.states.entry(row.id).or_default().appear.insert(Animated::new(0.0)).animate_to(1.0, PLACEMENT);
                }
                // It was there before, only out of view.
                None => {
                    let from = if first_known.is_some_and(|known| i < known) { &mut above } else { &mut below };
                    self.slide_from(row.id, *from - row.rect.top);
                    *from += row.rect.height();
                }
            }
        }
        if first_known.is_none() || list.count < count {
            for mut element in old.into_values().filter(|row| row.view.key.is_some() && !there.contains(&row.id) && Some(row.id) != carried) {
                element.view.look.appear = Some(fade);
                let state = self.states.entry(element.id).or_default();
                state.appear.get_or_insert_with(|| Animated::new(1.0)).animate_to(0.0, PLACEMENT);
                if let Some(swiped) = &mut state.swiped {
                    swiped.offset = Animated::new(swiped.offset.value());
                }
                self.ghosts.push(Ghost { element, parent: Place::default(), within: id, at: 0 });
            }
        }
    }

    /// Lays out the rows the view shows and lets go of the others; keeps the position within the content.
    pub(super) fn fill_list(&mut self, id: Id, lazy: &view::Lazy<M>, list: &mut List<M>) {
        let gap = self.theme.px(lazy.gap) as i32;
        let height = list.size.1 as i32;
        while list.offset < 0 && list.first > 0 {
            list.first -= 1;
            list.offset += self.row(id, lazy, list, list.first) + gap;
        }
        list.offset = list.offset.max(0);
        let last = loop {
            // Rows above the edge, then rows until the view is full.
            while list.first + 1 < list.count {
                let row = self.row(id, lazy, list, list.first) + gap;
                if list.offset < row {
                    break;
                }
                list.offset -= row;
                list.first += 1;
            }
            let (mut y, mut row) = (-list.offset, list.first);
            while row < list.count && y < height {
                y += self.row(id, lazy, list, row) + gap;
                row += 1;
            }
            let bottom = y - gap + self.theme.px(lazy.end) as i32;
            list.at_end = row == list.count && bottom <= height;
            let short = height - bottom;
            if row < list.count || short <= 0 || (list.first == 0 && list.offset == 0) {
                break row;
            }
            // Past the end: back until the last row rests on the bottom edge, or the first on the top.
            list.offset -= short;
            while list.offset < 0 && list.first > 0 {
                list.first -= 1;
                list.offset += self.row(id, lazy, list, list.first) + gap;
            }
            list.offset = list.offset.max(0);
        };
        list.rows.retain(|row, _| (list.first..last).contains(row));
        let mut y = -list.offset;
        for row in list.rows.values_mut() {
            row.rect = Rect::from_xywh(0.0, y as f32, row.rect.width(), row.rect.height());
            y += row.rect.height() as i32 + gap;
        }
    }

    /// The height of a row, which is laid out if it isn't yet.
    fn row(&mut self, id: Id, lazy: &view::Lazy<M>, list: &mut List<M>, row: usize) -> i32 {
        if !list.rows.contains_key(&row) {
            let view = (lazy.row)(list.size.0 / self.theme.scale, row);
            let (list_id, id) = (id, child_id(id, view.key, row));
            let outer = self.row_of.replace(list_id);
            let element = self.lay_out(view, id, (list.size.0, f32::INFINITY));
            self.row_of = outer;
            list.rows.insert(row, element);
        }
        list.rows[&row].rect.height() as i32
    }
}

fn style(theme: &Theme, layout: &view::Layout, parent: Option<Direction>) -> Style {
    let px = |dp: f32| theme.px(dp);
    let align = |align| match align {
        view::Align::Start => AlignItems::START,
        view::Align::Center => AlignItems::CENTER,
        view::Align::End => AlignItems::END,
    };
    let mut style = Style {
        display: Display::Flex,
        // An overlay is placed in its own parent.
        position: Position::Relative,
        flex_direction: match layout.direction {
            Direction::Row => FlexDirection::Row,
            Direction::Column => FlexDirection::Column,
        },
        flex_wrap: if layout.wrap { FlexWrap::Wrap } else { FlexWrap::NoWrap },
        size: Size { width: dimension(theme, layout.width), height: dimension(theme, layout.height) },
        min_size: Size { width: zero(), height: length(px(layout.min_height)) },
        max_size: Size { width: layout.max_width.map_or(auto(), |dp| length(px(dp))), height: auto() },
        padding: taffy::Rect {
            left: length(px(layout.padding.left)),
            right: length(px(layout.padding.right)),
            top: length(px(layout.padding.top)),
            bottom: length(px(layout.padding.bottom)),
        },
        gap: Size { width: length(px(layout.gap)), height: length(px(layout.gap)) },
        align_items: align(layout.cross),
        justify_content: match layout.main {
            view::Align::Start => JustifyContent::START,
            view::Align::Center => JustifyContent::CENTER,
            view::Align::End => JustifyContent::END,
        },
        ..Default::default()
    };
    if let Some(at) = layout.overlay {
        let inset = |dp: Option<f32>| dp.map_or(auto(), |dp| length(px(dp)));
        style.position = Position::Absolute;
        style.inset = taffy::Rect { left: inset(at.left), right: inset(at.right), top: inset(at.top), bottom: inset(at.bottom) };
        return style;
    }
    let (along, across) = match parent {
        Some(Direction::Column) => (layout.height, layout.width),
        _ => (layout.width, layout.height),
    };
    let weight = if along == Length::Fill { layout.weight.max(1.0) } else { layout.weight };
    if weight > 0.0 {
        style.flex_grow = weight;
        style.flex_basis = length(0.0);
    }
    // Text gives way in a row; nothing does in a column, where Compose lets content run over.
    style.flex_shrink = if layout.shrink {
        1.0
    } else if parent == Some(Direction::Column) && weight == 0.0 || matches!(along, Length::Dp(_)) {
        0.0
    } else {
        1.0
    };
    if across == Length::Fill {
        style.align_self = Some(AlignItems::STRETCH);
    }
    style
}

fn dimension(theme: &Theme, along: Length) -> Dimension {
    match along {
        Length::Dp(dp) => length(theme.px(dp)),
        Length::Auto | Length::Fill => auto(),
    }
}
