// SPDX-License-Identifier: AGPL-3.0-or-later
//! The sheets and dialogs. In the Kotlin app each is part of a page and can end up partly under the player bar; here
//! they lie over everything.

use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::rc::Rc;

use blossom_library::Summary;
use blossom_library::shelf::Sort;
use blossom_sources as sources;
use blossom_ui::components::{button, chip, dialog, field, input, list_item, media_row, sheet};
use blossom_ui::icons::{self, Icon};
use blossom_ui::text::TITLE_LARGE;
use blossom_ui::theme::Colors;
use blossom_ui::view::{Input, Kind, Lazy, View, column, icon, row, text};

use crate::library::songs;
use crate::model::{Arrange, Destination, Library, Message, Naming, Sheet, Sleep, Step};
use crate::screens::{at, fill, queue};
use crate::{import, sync, unreleased};
use crate::strings::{app, importer as i, library as l, nowplaying as np, settings as s};

/// What the player has, for its two sheets.
pub struct Player<'a> {
    pub track: Option<&'a sources::Track>,
    pub queue: &'a std::sync::Arc<[sources::Track]>,
    pub index: Option<usize>,
    pub version: u64,
    pub sleep: Option<Sleep>,
}

fn title(words: &str, colors: &Colors) -> View<Message> {
    at(20.0, 8.0, 20.0, 8.0, text(words, TITLE_LARGE, colors.on_surface)).fill_width()
}

/// A `GlassListItem`, `side` dp from the edges of the sheet.
fn item(words: &str, about: Option<&str>, glyph: Option<Icon>, checked: bool, side: f32, colors: &Colors, message: Message) -> View<Message> {
    let leading = glyph.map(|glyph| icon(glyph, 24.0, colors.on_surface));
    let check = checked.then(|| icon(icons::CHECK, 24.0, colors.accent)).into_iter().collect();
    row(vec![list_item(words.into(), about.map(Into::into), leading, check, colors, message).weight(1.0)]).fill_width().padding(side, 0.0)
}

fn named(name: &Naming, state: &Library) -> (&'static str, &'static str, Option<String>) {
    match name {
        Naming::NewPlaylist(_) => (l::CREATE_TITLE, l::CREATE_OK, None),
        Naming::NewFolder(_) => (l::LIB_NEW_FOLDER, l::CREATE_OK, None),
        Naming::RenameFolder(id) => (l::LIB_RENAME_FOLDER, l::LIB_SAVE, state.organization.folder(id).map(|folder| folder.name.clone())),
        Naming::Duplicate(id) => (l::LIB_DUPLICATE, l::CREATE_OK, state.playlist(id).map(|list| fill(l::LIB_COPY_NAME, &[&list.name]))),
    }
}

/// What the dialog that asks for a name starts with.
pub fn first_name(name: &Naming, state: &Library) -> Rc<str> {
    named(name, state).2.unwrap_or_default().into()
}

fn ask_name(naming: &Naming, name: &Rc<str>, state: &Library, colors: &Colors) -> Vec<View<Message>> {
    let (title, confirm, _) = named(naming, state);
    let plain = input(name.clone(), l::CREATE_HINT.into(), colors, Message::Naming, Some(Message::Named));
    let typed = field(Input { focus: true, ..plain }, None, None, colors);
    let buttons = vec![button(l::PL_CANCEL, None, false, true, colors, Message::Dismiss), button(confirm, None, true, true, colors, Message::Named)];
    dialog(title.into(), None, Some(row(vec![typed.weight(1.0)]).fill_width()), buttons, colors, Message::Dismiss)
}

