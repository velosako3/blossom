// SPDX-License-Identifier: AGPL-3.0-or-later
//! The pointer, the wheel and the keyboard, with the rules of Compose's `clickable`, `hoverable`, `GlassSlider` and
//! mouse wheel scrolling.

use skia_safe::{Point, Rect};

use super::{Drag, Element, Id, Place, Tree};
use crate::motion::NANOS_PER_MS;
use crate::view::{Kind, SharedWidget};

/// The keys controls react to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tab,
    BackTab,
    Enter,
    Space,
    Left,
    Right,
    Up,
    Down,
    /// Delete or Backspace.
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wheel {
    /// Notches of a wheel, up and left positive. Scrolls smoothly.
    Notches(f32),
    /// Pixels from a touchpad, which moves smoothly by itself.
    Pixels(f32),
}

/// Lines a notch scrolls, unless the system says otherwise.
const LINES: f32 = 3.0;
/// Up to this many dp a wheel scrolls at once; the rest follows at [`SPEED`].
const AT_ONCE: f32 = 6.0;
/// dp per millisecond.
const SPEED: f32 = 1.0;
const LONGEST: f32 = 100.0;
/// A mouse has to move this many dp for a press to become a drag.
const SLOP: f32 = 0.125;
/// How far an arrow key moves a slider.
const STEP: f32 = 0.05;

/// The rest of what the wheel asked for, on its way.
#[derive(Default)]
pub(super) struct WheelMotion {
    list: Option<Id>,
    target: f32,
    done: f32,
    from: f32,
    duration: f32,
    started: Option<i64>,
}

/// What is under a point.
struct Hit {
    /// Everything there that can be hovered, outermost first.
    over: Vec<Id>,
    /// The control a press would reach.
    control: Option<Id>,
    /// What scrolls there, outermost first.
    lists: Vec<Id>,
    strips: Vec<Id>,
    /// A press moves the window.
    moves_window: bool,
}

impl<M: Clone> Element<M> {
    /// Takes presses, also while disabled, so that they don't fall through to what is behind.
    fn is_control(&self) -> bool {
        self.view.on_click.is_some() || matches!(self.view.kind, Kind::Slider(_) | Kind::Input(_) | Kind::Widget(_)) || self.is_handle()
    }

    fn is_handle(&self) -> bool {
        self.view.more.as_ref().is_some_and(|more| more.handle.is_some())
    }
}

impl<M: Clone> Tree<M> {
    pub fn pointer_moved(&mut self, x: f32, y: f32) {
        self.pointer = Some(Point::new(x, y));
        if self.bar.is_some() {
            return self.pull_bar();
        }
        if self.carry.is_some() {
            return self.carry_on();
        }
        if self.selecting.is_some() {
            return self.select_to(Point::new(x, y));
        }
        self.hover();
        if let Some(pressed) = self.pressed.filter(|id| !self.contains(*id, Point::new(x, y))) {
            // Leaving a control lets go of it for good.
            debug_assert!(self.is_pressed(pressed));
            self.let_go_of_widget();
            self.pressed = None;
            self.dirty = true;
        }
        if let Some(drag) = &mut self.drag {
            if !drag.moving && (x - drag.from.x).abs() > SLOP * self.theme.scale {
                drag.moving = true;
            }
            if drag.moving {
                let id = drag.id;
                self.slide_to(id, x);
            }
        }
    }

    pub fn pointer_left(&mut self) {
        self.pointer = None;
        self.hover();
    }

    pub fn pointer_down(&mut self) {
        self.pointer_down_again(1);
    }

