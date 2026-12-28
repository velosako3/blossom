// SPDX-License-Identifier: AGPL-3.0-or-later
//! blossom's controls, as `core/designsystem/components` defines them.

use std::rc::Rc;

use crate::color::Rgba;
use crate::icons::Icon;
use crate::text::{BODY_LARGE, BODY_MEDIUM, BODY_SMALL, LABEL_LARGE, LABEL_MEDIUM, TITLE_LARGE, TITLE_SMALL};
use crate::motion::Spec;
use crate::painter::{SWITCH, secondary_container};
use crate::theme::{Colors, RADIUS_FULL, RADIUS_LARGE, RADIUS_SMALL};
use crate::view::{Align, Fill, How, Input, Kind, Overlay, Role, Shadow, Slider, View, artwork, column, icon, lines, row, text};

/// `GlassIconButton`.
pub struct IconButton<M> {
    pub icon: Icon,
    pub name: Rc<str>,
    pub on_click: M,
    pub size: f32,
    pub icon_size: f32,
    pub glass: bool,
    pub tint: Rgba,
    pub enabled: bool,
}

impl<M> IconButton<M> {
    pub fn new(icon: Icon, name: impl Into<Rc<str>>, tint: Rgba, on_click: M) -> Self {
        Self { icon, name: name.into(), on_click, size: 44.0, icon_size: 22.0, glass: true, tint, enabled: true }
    }
    pub fn size(self, size: f32, icon_size: f32) -> Self {
        Self { size, icon_size, ..self }
    }
    /// Just the icon, for a button that already sits on glass.
    pub fn bare(self) -> Self {
        Self { glass: false, ..self }
    }
    pub fn view(self) -> View<M> {
        let view = row(vec![icon(self.icon, self.icon_size, self.tint)]).size(self.size, self.size).main(Align::Center).cross(Align::Center);
        let view = view.press_scale(0.9).alpha(if self.enabled { 1.0 } else { 0.4 });
        let view = view.on_click(self.on_click).enabled(self.enabled).role(Role::Button, self.name);
        if self.glass { view.glass(RADIUS_FULL, false) } else { view }
    }
}

/// `GlassButton` with a text and perhaps an icon before it. `prominent` fills it with the accent, for the one main
/// action on a screen.
pub fn button<M>(label: impl Into<Rc<str>>, leading: Option<Icon>, prominent: bool, enabled: bool, colors: &Colors, on_click: M) -> View<M> {
    let label = label.into();
    let color = if prominent { colors.on_accent } else { colors.on_surface };
    let mut children: Vec<_> = leading.map(|glyph| icon(glyph, 24.0, color)).into_iter().collect();
    children.push(text(label.clone(), LABEL_LARGE, color));
    let view = row(children).min_height(44.0).padding(20.0, 12.0).gap(8.0).main(Align::Center).cross(Align::Center);
    let view = view.press_scale(0.95).alpha(if enabled { 1.0 } else { 0.45 }).on_click(on_click).enabled(enabled).role(Role::Button, label);
    if prominent {
        view.clip(RADIUS_FULL).background(Fill::solid(colors.accent)).shadow(Shadow { radius: 18.0, down: 6.0, color: colors.accent.with_alpha(0.35) })
    } else {
        view.glass(RADIUS_FULL, false)
    }
}

/// `GlassChip`.
pub fn chip<M>(label: impl Into<Rc<str>>, leading: Option<Icon>, selected: bool, colors: &Colors, on_click: M) -> View<M> {
    let label = label.into();
    let color = if selected { colors.on_accent } else { colors.on_surface };
    let mut children: Vec<_> = leading.map(|glyph| icon(glyph, 16.0, color)).into_iter().collect();
    children.push(text(label.clone(), LABEL_LARGE, color));
    let view = row(children).min_height(36.0).padding(14.0, 8.0).gap(6.0).cross(Align::Center);
    let view = view.press_scale(0.95).on_click(on_click).role(Role::Tab, label).selected(selected);
    if selected { view.clip(RADIUS_FULL).background(Fill::solid(colors.accent)) } else { view.glass(RADIUS_FULL, false) }
}

