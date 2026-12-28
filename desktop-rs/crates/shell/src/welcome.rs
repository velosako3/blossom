// SPDX-License-Identifier: AGPL-3.0-or-later
//! `OnboardingFlow`: what the first start shows over everything, and the chip for a new version.

use std::rc::Rc;

use blossom_ui::components::{button, chip};
use blossom_ui::icons;
use blossom_ui::motion::{Easing, Spec};
use blossom_ui::text::{BODY_LARGE, BODY_MEDIUM, HEADLINE_MEDIUM, LABEL_LARGE, TITLE_MEDIUM};
use blossom_ui::color::Rgba;
use blossom_ui::theme::{Colors, RADIUS_LARGE};
use blossom_ui::view::{Align, Fill, How, Overlay, Role, View, column, icon, lines, row, text};

use crate::model::{Destination, Message, Setting, ThemeMode};
use crate::screens::fill;
use crate::settings::touched;
use crate::strings::{app, settings as s};

pub const STEPS: u32 = 3;

pub fn welcome(step: u32, theme: ThemeMode, colors: &Colors) -> View<Message> {
    let title = |words| lines(words, HEADLINE_MEDIUM, colors.on_surface, 4);
    let quiet = |words| lines(words, BODY_MEDIUM, colors.on_surface_variant, 10);
    let inside = match step {
        0 => vec![title(s::ONB_WELCOME_TITLE), lines(s::ONB_WELCOME_BODY, BODY_LARGE, colors.on_surface, 10)],
        1 => {
            let choice = |(mode, label)| chip(label, None, theme == mode, colors, Message::Set(Setting::Theme(mode)));
            let themes = [(ThemeMode::System, s::SETTINGS_THEME_SYSTEM), (ThemeMode::Light, s::SETTINGS_THEME_LIGHT), (ThemeMode::Dark, s::SETTINGS_THEME_DARK)];
            vec![title(s::ONB_THEME_TITLE), quiet(s::ONB_THEME_BODY), row(themes.map(choice).into()).gap(8.0)]
        }
        _ => {
            let extra = |words: &'static str, to| {
                let children = vec![lines(words, TITLE_MEDIUM, colors.on_surface, 4).weight(1.0), icon(icons::KEYBOARD_ARROW_RIGHT, 24.0, colors.on_surface_variant)];
                let view = row(children).fill_width().padding(0.0, 10.0).cross(Align::Center).background(touched(colors));
                view.on_click(Message::Welcomed(Some(to))).role(Role::Button, Rc::from(words))
            };
            let extras = [(s::ONB_LOCAL, Destination::LocalFiles), (s::ONB_SYNC, Destination::Sync), (s::ONB_IMPORT, Destination::Import)];
            [title(s::ONB_EXTRAS_TITLE), quiet(s::ONB_EXTRAS_BODY)].into_iter().chain(extras.map(|(words, to)| extra(words, to))).collect()
        }
    };
    // `AnimatedContent`'s own way in: the old step goes first.
    let comes = if step == 0 { Spec::Snap } else { Spec::Late { wait: 90, ms: 220, easing: Easing::FAST_OUT_SLOW_IN } };
    let inside = column(inside).fill_width().gap(16.0).appear(How::Fade, comes, Spec::Tween { ms: 90, easing: Easing::FAST_OUT_SLOW_IN }).key(u64::from(step));
    let last = step + 1 == STEPS;
    let mut buttons = Vec::new();
    buttons.extend((!last).then(|| button(s::ONB_SKIP, None, false, true, colors, Message::Welcomed(None))));
    let (words, on) = match step {
        0 => (s::ONB_START, Message::WelcomeNext),
        1 => (s::ONB_NEXT, Message::WelcomeNext),
        _ => (s::ONB_DONE, Message::Welcomed(None)),
    };
    buttons.push(button(words, None, true, true, colors, on));
    let children = vec![
        text(fill(s::ONB_STEP, &[&(step + 1), &STEPS]), LABEL_LARGE, colors.on_surface_variant),
        inside,
        row(buttons).fill_width().gap(8.0).main(Align::End),
    ];
    let card = column(children).weight(1.0).max_width(520.0).padding(28.0, 28.0).gap(20.0).glass(RADIUS_LARGE, false);
    let everywhere = Overlay { left: Some(0.0), top: Some(0.0), right: Some(0.0), bottom: Some(0.0) };
    // Clicks beside the card don't reach the app underneath.
    row(vec![card]).main(Align::Center).cross(Align::Center).padding(16.0, 16.0).background(Fill::solid(Rgba::BLACK.with_alpha(0.55))).on_click(Message::Nothing).overlay(everywhere).modal()
}

/// `UpdateChip`, in the corner at the top. `progress` is how much of the new version is downloaded.
pub fn update(version: &str, progress: Option<f32>, colors: &Colors) -> View<Message> {
    let label = match progress {
        Some(progress) => fill(app::UPDATE_DOWNLOADING, &[&((progress * 100.0) as u32)]).replace("%%", "%"),
        None => fill(app::UPDATE_CHIP, &[&version]),
    };
    row(vec![chip(label, Some(icons::SYSTEM_UPDATE), true, colors, Message::Update)]).overlay(Overlay { left: None, top: Some(8.0), right: Some(16.0), bottom: None })
}
