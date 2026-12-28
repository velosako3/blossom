// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lays a [`View`] out, draws it and answers the pointer and the keyboard. Between rebuilds it keeps what belongs to
//! an element and not to the app: what is hovered, pressed or focused, running animations, scroll positions.

mod access;
mod bars;
mod carry;
mod edit;
mod input;
mod layout;
mod marquee;
mod paint;
mod ripple;
mod swipe;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use skia_safe::{Image, Point, Rect, Surface};

use crate::color::Rgba;
use crate::glass::{Glass, Quality};
use crate::motion::{Animated, BLOSSOM_SPRING, NANOS_PER_MS, Spec};
use crate::painter::{Icons, switch_thumb};
use crate::text::{Fonts, Label};
use crate::theme::{Colors, Palette};
use crate::view::{Fill, How, Kind, Stage, View};
pub use edit::Edit;
pub use input::{Key, Wheel};
pub(crate) use layout::MANY;
pub use ripple::Ripple;

/// Which element this is, from its place in the tree and the keys along the way.
pub type Id = u64;

/// A key and a place among the siblings are never the same, whatever their numbers.
fn child_id(parent: Id, key: Option<u64>, place: usize) -> Id {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    (parent, key.ok_or(place)).hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub colors: Colors,
    pub palette: Palette,
    pub quality: Quality,
    pub reduce_motion: bool,
    /// Pixels per dp.
    pub scale: f32,
}

impl Theme {
    fn px(&self, dp: f32) -> f32 {
        (dp * self.scale + 0.5).floor()
    }
}

/// A view with its place, relative to its parent, in whole pixels.
struct Element<M> {
    id: Id,
    rect: Rect,
    view: View<M>,
    label: Option<Rc<Label>>,
    glass: Option<Glass>,
    children: Vec<Element<M>>,
}

/// What an element keeps between rebuilds.
struct State<M> {
    press: Option<Animated<f32>>,
    fill: Option<Animated<Rgba>>,
    thumb: Option<Animated<f32>>,
    /// Where a switch's thumb is, and its size, in dp.
    switch: Option<[Animated<f32>; 2]>,
    list: Option<List<M>>,
    strip: Option<Strip>,
    typed: Option<edit::Typed>,
    /// From 0, away, to 1, there.
    appear: Option<Animated<f32>>,
    /// How far a row still is from its place, in pixels down.
    slide: Option<Animated<f32>>,
    swiped: Option<swipe::Swiped>,
    /// The first frame of something that turns without end.
    since: Option<i64>,
    ripple: Option<ripple::Ripple>,
    marquee: Option<marquee::Marquee>,
}

impl<M> Default for State<M> {
    fn default() -> Self {
        Self { press: None, fill: None, thumb: None, switch: None, list: None, strip: None, typed: None, appear: None, slide: None, swiped: None, since: None, ripple: None, marquee: None }
    }
}

/// The rows of a lazy list that are laid out, and where the view is on them.
struct List<M> {
    version: u64,
    /// The row at the top edge, and how far it is scrolled out, in pixels.
    first: usize,
    offset: i32,
    /// Scrolled but not yet a whole pixel.
    rest: f32,
    size: (f32, f32),
    count: usize,
    at_end: bool,
    rows: std::collections::BTreeMap<usize, Element<M>>,
}

/// Where a row that scrolls sideways is, in pixels.
#[derive(Clone, Copy, Default)]
struct Strip {
    /// The list it is in a row of: it stays where it is while that row is out of view.
    list: Option<Id>,
    offset: f32,
    /// Scrolled but not yet a whole pixel.
    rest: f32,
    item: f32,
    gap: f32,
    count: usize,
    view: f32,
    content: f32,
}

impl Strip {
    fn most(&self) -> f32 {
        (self.content - self.view).max(0.0)
    }
}

/// A slider that has the pointer.
struct Drag {
    id: Id,
    /// Where the pointer went down; a drag begins with the first move away from it.
    from: Point,
    moving: bool,
}

