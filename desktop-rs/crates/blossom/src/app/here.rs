// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is on this device: music files in your folders, saved songs, and what the pages show without a network.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use blossom_library::Summary;
use blossom_library::op::now_ms;
use blossom_local::Local;
use blossom_offline::{Change, Offline, Reason, Settings, Setup};
use blossom_player::Command;
use blossom_shell::model::{Load, OfflineHome, Results};
use blossom_sources::{AudioQuality, Track};
use blossom_store::Secrets;
use reqwest::blocking::Client;

use super::{App, Event};
use crate::online::Online;
use crate::{files, log, network};

const FOLDERS: &str = "local.folders";
const WIFI_ONLY: &str = "offline.wifiOnly";
const QUALITY: &str = "offline.quality";
const LIMIT: &str = "offline.limitBytes";
const QUALITIES: [(AudioQuality, &str); 3] = [(AudioQuality::Low, "LOW"), (AudioQuality::Normal, "NORMAL"), (AudioQuality::High, "HIGH")];
const NOTICE: Duration = Duration::from_secs(6);
const MONTH_MS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Default)]
pub(super) struct Device {
    pub saved: Option<Offline>,
    local: Option<Local>,
    /// How long the notice that there is no network stays.
    pub notice_until: Option<Instant>,
    /// Made when it is looked at.
    home: Option<OfflineHome>,
}

impl App {
    /// Once there is a library. Reading folders and going on with downloads happens on threads.
    pub(super) fn use_device(&mut self, data: &Path, secrets: Arc<Secrets>, http: Client, online: &Arc<Online>) {
        let send = self.send.clone();
        let local = Local::new(data.join("artwork"), move || send(Event::Local));
        let folders = self.folders();
        self.shelves.shown.here.folders = folders.iter().map(|folder| Rc::from(folder.as_str())).collect();
        if !folders.is_empty() {
            local.set_folders(folders.into_iter().map(PathBuf::from).collect());
        }
        let (finder, send) = (online.clone(), self.send.clone());
        let setup = Setup {
            database: data.join("blossom.db"),
            folder: data.join("offline"),
            secrets,
            http,
            settings: self.offline_settings(),
            find: Box::new(move |track, quality, fresh| finder.stream(track, quality, fresh)),
            changed: Box::new(move |change| send(Event::Saved(change))),
        };
        let saved = self.library_path.as_ref().and_then(|_| Offline::open(setup).inspect_err(|e| log::line(&format!("no saved songs: {e}"))).ok());
        online.use_files(saved.clone(), local.clone());
        if let Some(saved) = &saved {
            saved.begin(files::kotlin_folder().map(|folder| folder.join("offline")));
        }
        self.device.local = Some(local);
        self.device.saved = saved;
        self.saved_changed(Change::Songs);
        let send = self.send.clone();
        network::watch(move |online| send(Event::Network(online)));
    }

    fn folders(&self) -> Vec<String> {
        self.preferences.get(FOLDERS).and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default()
    }

    fn set_folders(&mut self, folders: Vec<String>) {
        self.preferences.set(FOLDERS, serde_json::json!(folders));
        self.shelves.shown.here.folders = folders.iter().map(|folder| Rc::from(folder.as_str())).collect();
        self.save_preferences();
        if let Some(local) = &self.device.local {
            local.set_folders(folders.into_iter().map(PathBuf::from).collect());
        }
    }

