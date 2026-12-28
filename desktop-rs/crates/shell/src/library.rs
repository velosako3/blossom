// SPDX-License-Identifier: AGPL-3.0-or-later
//! `LibraryScreen`, `PlaylistsPane` and `PlaylistScreen`: the library and one playlist of it.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use blossom_library::shelf::{Organization, arrange};
use blossom_library::op::EntryStatus;
use blossom_library::{Entry, Summary};
use blossom_sources::{self as sources, SourceKind};
use blossom_ui::color::Rgba;
use blossom_ui::components::{IconButton, button, chip, duration, field, input, list_entry, list_item, mosaic};
use blossom_ui::icons::{self, Icon};
use blossom_ui::text::{BODY_MEDIUM, HEADLINE_LARGE, HEADLINE_MEDIUM, LABEL_LARGE, LABEL_MEDIUM, PLAIN, TITLE_LARGE, TITLE_SMALL};
use blossom_ui::theme::{Colors, RADIUS_FULL, RADIUS_SMALL};
use blossom_ui::view::{Align, Fill, Input, Kind, Lazy, Overlay, Role, View, artwork, column, icon, lines, row, text};

use crate::model::{Arrange, Destination, Here, Library, Message, Naming, OwnPlaylist, Segment, Sheet};
use crate::screens::{at, cover, fill, in_list, key_of, list, top_bar};
use crate::shell::BAR_SPACE;
use crate::strings::{app, library as l};

pub(crate) fn songs(count: usize) -> Rc<str> {
    fill(if count == 1 { l::LIB_SONGS_ONE } else { l::LIB_SONGS_OTHER }, &[&count]).into()
}

pub(crate) fn covers(list: &Summary) -> Vec<Rc<str>> {
    list.artwork.iter().map(|url| url.as_str().into()).collect()
}

pub fn library(state: &Library, version: u64, colors: &Colors) -> View<Message> {
    let title = row(vec![
        text(l::LIB_TITLE, HEADLINE_LARGE, colors.on_surface).weight(1.0),
        IconButton::new(icons::ADD, l::LIB_ADD, colors.on_surface, Message::Show(Sheet::Add)).view(),
    ]);
    let part = |segment, label| chip(label, None, segment == state.segment, colors, Message::Segment(segment));
    let chips = vec![part(Segment::Playlists, l::LIB_PLAYLISTS), part(Segment::Liked, l::LIB_LIKED), part(Segment::Local, l::LIB_LOCAL), part(Segment::Saved, l::LIB_SAVED)];
    let below = match state.segment {
        Segment::Playlists => playlists(state, version, colors),
        Segment::Liked => songs_of(&state.liked, &state.here, l::LIB_LIKED_EMPTY, version, colors),
        Segment::Local => local_files(&state.here, version, colors),
        Segment::Saved => songs_of(&state.here.saved.tracks, &state.here, app::SAVED_EMPTY, version, colors),
    };
    column(vec![
        title.fill_width().edges(20.0, 12.0, 16.0, 0.0).cross(Align::Center),
        row(chips).padding(16.0, 12.0).gap(8.0),
        below.key(state.segment as u64),
    ])
}

/// `SavedIcon`.
fn saved_icon(colors: &Colors) -> View<Message> {
    icon(icons::DOWNLOAD_FOR_OFFLINE, 16.0, colors.accent).role(Role::Text, app::OFFLINE_SAVED_ICON)
}

/// `LikedList`.
pub fn songs_of(tracks: &Arc<[sources::Track]>, here: &Here, empty: &'static str, version: u64, colors: &Colors) -> View<Message> {
    if tracks.is_empty() {
        return at(24.0, 24.0, 24.0, 24.0, row(vec![lines(empty, PLAIN, colors.on_surface_variant, 4).weight(1.0)]).weight(1.0)).fill();
    }
    let (tracks, here, colors) = (tracks.clone(), here.clone(), *colors);
    list(version, 0.0, 1 + tracks.len(), move |i| {
        if i > 0 {
            let track = &tracks[i - 1];
            let available = here.is_available(track);
            let mut end: Vec<View<Message>> = here.saved.has(&track.id).then(|| saved_icon(&colors)).into_iter().collect();
            end.extend(time(track, &colors));
            let art = artwork(cover(&track.artwork_url), 8.0, 24.0).size(48.0, 48.0);
            let item = list_entry(track.title.as_str().into(), Some(track.artist_names().into()), Some(art), end, !available, &colors);
            let play = Message::PlayAll { tracks: tracks.clone(), index: i - 1, shuffle: false };
            return in_list(if available { item.on_click(play) } else { item });
        }
        let play = |shuffle| Message::PlayAll { tracks: tracks.clone(), index: 0, shuffle };
        let buttons = vec![button(l::PL_PLAY, None, true, true, &colors, play(false)), button(l::PL_SHUFFLE, None, false, true, &colors, play(true))];
        row(buttons).padding(20.0, 8.0).gap(12.0)
    })
}