/// Something that is no longer in the view and still on its way out.
struct Ghost<M> {
    element: Element<M>,
    parent: Place,
    /// What it was in, and before which child. It is drawn there for as long as that exists, else over everything.
    within: Id,
    at: usize,
}

/// A press this long is a hold rather than a click: `ViewConfiguration.longPressTimeoutMillis`.
const HOLD: i64 = 500 * NANOS_PER_MS;

pub struct Tree<M> {
    theme: Theme,
    size: (f32, f32),
    root: Option<Element<M>>,
    ghosts: Vec<Ghost<M>>,
    /// What there was when the view was last replaced.
    alive: HashSet<Id>,
    states: HashMap<Id, State<M>>,
    fonts: Fonts,
    icons: Icons,
    labels: HashMap<layout::LabelKey, Rc<Label>>,
    glasses: Vec<Glass>,
    /// The background of this frame, which every glass panel shows a piece of.
    background: RefCell<Option<Surface>>,
    pointer: Option<Point>,
    hovered: Vec<Id>,
    /// Held by the pointer or by a key.
    pressed: Option<Id>,
    pressed_by_key: Option<(Id, Key)>,
    drag: Option<Drag>,
    bar: Option<bars::Held>,
    carry: Option<carry::Carry<M>>,
    swipe: Option<swipe::Swipe>,
    /// The first frame of the press.
    pressed_since: Option<i64>,
    /// The text a selection is being dragged in.
    selecting: Option<Id>,
    focused: Option<Id>,
    /// Ripples show only the focus that came from Tab.
    focused_by_key: bool,
    /// Which part of a focused widget has the keyboard.
    focused_part: Option<usize>,
    /// Whether the window has the keyboard.
    active: bool,
    /// The list whose row is being laid out.
    row_of: Option<Id>,
    /// The time of the last frame.
    now: i64,
    /// A widget goes on changing.
    widgets: bool,
    wheel: input::WheelMotion,
    messages: Vec<M>,
    told: Option<access::Told>,
    /// Something looks different from the last frame drawn.
    dirty: bool,
}

/// Finds a cover by its address at a size in pixels.
pub type FindImage<'a> = &'a dyn Fn(&Rc<str>, i32) -> Option<Image>;

impl<M: Clone> Tree<M> {
    /// `size` in pixels.
    pub fn new(theme: Theme, size: (f32, f32)) -> Self {
        Self {
            theme,
            size,
            root: None,
            ghosts: Vec::new(),
            alive: HashSet::new(),
            states: HashMap::new(),
            fonts: Fonts::new(),
            icons: Icons::default(),
            labels: HashMap::new(),
            glasses: Vec::new(),
            background: RefCell::default(),
            pointer: None,
            hovered: Vec::new(),
            pressed: None,
            pressed_by_key: None,
            drag: None,
            bar: None,
            carry: None,
            swipe: None,
            pressed_since: None,
            selecting: None,
            focused: None,
            focused_by_key: false,
            focused_part: None,
            active: true,
            row_of: None,
            now: 0,
            widgets: false,
            wheel: input::WheelMotion::default(),
            messages: Vec::new(),
            told: None,
            dirty: true,
        }
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Takes effect with the next [`Tree::show`]. Lists lay their rows out anew.
    pub fn set_theme(&mut self, theme: Theme) {
        if theme.scale != self.theme.scale {
            self.ghosts.clear();
        }
        self.theme = theme;
        self.glasses.clear();
        self.forget_rows();
    }

    /// Takes effect with the next [`Tree::show`].
    pub fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
        self.ghosts.clear();
        self.dirty = true;
    }

    fn forget_rows(&mut self) {
        for list in self.states.values_mut().filter_map(|s| s.list.as_mut()) {
            list.rows.clear();
        }
        self.dirty = true;
    }

