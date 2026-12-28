// SPDX-License-Identifier: AGPL-3.0-or-later
//! `ImportScreen` and the sheets that put another song in the place of one that is missing or wrong.

use std::rc::Rc;
use std::sync::Arc;

use blossom_library::Entry;
use blossom_library::import::{Failure, Job};
use blossom_library::op::EntryStatus;
use blossom_sources::links::{Kind as LinkKind, Link, Service};
use blossom_sources::{SourceKind, Track};
use blossom_ui::components::{button, chip, duration, field, input, list_entry, loading, media_row, progress, text_field};
use blossom_ui::icons;
use blossom_ui::text::{BODY_MEDIUM, HEADLINE_LARGE, LABEL_MEDIUM, PLAIN, TITLE_LARGE, TITLE_MEDIUM};
use blossom_ui::theme::{Colors, RADIUS_LARGE};
use blossom_ui::view::{Align, Kind, Lazy, View, artwork, column, icon, lines, row, spinner, text};

use crate::model::{Destination, Message, Replacement, Sheet, Step};
use crate::screens::{at, cover, fill, in_list, list, top_bar};
use crate::strings::importer as s;

/// `ImportUi`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    NotALink,
    Detected(Link),
    /// There is a playlist from the same source.
    Duplicate { link: Link, id: Rc<str>, name: Rc<str> },
    /// No job until it is under way.
    Running { link: Link, job: Option<Job> },
    Done { link: Link, job: Job },
    Failed(Option<Failure>),
}

#[derive(Clone, Default)]
pub struct Import {
    pub state: State,
    /// What the fields hold.
    pub text: Rc<str>,
    pub name: Rc<str>,
    /// The link on the clipboard, if there is one.
    pub clipboard: Option<Link>,
    /// Whether there is a playlist to add to.
    pub has_playlists: bool,
    /// What the import has added so far.
    pub entries: Rc<[Entry]>,
}

