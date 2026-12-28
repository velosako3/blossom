// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SyncSettingsScreen` and `PairDeviceScreen`: where this device syncs, with whom, and how another one joins.

use std::rc::Rc;

use blossom_sync::{BackendConfig, BackendKind, Row};
use blossom_ui::color::Rgba;
use blossom_ui::components::{IconButton, button, chip, dialog, field, input};
use blossom_ui::icons;
use blossom_ui::text::{BODY_MEDIUM, BODY_SMALL, Face, HEADLINE_LARGE, TITLE_LARGE, TITLE_MEDIUM, Type};
use blossom_ui::theme::{Colors, RADIUS_LARGE};
use blossom_ui::view::{Align, Fill, Input, Kind, Role, View, column, icon, lines, row, text};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment};

use crate::model::Message;
use crate::screens::{fill, scrolling, top_bar};
use crate::strings::sync as s;

/// What someone does on these pages.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A chip: sync through this, once what it needs is known.
    Choose(BackendKind),
    Disconnect,
    Now,
    /// What is typed as the name of this device.
    Name(String),
    Rename,
    /// Asks whether to remove a device, and removes it.
    AskToForget(Rc<str>),
    Forget(Rc<str>),
    /// What is typed in the dialog for a server.
    Location(String),
    User(String),
    Password(String),
    Connect,
    /// Opens the page to pair on.
    Pair,
    /// What is typed there.
    Code(String),
    PairWith,
}

#[derive(Clone, Default)]
pub struct Syncing {
    pub kinds: Rc<[BackendKind]>,
    pub backend: Option<BackendConfig>,
    pub name: Rc<str>,
    /// The name as it is being typed.
    pub typed: Rc<str>,
    pub last_sync: Option<i64>,
    pub busy: bool,
    pub error: Option<Rc<str>>,
    pub devices: Rc<[Row]>,
}

/// What the dialog for a server holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub location: Rc<str>,
    pub user: Rc<str>,
    pub password: Rc<str>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Waiting,
    Working,
    Done(Rc<str>),
    Failed(Rc<str>),
}

#[derive(Clone, Default)]
pub struct Pair {
    /// None until this device can be reached.
    pub code: Option<Code>,
    pub words: Option<Rc<str>>,
    pub status: Status,
    pub typed: Rc<str>,
}

/// A QR code: whether each of its squares is dark, row by row.
#[derive(Clone)]
pub struct Code {
    pub size: usize,
    pub dark: Rc<[bool]>,
}

impl Code {
    /// With medium error correction, as the Kotlin app has it. None if that is too much for one code.
    pub fn new(words: &str) -> Option<Self> {
        let all = [QrSegment::make_bytes(words.as_bytes())];
        let code = QrCode::encode_segments_advanced(&all, QrCodeEcc::Medium, qrcodegen::Version::MIN, qrcodegen::Version::MAX, None, false).ok()?;
        let size = code.size();
        Some(Self { size: size as usize, dark: (0..size * size).map(|i| code.get_module(i % size, i / size)).collect() })
    }
}

fn label(kind: BackendKind) -> &'static str {
    match kind {
        BackendKind::Folder => s::SYNC_FOLDER,
        BackendKind::WebDav => s::SYNC_WEBDAV,
        BackendKind::GoogleDrive => s::SYNC_GDRIVE,
        BackendKind::Dropbox => s::SYNC_DROPBOX,
    }
}

/// "just now", "2 min ago", "3 h ago", "2 days ago".
fn time_ago(then: i64, now: i64) -> String {
    match (now - then).div_euclid(60_000) {
        ..1 => s::SYNC_JUST_NOW.into(),
        minutes @ 1..60 => fill(s::SYNC_MINUTES_AGO, &[&minutes]),
        minutes @ 60..2_880 => fill(s::SYNC_HOURS_AGO, &[&(minutes / 60)]),
        minutes => fill(s::SYNC_DAYS_AGO, &[&(minutes / 1_440)]),
    }
}

fn change(change: Change) -> Message {
    Message::Sync(change)
}

fn quiet(words: &str, kind: Type, colors: &Colors) -> View<Message> {
    lines(words, kind, colors.on_surface_variant, 1_000)
}

fn section(name: &'static str, children: Vec<View<Message>>, colors: &Colors) -> View<Message> {
    let name = row(vec![text(name, TITLE_MEDIUM, colors.on_surface)]).edges(4.0, 0.0, 0.0, 0.0);
    column([name].into_iter().chain(children).collect()).gap(8.0)
}

/// The parts of a page one below the other, scrolling.
fn page(parts: Vec<impl Fn(&Colors) -> View<Message> + 'static>, version: u64, colors: &Colors) -> View<Message> {
    let page_colors = *colors;
    let rows = scrolling(version, 16.0, 16.0, parts.len(), move |i| parts[i](&page_colors).weight(1.0));
    column(vec![top_bar("", true, colors), rows.weight(1.0)]).fill()
}

type Part = Box<dyn Fn(&Colors) -> View<Message>>;

