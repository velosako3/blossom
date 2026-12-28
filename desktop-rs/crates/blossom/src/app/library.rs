// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the app does with the library: playlists, likes, and what was listened to.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use blossom_library::op::{PlayEvent, now_ms};
use blossom_library::plays::{Now, Tracker, recover};
use blossom_library::shelf::Organization;
use blossom_library::{Library, NewEntry, Result, new_id};
use blossom_player::Command;
use blossom_shell::library::{is_gone, playable};
use blossom_shell::model::{Arrange, Destination, Message, Naming, OwnPlaylist, Segment, Sheet};
use blossom_shell::sheets::first_name;
use blossom_shell::strings::library as strings;
use blossom_sources::{SourceKind, Track};
use blossom_store::Properties;

use super::{App, Content, Wish};
use crate::files;
use crate::log;

pub(super) const ORGANIZATION: &str = "library.organize";
pub(super) const DEVICE: &str = "device.id";
/// The play that is under way, for when the app ends without warning.
const CHECKPOINT: &str = "stats.playCheckpoint";
const CHECKPOINT_EVERY: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(super) struct Shelves {
    db: Option<Library>,
    pub(super) shown: blossom_shell::model::Library,
    /// Whether what plays is liked.
    pub(super) liked: Option<bool>,
    tracker: Option<Tracker>,
    checkpoint_at: Option<Instant>,
    /// The playlist entry that is being dragged.
    carried: Option<Rc<str>>,
}

/// The public address of a song.
fn link(track: &Track) -> Option<String> {
    let id = track.id.source_id();
    match track.id.kind() {
        SourceKind::YoutubeMusic => Some(format!("https://music.youtube.com/watch?v={id}")),
        SourceKind::Youtube => Some(format!("https://www.youtube.com/watch?v={id}")),
        SourceKind::Tracker => Some(id.into()),
        SourceKind::Soundcloud | SourceKind::Untitled | SourceKind::Local => None,
    }
}

/// A number for a new folder in the digits and letters Kotlin's `toString(36)` uses.
fn folder_id() -> String {
    let mut number = u64::from_str_radix(&new_id().replace('-', "")[16..], 16).unwrap_or_default();
    let mut digits = Vec::new();
    while number > 0 {
        digits.push(char::from_digit((number % 36) as u32, 36).expect("a digit"));
        number /= 36;
    }
    digits.push('f');
    digits.iter().rev().collect()
}

impl App {
    /// Opens the library. The first time, that is a copy of the Kotlin app's, if that is installed.
    pub(super) fn open_library(&mut self, folder: &Path) {
        let path = folder.join("blossom.db");
        if !path.exists()
            && let Some(old) = files::kotlin_folder()
            && old.join("blossom.db").exists()
        {
            match std::fs::create_dir_all(folder).map_err(Into::into).and_then(|()| blossom_library::copy(&old.join("blossom.db"), &path)) {
                Ok(()) => {
                    self.preferences.take_over(&Properties::open(&old.join("preferences.properties")));
                    self.save_preferences();
                    log::line("copied the library of the installed blossom");
                }
                Err(e) => log::line(&format!("could not copy the library of the installed blossom: {e}")),
            }
        }
        let device = self.preferences.get(DEVICE).map(str::to_owned).unwrap_or_else(|| {
            let device = new_id();
            self.preferences.set(DEVICE, &device);
            self.save_preferences();
            device
        });
        match std::fs::create_dir_all(folder).map_err(Into::into).and_then(|()| Library::open(&path, &device)) {
            Ok(library) => {
                super::lyrics::forget_old(&path);
                self.library_path = Some(path);
                self.use_library(library, &device);
            }
            Err(e) => log::line(&format!("no library: {e}")),
        }
    }

    fn use_library(&mut self, library: Library, device: &str) {
        self.shelves.db = Some(library);
        self.shelves.tracker = Some(Tracker::new(device));
        let organization = self.preferences.get(ORGANIZATION).and_then(Organization::parse).unwrap_or_default();
        self.shelves.shown.organization = Rc::new(organization);
        if let Some(play) = self.preferences.get(CHECKPOINT).and_then(recover) {
            self.record(play);
        }
        self.library_changed();
    }

    /// Reads or changes the library, and reports what goes wrong.
    pub(super) fn with_library<T>(&mut self, work: impl FnOnce(&mut Library) -> Result<T>) -> Option<T> {
        let library = self.shelves.db.as_mut()?;
        let result = work(library).inspect_err(|e| log::line(&format!("library: {e}"))).ok();
        if library.take_written() {
            self.sync_soon();
        }
        result
    }

