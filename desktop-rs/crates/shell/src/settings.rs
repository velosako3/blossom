// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SettingsScreen` and the pages it leads to: storage, equalizer, signing in, licences.

use std::rc::Rc;

use blossom_offline as offline;
use blossom_player::{BANDS, EqSettings, LIMIT, Preset};
use blossom_sources::AudioQuality;
use blossom_ui::color::Rgba;
use blossom_ui::components::{button, chip, field, input, material_slider, progress, switch};
use blossom_ui::icons;
use blossom_ui::text::{BODY_MEDIUM, BODY_SMALL, HEADLINE_LARGE, LABEL_LARGE, TITLE_MEDIUM};
use blossom_ui::theme::{Colors, RADIUS_LARGE};
use blossom_ui::view::{Align, Fill, Input, Role, View, column, icon, lines, row, text};

use crate::model::{Account, Accounts, Destination, GlassPreference, Message, Setting, Settings, Sheet, SignIn, ThemeMode};
use crate::screens::{fill, list, top_bar};
use crate::strings::{app, settings as s};

const SOURCE_URL: &str = "https://github.com/velosako3/blossom";
const GAP: f32 = 20.0;

pub fn settings(state: &Settings, version: u64, colors: &Colors) -> View<Message> {
    let (state, colors) = (state.clone(), *colors);
    let rows = list(version, GAP, 10, move |i| {
        let part = match i {
            0 => text(s::SETTINGS_TITLE, HEADLINE_LARGE, colors.on_surface),
            1 => section(s::SETTINGS_APPEARANCE, appearance(&state, &colors), &colors),
            2 => section(s::SETTINGS_PLAYBACK, playback(&state, &colors), &colors),
            3 => {
                let all = switch_row(s::SETTINGS_UNRELEASED_ALL, s::SETTINGS_UNRELEASED_ALL_HINT, state.all_unreleased, Setting::AllUnreleased, &colors);
                section(s::SETTINGS_UNRELEASED, vec![all], &colors)
            }
            4 => {
                let about = row(vec![words(s::SETTINGS_LYRICS_HINT, &colors).weight(1.0)]).fill_width().edges(20.0, 16.0, 20.0, 4.0);
                section(s::SETTINGS_LYRICS, vec![about, link(s::SETTINGS_CLEAR_LYRICS, false, Message::ForgetLyrics, &colors)], &colors)
            }
            5 => {
                let links = [(s::SETTINGS_STORAGE, Destination::Storage), (s::SETTINGS_LOCAL_FILES, Destination::LocalFiles), (s::SETTINGS_SYNC, Destination::Sync)];
                section(s::SETTINGS_LIBRARY_SECTION, links.map(|(name, to)| link_row(name, Message::Open(to), &colors)).into(), &colors)
            }
            6 => section(s::SETTINGS_IMPORT, importing(&state, &colors), &colors),
            7 => section(s::SETTINGS_ACCOUNTS, accounts(&state.accounts, &colors), &colors),
            8 => section(s::SETTINGS_INTEGRATIONS, integrations(&state, &colors), &colors),
            _ => section(s::SETTINGS_ABOUT, about(&state, &colors), &colors),
        };
        row(vec![part.weight(1.0).max_width(720.0)]).fill_width().edges(16.0, if i == 0 { 16.0 } else { 0.0 }, 16.0, 0.0)
    });
    column(vec![top_bar("", false, &colors), rows.weight(1.0)]).fill()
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

fn playback(state: &Settings, colors: &Colors) -> Vec<View<Message>> {
    let words = if state.crossfade == 0 { s::SETTINGS_CROSSFADE_OFF.into() } else { fill(s::SETTINGS_CROSSFADE_SECONDS, &[&state.crossfade]) };
    let labels = row(vec![title(s::SETTINGS_CROSSFADE, colors).weight(1.0), text(words, BODY_MEDIUM, colors.on_surface_variant)]).fill_width().cross(Align::Center);
    let slider = material_slider(s::SETTINGS_CROSSFADE, state.crossfade as f32 / 12.0, 11, |to| Message::Set(Setting::Crossfade((to * 12.0).round() as u32)));
    vec![
        column(vec![labels, slider]).fill_width().padding(20.0, 12.0),
        switch_row(s::SETTINGS_AUTOPLAY, s::SETTINGS_AUTOPLAY_HINT, state.autoplay, Setting::Autoplay, colors),
        link_row(s::SETTINGS_EQUALIZER, Message::Open(Destination::Equalizer), colors),
    ]
}

/// "1.2 GB", "340 MB": in thousands, like the storage pages of the systems.
fn bytes(count: i64) -> String {
    match count {
        1_000_000_000.. => {
            let tenths = (count + 50_000_000) / 100_000_000;
            format!("{}.{} GB", tenths / 10, tenths % 10)
        }
        1_000_000.. => format!("{} MB", count / 1_000_000),
        1_000.. => format!("{} KB", count / 1_000),
        _ => format!("{count} B"),
    }
}

/// `StorageScreen`: the space saved music takes, its limit and quality.
pub fn storage(used: i64, state: &offline::Settings, version: u64, colors: &Colors) -> View<Message> {
    let (state, page_colors) = (*state, *colors);
    let rows = list(version, 16.0, 6, move |i| {
        let colors = &page_colors;
        let set = |settings| Message::Set(Setting::Offline(settings));
        let part = match i {
            0 => text(s::STORAGE_TITLE, HEADLINE_LARGE, colors.on_surface),
            1 => {
                let words = match state.limit_bytes {
                    None => fill(s::STORAGE_USED, &[&bytes(used)]),
                    Some(limit) => fill(s::STORAGE_USED_LIMIT, &[&bytes(used), &bytes(limit)]),
                };
                let mut children = vec![text(words, TITLE_MEDIUM, colors.on_surface)];
                children.extend(state.limit_bytes.map(|limit| progress((used as f32 / limit as f32).clamp(0.0, 1.0), colors)));
                column(children).fill_width().padding(20.0, 20.0).gap(12.0).glass(RADIUS_LARGE, false)
            }
            2 => {
                let choice = |limit, label: Rc<str>| chip(label, None, state.limit_bytes == limit, colors, set(offline::Settings { limit_bytes: limit, ..state }));
                let mut choices = vec![choice(None, s::STORAGE_UNLIMITED.into())];
                choices.extend([2, 5, 10, 20, 50].map(|gb| choice(Some(gb * 1_000_000_000), fill(s::STORAGE_GB, &[&gb]).into())));
                labelled(s::STORAGE_LIMIT, row(choices).gap(8.0).wrapped(), colors)
            }
            3 => {
                let choice = |(quality, label): (_, &'static str)| chip(label, None, state.quality == quality, colors, set(offline::Settings { quality, ..state }));
                let all = [(AudioQuality::Low, s::STORAGE_QUALITY_LOW), (AudioQuality::Normal, s::STORAGE_QUALITY_NORMAL), (AudioQuality::High, s::STORAGE_QUALITY_HIGH)];
                labelled(s::STORAGE_QUALITY, row(all.map(choice).into()).gap(8.0), colors)
            }
            4 => {
                let labels = column(vec![title(s::STORAGE_WIFI_ONLY, colors), words(s::STORAGE_WIFI_ONLY_HINT, colors)]).weight(1.0);
                let toggle = row(vec![labels, switch(state.wifi_only)]).fill_width().padding(20.0, 20.0).cross(Align::Center).background(touched(colors));
                let toggle = toggle.on_click(set(offline::Settings { wifi_only: !state.wifi_only, ..state })).role(Role::Switch, s::STORAGE_WIFI_ONLY).selected(state.wifi_only);
                column(vec![toggle]).glass(RADIUS_LARGE, false)
            }
            _ => row(vec![button(s::STORAGE_REMOVE_ALL, Some(icons::DELETE_OUTLINE), false, used > 0, colors, Message::Show(Sheet::RemoveSaved))]),
        };
        row(vec![part.weight(1.0)]).fill_width().edges(16.0, if i == 0 { 16.0 } else { 0.0 }, 16.0, 0.0)
    });
    column(vec![top_bar("", true, colors), rows.weight(1.0)]).fill()
}

/// `Section` of the storage page: a heading and what is chosen under it.
fn labelled(name: &'static str, choices: View<Message>, colors: &Colors) -> View<Message> {
    column(vec![row(vec![title(name, colors)]).edges(4.0, 0.0, 0.0, 0.0), choices]).gap(8.0)
}

/// `EqualizerScreen`: on and off, the presets, a preamp and ten bands.
pub fn equalizer(sound: &EqSettings, version: u64, colors: &Colors) -> View<Message> {
    let (sound, page_colors) = (*sound, *colors);
    let rows = list(version, 16.0, 5, move |i| {
        let colors = &page_colors;
        let set = |sound| Message::Set(Setting::Equalizer(sound));
        let part = match i {
            0 => text(s::EQ_TITLE, HEADLINE_LARGE, colors.on_surface),
            1 => {
                let labels = column(vec![title(s::EQ_ENABLED, colors), words(s::EQ_ENABLED_HINT, colors)]).weight(1.0);
                let toggle = row(vec![labels, switch(sound.enabled)]).fill_width().padding(20.0, 20.0).cross(Align::Center).background(touched(colors));
                let toggle = toggle.on_click(set(EqSettings { enabled: !sound.enabled, ..sound })).role(Role::Switch, s::EQ_ENABLED).selected(sound.enabled);
                column(vec![toggle]).glass(RADIUS_LARGE, false)
            }
            2 => row(vec![title(s::EQ_PRESETS, colors)]).edges(4.0, 0.0, 0.0, 0.0),
            3 => {
                let choice = |(preset, label)| chip(label, None, sound.preset == preset, colors, set(EqSettings { enabled: true, ..sound.choose(preset) }));
                row(Preset::ALL.into_iter().zip(PRESETS).map(choice).collect()).gap(8.0).wrapped()
            }
            _ => {
                let mut rows = vec![band(s::EQ_PREAMP.into(), sound.preamp, sound.enabled, colors, move |db| EqSettings { preamp: db, ..sound })];
                rows.extend(BANDS.into_iter().enumerate().map(|(i, hz)| {
                    let label = if hz >= 1000 { fill(s::EQ_KHZ, &[&(hz / 1000)]) } else { fill(s::EQ_HZ, &[&hz]) };
                    band(label.into(), sound.gains[i], sound.enabled, colors, move |db| sound.set_band(i, db))
                }));
                column(rows).fill_width().padding(20.0, 12.0).glass(RADIUS_LARGE, false)
            }
        };
        row(vec![part.weight(1.0)]).fill_width().edges(16.0, if i == 0 { 16.0 } else { 0.0 }, 16.0, 0.0)
    });
    column(vec![top_bar("", true, colors), rows.weight(1.0)]).fill()
}

/// In the order of [`Preset::ALL`].
const PRESETS: [&str; 10] = [s::EQ_FLAT, s::EQ_BASS_BOOST, s::EQ_TREBLE_BOOST, s::EQ_VOCAL, s::EQ_ROCK, s::EQ_POP, s::EQ_ELECTRONIC, s::EQ_HIP_HOP, s::EQ_ACOUSTIC, s::EQ_CUSTOM];

fn band(label: Rc<str>, db: f32, enabled: bool, colors: &Colors, change: impl Fn(f32) -> EqSettings + 'static) -> View<Message> {
    let to = move |at: f32| Message::Set(Setting::Equalizer(change(half_steps((at * 2.0 - 1.0) * LIMIT))));
    let slider = material_slider(label.clone(), (db / LIMIT + 1.0) / 2.0, 0, to).enabled(enabled);
    let value = lines(fill(s::EQ_DB, &[&decibels(db)]), LABEL_LARGE, colors.on_surface_variant, 2);
    row(vec![
        row(vec![text(label, LABEL_LARGE, colors.on_surface)]).width(64.0),
        row(vec![slider.weight(1.0)]).weight(1.0),
        row(vec![value]).width(60.0).edges(8.0, 0.0, 0.0, 0.0),
    ])
    .fill_width()
    .cross(Align::Center)
}

fn half_steps(db: f32) -> f32 {
    // Kotlin's `roundToInt` takes a half upwards.
    (db * 2.0 + 0.5).floor() / 2.0
}

/// "+6", "0", "−3.5".
fn decibels(db: f32) -> String {
    let db = half_steps(db);
    let sign = if db > 0.0 { "+" } else if db < 0.0 { "−" } else { "" };
    format!("{sign}{}", db.abs())
}

fn importing(state: &Settings, colors: &Colors) -> Vec<View<Message>> {
    let mut rows = vec![link_row(s::SETTINGS_IMPORT_PLAYLISTS, Message::Open(Destination::Import), colors)];
    rows.extend(state.accounts.spotify.then(|| link_row(s::SETTINGS_IMPORT_SPOTIFY_LIKED, Message::ImportLiked, colors)));
    rows.push(switch_row(s::SETTINGS_UNTITLED_AUTOSAVE, s::SETTINGS_UNTITLED_AUTOSAVE_HINT, state.save_untitled, Setting::SaveUntitled, colors));
    rows
}

fn accounts(state: &Accounts, colors: &Colors) -> Vec<View<Message>> {
    let ytm = account_row(s::SETTINGS_YTM, Some(s::SETTINGS_YTM_HINT), state.youtube_music, None, Account::YoutubeMusic, colors);
    vec![ytm, account_row(s::SETTINGS_SPOTIFY, Some(s::SETTINGS_SPOTIFY_HINT), state.spotify, None, Account::Spotify, colors)]
}

fn integrations(state: &Settings, colors: &Colors) -> Vec<View<Message>> {
    let accounts = &state.accounts;
    let mut rows = Vec::new();
    if accounts.last_fm_works {
        let detail = accounts.last_fm.as_ref().map(|user| fill(s::SETTINGS_LASTFM_USER, &[user]));
        rows.push(account_row(s::SETTINGS_LASTFM, None, accounts.last_fm.is_some(), detail, Account::LastFm, colors));
    }
    let detail = accounts.listenbrainz.then(|| s::SETTINGS_LISTENBRAINZ_ON.into());
    rows.push(account_row(s::SETTINGS_LISTENBRAINZ, None, accounts.listenbrainz, detail, Account::ListenBrainz, colors));
    rows.push(switch_row(s::SETTINGS_DISCORD, s::SETTINGS_DISCORD_HINT, state.discord, Setting::Discord, colors));
    rows
}

/// `AccountRow`: an account, whether it is signed in, and a button to change that.
fn account_row(name: &'static str, hint: Option<&'static str>, on: bool, detail: Option<String>, account: Account, colors: &Colors) -> View<Message> {
    let detail = detail.unwrap_or_else(|| if on { s::SETTINGS_SIGNED_IN } else { s::SETTINGS_SIGNED_OUT }.into());
    let mut labels = vec![title(name, colors), lines(detail, BODY_MEDIUM, colors.on_surface_variant, 1_000)];
    labels.extend(hint.map(|hint| lines(hint, BODY_SMALL, colors.on_surface_variant, 1_000)));
    let change = if on {
        button(s::SETTINGS_SIGN_OUT, None, false, true, colors, Message::SignOut(account))
    } else {
        button(s::SETTINGS_SIGN_IN, None, true, true, colors, Message::SignIn(account))
    };
    row(vec![column(labels).weight(1.0).edges(0.0, 0.0, 12.0, 0.0), change]).fill_width().padding(20.0, 12.0).cross(Align::Center)
}

/// `AccountSignInScreen`: a computer has no web page inside the app to sign in on, so it takes a browser's cookie.
pub fn sign_in(page: &SignIn, colors: &Colors) -> View<Message> {
    let [name, hint, label, refused] = if page.account == Account::Spotify {
        [app::SIGNIN_SPOTIFY_TITLE, app::SIGNIN_SPOTIFY_COOKIE_HINT, app::SIGNIN_SPOTIFY_COOKIE_LABEL, app::SIGNIN_SPOTIFY_COOKIE_BAD]
    } else {
        [app::SIGNIN_YTM_TITLE, app::SIGNIN_COOKIE_HINT, app::SIGNIN_COOKIE_LABEL, app::SIGNIN_COOKIE_BAD]
    };
    let typed = Input { secret: true, ..input(page.cookie.clone(), label.into(), colors, Message::Cookie, Some(Message::SaveCookie)) };
    let mut children = vec![lines(name, HEADLINE_LARGE, colors.on_surface, 4), words(hint, colors), field(typed, None, None, colors)];
    children.extend(page.refused.then(|| lines(refused, BODY_MEDIUM, colors.error, 1_000)));
    children.push(row(vec![button(app::SIGNIN_SAVE, None, true, !page.cookie.trim().is_empty(), colors, Message::SaveCookie)]));
    let inside = column(children).weight(1.0).max_width(672.0).padding(16.0, 16.0).gap(16.0);
    column(vec![top_bar("", true, colors), row(vec![inside]).fill_width()]).fill()
}

/// Name, version, licence and address of what blossom is made with; `scripts/licenses.sh` writes it.
const LICENSES: &str = include_str!("../data/licenses.txt");

/// `LicensesScreen`.
pub fn licenses(version: u64, colors: &Colors) -> View<Message> {
    let (all, page_colors) = (LICENSES.lines().collect::<Vec<_>>(), *colors);
    let rows = list(version, 0.0, 1 + all.len(), move |i| {
        let colors = &page_colors;
        let Some(i) = i.checked_sub(1) else { return row(vec![text(app::LICENSES_TITLE, HEADLINE_LARGE, colors.on_surface)]).edges(16.0, 16.0, 16.0, 12.0) };
        let mut parts = all[i].split('\t');
        let [name, version, license, address] = std::array::from_fn(|_| parts.next().unwrap_or_default());
        let mut children = vec![lines(format!("{name} {version}").trim_end(), TITLE_MEDIUM, colors.on_surface, 2)];
        children.extend((!license.is_empty()).then(|| lines(license, BODY_MEDIUM, colors.on_surface_variant, 4)));
        let entry = column(children).weight(1.0).padding(0.0, 10.0);
        let entry = if address.is_empty() { entry } else { entry.background(touched(colors)).on_click(Message::OpenUrl(address)).role(Role::Button, Rc::from(name)) };
        row(vec![entry]).fill_width().padding(16.0, 0.0)
    });
    column(vec![top_bar("", true, colors), rows.weight(1.0)]).fill()
}

fn about(state: &Settings, colors: &Colors) -> Vec<View<Message>> {
    let version = text(fill(s::SETTINGS_VERSION, &[&state.version]), TITLE_MEDIUM, colors.on_surface);
    vec![
        column(vec![version, words(s::SETTINGS_LICENSE, colors), words(s::SETTINGS_CREDITS, colors)]).padding(20.0, 20.0).gap(4.0),
        link_row(s::SETTINGS_SOURCE, Message::OpenUrl(SOURCE_URL), colors),
        link_row(s::SETTINGS_LICENSES, Message::Open(Destination::Licenses), colors),
        switch_row(s::SETTINGS_UPDATE_CHECK, s::SETTINGS_UPDATE_CHECK_HINT, state.update_check, Setting::UpdateCheck, colors),
        link_row(s::SETTINGS_ONBOARDING, Message::ShowWelcome, colors),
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
pub(crate) fn touched(colors: &Colors) -> Fill {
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
    link(name, true, message, colors)
}

fn link(name: &'static str, arrow: bool, message: Message, colors: &Colors) -> View<Message> {
    let mut children = vec![title(name, colors).weight(1.0)];
    children.extend(arrow.then(|| icon(icons::KEYBOARD_ARROW_RIGHT, 24.0, colors.on_surface_variant)));
    row(children).fill_width().padding(20.0, 14.0).cross(Align::Center).background(touched(colors)).on_click(message).role(Role::Button, Rc::from(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_counted_in_thousands() {
        assert_eq!([999, 12_345, 340_900_000, 1_249_999_999, 1_250_000_000, 50_000_000_000].map(bytes), ["999 B", "12 KB", "340 MB", "1.2 GB", "1.3 GB", "50.0 GB"]);
    }

    #[test]
    fn decibels_have_a_sign_and_half_steps() {
        let shown = [6.0, 0.0, -3.5, 0.2, -0.2, 11.8].map(decibels);
        assert_eq!(shown, ["+6", "0", "−3.5", "0", "0", "+12"]);
    }
}
