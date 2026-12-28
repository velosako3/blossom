// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a screen looks like at one moment: a tree of plain values, rebuilt whenever the state behind it changes.
//! Lengths are dp. [`crate::tree::Tree`] lays it out, draws it, and keeps what has to outlive a rebuild.

use std::cell::RefCell;
use std::rc::Rc;

use skia_safe::{Canvas, Point, Rect};

use crate::color::Rgba;
use crate::icons::Icon;
use crate::motion::Spec;
use crate::text::{Fonts, Type};
use crate::tree::Theme;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// As large as the content.
    #[default]
    Auto,
    Dp(f32),
    /// All that the parent has.
    Fill,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Direction {
    #[default]
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub direction: Direction,
    pub width: Length,
    pub height: Length,
    pub min_height: f32,
    pub max_width: Option<f32>,
    /// As large a square as fits, in the middle, with sides of this many dp at most.
    pub square: Option<f32>,
    /// Gives way when there is too little room, even with a size of its own.
    pub shrink: bool,
    /// Children that don't fit go on another line: `FlowRow`.
    pub wrap: bool,
    /// Share of the space the unweighted siblings leave, as `Modifier.weight`.
    pub weight: f32,
    pub padding: Edges,
    pub gap: f32,
    /// Along the direction.
    pub main: Align,
    /// Across it.
    pub cross: Align,
    /// Placed over the siblings at these distances from the parent's edges instead of next to them.
    pub overlay: Option<Overlay>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Overlay {
    pub left: Option<f32>,
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
}

/// A background that depends on what the pointer and the keyboard do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub rest: Rgba,
    pub hover: Rgba,
    pub focus: Rgba,
    pub press: Rgba,
    /// Changes with the blossom spring rather than at once.
    pub animated: bool,
}

impl Fill {
    pub fn solid(color: Rgba) -> Self {
        Self { rest: color, hover: color, focus: color, press: color, animated: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    /// Bends the page as well as the background: `GlassSurface(floating = true)`.
    pub floating: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub radius: f32,
    pub down: f32,
    pub color: Rgba,
}

/// `AnimatedVisibility`: how something shows up, and how it goes once it is no longer in the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appear {
    pub how: How,
    pub enter: Spec,
    pub exit: Spec,
    /// Doesn't come in, but is there, when what it is in is new as well: `AnimatedContent`.
    pub replaces: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Fade,
    /// In from below by its own height, and out the same way.
    Rise,
    /// Grows to its size from a little below it, and fades in: `PopIn` of the Wrapped cards.
    Pop,
}

impl How {
    /// What its animation starts from. It ends at 1.
    pub(crate) fn away(self) -> f32 {
        if self == How::Pop { 0.82 } else { 0.0 }
    }

    /// Whether Reduce motion leaves it out.
    pub(crate) fn moves(self) -> bool {
        self != How::Fade
    }
}

/// `Modifier.shadow`: what the lamps of Material throw below something this many dp above the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elevation {
    pub dp: f32,
    pub color: Rgba,
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub glass: Option<Panel>,
    /// Corner radius of the glass, or of the clip when there is no glass.
    pub radius: Option<f32>,
    /// Only the corners at the top are round.
    pub top_only: bool,
    pub appear: Option<Appear>,
    pub fill: Option<Fill>,
    pub shadow: Option<Shadow>,
    pub elevation: Option<Elevation>,
    pub alpha: f32,
    /// Size while pressed.
    pub press_scale: f32,
    /// The colour of what the pointer, the keyboard and presses show on it: `ripple()`.
    pub ripple: Option<Rgba>,
    /// A line that is too long passes by instead of ending in "…": `basicMarquee()`.
    pub marquee: bool,
    /// What floating glass bends: `Modifier.glassPageSource()`.
    pub page: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { glass: None, radius: None, top_only: false, appear: None, fill: None, shadow: None, elevation: None, alpha: 1.0, press_scale: 1.0, ripple: None, marquee: false, page: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    None,
    Button,
    Tab,
    Slider,
    Switch,
    Text,
    Image,
}

/// A list that lays out only the rows in view.
pub struct Lazy<M> {
    /// The rows are kept until this changes.
    pub version: u64,
    pub gap: f32,
    /// Empty space after the last row.
    pub end: f32,
    /// A scrollbar along the right edge that ends this much above the bottom. None for no scrollbar.
    pub bar: Option<f32>,
    /// How many rows there are at a width.
    pub count: Rc<dyn Fn(f32) -> usize>,
    /// The row with a number, for a width.
    pub row: Rc<dyn Fn(f32, usize) -> View<M>>,
}

pub struct Slider<M> {
    /// 0 to 1.
    pub value: f32,
    pub on_change: Rc<dyn Fn(f32) -> M>,
    /// The hand let go, or a key was pressed.
    pub on_done: Option<M>,
    /// Material's own `Slider` instead of the glass one, with this many stops between its ends, or 0 for none.
    pub material: Option<u32>,
}

/// How wide the thumb of Material's slider is, in dp, and while it is held. It keeps its place then.
pub(crate) const HANDLE: (f32, f32) = (4.0, 2.0);

impl<M> Slider<M> {
    /// The value at `x` of `width` pixels.
    pub(crate) fn at(&self, x: f32, width: f32, scale: f32) -> f32 {
        let Some(steps) = self.material else { return (x / width).clamp(0.0, 1.0) };
        let half = (HANDLE.0 * scale).round() / 2.0;
        let value = ((x - half) / (width - 2.0 * half)).clamp(0.0, 1.0);
        let parts = (steps + 1) as f32;
        if steps == 0 { value } else { (value * parts).round() / parts }
    }