    /// Replaces what is on screen.
    pub fn show(&mut self, view: View<M>) {
        // Glass is expensive to build and rarely changes, so the old panels are offered to the new tree.
        let mut coming = HashSet::new();
        appearing(&view, 0, &mut coming);
        if let Some(mut old) = self.root.take() {
            self.let_go(&mut old, Place::default(), &coming);
            self.collect_glass(old);
        }
        self.ghosts.retain(|ghost| !coming.contains(&ghost.element.id));
        let root = self.lay_out(view, 0, self.size);
        self.settle(&root, false);
        self.root = Some(root);
        self.glasses.clear();
        self.labels.retain(|_, label| Rc::strong_count(label) > 1);
        self.forget_missing();
        self.keep_focus_in_modal();
        self.relaid_carry();
        self.hover();
        self.dirty = true;
    }

    /// What only replaces something is there at once where there was nothing to replace.
    fn settle(&mut self, element: &Element<M>, known: bool) {
        if element.view.look.appear.is_some_and(|appear| appear.replaces) && !known {
            self.states.entry(element.id).or_default().appear.get_or_insert_with(|| Animated::new(1.0));
        }
        let known = self.alive.contains(&element.id);
        element.children.iter().for_each(|child| self.settle(child, known));
    }

    /// Takes what fades or slides away out of the old view.
    fn let_go(&mut self, element: &mut Element<M>, parent: Place, coming: &HashSet<Id>) {
        let inside = self.inside(element, self.place(element, parent));
        for i in (0..element.children.len()).rev() {
            let child = &mut element.children[i];
            if child.view.look.appear.is_some() && !coming.contains(&child.id) {
                let within = element.id;
                let element = element.children.remove(i);
                self.ghosts.push(Ghost { element, parent: inside, within, at: i });
            } else {
                self.let_go(child, inside, coming);
            }
        }
    }

    fn forget_missing(&mut self) {
        let mut alive = HashSet::new();
        self.visit(&mut |element, _| _ = alive.insert(element.id));
        let mut leaving = HashSet::new();
        for ghost in &self.ghosts {
            self.visit_from(&ghost.element, ghost.parent, &mut |element, _| _ = leaving.insert(element.id));
        }
        let there = |id: &Id| alive.contains(id) || leaving.contains(id);
        self.states.retain(|id, state| there(id) || state.strip.is_some_and(|strip| strip.list.is_some_and(|list| there(&list))));
        self.bar = self.bar.take().filter(|held| alive.contains(&held.id));
        self.selecting = self.selecting.filter(|id| alive.contains(id));
        self.pressed = self.pressed.filter(|id| alive.contains(id));
        self.pressed_by_key = self.pressed_by_key.filter(|(id, _)| alive.contains(id));
        self.focused = self.focused.filter(|id| alive.contains(id));
        self.drag = self.drag.take().filter(|drag| alive.contains(&drag.id));
        self.swipe = self.swipe.take().filter(|swipe| alive.contains(&swipe.id));
        self.alive = alive;
    }

    /// Every element with its place in the window, parents before children, list rows included.
    fn visit<'a>(&'a self, seen: &mut dyn FnMut(&'a Element<M>, Place)) {
        if let Some(root) = &self.root {
            self.visit_from(root, Place::default(), seen);
        }
    }

