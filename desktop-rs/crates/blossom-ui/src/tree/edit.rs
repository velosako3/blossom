// SPDX-License-Identifier: AGPL-3.0-or-later
//! Typing into a [`crate::view::Input`]: the cursor, the selection, undo, and text an input method is still composing.

use std::rc::Rc;

use skia_safe::{Canvas, Paint, Point, Rect};
use unicode_segmentation::UnicodeSegmentation;

use super::layout::MANY;
use super::{Id, Tree};
use crate::motion::NANOS_PER_MS;
use crate::text::Label;
use crate::view::{Input, Kind};

const BLINK: i64 = 500 * NANOS_PER_MS;
const UNDO_STEPS: usize = 100;

/// What a key does to the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
    Backspace,
    Delete,
    BackspaceWord,
    DeleteWord,
    SelectAll,
    Undo,
    Redo,
}

/// The text of an input. Places are bytes, always between whole characters as people see them.
#[derive(Default)]
pub(super) struct Typed {
    text: String,
    cursor: usize,
    /// The other end of the selection.
    anchor: usize,
    composing: String,
    secret: bool,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    label: Option<Rc<Label>>,
    /// While there is no text.
    placeholder: Option<Label>,
    /// How far the text is pushed out to the left, and how wide the field is, in pixels.
    scroll: f32,
    width: f32,
    blink_from: Option<i64>,
    on: bool,
}

impl Typed {
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Where the selection was begun, and where the cursor is.
    pub(super) fn ends(&self) -> (usize, usize) {
        (self.anchor, self.cursor)
    }

    fn selection(&self) -> std::ops::Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    /// The text with what is being composed, and where the cursor is in it, in UTF-16 units.
    fn shown(&self) -> (String, usize) {
        let mut text = self.text.clone();
        text.insert_str(self.cursor, &self.composing);
        if self.secret {
            // As many as there are UTF-16 units, so that every place stays where it is.
            text = "•".repeat(text.encode_utf16().count());
        }
        (text, self.utf16(self.cursor) + self.composing.encode_utf16().count())
    }

    fn utf16(&self, at: usize) -> usize {
        self.text[..at].encode_utf16().count()
    }

    fn byte_at(&self, units: usize) -> usize {
        let mut left = units;
        let whole = self.text.grapheme_indices(true).find(|(_, g)| match left.checked_sub(g.encode_utf16().count()) {
            Some(rest) => {
                left = rest;
                false
            }
            None => true,
        });
        whole.map_or(self.text.len(), |(at, _)| at)
    }

    fn before(&self) -> usize {
        self.text[..self.cursor].grapheme_indices(true).next_back().map_or(0, |(at, _)| at)
    }

    fn after(&self) -> usize {
        self.text[self.cursor..].graphemes(true).next().map_or(self.cursor, |g| self.cursor + g.len())
    }

    fn word_before(&self) -> usize {
        self.text[..self.cursor].unicode_word_indices().next_back().map_or(0, |(at, _)| at)
    }

    fn word_after(&self) -> usize {
        self.text[self.cursor..].unicode_word_indices().next().map_or(self.text.len(), |(at, word)| self.cursor + at + word.len())
    }

    /// Replaces a part of the text; the cursor goes behind what is new.
    fn replace(&mut self, range: std::ops::Range<usize>, new: &str) -> bool {
        if range.is_empty() && new.is_empty() {
            return false;
        }
        self.undo.push((self.text.clone(), self.cursor));
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.text.replace_range(range.clone(), new);
        self.cursor = range.start + new.len();
        self.anchor = self.cursor;
        true
    }

    /// Does what the key says. True if the text is another one now.
    fn edit(&mut self, edit: Edit, select: bool) -> bool {
        let selection = self.selection();
        let to = match edit {
            // Without Shift, an arrow goes to the end of the selection.
            Edit::Left if !select && !selection.is_empty() => selection.start,
            Edit::Right if !select && !selection.is_empty() => selection.end,
            Edit::Left => self.before(),
            Edit::Right => self.after(),
            Edit::WordLeft => self.word_before(),
            Edit::WordRight => self.word_after(),
            Edit::Start => 0,
            Edit::End => self.text.len(),
            Edit::SelectAll => {
                (self.anchor, self.cursor) = (0, self.text.len());
                return false;
            }
            Edit::Backspace | Edit::Delete | Edit::BackspaceWord | Edit::DeleteWord if !selection.is_empty() => return self.replace(selection, ""),
            Edit::Backspace => return self.replace(self.before()..self.cursor, ""),
            Edit::Delete => return self.replace(self.cursor..self.after(), ""),
            Edit::BackspaceWord => return self.replace(self.word_before()..self.cursor, ""),
            Edit::DeleteWord => return self.replace(self.cursor..self.word_after(), ""),
            Edit::Undo | Edit::Redo => {
                let (from, to) = if edit == Edit::Undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
                let Some((text, cursor)) = from.pop() else { return false };
                to.push((std::mem::replace(&mut self.text, text), self.cursor));
                (self.cursor, self.anchor) = (cursor, cursor);
                return true;
            }
        };
        self.cursor = to;
        if !select {
            self.anchor = to;
        }
        false
    }
}