    /// Changes the library and shows what came of it.
    pub(super) fn change<T>(&mut self, work: impl FnOnce(&mut Library) -> Result<T>) -> Option<T> {
        let result = self.with_library(work);
        self.library_changed();
        self.save_what_was_added();
        result
    }

    pub(super) fn library_changed(&mut self) {
        if let Some(playlists) = self.with_library(|library| library.playlists()) {
            self.shelves.shown.playlists = Some(playlists.into());
        }
        if let Some(liked) = self.with_library(|library| library.liked()) {
            self.shelves.shown.liked = liked.into();
        }
        self.look_up_like();
        let open: Vec<Rc<str>> = self.pages.keys().filter_map(|page| if let Destination::Own(id) = page { Some(id.clone()) } else { None }).collect();
        open.iter().for_each(|id| self.load_own(id));
        self.version += 1;
    }

    pub(super) fn look_up_like(&mut self) {
        let id = self.state.current().map(|track| track.id.clone());
        self.shelves.liked = id.and_then(|id| self.with_library(|library| library.is_liked(&id)));
    }

    /// Reads the page of a playlist, and leaves it if the playlist is gone.
    pub(super) fn load_own(&mut self, id: &Rc<str>) {
        let page = Destination::Own(id.clone());
        let Some(list) = self.with_library(|library| library.playlist(id)) else { return };
        let Some(list) = list else {
            self.pages.remove(&page);
            if *self.navigator.current() == page {
                self.back();
            }
            return;
        };
        let mut shown = OwnPlaylist { name: list.name.as_str().into(), description: list.description.as_deref().unwrap_or_default().into(), selected: Rc::new([]), list: Rc::new(list) };
        if let Some(Content::Own(old)) = self.pages.remove(&page) {
            // What is being typed stays, unless the text it is to replace has changed.
            if old.list.name == shown.list.name {
                shown.name = old.name;
            }
            if old.list.description == shown.list.description {
                shown.description = old.description;
            }
            shown.selected = old.selected.iter().filter(|id| shown.list.entries.iter().any(|entry| *entry.id == ***id)).cloned().collect();
        }
        self.pages.insert(page, Content::Own(shown));
        self.version += 1;
    }

    fn own(&mut self) -> Option<&mut OwnPlaylist> {
        match self.pages.get_mut(self.navigator.current()) {
            Some(Content::Own(page)) => Some(page),
            _ => None,
        }
    }

    /// Writes down a name and a description that were typed.
    pub(super) fn save_typed(&mut self) {
        let Some(page) = self.own() else { return };
        let (id, name, description) = (page.list.id.clone(), page.name.trim().to_owned(), page.description.trim().to_owned());
        let description = Some(description).filter(|text| !text.is_empty());
        let renamed = !name.is_empty() && *page.name != *page.list.name;
        let described = description != page.list.description;
        if renamed {
            self.change(|library| library.rename_playlist(&id, &name));
        }
        if described {
            self.change(|library| library.set_description(&id, description));
        }
    }

    fn organize(&mut self, change: impl FnOnce(&mut Organization)) {
        let mut next = (*self.shelves.shown.organization).clone();
        change(&mut next);
        if next == *self.shelves.shown.organization {
            return;
        }
        let text = next.encode();
        self.shelves.shown.organization = Rc::new(next);
        self.preferences.set(ORGANIZATION, &text);
        self.save_preferences();
        self.publish(ORGANIZATION, &text);
        self.version += 1;
    }

    /// Writes down the change of a setting that follows you to other devices.
    pub(super) fn publish(&mut self, key: &str, value: &str) {
        self.wrote_setting(key, value);
        self.with_library(|library| library.change_setting(key, serde_json::json!(value).to_string()));
    }

    pub(super) fn add_to(&mut self, playlist: &str, tracks: &[Track]) {
        let entries: Vec<NewEntry> = tracks.iter().cloned().map(Into::into).collect();
        self.change(|library| library.add_entries(playlist, entries, None));
    }