pub fn sync(state: &Syncing, now: i64, version: u64, colors: &Colors) -> View<Message> {
    let state = Rc::new(state.clone());
    let with = |part: fn(&Syncing, i64, &Colors) -> View<Message>| {
        let state = state.clone();
        Box::new(move |colors: &Colors| part(&state, now, colors)) as Part
    };
    let mut parts: Vec<Part> = vec![Box::new(|colors| text(s::SYNC_TITLE, HEADLINE_LARGE, colors.on_surface)), Box::new(|colors| quiet(s::SYNC_INTRO, BODY_MEDIUM, colors)), with(places)];
    if state.backend.is_some() {
        parts.push(with(place));
    }
    parts.extend([with(name), with(devices)]);
    page(parts, version, colors)
}

fn places(state: &Syncing, _: i64, colors: &Colors) -> View<Message> {
    let chosen = state.backend.as_ref().map(|backend| backend.kind);
    let none = chip(s::SYNC_NONE, None, chosen.is_none(), colors, if chosen.is_some() { change(Change::Disconnect) } else { Message::Nothing });
    // In the order of the Kotlin app.
    let chips = [none].into_iter().chain(state.kinds.iter().map(|kind| chip(label(*kind), None, chosen == Some(*kind), colors, change(Change::Choose(*kind)))));
    let mut children = vec![row(chips.collect()).gap(8.0).wrapped().fill_width()];
    children.extend(state.kinds.contains(&BackendKind::Folder).then(|| row(vec![quiet(s::SYNC_FOLDER_HINT, BODY_SMALL, colors).weight(1.0)]).fill_width().edges(4.0, 0.0, 0.0, 0.0)));
    section(s::SYNC_BACKEND, children, colors)
}

fn place(state: &Syncing, now: i64, colors: &Colors) -> View<Message> {
    let location = state.backend.as_ref().map_or("", |backend| &backend.location);
    let mut children = Vec::new();
    children.extend((!location.is_empty()).then(|| quiet(location, BODY_SMALL, colors)));
    let last = state.last_sync.map_or(s::SYNC_NEVER.into(), |at| fill(s::SYNC_LAST, &[&time_ago(at, now)]));
    children.push(text(last, TITLE_MEDIUM, colors.on_surface));
    children.extend(state.error.as_ref().map(|error| lines(fill(s::SYNC_ERROR, &[error]), BODY_MEDIUM, colors.error, 1_000)));
    let failed = state.error.is_some();
    children.push(row(vec![
        button(if failed { s::SYNC_RETRY } else { s::SYNC_NOW }, Some(icons::SYNC), failed, !state.busy, colors, change(Change::Now)),
        button(s::SYNC_DISCONNECT, None, false, true, colors, change(Change::Disconnect)),
    ]).gap(8.0));
    column(children).fill_width().padding(20.0, 20.0).gap(12.0).glass(RADIUS_LARGE, false)
}

fn name(state: &Syncing, _: i64, colors: &Colors) -> View<Message> {
    let typed = input(state.typed.clone(), "".into(), colors, |name| change(Change::Name(name)), Some(change(Change::Rename)));
    let save = (state.typed != state.name).then(|| button(s::SYNC_SAVE, None, false, true, colors, change(Change::Rename)));
    section(s::SYNC_DEVICE_NAME, vec![field(typed, None, save, colors)], colors)
}

fn devices(state: &Syncing, now: i64, colors: &Colors) -> View<Message> {
    let device = |device: &Row| {
        let detail = if device.this {
            s::SYNC_THIS_DEVICE.to_owned()
        } else {
            let how = if device.paired { s::SYNC_PAIRED } else { s::SYNC_THROUGH_BACKEND };
            device.last_seen.map_or(how.into(), |at| format!("{how} · {}", fill(s::SYNC_SEEN, &[&time_ago(at, now)])))
        };
        let names = column(vec![lines(device.name.as_str(), TITLE_MEDIUM, colors.on_surface, 1_000), quiet(&detail, BODY_SMALL, colors)]).weight(1.0);
        let mut children = vec![icon(icons::DEVICES, 24.0, colors.on_surface_variant), names];
        children.extend(device.paired.then(|| IconButton::new(icons::CLOSE, s::SYNC_REMOVE, colors.on_surface, change(Change::AskToForget(device.id.as_str().into()))).size(48.0, 24.0).bare().view()));
        row(children).fill_width().padding(20.0, 10.0).gap(16.0).cross(Align::Center)
    };
    let all = column(state.devices.iter().map(device).collect()).fill_width().padding(0.0, 8.0).glass(RADIUS_LARGE, false);
    let pair = row(vec![button(s::SYNC_PAIR, Some(icons::QR_CODE2), false, true, colors, change(Change::Pair))]);
    section(s::SYNC_DEVICES, vec![all, pair], colors)
}