fn time(track: &sources::Track, colors: &Colors) -> Option<View<Message>> {
    (track.duration_ms > 0).then(|| text(duration(track.duration_ms), LABEL_MEDIUM, colors.on_surface_variant))
}

/// `LocalFilesScreen`.
pub fn local_files(here: &Here, version: u64, colors: &Colors) -> View<Message> {
    let (tracks, folders, colors) = (here.local.clone(), here.folders.clone(), *colors);
    // The buttons, the folders under a label, and the songs or a hint that there are none.
    let before = 1 + if folders.is_empty() { 0 } else { 1 + folders.len() };
    list(version, 0.0, before + tracks.len().max(1), move |i| {
        let small = |glyph, size, name, message| IconButton::new(glyph, name, colors.on_surface, message).size(36.0, size).bare().view();
        if i == 0 {
            let play = |shuffle| Message::PlayAll { tracks: tracks.clone(), index: 0, shuffle };
            let any = !tracks.is_empty();
            let buttons = vec![
                button(l::PL_PLAY, None, true, any, &colors, play(false)),
                button(l::PL_SHUFFLE, None, false, any, &colors, play(true)),
                button(l::LOCAL_ADD_FOLDER, Some(icons::CREATE_NEW_FOLDER), false, true, &colors, Message::AddFolder),
            ];
            return row(buttons).padding(20.0, 8.0).gap(12.0).cross(Align::Center);
        }
        if i < before {
            if i == 1 {
                return row(vec![text(l::LOCAL_FOLDERS, LABEL_LARGE, colors.on_surface_variant)]).padding(20.0, 4.0);
            }
            let folder = &folders[i - 2];
            let remove = small(icons::CLOSE, 18.0, l::LOCAL_REMOVE_FOLDER, Message::RemoveFolder(folder.clone()));
            return in_list(list_entry(folder.clone(), None, Some(icon(icons::FOLDER, 24.0, colors.on_surface)), vec![remove], false, &colors));
        }
        let Some(track) = tracks.get(i - before) else {
            return row(vec![text(l::LOCAL_EMPTY, PLAIN, colors.on_surface_variant)]).padding(24.0, 16.0);
        };
        let about = [Some(track.artist_names()), track.album.as_ref().map(|album| album.title.clone())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let add = Message::Show(Sheet::AddTo([track.clone()].into()));
        let mut end: Vec<View<Message>> = time(track, &colors).into_iter().collect();
        end.push(small(icons::PLAYLIST_ADD, 20.0, l::LOCAL_ADD_TO_PLAYLIST, add.clone()));
        let art = artwork(cover(&track.artwork_url), 8.0, 24.0).size(48.0, 48.0);
        let item = list_item(track.title.as_str().into(), Some(about.into()), Some(art), end, &colors, Message::PlayAll { tracks: tracks.clone(), index: i - before, shuffle: false });
        in_list(item.on_hold(add))
    })
}

/// Something in the list of the playlists.
enum Cell {
    /// By its place in the library.
    Playlist(usize),
    Folder { id: Rc<str>, name: Rc<str>, inside: Vec<usize> },
    /// The way to the catalogues of the trackers.
    Unreleased,
    Label(&'static str),
    Hint(&'static str),
    Empty,
}

fn cells(state: &Library, all: &[Summary]) -> Vec<Cell> {
    let organization = &state.organization;
    if let Some(open) = state.folder.as_deref().and_then(|id| organization.folder(id)) {
        let shelf = arrange(all, organization, "");
        let inside = shelf.folders.into_iter().find(|(i, _)| organization.folders[*i].id == open.id).map(|(_, inside)| inside).unwrap_or_default();
        return if inside.is_empty() { vec![Cell::Hint(l::LIB_FOLDER_EMPTY)] } else { inside.into_iter().map(Cell::Playlist).collect() };
    }
    let shelf = arrange(all, organization, &state.query);
    let mut cells = Vec::new();
    if l::LIB_UNRELEASED.to_lowercase().contains(&state.query.trim().to_lowercase()) {
        cells.push(Cell::Unreleased);
    }
    if all.is_empty() {
        cells.push(Cell::Empty);
    }
    if !shelf.pinned.is_empty() {
        cells.push(Cell::Label(l::LIB_PINNED));
        cells.extend(shelf.pinned.iter().map(|&i| Cell::Playlist(i)));
        if !shelf.folders.is_empty() || !shelf.rest.is_empty() {
            cells.push(Cell::Label(l::LIB_ALL_PLAYLISTS));
        }
    }
    cells.extend(shelf.folders.into_iter().map(|(i, inside)| {
        let folder = &organization.folders[i];
        Cell::Folder { id: folder.id.as_str().into(), name: folder.name.as_str().into(), inside }
    }));
    cells.extend(shelf.rest.iter().map(|&i| Cell::Playlist(i)));
    if cells.is_empty() {
        cells.push(Cell::Hint(l::LIB_NO_MATCH));
    }
    cells
}

/// `GridCells.Adaptive(150.dp)` with 12 dp between the columns.
fn columns(width: f32) -> usize {
    (((width - 16.0 + GAP) / (150.0 + GAP)) as usize).max(1)
}

const GAP: f32 = 12.0;

/// The cells of each row: as many as fit, or one that takes it all.
fn rows(cells: &[Cell], columns: usize) -> Vec<Range<usize>> {
    let mut rows: Vec<Range<usize>> = Vec::new();
    let small = |i: usize| matches!(cells[i], Cell::Playlist(_) | Cell::Folder { .. } | Cell::Unreleased);
    for i in 0..cells.len() {
        match rows.last_mut() {
            Some(row) if small(i) && small(row.start) && row.len() < columns => row.end = i + 1,
            _ => rows.push(i..i + 1),
        }
    }
    rows
}

fn playlists(state: &Library, version: u64, colors: &Colors) -> View<Message> {
    let all: Rc<[Summary]> = state.playlists.clone().unwrap_or_default();
    let cells: Rc<[Cell]> = if state.playlists.is_some() { cells(state, &all).into() } else { Rc::new([]) };
    let open = state.folder.as_deref().and_then(|id| state.organization.folder(id));
    let round = |glyph, name, message| IconButton::new(glyph, name, colors.on_surface, message).view();
    let mut children = Vec::new();
    if let Some(folder) = open {
        let id: Rc<str> = folder.id.as_str().into();
        let head = vec![
            round(icons::ARROW_BACK, l::LIB_BACK, Message::OpenFolder(None)),
            text(folder.name.as_str(), TITLE_LARGE, colors.on_surface).weight(1.0),
            round(icons::MORE_VERT, l::LIB_MORE, Message::Show(Sheet::Folder(id))),
        ];
        children.push(row(head).fill_width().edges(12.0, 0.0, 12.0, 4.0).gap(8.0).cross(Align::Center));
        let ids: Rc<[Rc<str>]> = cells.iter().filter_map(|cell| if let Cell::Playlist(i) = cell { Some(all[*i].id.as_str().into()) } else { None }).collect();
        let play = |shuffle| Message::PlayPlaylists { ids: ids.clone(), shuffle };
        let any = !ids.is_empty();
        let buttons = vec![
            button(l::LIB_PLAY_ALL, Some(icons::PLAY_ARROW), true, any, colors, play(false)),
            button(l::LIB_SHUFFLE_ALL, Some(icons::SHUFFLE), false, any, colors, play(true)),
        ];
        children.push(row(buttons).padding(16.0, 4.0).gap(8.0));
    } else {
        let search = field(input(state.query.clone(), l::LIB_SEARCH_PLAYLISTS.into(), colors, Message::FilterPlaylists, None), Some(icons::SEARCH), None, colors);
        let (glyph, name) = if state.organization.grid { (icons::VIEW_LIST, l::LIB_LIST) } else { (icons::GRID_VIEW, l::LIB_GRID) };
        let head = vec![
            row(vec![search.weight(1.0)]).weight(1.0),
            round(icons::SORT, l::LIB_SORT, Message::Show(Sheet::Sort)),
            round(glyph, name, Message::Arrange(Arrange::ToggleGrid)),
            round(icons::CREATE_NEW_FOLDER, l::LIB_NEW_FOLDER, Message::Show(Sheet::Name(Naming::NewFolder(None), "".into()))),
        ];
        children.push(row(head).fill_width().edges(16.0, 0.0, 12.0, 8.0).gap(6.0).cross(Align::Center));
    }
    let shelf = Shelf { cells, all, organization: state.organization.clone(), grid: state.organization.grid, colors: *colors, rows: RefCell::default() };
    let shelf = Rc::new(shelf);
    let lazy = Lazy {
        version,
        gap: if shelf.grid { GAP } else { 0.0 },
        end: 24.0 + BAR_SPACE,
        bar: Some(BAR_SPACE),
        count: Rc::new({ let shelf = shelf.clone(); move |width| shelf.rows(width).len() }),
        row: Rc::new(move |width, i| shelf.row(width, i)),
    };
    // A folder has a place of its own to scroll to.
    children.push(View::new(Kind::Lazy(lazy)).fill().key(if open.is_some() { 2 } else { 1 }));
    column(children).fill()
}

struct Shelf {
    cells: Rc<[Cell]>,
    all: Rc<[Summary]>,
    organization: Rc<Organization>,
    grid: bool,
    colors: Colors,
    /// The rows for a number of columns.
    rows: RefCell<(usize, Rc<[Range<usize>]>)>,
}

impl Shelf {
    fn rows(&self, width: f32) -> Rc<[Range<usize>]> {
        let columns = if self.grid { columns(width) } else { 1 };
        let mut known = self.rows.borrow_mut();
        if known.0 != columns {
            *known = (columns, rows(&self.cells, columns).into());
        }
        known.1.clone()
    }

    fn row(&self, width: f32, i: usize) -> View<Message> {
        let place = self.rows(width)[i].clone();
        let columns = if self.grid { columns(width) } else { 1 };
        let across = (width - 16.0 - GAP * (columns - 1) as f32) / columns as f32;
        let words = self.colors.on_surface_variant;
        let wide = matches!(self.cells[place.start], Cell::Label(_) | Cell::Hint(_) | Cell::Empty);
        let mut children: Vec<View<Message>> = place
            .clone()
            .map(|i| match &self.cells[i] {
                Cell::Label(label) => row(vec![text(*label, LABEL_LARGE, words)]).padding(12.0, 8.0),
                Cell::Hint(hint) => row(vec![lines(*hint, BODY_MEDIUM, words, 4)]).padding(12.0, 24.0),
                Cell::Empty => self.empty(),
                Cell::Unreleased => {
                    let art = |size| self.symbol(icons::FOLDER_SPECIAL, size);
                    self.tile(l::LIB_UNRELEASED.into(), l::LIB_UNRELEASED_HINT.into(), art, across, false, Message::Open(Destination::Unreleased), None)
                }
                Cell::Playlist(i) => {
                    let list = &self.all[*i];
                    let id: Rc<str> = list.id.as_str().into();
                    let art = |size| mosaic(&covers(list), size);
                    let (open, more) = (Message::Open(Destination::Own(id.clone())), Sheet::Playlist(id));
                    self.tile(list.name.as_str().into(), songs(list.count), art, across, self.organization.is_pinned(&list.id), open, Some(more))
                }
                Cell::Folder { id, name, inside } => {
                    let art = |size| self.folder_art(inside, size);
                    let count = fill(if inside.len() == 1 { l::LIB_FOLDER_COUNT_ONE } else { l::LIB_FOLDER_COUNT_OTHER }, &[&inside.len()]);
                    self.tile(name.clone(), count.into(), art, across, false, Message::OpenFolder(Some(id.clone())), Some(Sheet::Folder(id.clone())))
                }
            })
            .map(|cell| cell.weight(1.0))
            .collect();
        if !wide {
            children.extend((place.len()..columns).map(|_| row(vec![]).weight(1.0)));
        }
        let top = if i == 0 { 4.0 } else { 0.0 };
        row(children).fill_width().edges(8.0, top, 8.0, 0.0).gap(if self.grid { GAP } else { 0.0 })
    }

    /// `EmptyLibrary`.
    fn empty(&self) -> View<Message> {
        let new = Message::Show(Sheet::Name(Naming::NewPlaylist(Arc::new([])), "".into()));
        let buttons = vec![
            button(l::LIB_EMPTY_TITLE, Some(icons::ADD), true, true, &self.colors, new),
            button(l::LIB_EMPTY_IMPORT, Some(icons::LINK), false, true, &self.colors, Message::Open(Destination::Import)),
        ];
        column(buttons).padding(32.0, 32.0).gap(12.0).cross(Align::Center)
    }

    fn folder_art(&self, inside: &[usize], size: f32) -> View<Message> {
        let covers: Vec<Rc<str>> = inside.iter().filter_map(|&i| self.all[i].artwork.first()).map(|url| url.as_str().into()).take(4).collect();
        if covers.len() == 4 {
            return mosaic(&covers, size);
        }
        self.symbol(icons::FOLDER, size)
    }

    fn symbol(&self, glyph: Icon, size: f32) -> View<Message> {
        let wash = Fill::solid(self.colors.accent.with_alpha(0.18));
        let glyph = icon(glyph, size / 2.2, self.colors.accent);
        row(vec![glyph]).size(size, size).main(Align::Center).cross(Align::Center).clip(if size > 100.0 { 20.0 } else { 8.0 }).background(wash)
    }

    /// `Tile`: a row in the list, a card in the grid.
    #[allow(clippy::too_many_arguments)]
    fn tile(&self, title: Rc<str>, subtitle: Rc<str>, art: impl Fn(f32) -> View<Message>, width: f32, pinned: bool, open: Message, more: Option<Sheet>) -> View<Message> {
        let colors = &self.colors;
        let mut trailing: Vec<View<Message>> = pinned.then(|| icon(icons::PUSH_PIN, 16.0, colors.accent)).into_iter().collect();
        trailing.extend(more.map(|more| IconButton::new(icons::MORE_VERT, l::LIB_MORE, colors.on_surface, Message::Show(more)).size(36.0, 18.0).bare().view()));
        if !self.grid {
            return list_item(title, Some(subtitle), Some(art(48.0)), trailing, colors, open);
        }
        let words = column(vec![text(title.clone(), TITLE_SMALL, colors.on_surface), text(subtitle, LABEL_MEDIUM, colors.on_surface_variant)]);
        let below = row(vec![words.weight(1.0).edges(4.0, 0.0, 0.0, 0.0), row(trailing).cross(Align::Center)]);
        column(vec![art(width - 8.0), below.fill_width().edges(0.0, 6.0, 0.0, 0.0).cross(Align::Center)])
            .padding(4.0, 4.0)
            .clip(RADIUS_SMALL)
            .ripple(colors.on_surface)
            .on_click(open)
            .role(Role::Button, title)
    }
}

/// A playlist's running time: "2 hr 31 min", "42 min".
fn total_length(ms: i64) -> String {
    let minutes = (ms + 30_000) / 60_000;
    if minutes >= 60 { fill(l::PL_TOTAL_HOURS, &[&(minutes / 60), &(minutes % 60)]) } else { fill(l::PL_TOTAL_MINUTES, &[&minutes.max(1)]) }
}

/// Whether the song can't be played at all any more. A saved one still can.
pub fn is_gone(entry: &Entry, here: &Here) -> bool {
    entry.track.as_ref().is_none_or(|track| entry.status == EntryStatus::Unavailable && !here.saved.has(&track.id))
}

/// `playableTracks`: what can play now, in order.
pub fn playable(entries: &[Entry], here: &Here) -> Vec<sources::Track> {
    entries.iter().filter(|entry| !is_gone(entry, here)).filter_map(|entry| entry.track.clone()).filter(|track| here.is_available(track)).collect()
}

pub fn own_playlist(page: &OwnPlaylist, here: &Here, version: u64, colors: &Colors) -> View<Message> {
    let count = page.list.entries.len();
    let selected = page.selected.len();
    let (page, here, colors) = (page.clone(), here.clone(), *colors);
    let list = list(version, 0.0, 1 + count, move |i| if i == 0 { header(&page, &here, &colors) } else { entry_row(&page, &here, i - 1, &colors) });
    if selected == 0 {
        return column(vec![list]);
    }
    let pill = row(vec![
        IconButton::new(icons::CLOSE, l::PL_CLEAR_SELECTION, colors.on_surface, Message::ClearSelection).bare().view(),
        text(fill(l::PL_SELECTED, &[&selected]), LABEL_LARGE, colors.on_surface),
        button(l::PL_ADD_TO, None, true, true, &colors, Message::AddSelected),
    ]);
    let pill = pill.padding(8.0, 0.0).gap(8.0).cross(Align::Center).glass(RADIUS_FULL, false);
    // Above the player bar, which would cover it.
    let place = Overlay { left: Some(0.0), right: Some(0.0), bottom: Some(BAR_SPACE + 16.0), top: None };
    column(vec![list, row(vec![pill]).main(Align::Center).overlay(place)])
}

fn header(page: &OwnPlaylist, here: &Here, colors: &Colors) -> View<Message> {
    let entries = &page.list.entries;
    let quiet = colors.on_surface_variant;
    let art: Vec<Rc<str>> = entries.iter().filter_map(|entry| entry.track.as_ref()?.artwork_url.as_deref()).take(4).map(Into::into).collect();
    let typed = |value: &Rc<str>, hint: &str, kind, color, wrap, change: fn(String) -> Message| {
        let plain = input(value.clone(), hint.into(), colors, change, None);
        let input = Input { kind, color, center: true, wrap, on_blur: Some(Message::PlaylistEdited), ..plain };
        View::new(Kind::Input(input)).weight(1.0).role(Role::Text, hint)
    };
    let wide = |view: View<Message>, top| row(vec![row(vec![view]).weight(1.0).max_width(520.0).edges(24.0, top, 24.0, 0.0)]).fill_width().main(Align::Center);
    let total: i64 = entries.iter().filter_map(|entry| entry.track.as_ref()).map(|track| track.duration_ms.max(0)).sum();
    let mut about = songs(entries.len()).to_string();
    if total > 0 {
        about += &format!(" · {}", total_length(total));
    }
    let songs: Arc<[sources::Track]> = playable(entries, here).into();
    let any = !songs.is_empty();
    let play = |shuffle| Message::PlayAll { tracks: songs.clone(), index: 0, shuffle };
    let mut buttons = vec![
        button(l::PL_PLAY, Some(icons::PLAY_ARROW), true, any, colors, play(false)),
        button(l::PL_SHUFFLE, Some(icons::SHUFFLE), false, any, colors, play(true)),
    ];
    let streamed: Vec<&sources::Track> = entries.iter().filter_map(|entry| entry.track.as_ref()).filter(|track| track.id.kind() != SourceKind::Local).collect();
    if here.saved.playlists.contains(&page.list.id) && !streamed.is_empty() {
        let saved = streamed.iter().filter(|track| here.saved.has(&track.id)).count();
        let words = if saved == streamed.len() { app::PL_SAVED_BADGE.into() } else { fill(app::PL_SAVING_BADGE, &[&saved, &streamed.len()]) };
        buttons.push(row(vec![saved_icon(colors), at(6.0, 0.0, 0.0, 0.0, text(words, LABEL_LARGE, colors.on_surface))]).cross(Align::Center));
    }
    buttons.push(IconButton::new(icons::MORE_HORIZ, l::PL_MORE, colors.on_surface, Message::Show(Sheet::Own(page.list.id.as_str().into()))).view());
    let mut children = vec![
        top_bar("", true, colors),
        at(0.0, 8.0, 0.0, 0.0, mosaic(&art, 200.0)),
        wide(typed(&page.name, l::PL_NAME, HEADLINE_MEDIUM, colors.on_surface, false, Message::PlaylistName), 20.0),
        wide(typed(&page.description, l::PL_DESCRIPTION_HINT, BODY_MEDIUM, quiet, true, Message::PlaylistDescription), 0.0),
        at(0.0, 4.0, 0.0, 0.0, text(about, LABEL_MEDIUM, quiet)),
        row(buttons).padding(0.0, 20.0).gap(12.0).cross(Align::Center),
    ];
    if entries.is_empty() {
        children.push(at(24.0, 24.0, 24.0, 24.0, text(l::PL_EMPTY, PLAIN, quiet)));
    }
    column(children).fill_width().cross(Align::Center)
}

/// `DragHandle` with the 8 dp around it.
pub(crate) fn drag_handle(rows: Range<usize>, colors: &Colors, on_move: impl Fn(usize, usize) -> Message + 'static, on_drop: Message) -> View<Message> {
    row(vec![icon(icons::DRAG_HANDLE, 24.0, colors.on_surface_variant)]).padding(8.0, 8.0).role(Role::Image, l::PL_REORDER).handle(rows, on_move, on_drop)
}

fn entry_row(page: &OwnPlaylist, here: &Here, i: usize, colors: &Colors) -> View<Message> {
    let entries = &page.list.entries;
    let entry = &entries[i];
    let track = entry.track.as_ref();
    let gone = is_gone(entry, here);
    let available = !gone && track.is_some_and(|track| here.is_available(track));
    let (title, subtitle) = match track {
        Some(track) if available => (&track.title, track.artist_names()),
        Some(track) if !gone => (&track.title, format!("{} · {}", track.artist_names(), l::PL_NOT_HERE)),
        _ => (track.map_or(&entry.source_title, |track| &track.title), format!("{} · {}", entry.source_artist, l::PL_UNAVAILABLE)),
    };
    let selected = page.selected.iter().any(|id| **id == *entry.id);
    let mark = |glyph: Icon, size, tint| row(vec![icon(glyph, size, tint)]).edges(0.0, 0.0, 6.0, 0.0);
    let mut trailing = Vec::new();
    if selected {
        trailing.push(mark(icons::CHECK_CIRCLE, 20.0, colors.accent));
    }
    if entry.status == EntryStatus::Uncertain {
        trailing.push(mark(icons::HELP_OUTLINE, 18.0, colors.on_surface_variant).role(Role::Image, l::PL_UNCERTAIN));
    }
    if track.is_some_and(|track| here.saved.has(&track.id)) {
        trailing.push(saved_icon(colors));
    }
    trailing.extend(track.and_then(|track| time(track, colors)));
    trailing.push(IconButton::new(icons::CLOSE, l::PL_REMOVE, colors.on_surface, Message::RemoveEntry(i)).size(36.0, 18.0).bare().view());
    // The first row of the list is the header.
    trailing.push(drag_handle(1..1 + entries.len(), colors, |from, to| Message::MoveEntry { from: from - 1, to: to - 1 }, Message::EntryMoved));
    let art = artwork(track.and_then(|track| cover(&track.artwork_url)), 8.0, 24.0).size(48.0, 48.0);
    let item = list_entry(title.as_str().into(), Some(subtitle.into()), Some(art), trailing, !available, colors);
    let item = item.on_click(Message::Entry(i)).on_hold(Message::SelectEntry(i)).on_delete(Message::RemoveEntry(i));
    let behind = if selected { colors.accent.with_alpha(0.18) } else { Rgba::TRANSPARENT };
    let item = row(vec![item.weight(1.0)]).clip(RADIUS_SMALL).background(Fill::solid(behind)).on_swipe(Message::RemoveEntry(i));
    in_list(item).key(key_of(&entry.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_fills_its_rows_and_breaks_at_labels() {
        assert_eq!((columns(100.0), columns(327.9), columns(328.0), columns(996.0)), (1, 1, 2, 6));
        let cells = [Cell::Label("a"), Cell::Playlist(0), Cell::Playlist(1), Cell::Playlist(2), Cell::Label("b"), Cell::Playlist(3)];
        assert_eq!(rows(&cells, 2), [0..1, 1..3, 3..4, 4..5, 5..6]);
        assert_eq!(rows(&cells, 1).len(), 6);
    }

    #[test]
    fn lengths_are_rounded_to_minutes() {
        assert_eq!((total_length(9_060_000), total_length(2_520_000), total_length(5_000)), ("2 hr 31 min".into(), "42 min".into(), "1 min".into()));
        assert_eq!((&*songs(1), &*songs(0)), ("1 song", "0 songs"));
    }
}
