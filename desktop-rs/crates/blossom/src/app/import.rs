// SPDX-License-Identifier: AGPL-3.0-or-later
//! Imports, and other songs for what an import didn't find or what is gone. The database is only touched here, on the
//! thread that draws; what waits for the network runs on others and reports back.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use blossom_library::Entry;
use blossom_library::import::{Failure, Job, Pending, Stage, Target, native};
use blossom_library::matcher::{self, Match};
use blossom_library::op::EntryStatus;
use blossom_offline::Reason;
use blossom_shell::import::{Import, State};
use blossom_shell::model::{Destination, Message, Replacement, Sheet, Step};
use blossom_sources::import::{ImportError, ImportedPlaylist};
use blossom_sources::links::{Link, Service};
use blossom_sources::{SourceKind, Track, TrackId};

use super::{App, Event, Wish};
use crate::log;
use crate::online::Online;

/// How many songs are matched before they are written.
const WINDOW: usize = 50;
const AT_ONCE: usize = 4;
/// The network gets another try after each of these; then the import goes on at the next start.
const TRIES: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(8), Duration::from_secs(30)];
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
pub(super) const SAVE_UNTITLED: &str = "untitledAutoSaveOffline";

/// What a thread that worked for an import found. None if the network didn't answer.
pub enum Progress {
    Read(Option<Result<ImportedPlaylist, Failure>>),
    Matched(Option<Vec<(Pending, Match)>>),
}

/// Whether an entry's link still leads somewhere.
pub struct Checked {
    playlist: Arc<str>,
    answers: Vec<(String, Track, EntryStatus, bool)>,
}

#[derive(Default)]
pub(super) struct Importing {
    page: Import,
    /// The import the page shows.
    job: Option<String>,
    running: HashSet<String>,
    /// When the links of these entries were tried.
    checked: HashMap<String, Instant>,
}

/// Tries again after a while as long as the network fails.
fn retrying<T>(mut work: impl FnMut() -> Option<T>) -> Option<T> {
    for pause in TRIES {
        if let Some(done) = work() {
            return Some(done);
        }
        std::thread::sleep(pause);
    }
    work()
}

fn read(online: &Online, link: &Link) -> Option<Result<ImportedPlaylist, Failure>> {
    retrying(|| match online.import(link) {
        Ok(playlist) => Some(Ok(playlist)),
        Err(ImportError::NeedsLogin) => Some(Err(Failure::NeedsLogin)),
        Err(ImportError::NotFound) => Some(Err(Failure::NotFound)),
        Err(ImportError::Unsupported(why)) => {
            log::line(&format!("can't import this: {why}"));
            Some(Err(Failure::Unsupported))
        }
        Err(ImportError::Failed(why)) => {
            log::line(&format!("could not read what is to be imported: {why}"));
            None
        }
    })
}

/// The best match for each song, a few at a time.
fn find(online: &Online, window: Vec<Pending>) -> Option<Vec<(Pending, Match)>> {
    let look = |(_, song): &Pending| match &song.native {
        Some(track) => Some(native(track.clone())),
        None => {
            let query = format!("{} {}", song.title, song.artists.join(", "));
            online.songs(&query).map(|found| matcher::find(song, found))
        }
    };
    retrying(|| {
        let mut found = Vec::with_capacity(window.len());
        for some in window.chunks(AT_ONCE) {
            let answers: Option<Vec<Match>> = std::thread::scope(|scope| {
                let threads: Vec<_> = some.iter().map(|song| scope.spawn(|| look(song))).collect();
                threads.into_iter().map(|thread| thread.join().ok().flatten()).collect()
            });
            found.extend(answers?);
        }
        Some(found)
    })
    .map(|found| window.into_iter().zip(found).collect())
}

impl App {
    /// Goes on with every import that was under way when the app ended.
    pub(super) fn resume_imports(&mut self) {
        for job in self.with_library(|library| library.unfinished_imports()).unwrap_or_default() {
            self.go_on(&job);
        }
    }