impl<M: Clone> Tree<M> {
    /// Takes over the text the app shows, unless it is what was typed.
    pub(super) fn open_input(&mut self, id: Id, input: &Input<M>, width: f32) {
        if input.focus && self.states.get(&id).is_none_or(|state| state.typed.is_none()) {
            self.focused = Some(id);
        }
        let typed = self.states.entry(id).or_default().typed.get_or_insert_default();
        if typed.text != *input.value {
            let end = input.value.len();
            *typed = Typed { text: input.value.to_string(), cursor: end, anchor: end, ..Default::default() };
        }
        typed.width = width;
        typed.secret = input.secret;
        self.set_label(id, input);
    }

    /// Lays the text out anew and keeps the cursor in view.
    fn set_label(&mut self, id: Id, input: &Input<M>) {
        let (fonts, scale) = (&self.fonts, self.theme.scale);
        let Some(typed) = self.states.get_mut(&id).and_then(|s| s.typed.as_mut()) else { return };
        let (text, cursor) = typed.shown();
        let width = typed.width;
        typed.placeholder = text.is_empty().then(|| fonts.lay_out(&input.placeholder, input.kind, input.quiet, scale, width, 1, false));
        let (widest, lines) = if input.wrap { (width, MANY) } else { (f32::INFINITY, 1) };
        let label = fonts.lay_out(&text, input.kind, input.color, scale, widest, lines, input.center);
        let caret = label.caret(cursor).left;
        let line = scale.floor().max(1.0);
        typed.scroll = typed.scroll.min(caret).max(caret + line - typed.width).min((label.width + line - typed.width).max(0.0)).max(0.0);
        if input.center && label.width <= width {
            typed.scroll = -((width - label.width) / 2.0).floor();
        }
        typed.label = Some(Rc::new(label));
        typed.blink_from = None;
        typed.on = true;
        self.dirty = true;
    }

    fn typing_in(&mut self) -> Option<(Id, &mut Typed)> {
        let id = self.focused?;
        Some((id, self.states.get_mut(&id)?.typed.as_mut()?))
    }

    /// Whether an input has the keyboard.
    pub fn typing(&self) -> bool {
        self.focused.and_then(|id| self.states.get(&id)).is_some_and(|state| state.typed.is_some())
    }

    /// Gives the keyboard to the first input on screen.
    pub fn focus_input(&mut self) -> bool {
        let mut found = None;
        self.visit(&mut |element, _| {
            if let Kind::Input(_) = element.view.kind {
                found.get_or_insert(element.id);
            }
        });
        self.set_focus(found.or(self.focused));
        found.is_some()
    }

