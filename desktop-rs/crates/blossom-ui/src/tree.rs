// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lays a [`View`] out, draws it and answers the pointer and the keyboard. Between rebuilds it keeps what belongs to
//! an element and not to the app: what is hovered, pressed or focused, running animations, scroll positions.

mod bars;
mod edit;
mod input;
mod layout;
mod paint;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use skia_safe::{Image, Point, Rect};

use crate::color::Rgba;
use crate::glass::{Glass, Quality};
use crate::motion::{Animated, BLOSSOM_SPRING};
use crate::painter::Icons;
use crate::text::{Fonts, Label};
use crate::theme::{Colors, Palette};
use crate::view::{Fill, Kind, View};
pub use edit::Edit;
pub use input::{Key, Wheel};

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
    list: Option<List<M>>,
    strip: Option<Strip>,
    typed: Option<edit::Typed>,
    /// The first frame of something that turns without end.
    since: Option<i64>,
}

impl<M> Default for State<M> {
    fn default() -> Self {
        Self { press: None, fill: None, thumb: None, list: None, strip: None, typed: None, since: None }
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

pub struct Tree<M> {
    theme: Theme,
    size: (f32, f32),
    root: Option<Element<M>>,
    states: HashMap<Id, State<M>>,
    fonts: Fonts,
    icons: Icons,
    labels: HashMap<layout::LabelKey, Rc<Label>>,
    glasses: Vec<Glass>,
    pointer: Option<Point>,
    hovered: Vec<Id>,
    /// Held by the pointer or by a key.
    pressed: Option<Id>,
    pressed_by_key: Option<(Id, Key)>,
    drag: Option<Drag>,
    bar: Option<bars::Held>,
    /// The text a selection is being dragged in.
    selecting: Option<Id>,
    focused: Option<Id>,
    /// Whether the window has the keyboard.
    active: bool,
    /// The list whose row is being laid out.
    row_of: Option<Id>,
    /// The time of the last frame.
    now: i64,
    wheel: input::WheelMotion,
    messages: Vec<M>,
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
            states: HashMap::new(),
            fonts: Fonts::new(),
            icons: Icons::default(),
            labels: HashMap::new(),
            glasses: Vec::new(),
            pointer: None,
            hovered: Vec::new(),
            pressed: None,
            pressed_by_key: None,
            drag: None,
            bar: None,
            selecting: None,
            focused: None,
            active: true,
            row_of: None,
            now: 0,
            wheel: input::WheelMotion::default(),
            messages: Vec::new(),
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
        self.theme = theme;
        self.glasses.clear();
        self.forget_rows();
    }

    /// Takes effect with the next [`Tree::show`].
    pub fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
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
        if let Some(old) = self.root.take() {
            self.collect_glass(old);
        }
        let root = self.lay_out(view, 0, self.size);
        self.root = Some(root);
        self.glasses.clear();
        self.labels.retain(|_, label| Rc::strong_count(label) > 1);
        self.forget_missing();
        self.hover();
        self.dirty = true;
    }

    fn forget_missing(&mut self) {
        let mut alive = HashSet::new();
        self.visit(&mut |element, _| _ = alive.insert(element.id));
        self.states.retain(|id, state| alive.contains(id) || state.strip.is_some_and(|strip| strip.list.is_some_and(|list| alive.contains(&list))));
        self.bar = self.bar.take().filter(|held| alive.contains(&held.id));
        self.selecting = self.selecting.filter(|id| alive.contains(id));
        self.pressed = self.pressed.filter(|id| alive.contains(id));
        self.pressed_by_key = self.pressed_by_key.filter(|(id, _)| alive.contains(id));
        self.focused = self.focused.filter(|id| alive.contains(id));
        self.drag = self.drag.take().filter(|drag| alive.contains(&drag.id));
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
            x: parent.x + parent.scale * (element.rect.left + cx * (1.0 - scale)),
            y: parent.y + parent.scale * (element.rect.top + cy * (1.0 - scale)),
            scale: parent.scale * scale,
        }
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
        found
    }

    fn artworks_in(&self, element: &Element<M>, parent: Place, view: Rect, found: &mut Vec<(Rc<str>, i32)>) {
        let place = self.place(element, parent);
        let bounds = Rect::from_xywh(place.x, place.y, element.rect.width() * place.scale, element.rect.height() * place.scale);
        let mut view = view;
        if let Kind::Lazy(_) | Kind::Strip | Kind::Artwork { .. } = element.view.kind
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
        self.now = now;
        let scrolling = self.step_wheel(now);
        let blinking = self.blink(now);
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
            if let Some(thumb) = &mut state.thumb {
                thumb.frame(now);
            }
            self.dirty |= was;
        }
        // Compose moves its animations first and starts new ones afterwards.
        self.aim(&root);
        self.root = Some(root);
        for state in self.states.values() {
            moving |= state.running();
        }
        moving || scrolling || blinking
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
        if let Kind::Slider(_) = element.view.kind {
            let held = self.focused == Some(id) || self.drag.as_ref().is_some_and(|drag| drag.id == id && drag.moving);
            let target = if held { THUMB_HELD } else { THUMB };
            if target != THUMB || self.states.contains_key(&id) {
                self.states.entry(id).or_default().thumb.get_or_insert_with(|| Animated::new(THUMB)).animate_to(target, spring);
            }
        }
        if let Kind::Spinner { .. } = element.view.kind {
            self.states.entry(id).or_default().since.get_or_insert(self.now);
            self.dirty = true;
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
            || self.since.is_some()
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

/// The slider's thumb in dp, and while dragged or focused.
const THUMB: f32 = 12.0;
const THUMB_HELD: f32 = 18.0;