    /// `clicks` is 2 for the second press of a double click, and so on.
    pub fn pointer_down_again(&mut self, clicks: u32) {
        let Some(point) = self.pointer else { return };
        let hit = self.hit(point);
        // A scrollbar takes the press before what is under it.
        if self.grab_bar(&hit.lists, &hit.strips) {
            return;
        }
        let Some(control) = hit.control else { return };
        let Some((element, place)) = self.find(control) else { return };
        if !element.view.enabled {
            return;
        }
        let at = place.local(point);
        if let Kind::Slider(_) = element.view.kind {
            self.drag = Some(Drag { id: control, from: point, moving: false });
        } else if element.is_handle() {
            self.pick_up(control);
        } else if let Kind::Input(_) = element.view.kind {
            self.set_focus(Some(control));
            self.start_selection(control, clicks);
        } else if let Kind::Widget(widget) = &element.view.kind {
            widget.borrow_mut().press();
            self.pressed = Some(control);
        } else {
            if element.view.look.ripple.is_some() {
                self.states.entry(control).or_default().ripple.get_or_insert_default().press(Some(at));
            }
            self.pressed = Some(control);
            // Clicking gives the keyboard to the control, as `clickable` does; a slider only takes it from Tab.
            self.set_focus(Some(control));
        }
        self.dirty = true;
    }

    /// Gives the keyboard to an element, or to none.
    pub(super) fn set_focus(&mut self, id: Option<Id>) {
        if self.focused == id {
            return;
        }
        if let Some(Kind::Input(input)) = self.focused.and_then(|old| self.find(old)).map(|(element, _)| &element.view.kind) {
            let message = input.on_blur.clone();
            self.messages.extend(message);
        }
        self.focused = id;
        self.focused_by_key = false;
        self.dirty = true;
    }

    /// While something modal is there, nothing behind it has the keyboard.
    pub(super) fn keep_focus_in_modal(&mut self) {
        let Some(focused) = self.focused else { return };
        if self.modal().is_some_and(|(modal, _)| find_view(modal, focused).is_none()) && !self.in_modal_list(focused) {
            self.set_focus(None);
        }
    }

    fn in_modal_list(&self, id: Id) -> bool {
        let mut found = false;
        if let Some((modal, place)) = self.modal() {
            self.visit_from(modal, place, &mut |element, _| found |= element.id == id);
        }
        found
    }

    /// What has the keyboard to itself, with the place of its parent.
    fn modal(&self) -> Option<(&Element<M>, Place)> {
        fn last<M>(element: &Element<M>) -> Option<&Element<M>> {
            element.children.iter().rev().find_map(last).or_else(|| Some(element).filter(|element| element.view.modal))
        }
        // Only the order of what is in it matters, not where it is.
        last(self.root.as_ref()?).map(|modal| (modal, Place::default()))
    }

    pub fn pointer_up(&mut self) {
        self.selecting = None;
        if self.put_down() {
            return self.hover();
        }
        if self.bar.take().is_some() {
            self.dirty = true;
            return self.hover();
        }
        if let Some(drag) = self.drag.take() {
            if !drag.moving {
                self.slide_to(drag.id, drag.from.x);
            }
            self.slider_done(drag.id);
            self.dirty = true;
        }
        if let Some(pressed) = self.pressed.take() {
            self.click(pressed);
            self.dirty = true;
        }
    }

    fn let_go_of_widget(&self) {
        if let Some((widget, _)) = self.pressed.and_then(|id| self.widget(id)) {
            widget.borrow_mut().cancel();
        }
    }

    /// The window lost the keyboard or the pointer: nothing stays held.
    pub fn release_all(&mut self) {
        self.let_go_of_widget();
        self.pressed = None;
        self.pressed_by_key = None;
        self.bar = None;
        self.selecting = None;
        self.put_down();
        if let Some(drag) = self.drag.take().filter(|drag| drag.moving) {
            self.slider_done(drag.id);
        }
        self.dirty = true;
    }

    /// True if a control used the key.
    pub fn key_down(&mut self, key: Key) -> bool {
        match key {
            Key::Tab | Key::BackTab => return self.move_focus(key == Key::Tab),
            _ => {}
        }
        let Some((element, _)) = self.focused.and_then(|id| self.find(id)) else { return false };
        let id = element.id;
        if !element.view.enabled {
            return false;
        }
        match (&element.view.kind, key) {
            (Kind::Slider(slider), Key::Left | Key::Down | Key::Right | Key::Up) => {
                let step = slider.step().unwrap_or(STEP);
                let step = if matches!(key, Key::Right | Key::Up) { step } else { -step };
                let message = (slider.on_change)((slider.value + step).clamp(0.0, 1.0));
                self.messages.push(message);
                self.slider_done(id);
                true
            }
            (Kind::Input(input), Key::Enter) => {
                let message = input.on_submit.clone();
                self.messages.extend(message);
                true
            }
            (_, Key::Enter | Key::Space) if element.view.on_click.is_some() => {
                self.pressed_by_key.get_or_insert((id, key));
                self.dirty = true;
                true
            }
            (_, Key::Delete) => {
                let message = element.view.more.as_ref().and_then(|more| more.on_delete.clone());
                let used = message.is_some();
                self.messages.extend(message);
                used
            }
            _ => false,
        }
    }

