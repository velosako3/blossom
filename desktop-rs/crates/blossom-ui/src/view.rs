// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a screen looks like at one moment: a tree of plain values, rebuilt whenever the state behind it changes.
//! Lengths are dp. [`crate::tree::Tree`] lays it out, draws it, and keeps what has to outlive a rebuild.

use std::rc::Rc;

use crate::color::Rgba;
use crate::icons::Icon;
use crate::text::Type;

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

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub glass: Option<Panel>,
    /// Corner radius of the glass, or of the clip when there is no glass.
    pub radius: Option<f32>,
    pub fill: Option<Fill>,
    pub shadow: Option<Shadow>,
    pub alpha: f32,
    /// Size while pressed.
    pub press_scale: f32,
    /// What floating glass bends: `Modifier.glassPageSource()`.
    pub page: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { glass: None, radius: None, fill: None, shadow: None, alpha: 1.0, press_scale: 1.0, page: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    None,
    Button,
    Tab,
    Slider,
    Text,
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
}

pub enum Kind<M> {
    Box,
    /// `center` is for texts of several lines; a single one is as wide as its letters and is placed by its parent.
    Text { text: Rc<str>, kind: Type, color: Rgba, max_lines: usize, center: bool },
    Input(Input<M>),
    /// A row that scrolls sideways, with a scrollbar below when it is longer than the view. The children are equally
    /// wide.
    Strip,
    /// `CircularProgressIndicator`, turning.
    Spinner { color: Rgba },
    Icon { icon: Icon, size: f32, tint: Rgba },
    Artwork { url: Option<Rc<str>>, icon_size: f32 },
    Slider(Slider<M>),
    Lazy(Lazy<M>),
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
    pub fn background(mut self, fill: Fill) -> Self {
        self.look.fill = Some(fill);
        self
    }
    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.look.shadow = Some(shadow);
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
    View { children, ..View::new(Kind::Strip) }.fill_width()
}

pub fn spinner<M>(color: Rgba) -> View<M> {
    View::new(Kind::Spinner { color }).size(40.0, 40.0)
}

pub fn icon<M>(icon: Icon, size: f32, tint: Rgba) -> View<M> {
    View::new(Kind::Icon { icon, size, tint }).size(size, size)
}

pub fn artwork<M>(url: Option<Rc<str>>, radius: f32, icon_size: f32) -> View<M> {
    View::new(Kind::Artwork { url, icon_size }).clip(radius)
}