    fn visit_from<'a>(&'a self, element: &'a Element<M>, parent: Place, seen: &mut dyn FnMut(&'a Element<M>, Place)) {
        let place = self.place(element, parent);
        seen(element, place);
        let inside = self.inside(element, place);
        for child in self.children(element) {
            self.visit_from(child, inside, seen);
        }
    }

    fn children<'a>(&'a self, element: &'a Element<M>) -> impl DoubleEndedIterator<Item = &'a Element<M>> {
        element.children.iter().chain(self.list(element.id).into_iter().flat_map(|list| list.rows.values()))
    }

    fn list(&self, id: Id) -> Option<&List<M>> {
        self.states.get(&id)?.list.as_ref()
    }

    /// Where the element is, squeezed around its centre while pressed.
    fn place(&self, element: &Element<M>, parent: Place) -> Place {
        let scale = self.press_scale(element.id);
        let (cx, cy) = (element.rect.width() / 2.0, element.rect.height() / 2.0);
        Place {
            x: parent.x + parent.scale * (element.rect.left + self.swiped(element.id) + cx * (1.0 - scale)),
            y: parent.y + parent.scale * (element.rect.top + self.shift(element) + cy * (1.0 - scale)),
            scale: parent.scale * scale,
        }
    }

    /// How far below its place the element is now, in whole pixels.
    fn shift(&self, element: &Element<M>) -> f32 {
        if let Some(carry) = self.carry.as_ref().filter(|carry| carry.row_id == element.id) {
            return (carry.top - element.rect.top).round();
        }
        let state = self.states.get(&element.id);
        let slide = state.and_then(|s| s.slide.as_ref()).map_or(0.0, |slide| slide.value());
        match element.view.look.appear {
            Some(appear) if appear.how == How::Rise => slide + (element.rect.height() * (1.0 - self.appeared(element))).round(),
            _ => slide.round(),
        }
    }

    /// How much of an element that comes and goes is there, 0 to 1.
    fn appeared(&self, element: &Element<M>) -> f32 {
        let Some(appear) = element.view.look.appear else { return 1.0 };
        self.states.get(&element.id).and_then(|s| s.appear.as_ref()).map_or(appear.how.away(), |appear| appear.value())
    }

    /// Where its children are measured from: a strip pushes them out to the left.
    fn inside(&self, element: &Element<M>, place: Place) -> Place {
        let offset = self.strip(element.id).map_or(0.0, |strip| strip.offset);
        Place { x: place.x - offset * place.scale, ..place }
    }

    fn strip(&self, id: Id) -> Option<&Strip> {
        self.states.get(&id)?.strip.as_ref()
    }

    fn press_scale(&self, id: Id) -> f32 {
        self.states.get(&id).and_then(|s| s.press.as_ref()).map_or(1.0, |press| press.value())
    }

    fn collect_glass(&mut self, element: Element<M>) {
        self.glasses.extend(element.glass);
        for child in element.children {
            self.collect_glass(child);
        }
    }

    /// The messages controls sent since the last call.
    pub fn take_messages(&mut self) -> Vec<M> {
        std::mem::take(&mut self.messages)
    }

    /// Whether a frame drawn now would differ from the last one.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Covers in view with their size in pixels, top to bottom.
    pub fn artworks(&self) -> Vec<(Rc<str>, i32)> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            self.artworks_in(root, Place::default(), Rect::from_wh(self.size.0, self.size.1), &mut found);
        }
        for ghost in &self.ghosts {
            self.artworks_in(&ghost.element, ghost.parent, Rect::from_wh(self.size.0, self.size.1), &mut found);
        }
        found
    }

    fn artworks_in(&self, element: &Element<M>, parent: Place, view: Rect, found: &mut Vec<(Rc<str>, i32)>) {
        let place = self.place(element, parent);
        let bounds = Rect::from_xywh(place.x, place.y, element.rect.width() * place.scale, element.rect.height() * place.scale);
        let mut view = view;
        if let Kind::Lazy(_) | Kind::Strip { .. } | Kind::Artwork { .. } = element.view.kind
            && !view.intersect(bounds)
        {
            return;
        }
        if let Kind::Artwork { url: Some(url), .. } = &element.view.kind {
            let wanted = (url.clone(), element.rect.width().max(element.rect.height()) as i32);
            if !found.contains(&wanted) {
                found.push(wanted);
            }
        }
        for child in self.children(element) {
            self.artworks_in(child, self.inside(element, place), view, found);
        }
    }

    /// Moves every animation on to the frame at `now` (nanoseconds of a clock that only goes forward). True while
    /// something still moves and another frame is needed.
    pub fn frame(&mut self, now: i64) -> bool {
        let carrying = self.step_carry(now);
        let holding = self.step_hold(now);
        self.now = now;
        let scrolling = self.step_wheel(now);
        let blinking = self.blink(now);
        self.step_swiped(now);
        let Some(root) = self.root.take() else { return false };
        let mut moving = false;
        for state in self.states.values_mut() {
            let was = state.running();
            if let Some(press) = &mut state.press {
                press.frame(now);
            }
            if let Some(fill) = &mut state.fill {
                fill.frame(now);
            }
            for value in [&mut state.thumb, &mut state.appear, &mut state.slide].into_iter().flatten().chain(state.switch.iter_mut().flatten()) {
                value.frame(now);
            }
            self.dirty |= was;
        }
        self.widgets = false;
        // Compose moves its animations first and starts new ones afterwards.
        self.aim(&root);
        self.root = Some(root);
        self.step_ghosts();
        for state in self.states.values() {
            moving |= state.running();
        }
        moving || scrolling || blinking || carrying || holding || self.widgets
    }

    fn step_ghosts(&mut self) {
        let states = &mut self.states;
        let before = self.ghosts.len();
        self.ghosts.retain(|ghost| {
            let (Some(appear), Some(value)) = (ghost.element.view.look.appear, states.get_mut(&ghost.element.id).and_then(|s| s.appear.as_mut())) else { return false };
            value.animate_to(appear.how.away(), appear.exit.or_snap(self.theme.reduce_motion && appear.how.moves()));
            value.running()
        });
        if self.ghosts.len() != before {
            self.forget_missing();
            self.dirty = true;
        }
    }

    /// Turns a press that lasts into a hold. True while one might.
    fn step_hold(&mut self, now: i64) -> bool {
        let on_hold = |id| self.find(id)?.0.view.more.as_ref()?.on_hold.clone();
        let Some(message) = self.pressed.and_then(on_hold) else {
            self.pressed_since = None;
            return false;
        };
        if now - *self.pressed_since.get_or_insert(now) < HOLD {
            return true;
        }
        self.pressed = None;
        self.pressed_since = None;
        self.messages.push(message);
        self.dirty = true;
        false
    }

    /// Whether controls have sent something since [`Tree::take_messages`].
    pub fn has_messages(&self) -> bool {
        !self.messages.is_empty()
    }

    /// Points the animations of an element and all below it at what they should be now.
    fn aim(&mut self, element: &Element<M>) {
        let id = element.id;
        let spring = BLOSSOM_SPRING.or_snap(self.theme.reduce_motion);
        let look = &element.view.look;
        if look.press_scale != 1.0 {
            let target = if self.is_pressed(id) { look.press_scale } else { 1.0 };
            if target != 1.0 || self.states.contains_key(&id) {
                self.states.entry(id).or_default().press.get_or_insert_with(|| Animated::new(1.0)).animate_to(target, spring);
            }
        }
        if let Some(fill) = look.fill.filter(|fill| fill.animated) {
            let target = self.fill_target(id, fill);
            self.states.entry(id).or_default().fill.get_or_insert_with(|| Animated::new(target)).animate_to(target, spring);
        }
        if look.ripple.is_some() {
            let (hovered, focused, pressed) = (self.hovered.contains(&id), self.focused == Some(id) && self.focused_by_key, self.is_pressed(id));
            if hovered || focused || pressed || self.states.get(&id).is_some_and(|state| state.ripple.is_some()) {
                let ripple = self.states.entry(id).or_default().ripple.get_or_insert_default();
                if pressed && !ripple.is_held() {
                    ripple.press(None);
                }
                ripple.frame(self.now, hovered, focused, pressed);
            }
        }
        if let Some(label) = element.label.as_ref().filter(|_| look.marquee) {
            let widths = (label.width, element.rect.width());
            let state = self.states.entry(id).or_default();
            state.marquee = (label.width > widths.1).then(|| marquee::Marquee::frame(state.marquee, widths, self.theme.scale, self.now));
        }
        if let Some(appear) = look.appear {
            let enter = appear.enter.or_snap(self.theme.reduce_motion && appear.how.moves());
            self.states.entry(id).or_default().appear.get_or_insert_with(|| Animated::new(appear.how.away())).animate_to(1.0, enter);
        }
        if let Kind::Slider(_) = element.view.kind {
            let held = self.focused == Some(id) || self.drag.as_ref().is_some_and(|drag| drag.id == id && drag.moving);
            let target = if held { THUMB_HELD } else { THUMB };
            if target != THUMB || self.states.contains_key(&id) {
                self.states.entry(id).or_default().thumb.get_or_insert_with(|| Animated::new(THUMB)).animate_to(target, spring);
            }
        }
        if let Kind::Switch { on } = element.view.kind {
            let (at, size) = switch_thumb(on);
            let parts = self.states.entry(id).or_default().switch.get_or_insert_with(|| [Animated::new(at), Animated::new(size)]);
            parts[0].animate_to(at, SWITCH_SPRING);
            parts[1].animate_to(size, SWITCH_SPRING);
        }
        if let Kind::Spinner { .. } | Kind::Loading { .. } = element.view.kind {
            self.states.entry(id).or_default().since.get_or_insert(self.now);
            self.dirty = true;
        }
        if let Kind::Widget(widget) = &element.view.kind {
            let stage = Stage { now: self.now, size: (element.rect.width(), element.rect.height()), theme: &self.theme, fonts: &self.fonts };
            let changing = widget.borrow_mut().frame(&stage);
            self.widgets |= changing;
            self.dirty |= changing;
        }
        for child in &element.children {
            self.aim(child);
        }
        if let Some(list) = self.states.get_mut(&id).and_then(|s| s.list.take()) {
            for row in list.rows.values() {
                self.aim(row);
            }
            self.states.entry(id).or_default().list = Some(list);
        }
    }

    fn is_pressed(&self, id: Id) -> bool {
        self.pressed == Some(id) || self.pressed_by_key.is_some_and(|(by_key, _)| by_key == id)
    }

    fn fill_target(&self, id: Id, fill: Fill) -> Rgba {
        if self.is_pressed(id) {
            fill.press
        } else if self.hovered.contains(&id) {
            fill.hover
        } else if self.focused == Some(id) {
            fill.focus
        } else {
            fill.rest
        }
    }
}