pub fn import(page: &Import, version: u64, colors: &Colors) -> View<Message> {
    let quiet = |words: &'static str| row(vec![lines(words, PLAIN, colors.on_surface_variant, 100).weight(1.0)]).fill_width();
    let plain = |label, message| button(label, None, false, true, colors, message);
    let main = |label, message| button(label, None, true, true, colors, message);
    let step = Message::Import;
    let mut children = vec![text(s::IMPORT_TITLE, HEADLINE_LARGE, colors.on_surface)];
    let started = matches!(page.state, State::Running { .. } | State::Done { .. });
    if !started {
        children.push(text_field(page.text.clone(), s::IMPORT_PASTE_HINT.into(), icons::LINK, None, colors, Message::ImportText, None));
    }
    if let (State::Idle, Some(link)) = (&page.state, &page.clipboard) {
        children.push(row(vec![chip(s::IMPORT_FROM_CLIPBOARD, Some(icons::CONTENT_PASTE), false, colors, Message::ImportText(link.url.clone()))]));
    }
    let card = |inside| column(inside).fill_width().padding(16.0, 16.0).gap(12.0).glass(RADIUS_LARGE, false);
    match &page.state {
        State::Idle => {}
        State::NotALink => children.push(quiet(s::IMPORT_NOT_A_LINK)),
        State::Detected(link) => {
            let name = field(input(page.name.clone(), s::IMPORT_NAME_HINT.into(), colors, Message::ImportName, None), None, None, colors);
            let mut buttons = vec![main(s::IMPORT_SAVE_NEW, step(Step::New))];
            if page.has_playlists {
                buttons.push(plain(s::IMPORT_ADD_EXISTING, Message::Show(Sheet::ImportInto)));
            }
            let about = format!("{} · {}", service(link.service), kind(link.kind));
            children.push(card(vec![text(about, TITLE_MEDIUM, colors.on_surface), name, row(buttons).gap(8.0).wrapped()]));
        }
        State::Duplicate { name, .. } => {
            let about = lines(fill(s::IMPORT_DUPLICATE, &[name]), TITLE_MEDIUM, colors.on_surface, 4);
            let buttons = vec![main(s::IMPORT_UPDATE_EXISTING, step(Step::Update)), plain(s::IMPORT_CREATE_COPY, step(Step::Copy))];
            children.push(card(vec![about, row(buttons).gap(8.0).wrapped()]));
        }
        State::Running { job, .. } => children.push(progress_header(job.as_ref(), false, colors)),
        State::Done { job, .. } => {
            children.push(progress_header(Some(job), true, colors));
            let single = match &*page.entries {
                [entry] if job.total == Some(1) => entry.track.as_ref(),
                _ => None,
            };
            let mut buttons = Vec::new();
            if let Some(track) = single {
                let track: Arc<[Track]> = [track.clone()].into();
                buttons.push(main(s::IMPORT_PLAY_NOW, Message::PlayAll { tracks: track.clone(), index: 0, shuffle: false }));
                buttons.push(plain(s::IMPORT_ADD_QUEUE, Message::Enqueue(track.clone())));
                buttons.push(plain(s::IMPORT_LIKE, Message::Like(track[0].clone())));
            }
            if let Some(id) = &job.playlist {
                buttons.push(button(s::IMPORT_OPEN_PLAYLIST, None, single.is_none(), true, colors, Message::Open(Destination::Own(id.as_str().into()))));
            }
            buttons.push(plain(s::IMPORT_AGAIN, step(Step::Reset)));
            children.push(row(buttons).gap(8.0).wrapped());
        }
        State::Failed(why) => {
            children.push(quiet(match why {
                Some(Failure::NeedsLogin) => s::IMPORT_FAILED_LOGIN,
                Some(Failure::NotFound) => s::IMPORT_FAILED_NOT_FOUND,
                _ => s::IMPORT_FAILED,
            }));
            children.push(row(vec![plain(s::IMPORT_AGAIN, step(Step::Reset))]));
        }
    }
    let mut all = vec![top_bar("", true, colors), column(children).fill_width().padding(16.0, 0.0).gap(12.0)];
    if started {
        let (entries, colors) = (page.entries.clone(), *colors);
        let rows = list(version, 0.0, entries.len(), move |i| {
            let view = entry_row(i, &entries[i], &colors);
            if i == 0 { at(0.0, 8.0, 0.0, 0.0, view.weight(1.0)).fill_width() } else { view }
        });
        all.push(rows.weight(1.0));
    }
    column(all).fill()
}

fn progress_header(job: Option<&Job>, finished: bool, colors: &Colors) -> View<Message> {
    let words = |words| text(words, TITLE_MEDIUM, colors.on_surface);
    let Some((job, total)) = job.and_then(|job| Some((job, job.total?))) else {
        return column(vec![words(s::IMPORT_READING.to_owned()), loading(colors)]).fill_width().gap(8.0);
    };
    let mut parts = Vec::new();
    if finished {
        parts.push(s::IMPORT_DONE.to_owned());
    }
    parts.push(fill(s::IMPORT_PROGRESS, &[&job.done, &total]));
    if job.attention > 0 {
        parts.push(fill(s::IMPORT_ATTENTION, &[&job.attention]));
    }
    let mut children = vec![words(parts.join(" · "))];
    if !finished {
        children.push(progress(if total == 0 { 1.0 } else { job.done as f32 / total as f32 }, colors));
    }
    column(children).fill_width().gap(8.0)
}