/// White over dark, black over light.
fn wash(colors: &Colors, dark: f32, light: f32) -> Rgba {
    if colors.is_dark { Rgba::WHITE.with_alpha(dark) } else { Rgba::BLACK.with_alpha(light) }
}

/// `GlassSidebarItem`.
pub fn sidebar_item<M>(label: impl Into<Rc<str>>, glyph: Option<Icon>, selected: bool, colors: &Colors, on_click: M) -> View<M> {
    let tint = if selected { colors.accent } else { colors.on_surface };
    sidebar_entry(label, glyph.map(|glyph| icon(glyph, 20.0, tint)), selected, colors, on_click)
}

/// The same with anything before the text.
pub fn sidebar_entry<M>(label: impl Into<Rc<str>>, leading: Option<View<M>>, selected: bool, colors: &Colors, on_click: M) -> View<M> {
    let label = label.into();
    let tint = if selected { colors.accent } else { colors.on_surface };
    let mut children: Vec<_> = leading.into_iter().collect();
    children.push(text(label.clone(), LABEL_LARGE, tint));
    let chosen = wash(colors, 0.16, 0.08);
    let hover = if selected { chosen } else { wash(colors, 0.07, 0.04) };
    let rest = if selected { chosen } else { Rgba::TRANSPARENT };
    row(children)
        .fill_width()
        .min_height(40.0)
        .padding(12.0, 8.0)
        .gap(12.0)
        .cross(Align::Center)
        .clip(RADIUS_SMALL)
        .background(Fill { rest, hover, focus: rest, press: hover, animated: true })
        .on_click(on_click)
        .role(Role::Tab, label)
        .selected(selected)
}

/// `GlassSlider`, 32 dp high.
pub fn slider<M>(name: impl Into<Rc<str>>, value: f32, on_change: impl Fn(f32) -> M + 'static, on_done: Option<M>) -> View<M> {
    View::new(Kind::Slider(Slider { value: value.clamp(0.0, 1.0), on_change: Rc::new(on_change), on_done, material: None })).fill_width().height(32.0).role(Role::Slider, name)
}

/// Material's `Slider` with `steps` stops between its ends, 48 dp high.
pub fn material_slider<M>(name: impl Into<Rc<str>>, value: f32, steps: u32, on_change: impl Fn(f32) -> M + 'static) -> View<M> {
    let slider = Slider { value: value.clamp(0.0, 1.0), on_change: Rc::new(on_change), on_done: None, material: Some(steps) };
    View::new(Kind::Slider(slider)).fill_width().height(48.0).role(Role::Slider, name)
}

/// Material's `Switch` in blossom's colours, for a row that toggles it.
pub fn switch<M>(on: bool) -> View<M> {
    View::new(Kind::Switch { on }).size(SWITCH.0, SWITCH.1)
}

/// Material's `LinearProgressIndicator`: two pills with a gap, and a dot at the end.
pub fn progress<M>(share: f32, colors: &Colors) -> View<M> {
    let pill = |color| row(vec![]).height(4.0).clip(RADIUS_FULL).background(Fill::solid(color));
    let across = |left, right| Overlay { left: Some(left), right: Some(right), top: Some(0.0), bottom: Some(0.0) };
    let mut children = Vec::new();
    if share > 0.0 {
        children.push(row(vec![pill(colors.accent).overlay(across(0.0, if share < 1.0 { -2.0 } else { 0.0 }))]).height(4.0).weight(share));
    }
    if share < 1.0 {
        let dot = pill(colors.accent).width(4.0).overlay(Overlay { left: None, ..across(0.0, 0.0) });
        children.push(row(vec![pill(secondary_container(colors)).overlay(across(if share > 0.0 { 6.0 } else { 0.0 }, 0.0)), dot]).height(4.0).weight(1.0 - share));
    }
    row(children).fill_width().height(4.0)
}

/// The same for something that takes an unknown time.
pub fn loading<M>(colors: &Colors) -> View<M> {
    View::new(Kind::Loading { color: colors.accent, track: secondary_container(colors) }).fill_width().height(4.0)
}