    /// Does what the dialog with the name was opened for.
    fn named(&mut self) {
        let Some(Sheet::Name(naming, name)) = self.sheet.take() else { return };
        let name = name.trim();
        let or = |default: &str| if name.is_empty() { default.to_owned() } else { name.to_owned() };
        match naming {
            Naming::NewPlaylist(tracks) => {
                let name = or(strings::UNTITLED_PLAYLIST);
                let Some(id) = self.change(|library| library.create_playlist(&name, None, None)) else { return };
                if tracks.is_empty() {
                    self.go(Destination::Own(id.into()));
                } else {
                    self.add_to(&id, &tracks);
                }
            }
            Naming::NewFolder(playlist) => {
                let (id, name) = (folder_id(), or(strings::LIB_FOLDER_DEFAULT));
                self.organize(|all| {
                    all.new_folder(&id, &name);
                    if let Some(playlist) = &playlist {
                        all.move_to(playlist, Some(&id));
                    }
                });
            }
            Naming::RenameFolder(id) if !name.is_empty() => self.organize(|all| all.rename_folder(&id, name)),
            Naming::RenameFolder(_) => {}
            Naming::Duplicate(id) => {
                let name = or(&first_name(&Naming::Duplicate(id.clone()), &self.shelves.shown));
                let copy = self.change(|library| {
                    let Some(list) = library.playlist(&id)? else { return Ok(None) };
                    let copy = library.create_playlist(&name, list.description, None)?;
                    let entries = list.entries.into_iter().map(|entry| NewEntry {
                        track: entry.track,
                        status: entry.status,
                        source_title: entry.source_title,
                        source_artist: entry.source_artist,
                        confidence: entry.confidence,
                    });
                    library.add_entries(&copy, entries.collect(), None)?;
                    Ok(Some(copy))
                });
                let folder = self.shelves.shown.organization.folder_of(&id).map(|folder| folder.id.clone());
                if let (Some(Some(copy)), Some(folder)) = (copy, folder) {
                    self.organize(|all| all.move_to(&copy, Some(&folder)));
                }
            }
        }
    }

    fn arrange(&mut self, change: Arrange) {
        match change {
            Arrange::Pin(id) => self.organize(|all| all.toggle_pin(&id)),
            Arrange::Move { playlist, folder } => self.organize(|all| all.move_to(&playlist, folder.as_deref())),
            Arrange::Sort(sort) => self.organize(|all| all.sort = sort),
            Arrange::ToggleGrid => self.organize(|all| all.grid = !all.grid),
            Arrange::DeleteFolder(id) => {
                self.shelves.shown.folder.take_if(|open| *open == id);
                self.organize(|all| all.delete_folder(&id));
            }
        }
    }

    pub(super) fn library_message(&mut self, message: Message) {
        match message {
            Message::Show(sheet) => {
                self.sheet = Some(match sheet {
                    Sheet::Name(naming, name) if name.is_empty() => {
                        let name = first_name(&naming, &self.shelves.shown);
                        Sheet::Name(naming, name)
                    }
                    sheet => sheet,
                });
            }
            Message::Dismiss => self.sheet = None,
            Message::Naming(text) => {
                if let Some(Sheet::Name(_, name)) = &mut self.sheet {
                    *name = text.into();
                }
            }
            Message::Named => self.named(),
            Message::Segment(segment) => self.show_segment(segment),
            Message::FilterPlaylists(query) => {
                self.shelves.shown.query = query.into();
                self.version += 1;
            }
            Message::OpenFolder(folder) => {
                if folder.is_some() {
                    self.shelves.shown.query = "".into();
                }
                self.shelves.shown.folder = folder;
                self.version += 1;
            }
            Message::Arrange(change) => {
                self.sheet = None;
                self.arrange(change);
            }
            Message::PlayPlaylists { ids, shuffle } => {
                self.sheet = None;
                let lists = self.with_library(|library| ids.iter().map(|id| library.playlist(id)).collect::<Result<Vec<_>>>());
                let entries = lists.into_iter().flatten().flatten().flat_map(|list| list.entries);
                self.play(entries.filter_map(|entry| entry.track).collect(), 0, shuffle);
            }
            Message::DeletePlaylist(id) => {
                self.sheet = None;
                self.organize(|all| all.forget(&id));
                self.change(|library| library.delete_playlist(&id));
            }
            Message::AddTo(id) => {
                if let Some(Sheet::AddTo(tracks)) = self.sheet.take() {
                    self.add_to(&id, &tracks);
                }
            }
            Message::AddFolder => self.ask_for_folder(super::Event::Folder),
            Message::RemoveFolder(folder) => self.remove_folder(&folder),
            Message::SaveSong(save) => {
                self.sheet = None;
                self.save_song(save);
            }
            Message::SavePlaylist(id, save) => {
                self.sheet = None;
                self.save_playlist(&id, save);
            }
            Message::RemoveSaved => {
                self.sheet = None;
                self.remove_saved();
            }
            Message::Like(track) => _ = self.change(|library| library.like(track)),
            Message::ToggleLike => {
                if let Some(track) = self.state.current().cloned() {
                    self.change(|library| library.toggle_like(&track));
                }
            }
            Message::Share => {
                self.sheet = None;
                self.wishes.extend(self.state.current().and_then(link).map(Wish::Copy));
            }
            Message::PlaylistEdited => self.save_typed(),
            Message::EntryMoved => {
                let entry = self.shelves.carried.take();
                let Some((page, entry)) = self.own().zip(entry) else { return };
                let Some(to) = page.list.entries.iter().position(|e| *e.id == *entry) else { return };
                let id = page.list.id.clone();
                self.change(|library| library.move_entry(&id, &entry, to));
            }
            Message::RemoveEntry(i) => {
                let Some(page) = self.own() else { return };
                let Some(entry) = page.list.entries.get(i).map(|entry| entry.id.clone()) else { return };
                let id = page.list.id.clone();
                self.change(|library| library.remove_entry(&id, &entry));
            }
            message => self.page_message(message),
        }
    }

