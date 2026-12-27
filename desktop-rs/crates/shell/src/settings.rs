// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SettingsScreen`. Only settings that do something here are shown; the others come with what they set.

use std::rc::Rc;

use blossom_ui::color::Rgba;
use blossom_ui::components::{chip, switch};
use blossom_ui::icons;
use blossom_ui::text::{BODY_MEDIUM, HEADLINE_LARGE, TITLE_MEDIUM};
use blossom_ui::theme::{Colors, RADIUS_LARGE};
use blossom_ui::view::{Align, Fill, Role, View, column, icon, lines, row, text};

use crate::model::{GlassPreference, Message, Setting, Settings, ThemeMode};
use crate::screens::{fill, list};
use crate::strings::settings as s;

const SOURCE_URL: &str = "https://github.com/velosako3/blossom";
const GAP: f32 = 20.0;

pub fn settings(state: &Settings, version: u64, colors: &Colors) -> View<Message> {
    let (state, colors) = (*state, *colors);
    list(version, GAP, 4, move |i| {
        let part = match i {
            0 => text(s::SETTINGS_TITLE, HEADLINE_LARGE, colors.on_surface),
            1 => section(s::SETTINGS_APPEARANCE, appearance(&state, &colors), &colors),
            2 => section(s::SETTINGS_PLAYBACK, vec![switch_row(s::SETTINGS_AUTOPLAY, s::SETTINGS_AUTOPLAY_HINT, state.autoplay, Setting::Autoplay, &colors)], &colors),
            _ => section(s::SETTINGS_ABOUT, about(&colors), &colors),
        };
        row(vec![part.weight(1.0).max_width(720.0)]).fill_width().edges(16.0, if i == 0 { 16.0 } else { 0.0 }, 16.0, 0.0)
    })
}

fn appearance(state: &Settings, colors: &Colors) -> Vec<View<Message>> {
    let theme = |mode, label| chip(label, None, state.theme == mode, colors, Message::Set(Setting::Theme(mode)));
    let glass = |quality, label| chip(label, None, state.glass == quality, colors, Message::Set(Setting::Glass(quality)));
    let themes = vec![theme(ThemeMode::System, s::SETTINGS_THEME_SYSTEM), theme(ThemeMode::Light, s::SETTINGS_THEME_LIGHT), theme(ThemeMode::Dark, s::SETTINGS_THEME_DARK)];
    let qualities = vec![
        glass(GlassPreference::Auto, s::SETTINGS_GLASS_AUTO),
        glass(GlassPreference::Full, s::SETTINGS_GLASS_FULL),
        glass(GlassPreference::Reduced, s::SETTINGS_GLASS_REDUCED),
        glass(GlassPreference::Off, s::SETTINGS_GLASS_OFF),
    ];
    vec![
        column(vec![title(s::SETTINGS_THEME, colors), row(themes).gap(8.0)]).padding(20.0, 20.0).gap(8.0),
        column(vec![title(s::SETTINGS_GLASS, colors), words(s::SETTINGS_GLASS_HINT, colors), row(qualities).gap(8.0)]).padding(20.0, 8.0).gap(8.0),
        switch_row(s::SETTINGS_REDUCE_MOTION, s::SETTINGS_REDUCE_MOTION_HINT, state.reduce_motion, Setting::ReduceMotion, colors),
        switch_row(s::SETTINGS_SYSTEM_TITLE_BAR, s::SETTINGS_SYSTEM_TITLE_BAR_HINT, state.system_title_bar, Setting::SystemTitleBar, colors),
    ]
}

fn about(colors: &Colors) -> Vec<View<Message>> {
    let version = text(fill(s::SETTINGS_VERSION, &[&env!("CARGO_PKG_VERSION")]), TITLE_MEDIUM, colors.on_surface);
    vec![
        column(vec![version, words(s::SETTINGS_LICENSE, colors), words(s::SETTINGS_CREDITS, colors)]).padding(20.0, 20.0).gap(4.0),
        link_row(s::SETTINGS_SOURCE, Message::OpenUrl(SOURCE_URL), colors),
    ]
}

fn title(words: &'static str, colors: &Colors) -> View<Message> {
    text(words, TITLE_MEDIUM, colors.on_surface)
}

fn words(words: &'static str, colors: &Colors) -> View<Message> {
    lines(words, BODY_MEDIUM, colors.on_surface_variant, 1_000)
}

fn section(name: &'static str, rows: Vec<View<Message>>, colors: &Colors) -> View<Message> {
    let name = row(vec![text(name, TITLE_MEDIUM, colors.on_surface_variant)]).edges(4.0, 0.0, 0.0, 0.0);
    column(vec![name, column(rows).fill_width().padding(0.0, 4.0).glass(RADIUS_LARGE, false)]).gap(8.0)
}

/// The colours a row takes under the pointer: Material's state layers, without the ripple that grows from the click.
fn touched(colors: &Colors) -> Fill {
    let layer = |alpha| colors.on_surface.with_alpha(alpha);
    Fill { rest: Rgba::TRANSPARENT, hover: layer(0.08), focus: layer(0.1), press: layer(0.1), animated: false }
}

/// A switch with its label; all of the row toggles it.
fn switch_row(name: &'static str, hint: &'static str, on: bool, setting: fn(bool) -> Setting, colors: &Colors) -> View<Message> {
    let labels = column(vec![title(name, colors), words(hint, colors)]).weight(1.0).edges(0.0, 0.0, 12.0, 0.0);
    let view = row(vec![labels, switch(on)]).fill_width().padding(20.0, 12.0).cross(Align::Center);
    view.background(touched(colors)).on_click(Message::Set(setting(!on))).role(Role::Switch, name).selected(on)
}

fn link_row(name: &'static str, message: Message, colors: &Colors) -> View<Message> {
    let children = vec![title(name, colors).weight(1.0), icon(icons::KEYBOARD_ARROW_RIGHT, 24.0, colors.on_surface_variant)];
    row(children).fill_width().padding(20.0, 14.0).cross(Align::Center).background(touched(colors)).on_click(message).role(Role::Button, Rc::from(name))
}