/// `MediaCard`: a square cover with up to three lines of text below, `width` dp wide.
pub fn media_card<M>(title: Rc<str>, subtitle: Option<Rc<str>>, cover: Option<Rc<str>>, circle: bool, width: f32, colors: &Colors, on_click: M) -> View<M> {
    let mut children = vec![
        artwork(cover, if circle { RADIUS_FULL } else { 14.0 }, 24.0).size(width, width),
        column(vec![lines(title.clone(), TITLE_SMALL, colors.on_surface, 2)]).edges(0.0, 8.0, 0.0, 0.0).fill_width(),
    ];
    children.extend(subtitle.map(|subtitle| text(subtitle, BODY_SMALL, colors.on_surface_variant)));
    column(children).width(width).press_scale(0.95).on_click(on_click).role(Role::Button, title)
}

/// `GlassListItem`: something before two lines of text, and something after them.
pub fn list_item<M>(title: Rc<str>, subtitle: Option<Rc<str>>, leading: Option<View<M>>, trailing: Vec<View<M>>, colors: &Colors, on_click: M) -> View<M> {
    list_entry(title, subtitle, leading, trailing, false, colors).on_click(on_click)
}

/// The same without anything to click. `dimmed` is for what can't be used now.
pub fn list_entry<M>(title: Rc<str>, subtitle: Option<Rc<str>>, leading: Option<View<M>>, trailing: Vec<View<M>>, dimmed: bool, colors: &Colors) -> View<M> {
    let mut words = vec![text(title.clone(), BODY_LARGE, colors.on_surface)];
    words.extend(subtitle.map(|subtitle| text(subtitle, BODY_MEDIUM, colors.on_surface_variant)));
    let touched = wash(colors, 0.08, 0.08);
    let mut children: Vec<View<M>> = leading.into_iter().collect();
    children.push(column(words).weight(1.0));
    if !trailing.is_empty() {
        children.push(row(trailing).cross(Align::Center));
    }
    let inside = row(children).weight(1.0).min_height(56.0).padding(12.0, 8.0).gap(12.0).cross(Align::Center);
    row(vec![inside.alpha(if dimmed { 0.45 } else { 1.0 })])
        .fill_width()
        .clip(RADIUS_SMALL)
        .background(Fill { rest: Rgba::TRANSPARENT, hover: touched, focus: touched, press: wash(colors, 0.14, 0.14), animated: false })
        .role(Role::Button, title)
}

/// `MediaRow`: a list item with a 48 dp cover, a time and more controls at the end.
pub fn media_row<M>(title: Rc<str>, subtitle: Option<Rc<str>>, cover: Option<Rc<str>>, time: Option<Rc<str>>, trailing: Vec<View<M>>, colors: &Colors, on_click: M) -> View<M> {
    let mut end: Vec<View<M>> = time.map(|time| text(time, LABEL_MEDIUM, colors.on_surface_variant)).into_iter().collect();
    end.extend(trailing);
    list_item(title, subtitle, Some(artwork(cover, 8.0, 24.0).size(48.0, 48.0)), end, colors, on_click)
}

/// The same for a person, whose picture is round.
pub fn artist_row<M>(name: Rc<str>, cover: Option<Rc<str>>, colors: &Colors, on_click: M) -> View<M> {
    list_item(name, None, Some(artwork(cover, RADIUS_FULL, 24.0).size(48.0, 48.0)), Vec::new(), colors, on_click)
}

/// `GlassTextField` with an icon before the text and perhaps a button after it.
pub fn text_field<M>(value: Rc<str>, placeholder: Rc<str>, leading: Icon, trailing: Option<View<M>>, colors: &Colors, on_change: impl Fn(String) -> M + 'static, on_submit: Option<M>) -> View<M> {
    field(input(value, placeholder, colors, on_change, on_submit), Some(leading), trailing, colors)
}

/// Text to type in, without anything around it.
pub fn input<M>(value: Rc<str>, placeholder: Rc<str>, colors: &Colors, on_change: impl Fn(String) -> M + 'static, on_submit: Option<M>) -> Input<M> {
    Input {
        value,
        placeholder,
        kind: BODY_LARGE,
        color: colors.on_surface,
        quiet: colors.on_surface_variant,
        accent: colors.accent,
        on_change: Rc::new(on_change),
        on_submit,
        on_blur: None,
        focus: false,
        center: false,
        wrap: false,
        secret: false,
    }
}