impl<M> State<M> {
    fn running(&self) -> bool {
        self.press.as_ref().is_some_and(Animated::running) || self.fill.as_ref().is_some_and(Animated::running) || self.thumb.as_ref().is_some_and(Animated::running)
            || self.switch.as_ref().is_some_and(|parts| parts.iter().any(Animated::running))
            || self.appear.as_ref().is_some_and(Animated::running)
            || self.slide.as_ref().is_some_and(Animated::running)
            || self.swiped.as_ref().is_some_and(|swiped| swiped.offset.running())
            || self.since.is_some()
            || self.ripple.as_ref().is_some_and(ripple::Ripple::running)
            || self.marquee.is_some_and(|marquee| marquee.running)
    }
}

/// From an element's own pixels to the window's.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    scale: f32,
}

impl Default for Place {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0 }
    }
}

impl Place {
    /// A point of the window in the element's own pixels.
    fn local(self, point: Point) -> Point {
        Point::new((point.x - self.x) / self.scale, (point.y - self.y) / self.scale)
    }
}

/// The elements of a view that come and go.
fn appearing<M>(view: &View<M>, id: Id, found: &mut HashSet<Id>) {
    if view.look.appear.is_some() {
        found.insert(id);
    }
    for (i, child) in view.children.iter().enumerate() {
        appearing(child, child_id(id, child.key, i), found);
    }
}

/// Compose's `spring()` with `StiffnessMediumLow`, which moves list rows to their new places.
const PLACEMENT: Spec = Spec::Spring { damping: 1.0, stiffness: 400.0 };

/// Material's `MotionSchemeKeyTokens.FastSpatial`. Reduced motion doesn't change it in the Kotlin app either.
const SWITCH_SPRING: Spec = Spec::Spring { damping: 0.9, stiffness: 1_400.0 };

/// The slider's thumb in dp, and while dragged or focused.
const THUMB: f32 = 12.0;
const THUMB_HELD: f32 = 18.0;