    /// What is clicked and typed on a playlist's page and isn't written down yet.
    fn page_message(&mut self, message: Message) {
        let mut carried = None;
        let here = self.shelves.shown.here.clone();
        let Some(page) = self.own() else { return };
        match message {
            Message::PlaylistName(text) => page.name = text.into(),
            Message::PlaylistDescription(text) => page.description = text.into(),
            Message::ClearSelection => page.selected = Rc::new([]),
            Message::MoveEntry { from, to } => {
                let entries = &mut Rc::make_mut(&mut page.list).entries;
                if from < entries.len() && to < entries.len() {
                    let entry = entries.remove(from);
                    carried = Some(entry.id.as_str().into());
                    entries.insert(to, entry);
                }
            }
            Message::SelectEntry(i) => select(page, i),
            Message::Entry(i) if !page.selected.is_empty() => select(page, i),
            Message::Entry(i) => {
                if let Some(entry) = page.list.entries.get(i).filter(|entry| is_gone(entry, &here)).cloned() {
                    let id = page.list.id.clone();
                    return self.look_for_replacement(&id, &entry, true);
                }
                let songs = playable(&page.list.entries, &here);
                let clicked = page.list.entries.get(i).and_then(|entry| playable(std::slice::from_ref(entry), &here).pop());
                if let Some(index) = clicked.and_then(|track| songs.iter().position(|song| *song == track)) {
                    self.play(songs, index, false);
                }
                return;
            }
            Message::AddSelected => {
                let chosen = page.list.entries.iter().filter(|entry| page.selected.iter().any(|id| **id == *entry.id));
                let tracks: Arc<[Track]> = chosen.filter_map(|entry| entry.track.clone()).collect();
                page.selected = Rc::new([]);
                self.sheet = Some(Sheet::AddTo(tracks));
            }
            _ => return,
        }
        self.shelves.carried = carried.or(self.shelves.carried.take());
        self.version += 1;
    }

    fn show_segment(&mut self, segment: Segment) {
        self.shelves.shown.segment = segment;
        self.version += 1;
    }

    fn play(&mut self, tracks: Vec<Track>, index: usize, shuffle: bool) {
        if !tracks.is_empty() {
            self.command(Command::SetQueue { tracks, index });
            self.command(Command::SetShuffle(shuffle));
        }
    }

    // Listening

    fn record(&mut self, play: PlayEvent) {
        let kept = play.clone();
        self.listened(&play);
        if self.shelves.db.is_none() {
            return;
        }
        if self.with_library(|library| library.record_play(play)).is_some() {
            self.preferences.remove(CHECKPOINT);
        } else {
            // Another try at the next start.
            self.preferences.set(CHECKPOINT, serde_json::json!(kept));
        }
        self.save_preferences();
        self.read_stats();
    }