    /// How far a key moves it.
    pub(crate) fn step(&self) -> Option<f32> {
        self.material.map(|steps| if steps > 0 { 1.0 / (steps + 1) as f32 } else { 0.01 })
    }
}

/// One line of text to type in.
pub struct Input<M> {
    pub value: Rc<str>,
    /// Shown while there is no text, in `quiet`.
    pub placeholder: Rc<str>,
    pub kind: Type,
    pub color: Rgba,
    pub quiet: Rgba,
    /// The cursor's colour, and thinner the selection's.
    pub accent: Rgba,
    pub on_change: Rc<dyn Fn(String) -> M>,
    /// Enter.
    pub on_submit: Option<M>,
    /// The keyboard went elsewhere.
    pub on_blur: Option<M>,
    /// Takes the keyboard when it shows up.
    pub focus: bool,
    /// In the middle, and on as many lines as it needs, instead of on one that scrolls.
    pub center: bool,
    pub wrap: bool,
    /// A password: dots in place of what is typed, and nothing to copy.
    pub secret: bool,
}

/// What only some controls do.
pub struct More<M> {
    /// Held for half a second; there is no click then.
    pub on_hold: Option<M>,
    /// The Delete or Backspace key.
    pub on_delete: Option<M>,
    /// Pushed out to the side.
    pub on_swipe: Option<M>,
    pub handle: Option<Handle<M>>,
    /// A text that a screen reader says by itself when it appears or changes.
    pub announced: bool,
}

/// Dragging this carries the row of the list it is in to another place.
pub struct Handle<M> {
    /// The rows that can trade places.
    pub rows: std::ops::Range<usize>,
    /// The row is now at another place, from and to. Sent on the way.
    pub on_move: Rc<dyn Fn(usize, usize) -> M>,
    pub on_drop: M,
}

/// Something in a [`Widget`] that the keyboard and screen readers reach.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Its number, which stays the same while others come and go.
    pub index: usize,
    /// In the widget, in pixels.
    pub area: Rect,
    pub name: Rc<str>,
    pub can_press: bool,
}

/// A part of the window that lays out, moves and draws what is in it by itself: the lyrics.
pub trait Widget<M> {
    /// Moves on to the next frame. True while it goes on changing.
    fn frame(&mut self, stage: &Stage) -> bool;
    fn draw(&self, canvas: &Canvas);
    /// Where the pointer is, None if it isn't over the widget.
    fn hover(&mut self, at: Option<Point>);
    fn press(&mut self);
    fn release(&mut self) -> Option<M>;
    /// The press ends without a click: the pointer went elsewhere.
    fn cancel(&mut self) {}
    /// What of it is in view, in order.
    fn parts(&self) -> Vec<Part> {
        Vec::new()
    }
    /// One of its parts has the keyboard, or none.
    fn focus(&mut self, _part: Option<usize>) {}
    /// A part is pressed with a key or by a screen reader.
    fn activate(&mut self, _part: usize) -> Option<M> {
        None
    }
    fn can_scroll(&self, up: bool) -> bool;
    /// By pixels, down positive.
    fn scroll(&mut self, by: f32);
}

pub type SharedWidget<M> = Rc<RefCell<dyn Widget<M>>>;

/// Where and when a [`Widget`] is.
pub struct Stage<'a> {
    /// Nanoseconds of the clock of the frames.
    pub now: i64,
    pub size: (f32, f32),
    pub theme: &'a Theme,
    pub fonts: &'a Fonts,
}