    pub(super) fn import_page(&self) -> Import {
        Import { has_playlists: self.shelves.shown.playlists.as_ref().is_some_and(|all| !all.is_empty()), ..self.importing.page.clone() }
    }

    /// Asks the window what is on the clipboard, for the page that opens.
    pub(super) fn look_at_clipboard(&mut self) {
        self.wishes.push(Wish::ReadClipboard);
    }

    pub fn clipboard(&mut self, text: Option<String>) {
        self.importing.page.clipboard = text.as_deref().and_then(Link::detect);
        self.version += 1;
    }

    fn typed(&mut self, text: String) {
        let page = &mut self.importing.page;
        page.text = text.as_str().into();
        if !matches!(page.state, State::Running { .. }) {
            page.state = match Link::detect(&text) {
                _ if text.trim().is_empty() => State::Idle,
                Some(link) => State::Detected(link),
                None => State::NotALink,
            };
        }
    }

    fn take_step(&mut self, step: Step) {
        let name = Some(self.importing.page.name.trim().to_owned()).filter(|name| !name.is_empty());
        match (step, self.importing.page.state.clone()) {
            (Step::New, State::Detected(link)) => {
                let all = self.shelves.shown.playlists.clone().unwrap_or_default();
                match all.iter().find(|list| list.origin.as_ref().is_some_and(|origin| origin.url == link.url)) {
                    Some(same) => self.importing.page.state = State::Duplicate { link, id: same.id.as_str().into(), name: same.name.as_str().into() },
                    None => self.begin(link, &Target::New { name }),
                }
            }
            (Step::Into(id), State::Detected(link)) => self.begin(link, &Target::Existing { id: id.to_string() }),
            (Step::Update, State::Duplicate { link, id, .. }) => self.begin(link, &Target::Update { id: id.to_string() }),
            (Step::Copy, State::Duplicate { link, .. }) => self.begin(link, &Target::New { name: None }),
            (Step::Reset, _) => {
                self.importing.job = None;
                self.importing.page = Import::default();
            }
            _ => {}
        }
    }

    fn begin(&mut self, link: Link, target: &Target) {
        let Some(id) = self.with_library(|library| library.start_import(&link.url, link.service, target)) else { return };
        self.importing.job = Some(id.clone());
        self.importing.page = Import { state: State::Running { link, job: None }, ..Import::default() };
        self.go_on(&id);
    }

    fn job(&mut self, id: &str) -> Option<Job> {
        self.with_library(|library| library.import(id))?
    }

    /// Starts the next piece of work for an import, unless something still works on it.
    fn go_on(&mut self, id: &str) {
        if self.services.is_none() || !self.importing.running.insert(id.to_owned()) {
            return;
        }
        let Some(job) = self.job(id) else { return self.stop(id) };
        let (key, url) = (id.to_owned(), job.url.clone());
        match job.stage {
            Stage::Reading => match Link::detect(&url) {
                Some(link) => self.ask(move |online| Progress::Read(read(online, &link)), move |read| Event::Import(key, read)),
                None => self.imported(id.to_owned(), Progress::Read(Some(Err(Failure::Unsupported)))),
            },
            Stage::Matching => {
                let window = self.with_library(|library| library.pending_imports(id, WINDOW)).unwrap_or_default();
                if window.is_empty() {
                    self.with_library(|library| library.finish_import(id));
                    self.stop(id);
                } else {
                    self.ask(move |online| Progress::Matched(find(online, window)), move |found| Event::Import(key, found));
                }
            }
            Stage::Done | Stage::Failed(_) => self.stop(id),
        }
        self.show_import();
    }

    fn stop(&mut self, id: &str) {
        self.importing.running.remove(id);
    }