    /// Takes note of what the player does.
    pub(super) fn listen(&mut self) {
        if self.is_unheard() {
            return;
        }
        let position = self.state.position;
        let now = Now {
            song: self.state.current().zip(self.state.index),
            sounding: self.state.playing && !position.buffering,
            position_ms: position.ms,
            duration_ms: position.duration_ms,
        };
        let Some(tracker) = &mut self.shelves.tracker else { return };
        let finished = tracker.see(now, now_ms());
        if now.sounding {
            self.shelves.checkpoint_at.get_or_insert_with(|| Instant::now() + CHECKPOINT_EVERY);
        } else {
            self.shelves.checkpoint_at = None;
        }
        if let Some(play) = finished {
            self.record(play);
        }
    }

    /// Ends the play that is under way.
    pub(super) fn finish_play(&mut self) {
        if let Some(play) = self.shelves.tracker.as_mut().and_then(|tracker| tracker.finish(now_ms())) {
            self.record(play);
        }
    }

    /// A song that came without a length has one once it plays.
    pub(super) fn learn_length(&mut self) {
        let known = self.state.position.duration_ms;
        let unknown = self.state.current().filter(|track| track.duration_ms <= 0 && known > 0).map(|track| track.id.clone());
        if let Some(id) = unknown.filter(|id| self.shelves.db.is_some() && self.learnt.insert(id.clone())) {
            self.change(|library| library.remember_length(&id, known));
        }
    }

    pub(super) fn keep_checkpoint(&mut self, now: Instant) {
        if self.shelves.checkpoint_at.take_if(|at| now >= *at).is_some()
            && let Some(play) = self.shelves.tracker.as_ref().and_then(|tracker| tracker.checkpoint(now_ms()))
        {
            self.shelves.checkpoint_at = Some(now + CHECKPOINT_EVERY);
            self.preferences.set(CHECKPOINT, serde_json::json!(play));
            self.save_preferences();
        }
    }

    pub(super) fn checkpoint_at(&self) -> Option<Instant> {
        self.shelves.checkpoint_at
    }

    /// The app is about to end.
    pub fn finish(&mut self) {
        self.save_typed();
        self.finish_play();
    }
}