pub enum Kind<M> {
    Box,
    /// `center` is for texts of several lines; a single one is as wide as its letters and is placed by its parent.
    Text { text: Rc<str>, kind: Type, color: Rgba, max_lines: usize, center: bool },
    Input(Input<M>),
    /// A row that scrolls sideways. With `bar` it has a scrollbar below when it is longer than the view, for which the
    /// children have to be equally wide.
    Strip { bar: bool },
    /// `CircularProgressIndicator`, turning.
    Spinner { color: Rgba },
    /// `LinearProgressIndicator` for something that takes an unknown time.
    Loading { color: Rgba, track: Rgba },
    Icon { icon: Icon, size: f32, tint: Rgba },
    Artwork { url: Option<Rc<str>>, icon_size: f32 },
    Slider(Slider<M>),
    /// `Charts.kt`: a bar for each value, the largest in a colour of its own.
    Bars { values: Rc<[i64]>, most: Rgba, rest: Rgba },
    /// A grid of squares, `size` in each direction, of which these are black. For QR codes.
    Squares { size: usize, dark: Rc<[bool]> },
    /// Material's switch, which the control around it toggles.
    Switch { on: bool },
    Lazy(Lazy<M>),
    Widget(SharedWidget<M>),
}

pub struct View<M> {
    pub key: Option<u64>,
    pub layout: Layout,
    pub look: Look,
    pub kind: Kind<M>,
    pub on_click: Option<M>,
    /// False for a control that is there but can't be used now.
    pub enabled: bool,
    pub role: Role,
    pub name: Option<Rc<str>>,
    pub selected: bool,
    /// Pressing here, where nothing else takes it, moves the window.
    pub moves_window: bool,
    /// Keeps the keyboard to itself while it is there.
    pub modal: bool,
    pub more: Option<Box<More<M>>>,
    pub children: Vec<View<M>>,
}

impl<M> View<M> {
    pub fn new(kind: Kind<M>) -> Self {
        Self {
            key: None,
            layout: Layout::default(),
            look: Look::default(),
            kind,
            on_click: None,
            enabled: true,
            role: Role::None,
            name: None,
            selected: false,
            moves_window: false,
            modal: false,
            more: None,
            children: Vec::new(),
        }
    }