pub fn pair(state: &Pair, version: u64, colors: &Colors) -> View<Message> {
    let mut parts: Vec<Part> = vec![Box::new(|colors| text(s::PAIR_TITLE, HEADLINE_LARGE, colors.on_surface))];
    let status = match &state.status {
        Status::Waiting => None,
        Status::Working => Some(s::PAIR_WAITING.into()),
        Status::Done(name) => Some(fill(s::PAIR_DONE, &[name])),
        Status::Failed(why) => Some(fill(s::PAIR_FAILED, &[why])),
    };
    if let Some(status) = status {
        let failed = matches!(state.status, Status::Failed(_));
        parts.push(Box::new(move |colors| lines(status.as_str(), TITLE_MEDIUM, if failed { colors.error } else { colors.on_surface }, 1_000).announced()));
    }
    if let Some(code) = state.code.clone() {
        parts.push(Box::new(|colors| row(vec![quiet(s::PAIR_SHOW_HINT, BODY_MEDIUM, colors)]).main(Align::Center)));
        // Black on white in every theme: that is what cameras can read.
        parts.push(Box::new(move |_| {
            let squares = View::new(Kind::Squares { size: code.size, dark: code.dark.clone() }).size(240.0, 240.0).role(Role::Image, s::PAIR_TITLE);
            row(vec![row(vec![squares]).padding(16.0, 16.0).clip(16.0).background(Fill::solid(Rgba::WHITE))]).main(Align::Center)
        }));
    }
    if let Some(words) = state.words.clone() {
        let kind = Type { face: Face::Mono, ..TITLE_LARGE };
        parts.push(Box::new(move |colors| {
            let children = vec![quiet(s::PAIR_WORDS_HINT, BODY_MEDIUM, colors), lines(words.clone(), kind, colors.on_surface, 1_000)];
            column(children).fill_width().padding(20.0, 20.0).gap(8.0).glass(RADIUS_LARGE, false)
        }));
    }
    let (typed, working) = (state.typed.clone(), state.status == Status::Working);
    parts.push(Box::new(move |colors| {
        let ready = !typed.trim().is_empty();
        let code = input(typed.clone(), s::PAIR_ENTER_HINT.into(), colors, |code| change(Change::Code(code)), ready.then(|| change(Change::PairWith)));
        let go = button(s::PAIR_CONNECT, None, false, ready && !working, colors, change(Change::PairWith));
        section(s::PAIR_ENTER, vec![field(code, None, Some(go), colors)], colors)
    }));
    page(parts, version, colors)
}

/// Asks for the address of a WebDAV server and who one is there.
pub fn server(typed: &Server, colors: &Colors) -> Vec<View<Message>> {
    let field = |value: &Rc<str>, hint: &'static str, secret, first, typed: fn(String) -> Change| {
        let plain = input(value.clone(), hint.into(), colors, move |text| change(typed(text)), Some(change(Change::Connect)));
        field(Input { focus: first, secret, ..plain }, None, None, colors)
    };
    let fields = vec![
        field(&typed.location, s::SYNC_WEBDAV_URL, false, true, Change::Location),
        field(&typed.user, s::SYNC_WEBDAV_USER, false, false, Change::User),
        field(&typed.password, s::SYNC_WEBDAV_PASSWORD, true, false, Change::Password),
    ];
    let connect = button(s::SYNC_CONNECT, None, true, !typed.location.trim().is_empty(), colors, change(Change::Connect));
    let buttons = vec![button(s::SYNC_CANCEL, None, false, true, colors, Message::Dismiss), connect];
    dialog(s::SYNC_WEBDAV.into(), None, Some(column(fields).fill_width().gap(8.0)), buttons, colors, Message::Dismiss)
}

pub fn forget(id: &Rc<str>, name: &Rc<str>, colors: &Colors) -> Vec<View<Message>> {
    let buttons = vec![button(s::SYNC_CANCEL, None, false, true, colors, Message::Dismiss), button(s::SYNC_REMOVE, None, true, true, colors, change(Change::Forget(id.clone())))];
    dialog(s::SYNC_REMOVE.into(), Some(name.clone()), None, buttons, colors, Message::Dismiss)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_told_roughly() {
        let (minute, now) = (60_000, 1_800_000_000_000);
        let ago = |minutes: i64| time_ago(now - minutes * minute, now);
        assert_eq!([0, 1, 59, 60, 2_879, 2_880, 10_000].map(ago), ["just now", "1 min ago", "59 min ago", "1 h ago", "47 h ago", "2 days ago", "6 days ago"]);
        assert_eq!(time_ago(now + minute, now), "just now", "a clock that is ahead");
    }

    #[test]
    fn a_link_fits_a_code() {
        let code = Code::new(&format!("blossom://pair?d={}", "a".repeat(400))).unwrap();
        assert_eq!(code.dark.len(), code.size * code.size);
        // The corners that make it a code.
        assert!(code.dark[0] && code.dark[code.size - 1] && code.dark[code.size * (code.size - 1)] && !code.dark[code.size + 1]);
        assert!(Code::new(&"a".repeat(3_000)).is_none());
    }
}