    /// True if a control used the key.
    pub fn key_up(&mut self, key: Key) -> bool {
        let Some((id, _)) = self.pressed_by_key.take_if(|(_, held)| *held == key) else { return false };
        self.click(id);
        self.dirty = true;
        true
    }

    pub fn wheel(&mut self, wheel: Wheel) {
        self.turn(wheel, false);
    }

    /// The same for a wheel turned with Shift, or a touchpad swiped to the side; left is positive.
    pub fn wheel_sideways(&mut self, wheel: Wheel) {
        self.turn(wheel, true);
    }

    fn turn(&mut self, wheel: Wheel, sideways: bool) {
        let Some(point) = self.pointer else { return };
        let up = match wheel {
            Wheel::Notches(v) | Wheel::Pixels(v) => v > 0.0,
        };
        let moving = self.wheel.list;
        let hit = self.hit(point);
        let lists = if sideways { hit.strips } else { hit.lists };
        let can = |id: &Id| {
            let list = self.list(*id).is_some_and(|list| if up { list.first > 0 || list.offset > 0 } else { !list.at_end });
            list || self.widget(*id).is_some_and(|(widget, _)| widget.borrow().can_scroll(up)) || self.strip(*id).is_some_and(|strip| if up { strip.offset > 0.0 } else { strip.offset < strip.most() })
        };
        // A list that is scrolling keeps the wheel even when it has reached its end.
        let Some(id) = lists.iter().rev().copied().find(|id| moving == Some(*id) || can(id)) else { return };
        let shown = || self.strip(id).map(|strip| strip.view).or_else(|| Some(self.widget(id)?.1.height()));
        let height = self.list(id).map(|list| list.size.1).or_else(shown).unwrap_or(0.0);
        let delta = match wheel {
            Wheel::Pixels(v) => {
                self.scroll(id, -v);
                return;
            }
            Wheel::Notches(v) => -v * LINES * if cfg!(windows) { height / 20.0 } else { height.sqrt() },
        };
        if moving != Some(id) {
            self.wheel = WheelMotion { list: Some(id), ..Default::default() };
        }
        let at_once = AT_ONCE * self.theme.scale;
        self.wheel.target += delta;
        let left = self.wheel.target - self.wheel.done;
        let now = if left.abs() < at_once { left } else { at_once.copysign(left) };
        self.scroll(id, now);
        let wheel = &mut self.wheel;
        wheel.done += now;
        wheel.from = wheel.done;
        wheel.duration = ((wheel.target - wheel.done).abs() / (SPEED * self.theme.scale)).round().min(LONGEST);
        wheel.started = None;
        self.dirty = true;
    }

    /// Scrolls on to the frame at `now`. True while there is more.
    pub(super) fn step_wheel(&mut self, now: i64) -> bool {
        let Some(id) = self.wheel.list else { return false };
        let wheel = &mut self.wheel;
        let time = (now - *wheel.started.get_or_insert(now)) as f32 / NANOS_PER_MS as f32;
        let done = time >= wheel.duration;
        let value = if done { wheel.target } else { wheel.from + (wheel.target - wheel.from) * time / wheel.duration };
        let delta = value - wheel.done;
        wheel.done = value;
        if done {
            wheel.list = None;
        }
        self.scroll(id, delta);
        !done
    }