    pub fn width(mut self, dp: f32) -> Self {
        self.layout.width = Length::Dp(dp);
        self
    }
    pub fn height(mut self, dp: f32) -> Self {
        self.layout.height = Length::Dp(dp);
        self
    }
    pub fn size(self, width: f32, height: f32) -> Self {
        self.width(width).height(height)
    }
    pub fn fill_width(mut self) -> Self {
        self.layout.width = Length::Fill;
        self
    }
    pub fn fill_height(mut self) -> Self {
        self.layout.height = Length::Fill;
        self
    }
    pub fn fill(self) -> Self {
        self.fill_width().fill_height()
    }
    pub fn min_height(mut self, dp: f32) -> Self {
        self.layout.min_height = dp;
        self
    }
    pub fn max_width(mut self, dp: f32) -> Self {
        self.layout.max_width = Some(dp);
        self
    }
    pub fn square(mut self, most: f32) -> Self {
        self.layout.square = Some(most);
        self.fill()
    }
    pub fn shrink(mut self) -> Self {
        self.layout.shrink = true;
        self
    }
    pub fn wrapped(mut self) -> Self {
        self.layout.wrap = true;
        self
    }
    pub fn weight(mut self, weight: f32) -> Self {
        self.layout.weight = weight;
        self
    }
    pub fn padding(self, horizontal: f32, vertical: f32) -> Self {
        self.edges(horizontal, vertical, horizontal, vertical)
    }
    pub fn edges(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.layout.padding = Edges { left, top, right, bottom };
        self
    }
    pub fn gap(mut self, dp: f32) -> Self {
        self.layout.gap = dp;
        self
    }
    /// How children sit along the direction.
    pub fn main(mut self, align: Align) -> Self {
        self.layout.main = align;
        self
    }
    /// How children sit across the direction.
    pub fn cross(mut self, align: Align) -> Self {
        self.layout.cross = align;
        self
    }
    pub fn overlay(mut self, overlay: Overlay) -> Self {
        self.layout.overlay = Some(overlay);
        self
    }
    pub fn glass(mut self, radius: f32, floating: bool) -> Self {
        self.look.glass = Some(Panel { floating });
        self.look.radius = Some(radius);
        self
    }
    pub fn clip(mut self, radius: f32) -> Self {
        self.look.radius = Some(radius);
        self
    }
    /// `RoundedCornerShape(topStart, topEnd)`.
    pub fn top_only(mut self) -> Self {
        self.look.top_only = true;
        self
    }
    pub fn appear(mut self, how: How, enter: Spec, exit: Spec) -> Self {
        self.look.appear = Some(Appear { how, enter, exit, replaces: false });
        self
    }
    /// Fades in over what had its place before, while that fades out. Give it a key of its own.
    pub fn replaces(mut self, enter: Spec, exit: Spec) -> Self {
        self.look.appear = Some(Appear { how: How::Fade, enter, exit, replaces: true });
        self
    }
    pub fn background(mut self, fill: Fill) -> Self {
        self.look.fill = Some(fill);
        self
    }
    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.look.shadow = Some(shadow);
        self
    }
    pub fn elevation(mut self, dp: f32, color: Rgba) -> Self {
        self.look.elevation = Some(Elevation { dp, color });
        self
    }
    pub fn alpha(mut self, alpha: f32) -> Self {
        self.look.alpha = alpha;
        self
    }
    pub fn press_scale(mut self, scale: f32) -> Self {
        self.look.press_scale = scale;
        self
    }
    pub fn ripple(mut self, color: Rgba) -> Self {
        self.look.ripple = Some(color);
        self
    }
    pub fn marquee(mut self) -> Self {
        self.look.marquee = true;
        self
    }
    pub fn page(mut self) -> Self {
        self.look.page = true;
        self
    }
    pub fn on_click(mut self, message: M) -> Self {
        self.on_click = Some(message);
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn role(mut self, role: Role, name: impl Into<Rc<str>>) -> Self {
        self.role = role;
        self.name = Some(name.into());
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub fn modal(mut self) -> Self {
        self.modal = true;
        self
    }
    fn more(&mut self) -> &mut More<M> {
        self.more.get_or_insert_with(|| Box::new(More { on_hold: None, on_delete: None, on_swipe: None, handle: None, announced: false }))
    }
    pub fn announced(mut self) -> Self {
        self.more().announced = true;
        self
    }
    pub fn on_hold(mut self, message: M) -> Self {
        self.more().on_hold = Some(message);
        self
    }
    pub fn on_delete(mut self, message: M) -> Self {
        self.more().on_delete = Some(message);
        self
    }
    pub fn on_swipe(mut self, message: M) -> Self {
        self.more().on_swipe = Some(message);
        self
    }
    pub fn handle(mut self, rows: std::ops::Range<usize>, on_move: impl Fn(usize, usize) -> M + 'static, on_drop: M) -> Self {
        self.more().handle = Some(Handle { rows, on_move: Rc::new(on_move), on_drop });
        self
    }
    pub fn moves_window(mut self) -> Self {
        self.moves_window = true;
        self
    }
    /// Tells this element from its siblings when their number or order changes.
    pub fn key(mut self, key: u64) -> Self {
        self.key = Some(key);
        self
    }
}

pub fn row<M>(children: Vec<View<M>>) -> View<M> {
    View { children, ..View::new(Kind::Box) }
}

pub fn column<M>(children: Vec<View<M>>) -> View<M> {
    let mut view = row(children);
    view.layout.direction = Direction::Column;
    view
}

/// One line of text.
pub fn text<M>(text: impl Into<Rc<str>>, kind: Type, color: Rgba) -> View<M> {
    lines(text, kind, color, 1)
}

pub fn lines<M>(content: impl Into<Rc<str>>, kind: Type, color: Rgba, max_lines: usize) -> View<M> {
    View::new(Kind::Text { text: content.into(), kind, color, max_lines, center: false })
}

/// Text of any length, each line in the middle.
pub fn centered<M>(content: impl Into<Rc<str>>, kind: Type, color: Rgba) -> View<M> {
    // Asked for an unlimited number, Skia would cut the text off after one line.
    View::new(Kind::Text { text: content.into(), kind, color, max_lines: 1_000, center: true })
}

pub fn strip<M>(children: Vec<View<M>>) -> View<M> {
    View { children, ..View::new(Kind::Strip { bar: true }) }.fill_width()
}

/// `Modifier.horizontalScroll`.
pub fn sideways<M>(children: Vec<View<M>>) -> View<M> {
    View { children, ..View::new(Kind::Strip { bar: false }) }.fill_width()
}

pub fn spinner<M>(color: Rgba) -> View<M> {
    View::new(Kind::Spinner { color }).size(40.0, 40.0)
}

pub fn icon<M>(icon: Icon, size: f32, tint: Rgba) -> View<M> {
    View::new(Kind::Icon { icon, size, tint }).size(size, size)
}

pub fn widget<M>(widget: SharedWidget<M>) -> View<M> {
    View::new(Kind::Widget(widget))
}

pub fn artwork<M>(url: Option<Rc<str>>, radius: f32, icon_size: f32) -> View<M> {
    View::new(Kind::Artwork { url, icon_size }).clip(radius)
}