fn select(page: &mut OwnPlaylist, i: usize) {
    let Some(entry) = page.list.entries.get(i) else { return };
    let id: Rc<str> = entry.id.as_str().into();
    page.selected = if page.selected.contains(&id) {
        page.selected.iter().filter(|other| **other != id).cloned().collect()
    } else {
        page.selected.iter().cloned().chain([id]).collect()
    };
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use blossom_shell::model::Page;
    use blossom_sources::{ArtistRef, TrackId};

    pub struct Folder(std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn app(name: &str) -> (App, Folder) {
        let folder = Folder(std::env::temp_dir().join(format!("blossom-app-{name}-{}", std::process::id())));
        let mut app = App::new(Properties::open(&folder.0.join("preferences.properties")), true, Instant::now(), |_| {});
        std::fs::create_dir_all(&folder.0).unwrap();
        let library = Library::open(&folder.0.join("blossom.db"), "dev").unwrap();
        app.use_library(library, "dev");
        (app, folder)
    }

    pub fn track(n: usize) -> Track {
        Track {
            id: TrackId::new(SourceKind::YoutubeMusic, &format!("v{n}")),
            title: format!("Song {n}"),
            artists: vec![ArtistRef::named("Artist")],
            album: None,
            duration_ms: 0,
            artwork_url: None,
            explicit: false,
        }
    }

    fn new_playlist(app: &mut App, name: &str, tracks: usize) -> Rc<str> {
        app.message(Message::Show(Sheet::Name(Naming::NewPlaylist((0..tracks).map(track).collect()), "".into())));
        app.message(Message::Naming(name.into()));
        app.message(Message::Named);
        let all = app.shelves.shown.playlists.clone().unwrap();
        all.iter().max_by_key(|list| list.created_at).unwrap().id.as_str().into()
    }

    fn titles(app: &mut App) -> Vec<String> {
        app.own().unwrap().list.entries.iter().map(|entry| entry.source_title.clone()).collect()
    }

    #[test]
    fn a_playlist_is_made_renamed_reordered_and_deleted() {
        let (mut app, _folder) = app("playlist");
        app.message(Message::Go(Page::Library));
        let id = new_playlist(&mut app, "  Mix ", 3);
        assert_eq!(*app.navigator.current(), Destination::Top(Page::Library), "songs were added, so there is nothing to look at");
        app.message(Message::Open(Destination::Own(id.clone())));
        app.message(Message::PlaylistName("Better".into()));
        app.message(Message::PlaylistDescription("two\nlines ".into()));
        app.message(Message::MoveEntry { from: 0, to: 1 });
        app.message(Message::MoveEntry { from: 1, to: 2 });
        app.message(Message::EntryMoved);
        assert_eq!(titles(&mut app), ["Song 1", "Song 2", "Song 0"]);
        assert_eq!(&*app.own().unwrap().name, "Better", "typed text survives other changes");
        // Leaving the page is enough to keep what was typed.
        app.message(Message::Back);
        app.message(Message::Open(Destination::Own(id.clone())));
        let list = app.own().unwrap().list.clone();
        assert_eq!((list.name.as_str(), list.description.as_deref()), ("Better", Some("two\nlines")));
        app.message(Message::RemoveEntry(0));
        assert_eq!(titles(&mut app), ["Song 2", "Song 0"]);
        app.message(Message::SelectEntry(1));
        app.message(Message::Entry(0));
        app.message(Message::Entry(1));
        app.message(Message::AddSelected);
        assert_eq!(app.sheet, Some(Sheet::AddTo([track(2)].into())));
        app.message(Message::AddTo(id.clone()));
        assert_eq!(titles(&mut app), ["Song 2", "Song 0", "Song 2"]);
        app.message(Message::Show(Sheet::Delete(id.clone())));
        app.message(Message::DeletePlaylist(id));
        assert_eq!((app.navigator.current(), &app.sheet), (&Destination::Top(Page::Library), &None));
        assert!(app.shelves.shown.playlists.as_ref().unwrap().is_empty());
    }

    #[test]
    fn folders_and_copies_are_kept_for_the_next_start() {
        let (mut app, folder) = app("folders");
        let id = new_playlist(&mut app, "Mix", 2);
        app.message(Message::Show(Sheet::Name(Naming::NewFolder(Some(id.clone())), "".into())));
        app.message(Message::Named);
        app.message(Message::Show(Sheet::Name(Naming::Duplicate(id.clone()), "".into())));
        assert_eq!(app.sheet, Some(Sheet::Name(Naming::Duplicate(id.clone()), "Mix (copy)".into())));
        app.message(Message::Named);
        app.message(Message::Arrange(Arrange::Pin(id.clone())));
        let organization = Organization::parse(Properties::open(&folder.0.join("preferences.properties")).get(ORGANIZATION).unwrap()).unwrap();
        assert_eq!((organization.folders[0].name.as_str(), organization.folders[0].playlists.len()), ("My folder", 2));
        assert!(organization.is_pinned(&id));
        let stored = app.with_library(|library| library.setting(ORGANIZATION)).unwrap().unwrap();
        assert_eq!(serde_json::from_str::<String>(&stored).unwrap(), organization.encode());
        let folder = organization.folders[0].id.as_str().into();
        app.message(Message::OpenFolder(Some(folder)));
        app.message(Message::Arrange(Arrange::DeleteFolder(organization.folders[0].id.as_str().into())));
        assert_eq!(app.shelves.shown.folder, None);
    }

    #[test]
    fn listening_is_recorded_also_after_a_crash() {
        let (mut app, folder) = app("plays");
        app.state.queue = [track(1)].into();
        app.state.index = Some(0);
        app.look_up_like();
        assert_eq!(app.shelves.liked, Some(false));
        app.message(Message::ToggleLike);
        assert_eq!((app.shelves.liked, app.shelves.shown.liked.len()), (Some(true), 1));
        app.state.playing = true;
        app.state.position.duration_ms = 200_000;
        app.learn_length();
        app.listen();
        std::thread::sleep(Duration::from_millis(5));
        app.keep_checkpoint(Instant::now() + CHECKPOINT_EVERY * 2);
        let preferences = Properties::open(&folder.0.join("preferences.properties"));
        assert!(preferences.get(CHECKPOINT).is_some());
        drop(app);
        let mut app = App::new(preferences, true, Instant::now(), |_| {});
        app.use_library(Library::open(&folder.0.join("blossom.db"), "dev").unwrap(), "dev");
        let plays = app.with_library(|library| library.plays(0, i64::MAX)).unwrap();
        assert!(plays.len() == 1 && plays[0].played_ms > 0 && !plays[0].counted);
        assert_eq!(app.preferences.get(CHECKPOINT), None);
        assert_eq!(app.shelves.shown.liked[0].duration_ms, 200_000);
    }

    #[test]
    fn folder_ids_look_like_kotlins() {
        let id = folder_id();
        assert!(id.starts_with('f') && id.len() > 5 && id.chars().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()), "{id}");
    }
}