    /// Scrolls a list or a strip by pixels, down or right positive.
    pub(super) fn scroll(&mut self, id: Id, by: f32) {
        if let Some(strip) = self.states.get_mut(&id).and_then(|state| state.strip.as_mut()) {
            strip.rest += by;
            let whole = if strip.rest.abs() > 0.5 { strip.rest.round() } else { 0.0 };
            strip.rest -= whole;
            strip.offset = (strip.offset + whole).clamp(0.0, strip.most());
            self.dirty |= whole != 0.0;
            return self.hover();
        }
        if let Some((widget, _)) = self.widget(id) {
            widget.borrow_mut().scroll(by);
            self.dirty = true;
            return;
        }
        let Some(mut list) = self.states.get_mut(&id).and_then(|state| state.list.take()) else { return };
        list.rest += by;
        let whole = if list.rest.abs() > 0.5 { list.rest.round() } else { 0.0 };
        list.rest -= whole;
        if whole != 0.0
            && let Some(root) = self.root.take()
        {
            list.offset += whole as i32;
            self.refill(&root, id, &mut list);
            self.root = Some(root);
        }
        self.states.entry(id).or_default().list = Some(list);
        self.hover();
    }

    /// Lays out the rows a list shows after it moved.
    pub(super) fn refill(&mut self, root: &Element<M>, id: Id, list: &mut super::List<M>) {
        if let Some(Kind::Lazy(lazy)) = find_view(root, id).map(|element| &element.view.kind) {
            self.fill_list(id, lazy, list);
        }
        self.labels.retain(|_, label| std::rc::Rc::strong_count(label) > 1);
        self.dirty = true;
    }

    fn first_list(&self) -> Option<Id> {
        let mut found = None;
        self.visit(&mut |element, _| {
            if let (None, Kind::Lazy(_)) = (found, &element.view.kind) {
                found = Some(element.id);
            }
        });
        found
    }

    /// Scrolls the first list on screen to `row` with `offset` pixels of it gone.
    pub fn scroll_to(&mut self, row: usize, offset: i32) {
        let Some(id) = self.first_list() else { return };
        if let Some(list) = self.states.get_mut(&id).and_then(|state| state.list.as_mut()) {
            list.first = row.min(list.count.saturating_sub(1));
            list.offset = offset;
            // A pixel there and back lays the rows out.
            self.scroll(id, 1.0);
            self.scroll(id, -1.0);
        }
    }

    /// Scrolls the first list on screen by pixels. False once it is at its end.
    pub fn scroll_by(&mut self, pixels: f32) -> bool {
        let Some(id) = self.first_list() else { return false };
        self.scroll(id, pixels);
        self.list(id).is_some_and(|list| !list.at_end)
    }

    fn click(&mut self, id: Id) {
        if let Some(Kind::Widget(widget)) = self.find(id).map(|(element, _)| &element.view.kind) {
            let message = widget.borrow_mut().release();
            self.messages.extend(message);
        }
        if let Some(message) = self.find(id).filter(|(e, _)| e.view.enabled).and_then(|(element, _)| element.view.on_click.clone()) {
            self.messages.push(message);
        }
    }

    fn slide_to(&mut self, id: Id, x: f32) {
        let Some((element, place)) = self.find(id) else { return };
        let Kind::Slider(slider) = &element.view.kind else { return };
        let message = (slider.on_change)(slider.at(place.local(Point::new(x, 0.0)).x, element.rect.width(), self.theme.scale));
        self.messages.push(message);
    }

    fn slider_done(&mut self, id: Id) {
        if let Some(Kind::Slider(slider)) = self.find(id).map(|(element, _)| &element.view.kind) {
            let message = slider.on_done.clone();
            self.messages.extend(message);
        }
    }

    fn move_focus(&mut self, forward: bool) -> bool {
        let mut order = Vec::new();
        let mut seen = |element: &Element<M>, _: Place| {
            if element.is_control() && !element.is_handle() && !matches!(element.view.kind, Kind::Widget(_)) && element.view.enabled {
                order.push(element.id);
            }
        };
        match self.modal() {
            Some((modal, place)) => self.visit_from(modal, place, &mut seen),
            None => self.visit(&mut seen),
        }
        let count = order.len();
        if count == 0 {
            return false;
        }
        let at = self.focused.and_then(|id| order.iter().position(|other| *other == id));
        self.set_focus(Some(match (at, forward) {
            (Some(at), true) => order[(at + 1) % count],
            (Some(at), false) => order[(at + count - 1) % count],
            (None, true) => order[0],
            (None, false) => order[count - 1],
        }));
        self.focused_by_key = true;
        true
    }