/// `GlassTextField` around an input.
pub fn field<M>(input: Input<M>, leading: Option<Icon>, trailing: Option<View<M>>, colors: &Colors) -> View<M> {
    let name = input.placeholder.clone();
    let mut children: Vec<_> = leading.map(|glyph| icon(glyph, 20.0, colors.on_surface_variant)).into_iter().collect();
    children.push(View::new(Kind::Input(input)).weight(1.0).role(Role::Text, name));
    children.extend(trailing);
    row(children).fill_width().min_height(48.0).padding(16.0, 0.0).gap(10.0).cross(Align::Center).glass(RADIUS_FULL, false)
}

/// `PlaylistArtwork`: a mosaic of four covers, or the first one if there are fewer.
pub fn mosaic<M>(covers: &[Rc<str>], size: f32) -> View<M> {
    let radius = if size > 100.0 { 20.0 } else { 8.0 };
    let [a, b, c, d, ..] = covers else { return artwork(covers.first().cloned(), radius, size / 3.0).size(size, size) };
    let pair = |x: &Rc<str>, y: &Rc<str>| row([x, y].map(|url| artwork(Some(url.clone()), 0.0, 0.0).weight(1.0).fill_height()).into()).fill_width().weight(1.0);
    column(vec![pair(a, b), pair(c, d)]).size(size, size).clip(radius)
}

/// What is behind something modal, with a click there to leave it.
fn scrim<M>(alpha: f32, on_leave: M) -> View<M> {
    row(vec![]).overlay(EVERYWHERE).background(Fill::solid(Rgba::BLACK.with_alpha(alpha))).on_click(on_leave)
}

const EVERYWHERE: Overlay = Overlay { left: Some(0.0), top: Some(0.0), right: Some(0.0), bottom: Some(0.0) };

/// `GlassSheet`, for the end of a [`column`] that fills the window: it comes up from the bottom. `kind` tells apart
/// sheets that can follow one another.
pub fn sheet<M: Clone>(content: Vec<View<M>>, kind: u64, on_leave: M) -> Vec<View<M>> {
    let fade = Spec::Spring { damping: 1.0, stiffness: 400.0 };
    let grip = row(vec![]).size(36.0, 4.0).clip(2.0).background(Fill::solid(Rgba::WHITE.with_alpha(0.35)));
    let mut children = vec![row(vec![grip]).main(Align::Center).fill_width().edges(0.0, 10.0, 0.0, 6.0)];
    children.extend(content);
    let sheet = column(children).edges(0.0, 0.0, 0.0, 16.0).weight(1.0).max_width(640.0).shrink().glass(RADIUS_LARGE, false).top_only();
    let (enter, exit) = (Spec::Spring { damping: 0.85, stiffness: 380.0 }, Spec::Spring { damping: 1.0, stiffness: 600.0 });
    let place = row(vec![sheet]).main(Align::Center).fill_width().shrink().appear(How::Rise, enter, exit);
    vec![scrim(0.4, on_leave).appear(How::Fade, fade, fade).key(1), column(vec![place.key(kind)]).main(Align::End).overlay(EVERYWHERE).modal().key(2)]
}

/// `GlassDialog`, for the end of a [`column`] that fills the window. The main button comes last.
pub fn dialog<M: Clone>(title: Rc<str>, words: Option<Rc<str>>, content: Option<View<M>>, buttons: Vec<View<M>>, colors: &Colors, on_leave: M) -> Vec<View<M>> {
    let mut children = vec![text(title, TITLE_LARGE, colors.on_surface)];
    children.extend(words.map(|words| lines(words, BODY_MEDIUM, colors.on_surface_variant, 1_000)));
    children.extend(content);
    children.push(row(buttons).fill_width().gap(8.0).main(Align::End).edges(0.0, 8.0, 0.0, 0.0));
    let panel = column(children).weight(1.0).max_width(420.0).padding(24.0, 24.0).gap(12.0).glass(RADIUS_LARGE, false);
    let place = row(vec![panel]).main(Align::Center).cross(Align::Center).padding(24.0, 24.0).overlay(EVERYWHERE);
    vec![scrim(0.45, on_leave).key(3), place.modal().key(4)]
}

/// "3:45" or "1:02:03".
pub fn duration(ms: i64) -> String {
    let total = (ms / 1000).max(0);
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}