    /// The window got or lost the keyboard.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
        self.dirty = true;
        if !active {
            self.release_all();
        }
    }

    /// Changes the text and, if that made it another one, tells the app.
    fn change(&mut self, change: impl FnOnce(&mut Typed) -> bool) {
        let Some((id, typed)) = self.typing_in() else { return };
        let changed = change(typed);
        let text = typed.text.clone();
        self.relabel(id);
        if changed && let Some(Kind::Input(input)) = self.find(id).map(|(element, _)| &element.view.kind) {
            let message = (input.on_change)(text);
            self.messages.push(message);
        }
    }

    fn relabel(&mut self, id: Id) {
        let Some(root) = self.root.take() else { return };
        if let Some(Kind::Input(input)) = super::input::find_view(&root, id).map(|element| &element.view.kind) {
            self.set_label(id, input);
        }
        self.root = Some(root);
    }

    /// Puts text in place of the selection. Line breaks and other control characters are left out.
    pub fn type_text(&mut self, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        self.change(|typed| {
            typed.composing.clear();
            typed.replace(typed.selection(), &text)
        });
    }

    /// `select` is Shift: the other end of the selection stays.
    pub fn edit(&mut self, edit: Edit, select: bool) {
        self.change(|typed| typed.edit(edit, select));
    }

    /// Shows what an input method has so far.
    pub fn compose(&mut self, text: &str) {
        self.change(|typed| {
            let changed = !text.is_empty() && typed.replace(typed.selection(), "");
            typed.composing = text.into();
            changed
        });
    }

    pub fn selected_text(&self) -> Option<&str> {
        let typed = self.states.get(&self.focused?)?.typed.as_ref()?;
        Some(&typed.text[typed.selection()]).filter(|text| !text.is_empty() && !typed.secret)
    }

    /// Where the cursor is in the window, for the input method's list of candidates.
    pub fn cursor_area(&self) -> Option<Rect> {
        let id = self.focused?;
        let (_, place) = self.find(id)?;
        let typed = self.states.get(&id)?.typed.as_ref()?;
        let caret = typed.label.as_ref()?.caret(typed.shown().1);
        Some(Rect::from_xywh(place.x + (caret.left - typed.scroll) * place.scale, place.y + caret.top * place.scale, 1.0, caret.height() * place.scale))
    }

    pub(super) fn start_selection(&mut self, id: Id, clicks: u32) {
        let Some(at) = self.pointer.and_then(|point| self.place_in_text(id, point)) else { return };
        self.selecting = (clicks == 1).then_some(id);
        self.change(|typed| {
            (typed.anchor, typed.cursor) = (at, at);
            if clicks == 2 {
                let word = typed.text.split_word_bound_indices().map(|(from, word)| from..from + word.len()).find(|word| (word.start..=word.end).contains(&at));
                (typed.anchor, typed.cursor) = word.map_or((at, at), |word| (word.start, word.end));
            } else if clicks > 2 {
                (typed.anchor, typed.cursor) = (0, typed.text.len());
            }
            false
        });
    }

    pub(super) fn select_to(&mut self, point: Point) {
        let Some(at) = self.selecting.and_then(|id| self.place_in_text(id, point)) else { return };
        self.change(|typed| {
            typed.cursor = at;
            false
        });
    }

    fn place_in_text(&self, id: Id, point: Point) -> Option<usize> {
        let (_, place) = self.find(id)?;
        let typed = self.states.get(&id)?.typed.as_ref()?;
        let point = place.local(point);
        Some(typed.byte_at(typed.label.as_ref()?.at(point.x + typed.scroll, point.y)))
    }

    /// Turns the cursor on and off. True while there is one.
    pub(super) fn blink(&mut self, now: i64) -> bool {
        let active = self.active;
        let Some((_, typed)) = self.typing_in() else { return false };
        let on = (now - *typed.blink_from.get_or_insert(now)) / BLINK % 2 == 0;
        if std::mem::replace(&mut typed.on, on) != on {
            self.dirty = true;
        }
        active
    }

    pub(super) fn draw_input(&self, canvas: &Canvas, id: Id, input: &Input<M>, bounds: Rect) {
        let Some(typed) = self.states.get(&id).and_then(|s| s.typed.as_ref()) else { return };
        let Some(label) = &typed.label else { return };
        if let Some(placeholder) = &typed.placeholder {
            let left = if input.center { ((bounds.width() - placeholder.width) / 2.0).floor() } else { 0.0 };
            placeholder.draw(canvas, left, 0.0);
        }
        let mut paint = Paint::default();
        let selection = typed.selection();
        if !selection.is_empty() {
            paint.set_color(input.accent.with_alpha(0.4).skia());
            for rect in label.covers(typed.utf16(selection.start)..typed.utf16(selection.end)) {
                canvas.draw_rect(rect.with_offset((-typed.scroll, 0.0)), &paint);
            }
        }
        label.draw(canvas, -typed.scroll, 0.0);
        paint.set_color(input.accent.skia());
        let line = self.theme.scale.floor().max(1.0);
        let (_, cursor) = typed.shown();
        if !typed.composing.is_empty() {
            paint.set_color(input.color.skia());
            for rect in label.covers(typed.utf16(typed.cursor)..cursor) {
                canvas.draw_rect(Rect::new(rect.left - typed.scroll, rect.bottom - line, rect.right - typed.scroll, rect.bottom), &paint);
            }
            paint.set_color(input.accent.skia());
        }
        if self.focused == Some(id) && self.active && typed.on && selection.is_empty() {
            let caret = label.caret(cursor);
            let x = (caret.left - typed.scroll).min(bounds.width() - line).max(0.0).floor();
            let (top, bottom) = if input.wrap { (caret.top, caret.bottom) } else { (0.0, bounds.height()) };
            canvas.draw_rect(Rect::new(x, top, x + line, bottom), &paint);
        }
    }
}