    fn widget(&self, id: Id) -> Option<(&SharedWidget<M>, Rect)> {
        let (element, _) = self.find(id)?;
        if let Kind::Widget(widget) = &element.view.kind { Some((widget, element.rect)) } else { None }
    }

    /// Works out anew what the pointer is over.
    pub(super) fn hover(&mut self) {
        let over = self.pointer.map(|point| self.hit(point).over).unwrap_or_default();
        self.visit(&mut |element, place| {
            if let Kind::Widget(widget) = &element.view.kind {
                widget.borrow_mut().hover(self.pointer.filter(|_| over.last() == Some(&element.id)).map(|point| place.local(point)));
            }
        });
        if over != self.hovered {
            self.hovered = over;
            self.dirty = true;
        }
    }

    /// Whether the pointer is over text to type in, and not over a button in it.
    pub fn over_text(&self) -> bool {
        let control = self.pointer.and_then(|point| self.hit(point).control);
        control.and_then(|id| self.find(id)).is_some_and(|(element, _)| matches!(element.view.kind, Kind::Input(_)))
    }

    /// Whether a press here moves the window.
    pub fn over_title_bar(&self) -> bool {
        self.pointer.map(|point| self.hit(point)).is_some_and(|hit| hit.moves_window && hit.control.is_none())
    }

    fn hit(&self, point: Point) -> Hit {
        let mut hit = Hit { over: Vec::new(), control: None, lists: Vec::new(), strips: Vec::new(), moves_window: false };
        if let Some(root) = &self.root {
            self.hit_from(root, Place::default(), point, &mut hit);
        }
        hit
    }

    /// True if the element or something in it takes the pointer; siblings behind it then don't.
    fn hit_from(&self, element: &Element<M>, parent: Place, point: Point, hit: &mut Hit) -> bool {
        let place = self.place(element, parent);
        let inside = is_inside(element, place, point);
        let look = &element.view.look;
        let list = matches!(element.view.kind, Kind::Lazy(_) | Kind::Strip { .. });
        if !inside && (list || look.radius.is_some() || look.alpha < 1.0) {
            return false;
        }
        let before = hit.over.len();
        let taker = inside && (element.is_control() || (look.ripple.is_some() || look.fill.is_some_and(|fill| fill.hover != fill.rest)));
        if taker {
            hit.over.push(element.id);
        }
        if inside && matches!(element.view.kind, Kind::Widget(_)) {
            hit.lists.push(element.id);
        }
        if list {
            if let Kind::Strip { .. } = element.view.kind { &mut hit.strips } else { &mut hit.lists }.push(element.id);
        }
        hit.moves_window |= inside && element.view.moves_window;
        let within = self.inside(element, place);
        let deeper = self.children(element).rev().any(|child| self.hit_from(child, within, point, hit));
        if !deeper && inside {
            // What surrounds an input belongs to it: a press on the padding or the icon goes to the text.
            let input = || element.children.iter().find(|child| matches!(child.view.kind, Kind::Input(_))).map(|input| input.id);
            hit.control = if element.is_control() { Some(element.id) } else { input() };
        }
        let taker = taker || (inside && hit.control.is_some());
        debug_assert!(hit.over.len() >= before);
        deeper || taker || list
    }

    fn contains(&self, id: Id, point: Point) -> bool {
        self.find(id).is_some_and(|(element, place)| is_inside(element, place, point))
    }

    pub(super) fn find(&self, id: Id) -> Option<(&Element<M>, Place)> {
        let mut found = None;
        self.visit(&mut |element, place| {
            if element.id == id {
                found = Some((element, place));
            }
        });
        found
    }
}

fn is_inside<M>(element: &Element<M>, place: Place, point: Point) -> bool {
    let p = place.local(point);
    (0.0..element.rect.width()).contains(&p.x) && (0.0..element.rect.height()).contains(&p.y)
}

/// Lists inside the rows of another list aren't found; blossom's rows that scroll sideways come with the screens.
pub(super) fn find_view<M>(element: &Element<M>, id: Id) -> Option<&Element<M>> {
    if element.id == id { Some(element) } else { element.children.iter().find_map(|child| find_view(child, id)) }
}