    /// Asks for a folder in a dialog of the system's.
    pub(super) fn ask_for_folder(&self, event: fn(PathBuf) -> Event) {
        let send = self.send.clone();
        let ask = move || {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                send(event(folder));
            }
        };
        let _ = std::thread::Builder::new().name("dialog".into()).spawn(ask);
    }

    pub(super) fn add_folder(&mut self, folder: &Path) {
        let mut folders = self.folders();
        let folder = folder.to_string_lossy().into_owned();
        if !folders.contains(&folder) {
            folders.push(folder);
            self.set_folders(folders);
        }
    }

    pub(super) fn remove_folder(&mut self, folder: &str) {
        let mut folders = self.folders();
        folders.retain(|other| other != folder);
        self.set_folders(folders);
    }

    pub(super) fn local_changed(&mut self) {
        if let Some(covers) = self.covers() {
            covers.try_again();
        }
        let Some(local) = &self.device.local else { return };
        let here = &mut self.shelves.shown.here;
        here.local = local.tracks();
        here.local_ids = Rc::new(here.local.iter().map(|track| track.id.clone()).collect());
        self.here_changed();
    }

    pub(super) fn saved_changed(&mut self, change: Change) {
        let Some(saved) = &self.device.saved else { return };
        let here = &mut self.shelves.shown.here;
        let read = match change {
            Change::Songs => saved.saved().map(|now| here.saved = Rc::new(now)),
            Change::Bytes => saved.bytes().map(|bytes| Rc::make_mut(&mut here.saved).bytes = bytes),
        };
        if let Err(e) = read {
            log::line(&format!("could not read what is saved: {e}"));
        }
        match change {
            Change::Songs => self.here_changed(),
            Change::Bytes => self.version += 1,
        }
    }

    /// Something else can be played now.
    fn here_changed(&mut self) {
        self.device.home = None;
        if !self.shelves.shown.here.online && !self.search.query.trim().is_empty() {
            self.run_search(true);
        }
        self.version += 1;
    }

    /// `online` as of just now.
    pub(super) fn network_changed(&mut self, online: bool) {
        let Some(services) = &self.services else { return };
        if !services.online.set_connected(online) {
            return;
        }
        log::line(if online { "online" } else { "offline" });
        if online {
            services.player.send(Command::Online);
            if let Some(covers) = self.covers() {
                covers.try_again();
            }
        }
        if let Some(saved) = &self.device.saved {
            saved.set_online(online);
        }
        self.shelves.shown.here.online = online;
        self.play_softly();
        self.send_scrobbles(Duration::ZERO);
        self.search.offline = !online;
        self.device.notice_until = (!online).then(|| Instant::now() + NOTICE);
        self.here_changed();
        if online {
            if !matches!(self.home, Load::Ready(_)) {
                self.load_home();
            }
            self.run_search(true);
        }
    }

    /// The songs here with these words in their title, artist or album.
    pub(super) fn found_here(&self, query: &str) -> Results {
        let here = &self.shelves.shown.here;
        let query = query.to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&query);
        let matches = |track: &&Track| has(&track.title) || has(&track.artist_names()) || track.album.as_ref().is_some_and(|album| has(&album.title));
        let songs = here.local.iter().chain(here.saved.tracks.iter()).filter(matches).cloned().collect();
        Results { songs, albums: Vec::new(), artists: Vec::new(), playlists: Vec::new() }
    }

    /// Saved playlists, and the saved songs that were played last, or else saved last.
    pub(super) fn offline_home(&mut self) -> OfflineHome {
        if let Some(home) = &self.device.home {
            return home.clone();
        }
        let mut plays = self.with_library(|library| library.plays(now_ms() - MONTH_MS, i64::MAX)).unwrap_or_default();
        plays.sort_by_key(|play| std::cmp::Reverse(play.started_at));
        let saved = self.shelves.shown.here.saved.clone();
        let mut recent: Vec<Track> = Vec::new();
        for play in plays {
            if recent.len() < 20 && saved.has(&play.track.id) && recent.iter().all(|track| track.id != play.track.id) {
                recent.push(play.track);
            }
        }
        if recent.is_empty() {
            recent.extend(saved.tracks.iter().take(20).cloned());
        }
        let all = self.shelves.shown.playlists.clone().unwrap_or_default();
        let playlists: Vec<Summary> = all.iter().filter(|list| saved.playlists.contains(&list.id)).cloned().collect();
        let home = OfflineHome { playlists: playlists.into(), recent: recent.into() };
        self.device.home = Some(home.clone());
        home
    }

    pub(super) fn offline_settings(&self) -> Settings {
        let quality = QUALITIES.into_iter().find(|(_, name)| self.preferences.get(QUALITY) == Some(name));
        Settings {
            wifi_only: self.preferences.get(WIFI_ONLY) == Some("true"),
            quality: quality.map_or(AudioQuality::High, |(quality, _)| quality),
            limit_bytes: self.preferences.get(LIMIT).and_then(|bytes| bytes.parse().ok()),
        }
    }

    pub(super) fn set_offline(&mut self, settings: Settings) {
        self.preferences.set(WIFI_ONLY, settings.wifi_only);
        self.preferences.set(QUALITY, QUALITIES.into_iter().find(|(quality, _)| *quality == settings.quality).map_or("HIGH", |(_, name)| name));
        match settings.limit_bytes {
            Some(bytes) => self.preferences.set(LIMIT, bytes),
            None => self.preferences.remove(LIMIT),
        }
        self.save_preferences();
        if let Some(saved) = &self.device.saved {
            saved.set(settings);
        }
    }

    /// Changes what is saved, and reports what goes wrong.
    pub(super) fn with_saved(&self, work: impl FnOnce(&Offline) -> blossom_offline::Result<()>) {
        if let Some(Err(e)) = self.device.saved.as_ref().map(work) {
            log::line(&format!("could not change what is saved: {e}"));
        }
    }

    pub(super) fn save_song(&mut self, save: bool) {
        let Some(track) = self.state.current().cloned() else { return };
        let reason = Reason::Single(track.id.clone());
        self.with_saved(|saved| if save { saved.save(&[track], &reason) } else { saved.unsave(&reason) });
    }

    pub(super) fn save_playlist(&mut self, id: &str, save: bool) {
        if !save {
            return self.with_saved(|saved| saved.unsave_playlist(id));
        }
        let Some(tracks) = self.songs_of(id) else { return };
        self.with_saved(|saved| saved.save_playlist(id, &tracks));
    }

    fn songs_of(&mut self, playlist: &str) -> Option<Vec<Track>> {
        let list = self.with_library(|library| library.playlist(playlist))??;
        Some(list.entries.into_iter().filter_map(|entry| entry.track).collect())
    }

    /// Saved playlists are saved with all that is added to them.
    pub(super) fn save_what_was_added(&mut self) {
        self.device.home = None;
        let playlists: Vec<String> = self.shelves.shown.here.saved.playlists.iter().cloned().collect();
        for id in playlists {
            if let Some(tracks) = self.songs_of(&id) {
                self.with_saved(|saved| saved.playlist_changed(&id, &tracks));
            }
        }
    }

    pub(super) fn remove_saved(&self) {
        let Some(saved) = self.device.saved.clone() else { return };
        let clear = move || {
            if let Err(e) = saved.clear() {
                log::line(&format!("could not remove the saved songs: {e}"));
            }
        };
        let _ = std::thread::Builder::new().name("offline".into()).spawn(clear);
    }
}