    /// Writes down what a thread found, and goes on.
    pub(super) fn imported(&mut self, id: String, progress: Progress) {
        self.stop(&id);
        let Some(job) = self.job(&id) else { return };
        let written = match progress {
            // The next start tries again.
            Progress::Read(None) | Progress::Matched(None) => None,
            Progress::Read(Some(Ok(source))) => self.change(|library| library.import_was_read(&job, source)),
            Progress::Read(Some(Err(why))) => self.with_library(|library| library.fail_import(&id, why)),
            Progress::Matched(Some(found)) => {
                let Some(playlist) = &job.playlist else { return };
                let tracks: Vec<Track> = found.iter().filter(|(_, found)| found.status == EntryStatus::Matched).filter_map(|(_, found)| found.track.clone()).collect();
                let written = self.change(|library| library.write_imports(&id, playlist, found));
                if job.service == Service::Untitled && written.is_some() {
                    self.keep_untitled(&tracks);
                }
                written
            }
        };
        match written {
            Some(()) => self.go_on(&id),
            None => self.show_import(),
        }
    }

    pub(super) fn saves_untitled(&self) -> bool {
        self.preferences.get(SAVE_UNTITLED) != Some("false")
    }

    /// Links of untitled can vanish, so its songs are saved as they come in.
    fn keep_untitled(&self, tracks: &[Track]) {
        let tracks: Vec<Track> = tracks.iter().filter(|track| track.id.kind() == SourceKind::Untitled).cloned().collect();
        if self.saves_untitled() && !tracks.is_empty() {
            self.with_saved(|saved| saved.save(&tracks, &Reason::Untitled));
        }
    }

    /// Brings the page up to date with its import.
    fn show_import(&mut self) {
        let Some(id) = self.importing.job.clone() else { return };
        let Some(job) = self.job(&id) else { return };
        self.show_imported(&job);
        let page = &mut self.importing.page;
        let (State::Running { link, .. } | State::Done { link, .. }) = &page.state else { return };
        let link = link.clone();
        page.state = match job.stage {
            Stage::Done => State::Done { link, job },
            Stage::Failed(why) => State::Failed(why),
            Stage::Reading | Stage::Matching => State::Running { link, job: Some(job) },
        };
        self.version += 1;
    }

    fn show_imported(&mut self, job: &Job) {
        let list = job.playlist.as_ref().and_then(|playlist| self.with_library(|library| library.playlist(playlist))?);
        let entries: Vec<Entry> = list.map(|list| list.entries).unwrap_or_default().into_iter().filter(|entry| entry.added_at >= job.created_at).collect();
        self.importing.page.entries = entries.into();
    }

    pub(super) fn import_message(&mut self, message: Message) {
        match message {
            Message::ImportText(text) => self.typed(text),
            Message::ImportName(name) => self.importing.page.name = name.into(),
            Message::Import(step) => {
                self.sheet = None;
                self.take_step(step);
            }
            Message::FixImport(i) => {
                let page = &self.importing.page;
                let (State::Running { link, job: Some(job) } | State::Done { link, job }) = &page.state else { return };
                let (Some(entry), Some(playlist)) = (page.entries.get(i).cloned(), job.playlist.clone()) else { return };
                let untitled = link.service == Service::Untitled || entry.track.as_ref().is_some_and(|track| track.id.kind() == SourceKind::Untitled);
                self.look_for_replacement(&playlist, &entry, untitled);
            }
            Message::ReplaceWith(track) => {
                let Some(Sheet::Replace(for_)) = self.sheet.take() else { return };
                self.change(|library| library.replace_track(&for_.playlist, &for_.entry, track, EntryStatus::Matched));
                self.show_import();
            }
            Message::Refetch(id) => {
                let link = self.shelves.shown.playlist(&id).and_then(|list| Link::detect(&list.origin.as_ref()?.url));
                if let Some(link) = link {
                    self.begin(link, &Target::Update { id: id.to_string() });
                    self.go(Destination::Import);
                }
            }
            _ => return,
        }
        self.version += 1;
    }