/// Found, not sure, or not found; the last two are clicked to put them right.
fn entry_row(i: usize, entry: &Entry, colors: &Colors) -> View<Message> {
    let (glyph, tint, status) = match entry.status {
        EntryStatus::Matched => (icons::CHECK_CIRCLE, colors.accent, s::IMPORT_STATUS_MATCHED),
        EntryStatus::Uncertain => (icons::HELP, colors.on_surface_variant, s::IMPORT_STATUS_UNCERTAIN),
        EntryStatus::Unavailable => (icons::ERROR, colors.error, s::IMPORT_STATUS_UNAVAILABLE),
    };
    let track = entry.track.as_ref();
    let title = track.map_or(entry.source_title.as_str(), |track| &track.title);
    let matched = entry.status == EntryStatus::Matched;
    let about = match track {
        Some(track) if matched => track.artist_names(),
        _ if matched => entry.source_artist.clone(),
        _ => format!("{} · {status}", entry.source_artist),
    };
    let art = artwork(track.and_then(|track| cover(&track.artwork_url)), 8.0, 24.0).size(48.0, 48.0);
    let badge = row(vec![icon(glyph, 18.0, tint)]).edges(0.0, 0.0, 6.0, 0.0);
    let item = list_entry(title.into(), Some(about.into()), Some(art), vec![badge], entry.status == EntryStatus::Unavailable, colors);
    in_list(if matched { item } else { item.on_click(Message::FixImport(i)) })
}

fn service(service: Service) -> &'static str {
    match service {
        Service::Spotify => "Spotify",
        Service::YoutubeMusic => "YouTube Music",
        Service::Soundcloud => "SoundCloud",
        Service::Untitled => "untitled",
    }
}

fn kind(kind: LinkKind) -> &'static str {
    match kind {
        LinkKind::Track => s::IMPORT_KIND_TRACK,
        LinkKind::Playlist => s::IMPORT_KIND_PLAYLIST,
        LinkKind::Album => s::IMPORT_KIND_ALBUM,
    }
}

/// `ReplacementSheet`: what could stand in for a song.
pub(crate) fn replacement(for_: &Replacement, colors: &Colors) -> Vec<View<Message>> {
    let (title, subtitle, none) = if for_.uploads {
        (s::REPLACE_TITLE, s::REPLACE_SUBTITLE, s::REPLACE_NONE)
    } else {
        (s::MATCH_TITLE, s::MATCH_SUBTITLE, s::MATCH_NONE)
    };
    let quiet = colors.on_surface_variant;
    let about = lines(fill(subtitle, &[&for_.title]), BODY_MEDIUM, quiet, 10).weight(1.0);
    let content = match &for_.found {
        None => row(vec![spinner(colors.accent)]).fill_width().padding(24.0, 24.0).main(Align::Center),
        Some(found) if found.is_empty() => at(0.0, 16.0, 0.0, 16.0, text(none, PLAIN, quiet)),
        Some(found) => candidates(found.clone(), colors),
    };
    vec![column(vec![text(title, TITLE_LARGE, colors.on_surface), row(vec![about]).fill_width().edges(0.0, 4.0, 0.0, 12.0), content]).fill_width().shrink().padding(16.0, 0.0)]
}

fn candidates(found: Arc<[Track]>, colors: &Colors) -> View<Message> {
    let (count, colors) = (found.len(), *colors);
    let item = move |i: usize| {
        let track = &found[i];
        let source = match track.id.kind() {
            SourceKind::Soundcloud => Some(s::REPLACE_SOURCE_SOUNDCLOUD),
            SourceKind::Youtube => Some(s::REPLACE_SOURCE_YOUTUBE),
            _ => None,
        };
        let about = [Some(track.artist_names()), source.map(str::to_owned)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let time = (track.duration_ms > 0).then(|| duration(track.duration_ms).into());
        media_row(track.title.as_str().into(), Some(about.into()), cover(&track.artwork_url), time, Vec::new(), &colors, Message::ReplaceWith(track.clone()))
    };
    let lazy = Lazy { version: 0, gap: 0.0, end: 0.0, bar: Some(0.0), count: Rc::new(move |_| count), row: Rc::new(move |_, i| item(i)) };
    row(vec![View::new(Kind::Lazy(lazy)).weight(1.0).fill_height()]).fill_width().height((count as f32 * 64.0).min(420.0)).shrink()
}

/// The time at the end of a row, if it is known.
pub(crate) fn time(ms: i64, colors: &Colors) -> Option<View<Message>> {
    (ms > 0).then(|| text(duration(ms), LABEL_MEDIUM, colors.on_surface_variant))
}