#[cfg(test)]
mod tests {
    use blossom_offline::{Saved, State};
    use blossom_shell::model::{Destination, Message, Page};
    use blossom_sources::{SourceKind, TrackId};

    use super::*;
    use crate::app::library::tests::{app, track};

    #[test]
    fn without_a_network_what_is_here_is_found_and_shown() {
        let (mut app, _folder) = app("here");
        let file = Track { id: TrackId::new(SourceKind::Local, "x"), title: "A Song of files".into(), ..track(0) };
        app.shelves.shown.here.local = [file.clone()].into();
        app.shelves.shown.here.local_ids = Rc::new([file.id.clone()].into());
        let states = [(track(1).id, State::Saved), (track(2).id, State::Queued)].into();
        app.shelves.shown.here.saved = Rc::new(Saved { states, tracks: [track(1)].into(), ..Saved::default() });
        app.search.offline = true;
        app.message(Message::Go(Page::Search));
        app.message(Message::Query("song".into()));
        app.run_search(true);
        let found = app.search.results.clone().unwrap();
        assert_eq!(found.songs.iter().map(|song| song.title.as_str()).collect::<Vec<_>>(), ["A Song of files", "Song 1"]);
        let here = &app.shelves.shown.here;
        assert_eq!([file, track(1), track(2)].map(|track| here.is_available(&track)), [true, true, false]);
        assert_eq!(app.offline_home().recent.len(), 1);
        app.message(Message::Open(Destination::Storage));
        app.view();
        app.message(Message::Go(Page::Home));
        app.view();
    }

    #[test]
    fn folders_are_kept_once() {
        let (mut app, _folder) = app("music-folders");
        app.add_folder(Path::new("/music"));
        app.add_folder(Path::new("/more"));
        app.add_folder(Path::new("/music"));
        assert_eq!(app.preferences.get(FOLDERS), Some(r#"["/music","/more"]"#));
        app.message(Message::RemoveFolder("/music".into()));
        assert_eq!(*app.shelves.shown.here.folders, [Rc::from("/more")]);
        let chosen = Settings { quality: AudioQuality::Low, limit_bytes: Some(2_000_000_000), ..Settings::default() };
        app.set_offline(chosen);
        assert_eq!(app.offline_settings(), chosen);
    }
}