    /// Opens the sheet with songs that could take the place of an entry.
    pub(super) fn look_for_replacement(&mut self, playlist: &str, entry: &Entry, uploads: bool) {
        let title = entry.track.as_ref().map_or(&entry.source_title, |track| &track.title).as_str().into();
        self.sheet = Some(Sheet::Replace(Replacement { playlist: playlist.into(), entry: entry.id.as_str().into(), title, uploads, found: None }));
        let query = format!("{} {}", entry.source_artist, entry.source_title).trim().to_owned();
        let id = entry.id.clone();
        self.ask(move |online| online.replacements(&query, uploads), move |found| Event::Replacements(id, found));
    }

    pub(super) fn replacements_found(&mut self, entry: &str, found: Vec<Track>) {
        if let Some(Sheet::Replace(for_)) = &mut self.sheet
            && *for_.entry == *entry
        {
            // One and the same can be found twice.
            let mut seen: HashSet<TrackId> = HashSet::new();
            for_.found = Some(found.into_iter().filter(|track| seen.insert(track.id.clone())).collect());
        }
    }

    /// Songs of untitled and SoundCloud can vanish: their links are tried when a playlist opens, once a day at most.
    pub(super) fn check_links(&mut self, playlist: &str) {
        if !self.shelves.shown.here.online {
            return;
        }
        let Some(Some(list)) = self.with_library(|library| library.playlist(playlist)) else { return };
        let vanishes = |track: &Track| matches!(track.id.kind(), SourceKind::Untitled | SourceKind::Soundcloud);
        let checked = &self.importing.checked;
        let due = |entry: &Entry| checked.get(&entry.id).is_none_or(|at| at.elapsed() >= DAY);
        let entries: Vec<_> = list.entries.into_iter().filter(due).filter_map(|entry| Some((entry.id, entry.track.filter(vanishes)?, entry.status))).collect();
        if entries.is_empty() {
            return;
        }
        let playlist: Arc<str> = playlist.into();
        self.ask(
            move |online| {
                let answers = entries.into_iter().filter_map(|(id, track, status)| Some((id, online.is_there(&track.id)?, track, status)));
                Checked { answers: answers.map(|(id, there, track, status)| (id, track, status, there)).collect(), playlist }
            },
            Event::Links,
        );
    }

