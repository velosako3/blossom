// SPDX-License-Identifier: AGPL-3.0-or-later
//! blossom's controls, as `core/designsystem/components` defines them.

use std::rc::Rc;

use crate::color::Rgba;
use crate::icons::Icon;
use crate::text::{BODY_LARGE, BODY_MEDIUM, BODY_SMALL, LABEL_LARGE, LABEL_MEDIUM, TITLE_SMALL};
use crate::theme::{Colors, RADIUS_FULL, RADIUS_SMALL};
use crate::view::{Align, Fill, Input, Kind, Role, Shadow, Slider, View, artwork, column, icon, lines, row, text};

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
    let mut children: Vec<_> = leading.map(|glyph| icon(glyph, 20.0, color)).into_iter().collect();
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
    let label = label.into();
    let tint = if selected { colors.accent } else { colors.on_surface };
    let mut children: Vec<_> = glyph.map(|glyph| icon(glyph, 20.0, tint)).into_iter().collect();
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
    View::new(Kind::Slider(Slider { value: value.clamp(0.0, 1.0), on_change: Rc::new(on_change), on_done })).fill_width().height(32.0).role(Role::Slider, name)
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
    let mut words = vec![text(title.clone(), BODY_LARGE, colors.on_surface)];
    words.extend(subtitle.map(|subtitle| text(subtitle, BODY_MEDIUM, colors.on_surface_variant)));
    let touched = wash(colors, 0.08, 0.08);
    let mut children: Vec<View<M>> = leading.into_iter().collect();
    children.extend([column(words).weight(1.0), row(trailing).cross(Align::Center)]);
    row(children)
        .fill_width()
        .min_height(56.0)
        .padding(12.0, 8.0)
        .gap(12.0)
        .cross(Align::Center)
        .clip(RADIUS_SMALL)
        .background(Fill { rest: Rgba::TRANSPARENT, hover: touched, focus: touched, press: wash(colors, 0.14, 0.14), animated: false })
        .on_click(on_click)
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
    let input = Input {
        value,
        placeholder: placeholder.clone(),
        kind: BODY_LARGE,
        color: colors.on_surface,
        quiet: colors.on_surface_variant,
        accent: colors.accent,
        on_change: Rc::new(on_change),
        on_submit,
    };
    let mut children = vec![icon(leading, 20.0, colors.on_surface_variant), View::new(Kind::Input(input)).weight(1.0).role(Role::Text, placeholder)];
    children.extend(trailing);
    row(children).fill_width().min_height(48.0).padding(16.0, 0.0).gap(10.0).cross(Align::Center).glass(RADIUS_FULL, false)
}

/// "3:45" or "1:02:03".
pub fn duration(ms: i64) -> String {
    let total = (ms / 1000).max(0);
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}