pub fn show(which: &Sheet, state: &Library, player: Player, colors: &Colors) -> Vec<View<Message>> {
    let menu = |words, glyph, message| item(words, None, Some(glyph), false, 8.0, colors, message);
    let play = |ids: Rc<[Rc<str>]>, shuffle| Message::PlayPlaylists { ids, shuffle };
    let content = match which {
        Sheet::Name(naming, name) => return ask_name(naming, name, state, colors),
        Sheet::Delete(id) => {
            let Some(list) = state.playlist(id) else { return Vec::new() };
            let words = format!("{}\n{}", list.name, l::PL_DELETE_TEXT);
            let buttons = vec![button(l::PL_CANCEL, None, false, true, colors, Message::Dismiss), button(l::PL_DELETE, None, true, true, colors, Message::DeletePlaylist(id.clone()))];
            return dialog(l::PL_DELETE_TITLE.into(), Some(words.into()), None, buttons, colors, Message::Dismiss);
        }
        Sheet::Add => vec![
            item(l::LIB_NEW_PLAYLIST, None, Some(icons::ADD), false, 0.0, colors, Message::Show(Sheet::Name(Naming::NewPlaylist([].into()), "".into()))),
            item(l::LIB_IMPORT, None, Some(icons::LINK), false, 0.0, colors, Message::Open(Destination::Import)),
        ],
        Sheet::Sort => {
            let sorts = [(Sort::Oldest, l::LIB_SORT_OLDEST), (Sort::Newest, l::LIB_SORT_NEWEST), (Sort::Updated, l::LIB_SORT_UPDATED), (Sort::Name, l::LIB_SORT_NAME), (Sort::Size, l::LIB_SORT_SIZE)];
            let choice = |(sort, label)| item(label, None, None, state.organization.sort == sort, 8.0, colors, Message::Arrange(Arrange::Sort(sort)));
            [title(l::LIB_SORT, colors)].into_iter().chain(sorts.map(choice)).collect()
        }
        Sheet::Playlist(id) => {
            let Some(list) = state.playlist(id) else { return Vec::new() };
            let pin = if state.organization.is_pinned(id) { l::LIB_UNPIN } else { l::LIB_PIN };
            let ids: Rc<[Rc<str>]> = [id.clone()].into();
            vec![
                title(&list.name, colors),
                menu(l::LIB_PLAY, icons::PLAY_ARROW, play(ids.clone(), false)),
                menu(l::LIB_SHUFFLE, icons::SHUFFLE, play(ids, true)),
                menu(pin, icons::PUSH_PIN, Message::Arrange(Arrange::Pin(id.clone()))),
                menu(l::LIB_MOVE_FOLDER, icons::FOLDER_OPEN, Message::Show(Sheet::MoveToFolder(id.clone()))),
                menu(l::LIB_DUPLICATE, icons::CONTENT_COPY, Message::Show(Sheet::Name(Naming::Duplicate(id.clone()), "".into()))),
                menu(l::PL_DELETE, icons::DELETE, Message::Show(Sheet::Delete(id.clone()))),
            ]
        }
        Sheet::MoveToFolder(id) => {
            let current = state.organization.folder_of(id);
            let to = |folder: Option<&str>| Message::Arrange(Arrange::Move { playlist: id.clone(), folder: folder.map(Into::into) });
            let new = Message::Show(Sheet::Name(Naming::NewFolder(Some(id.clone())), "".into()));
            let mut items = vec![title(l::LIB_MOVE_FOLDER, colors), menu(l::LIB_NEW_FOLDER, icons::CREATE_NEW_FOLDER, new)];
            items.extend(current.map(|_| menu(l::LIB_OUT_OF_FOLDER, icons::FOLDER_OFF, to(None))));
            let is_current = |id: &str| current.is_some_and(|folder| folder.id == id);
            items.extend(state.organization.folders.iter().map(|folder| item(&folder.name, None, Some(icons::FOLDER), is_current(&folder.id), 8.0, colors, to(Some(&folder.id)))));
            items
        }
        Sheet::Folder(id) => {
            let Some(folder) = state.organization.folder(id) else { return Vec::new() };
            let all = state.playlists.iter().flat_map(|all| all.iter());
            let ids: Rc<[Rc<str>]> = all.filter(|list| folder.playlists.contains(&list.id)).map(|list| list.id.as_str().into()).collect();
            vec![
                title(&folder.name, colors),
                menu(l::LIB_PLAY_ALL, icons::PLAY_ARROW, play(ids.clone(), false)),
                menu(l::LIB_SHUFFLE_ALL, icons::SHUFFLE, play(ids, true)),
                menu(l::LIB_RENAME_FOLDER, icons::EDIT, Message::Show(Sheet::Name(Naming::RenameFolder(id.clone()), "".into()))),
                item(l::LIB_DELETE_FOLDER, Some(l::LIB_DELETE_FOLDER_HINT), Some(icons::DELETE), false, 8.0, colors, Message::Arrange(Arrange::DeleteFolder(id.clone()))),
            ]
        }
        Sheet::Own(id) => {
            let saved = state.here.saved.playlists.contains(&**id);
            let save = if saved { app::MENU_REMOVE_DOWNLOAD } else { app::MENU_SAVE_OFFLINE };
            let refresh = state.playlist(id).filter(|list| list.origin.is_some()).map(|_| item(app::MENU_REFRESH_FROM_SOURCE, None, None, false, 0.0, colors, Message::Refetch(id.clone())));
            let mut items = vec![item(save, None, None, false, 0.0, colors, Message::SavePlaylist(id.clone(), !saved))];
            items.extend(refresh);
            items.extend([
                item(l::PL_DELETE, None, None, false, 0.0, colors, Message::Show(Sheet::Delete(id.clone()))),
            ]);
            items
        }
        Sheet::ImportInto => {
            let all: Rc<[Summary]> = state.playlists.clone().unwrap_or_default();
            let title = at(16.0, 8.0, 16.0, 8.0, text(i::IMPORT_PICK_PLAYLIST, TITLE_LARGE, colors.on_surface)).fill_width();
            let row = {
                let (all, colors) = (all.clone(), *colors);
                move |i: usize| list_item(all[i].name.as_str().into(), None, None, Vec::new(), &colors, Message::Import(Step::Into(all[i].id.as_str().into())))
            };
            vec![title, few(all.len(), 56.0, 0.0, row)]
        }
        Sheet::Replace(replacement) => import::replacement(replacement, colors),
        Sheet::Song(song) => unreleased::song_menu(song, colors, |words, message| item(words, None, None, false, 0.0, colors, message)),
        Sheet::LastFm => {
            let buttons = vec![button(s::SETTINGS_CANCEL, None, false, true, colors, Message::Dismiss), button(s::SETTINGS_DONE, None, true, true, colors, Message::LastFmApproved)];
            return dialog(s::SETTINGS_LASTFM.into(), Some(s::SETTINGS_LASTFM_APPROVE.into()), None, buttons, colors, Message::Dismiss);
        }
        Sheet::Token(token) => {
            let plain = input(token.clone(), s::SETTINGS_LISTENBRAINZ_TOKEN.into(), colors, Message::Token, Some(Message::SaveToken));
            let typed = field(Input { secret: true, focus: true, ..plain }, None, None, colors);
            let save = button(s::SETTINGS_SAVE, None, true, !token.trim().is_empty(), colors, Message::SaveToken);
            let buttons = vec![button(s::SETTINGS_CANCEL, None, false, true, colors, Message::Dismiss), save];
            return dialog(s::SETTINGS_LISTENBRAINZ.into(), None, Some(row(vec![typed.weight(1.0)]).fill_width()), buttons, colors, Message::Dismiss);
        }
        Sheet::Server(typed) => return sync::server(typed, colors),
        Sheet::ForgetDevice(id, name) => return sync::forget(id, name, colors),
        Sheet::RemoveSaved => {
            let buttons = vec![button(s::STORAGE_CANCEL, None, false, true, colors, Message::Dismiss), button(s::STORAGE_REMOVE_CONFIRM, None, true, true, colors, Message::RemoveSaved)];
            return dialog(s::STORAGE_REMOVE_TITLE.into(), Some(s::STORAGE_REMOVE_BODY.into()), None, buttons, colors, Message::Dismiss);
        }
        Sheet::AddTo(tracks) => {
            let all: Rc<[Summary]> = state.playlists.clone().unwrap_or_default();
            let new = Message::Show(Sheet::Name(Naming::NewPlaylist(tracks.clone()), "".into()));
            vec![title(l::ADD_SHEET_TITLE, colors), menu(l::ADD_SHEET_NEW, icons::ADD, new), choices(all, colors)]
        }
        Sheet::SleepTimer => {
            let choice = |label: Rc<str>, sleep, chosen| chip(label, None, chosen, colors, Message::Sleep(Some(sleep)));
            let mut choices: Vec<_> = [5, 10, 15, 30, 45, 60].map(|minutes| choice(fill(app::SLEEP_MINUTES, &[&minutes]).into(), Sleep::In(minutes), false)).into();
            choices.push(choice(app::SLEEP_END_OF_TRACK.into(), Sleep::EndOfSong, player.sleep == Some(Sleep::EndOfSong)));
            let (label, message) = if player.sleep.is_some() { (app::SLEEP_OFF, Message::Sleep(None)) } else { (app::SLEEP_CLOSE, Message::Dismiss) };
            let content = row(choices).gap(8.0).wrapped().fill_width();
            return dialog(app::SLEEP_TIMER.into(), None, Some(content), vec![button(label, None, false, true, colors, message)], colors, Message::Dismiss);
        }
        Sheet::Queue => vec![column(vec![queue(player.queue, player.index, player.version, colors).fill()]).fill_width().height(480.0)],
        Sheet::Player => {
            let Some(track) = player.track else { return Vec::new() };
            let plain = |words: &str, message| item(words, None, None, false, 0.0, colors, message);
            let mut items = vec![plain(app::MENU_ADD_TO_PLAYLIST, Message::Show(Sheet::AddTo([track.clone()].into())))];
            let sleep = match player.sleep {
                None => app::SLEEP_TIMER.into(),
                Some(Sleep::EndOfSong) => app::SLEEP_TIMER_END.into(),
                Some(Sleep::In(minutes)) => fill(app::SLEEP_TIMER_LEFT, &[&minutes]),
            };
            items.push(plain(&sleep, Message::Show(Sheet::SleepTimer)));
            if track.id.kind() != sources::SourceKind::Local {
                let kept = state.here.saved.states.contains_key(&track.id);
                items.push(plain(if kept { app::MENU_REMOVE_DOWNLOAD } else { app::MENU_SAVE_OFFLINE }, Message::SaveSong(!kept)));
            }
            items.extend(track.album.as_ref().and_then(|album| album.id.as_deref()).map(|id| plain(np::NP_GO_ALBUM, Message::Open(Destination::Album(id.into())))));
            items.extend(track.artists.first().and_then(|artist| artist.id.as_deref()).map(|id| plain(np::NP_GO_ARTIST, Message::Open(Destination::Artist(id.into())))));
            items.push(plain(np::NP_SHARE, Message::Share));
            items
        }
    };
    // One sheet can follow another; each comes up on its own.
    let kind = BuildHasherDefault::<DefaultHasher>::default().hash_one(std::mem::discriminant(which));
    sheet(content, kind, Message::Dismiss)
}

/// The playlists a song can go into: as high as they are, up to a point.
fn choices(all: Rc<[Summary]>, colors: &Colors) -> View<Message> {
    let (count, colors) = (all.len(), *colors);
    few(count, 64.0, 2.0, move |i| {
        let list = &all[i];
        media_row(list.name.as_str().into(), Some(songs(list.count)), None, None, Vec::new(), &colors, Message::AddTo(list.id.as_str().into()))
    })
}

/// A list as high as its rows are, up to a point.
fn few(count: usize, each: f32, gap: f32, item: impl Fn(usize) -> View<Message> + 'static) -> View<Message> {
    let height = (count as f32 * (each + gap) - gap).clamp(0.0, 400.0);
    let lazy = Lazy { version: 0, gap, end: 0.0, bar: Some(0.0), count: Rc::new(move |_| count), row: Rc::new(move |_, i| item(i)) };
    row(vec![View::new(Kind::Lazy(lazy)).weight(1.0).fill_height()]).fill_width().height(height).shrink().padding(8.0, 0.0)
}