    pub(super) fn links_checked(&mut self, checked: Checked) {
        let now = Instant::now();
        let mut changed = Vec::new();
        for (id, track, status, there) in checked.answers {
            self.importing.checked.insert(id.clone(), now);
            match (there, status) {
                (false, EntryStatus::Matched | EntryStatus::Uncertain) => changed.push((id, track, EntryStatus::Unavailable)),
                (true, EntryStatus::Unavailable) => changed.push((id, track, EntryStatus::Matched)),
                _ => {}
            }
        }
        if !changed.is_empty() {
            self.change(|library| changed.into_iter().try_for_each(|(id, track, status)| library.replace_track(&checked.playlist, &id, track, status)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use blossom_library::NewEntry;
    use blossom_shell::model::Page;
    use blossom_sources::PlaylistOrigin;
    use blossom_sources::import::ImportedTrack;

    use super::*;
    use crate::app::library::tests::{app, track};

    const URL: &str = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";

    fn source(songs: usize) -> ImportedPlaylist {
        let song = |n: usize| ImportedTrack { title: format!("Song {n}"), artists: vec!["Artist".into()], duration_ms: None, isrc: None, native: None, album: None, source_key: None };
        ImportedPlaylist { name: "Theirs".into(), description: None, origin: PlaylistOrigin { source: None, service: "SPOTIFY".into(), url: URL.into() }, tracks: (0..songs).map(song).collect() }
    }

    /// Does what the threads would, without a network: every third song isn't found.
    fn run(app: &mut App, songs: usize) {
        let id = app.importing.job.clone().unwrap();
        app.imported(id.clone(), Progress::Read(Some(Ok(source(songs)))));
        loop {
            let window = app.with_library(|library| library.pending_imports(&id, WINDOW)).unwrap();
            if window.is_empty() {
                break;
            }
            let found = window.into_iter().map(|(n, song)| {
                let found = if n % 3 == 2 { matcher::find(&song, Vec::new()) } else { native(track(n as usize)) };
                ((n, song), found)
            });
            app.imported(id.clone(), Progress::Matched(Some(found.collect())));
        }
        app.with_library(|library| library.finish_import(&id));
        app.show_import();
    }

    #[test]
    fn a_link_becomes_a_playlist_and_later_updates_it() {
        let (mut app, _folder) = app("import");
        app.message(Message::Go(Page::Library));
        app.message(Message::Open(Destination::Import));
        app.clipboard(Some(format!("{URL}?si=abc")));
        assert_eq!(app.import_page().clipboard.unwrap().url, URL);
        app.message(Message::ImportText("not a link".into()));
        assert_eq!(app.importing.page.state, State::NotALink);
        app.message(Message::ImportText(format!("{URL}?si=abc")));
        app.message(Message::ImportName(" Mine ".into()));
        app.message(Message::Import(Step::New));
        assert!(matches!(app.importing.page.state, State::Running { job: None, .. }));
        app.view();
        run(&mut app, 60);
        let State::Done { job, .. } = &app.importing.page.state else { panic!("{:?}", app.importing.page.state) };
        assert_eq!((job.total, job.done, job.attention), (Some(60), 60, 20));
        let playlist: Rc<str> = job.playlist.clone().unwrap().into();
        let page = app.import_page();
        assert_eq!((page.entries.len(), app.shelves.shown.playlist(&playlist).unwrap().name.as_str()), (60, "Mine"));
        app.view();

        // One that wasn't found gets a song by hand.
        app.message(Message::FixImport(2));
        assert!(matches!(&app.sheet, Some(Sheet::Replace(Replacement { found: None, uploads: false, title, .. })) if &**title == "Song 2"));
        let entry = page.entries[2].id.clone();
        app.replacements_found(&entry, vec![track(7), track(7), track(8)]);
        assert!(matches!(&app.sheet, Some(Sheet::Replace(Replacement { found: Some(found), .. })) if found.len() == 2));
        app.view();
        app.message(Message::ReplaceWith(track(7)));
        assert_eq!((app.importing.page.entries[2].status, app.importing.page.entries[2].track.clone()), (EntryStatus::Matched, Some(track(7))));

        // The same link again: only what is new is added.
        app.message(Message::Import(Step::Reset));
        app.message(Message::ImportText(URL.into()));
        app.message(Message::Import(Step::New));
        assert!(matches!(&app.importing.page.state, State::Duplicate { id, .. } if *id == playlist));
        app.message(Message::Import(Step::Update));
        run(&mut app, 63);
        let State::Done { job, .. } = &app.importing.page.state else { panic!() };
        assert_eq!((job.total, app.shelves.shown.playlist(&playlist).unwrap().count), (Some(3), 63));
        app.message(Message::Refetch(playlist));
        assert!(matches!(app.importing.page.state, State::Running { .. }));
    }

    #[test]
    fn links_that_vanish_are_marked_and_come_back() {
        let (mut app, _folder) = app("links");
        let song = Track { id: TrackId::new(SourceKind::Untitled, "x"), ..track(1) };
        let entry = NewEntry::from(song.clone());
        let id = app.change(|library| library.create_playlist("Mix", None, None)).unwrap();
        let entry = app.change(|library| library.add_entries(&id, vec![entry], None)).unwrap().remove(0);
        for (there, before, after) in [(false, EntryStatus::Matched, EntryStatus::Unavailable), (true, EntryStatus::Unavailable, EntryStatus::Matched)] {
            app.links_checked(Checked { playlist: id.as_str().into(), answers: vec![(entry.clone(), song.clone(), before, there)] });
            let list = app.with_library(|library| library.playlist(&id)).unwrap().unwrap();
            assert_eq!(list.entries[0].status, after);
        }
        assert!(app.importing.checked.contains_key(&entry));
    }
}
