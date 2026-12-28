// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SqlOfflineStore.kt` and `KeyVault.kt`: which songs are saved, why, and their files.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use blossom_sources::{SourceKind, Track, TrackId};
use blossom_store::Secrets;
use reqwest::blocking::Client;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::cipher::{Key, Reader};
use crate::download::Jobs;
use crate::{Change, Find, Reason, Settings, State};

const KEY: &str = "offline.key";

/// What is saved, at one moment.
#[derive(Clone, Default)]
pub struct Saved {
    pub states: HashMap<TrackId, State>,
    /// The songs that are here, the newest first.
    pub tracks: Arc<[Track]>,
    /// The playlists that are saved, with all that is added to them.
    pub playlists: HashSet<String>,
    pub bytes: i64,
}

impl Saved {
    pub fn has(&self, id: &TrackId) -> bool {
        self.states.get(id) == Some(&State::Saved)
    }

    pub fn is_out_of_space(&self) -> bool {
        self.states.values().any(|state| *state == State::PausedStorage)
    }
}

/// A saved song, readable from any place.
pub type SavedSong = Reader<Arc<Key>, File>;

/// Cheap to clone.
#[derive(Clone)]
pub struct Offline(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    pub db: Mutex<Connection>,
    pub folder: PathBuf,
    secrets: Arc<Secrets>,
    key: OnceLock<Arc<Key>>,
    pub http: Client,
    pub find: Box<Find>,
    pub changed: Box<dyn Fn(Change) + Send + Sync>,
    /// Locked before `db` where both are.
    pub jobs: Mutex<Jobs>,
    pub wake: Condvar,
    pub backoff: [Duration; 3],
}

pub type Result<T> = rusqlite::Result<T>;

/// Where to look for songs, what to do with them, and whom to tell.
pub struct Setup {
    pub database: PathBuf,
    pub folder: PathBuf,
    pub secrets: Arc<Secrets>,
    pub http: Client,
    pub settings: Settings,
    pub find: Box<Find>,
    pub changed: Box<dyn Fn(Change) + Send + Sync>,
}

impl Offline {
    /// The library has to have been opened before. Nothing is downloaded until [`Offline::begin`].
    pub fn open(setup: Setup) -> Result<Self> {
        Self::with_backoff(setup, [2, 8, 30].map(Duration::from_secs))
    }

    pub(crate) fn with_backoff(setup: Setup, backoff: [Duration; 3]) -> Result<Self> {
        let Setup { database, folder, secrets, http, settings, find, changed } = setup;
        let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        db.busy_timeout(Duration::from_secs(10))?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        let jobs = Mutex::new(Jobs::new(settings));
        Ok(Self(Arc::new(Inner { db: Mutex::new(db), folder, secrets, key: OnceLock::new(), http, find, changed, jobs, wake: Condvar::new(), backoff })))
    }

    /// Tidies up and goes on with what was to be downloaded, on a thread of its own. Songs that are only in `old`, the
    /// folder of the Kotlin app, are taken from there.
    pub fn begin(&self, old: Option<PathBuf>) {
        let store = self.clone();
        let run = move || {
            // Now, so that no song has to wait for the keyring.
            store.0.key();
            if let Some(old) = &old {
                store.0.adopt(old);
            }
            if store.0.sweep().is_ok() {
                store.kick(true);
            }
        };
        let _ = std::thread::Builder::new().name("offline".into()).spawn(run);
    }

    pub fn saved(&self) -> Result<Saved> {
        let db = self.0.db.lock().unwrap();
        let mut rows = db.prepare_cached("SELECT track_id, state FROM offline_item")?;
        let states = rows.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        let states = states.filter_map(|row| row.map(|(id, state)| Some((TrackId::parse(&id)?, State::parse(&state)?))).transpose()).collect::<Result<_>>()?;
        let mut rows = db.prepare_cached("SELECT track_json FROM offline_item WHERE state = 'SAVED' ORDER BY rowid DESC")?;
        let tracks = rows.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>>>()?;
        let tracks = tracks.iter().filter_map(|json| serde_json::from_str(json).ok()).collect();
        let playlists = db.prepare_cached("SELECT playlist_id FROM offline_playlist")?.query_map([], |row| row.get(0))?.collect::<Result<_>>()?;
        Ok(Saved { states, tracks, playlists, bytes: usage(&db, "")? })
    }

    pub fn bytes(&self) -> Result<i64> {
        usage(&self.0.db.lock().unwrap(), "")
    }

    pub fn is_saved(&self, id: &TrackId) -> bool {
        self.0.state(id.as_str()).is_ok_and(|state| state == Some(State::Saved))
    }

    pub fn settings(&self) -> Settings {
        self.0.jobs.lock().unwrap().settings
    }

    pub fn set(&self, settings: Settings) {
        self.0.jobs.lock().unwrap().settings = settings;
        self.kick(true);
    }

    pub fn save(&self, tracks: &[Track], reason: &Reason) -> Result<()> {
        // Local files are here already.
        let streamed: Vec<&Track> = tracks.iter().filter(|track| track.id.kind() != SourceKind::Local).collect();
        if streamed.is_empty() {
            return Ok(());
        }
        let mut db = self.0.db.lock().unwrap();
        let transaction = db.transaction()?;
        for track in streamed {
            let (id, json) = (track.id.as_str(), serde_json::to_string(track).expect("a track is plain data"));
            transaction.prepare_cached("INSERT OR IGNORE INTO offline_item(track_id, track_json, state) VALUES (?, ?, 'QUEUED')")?.execute([id, &json])?;
            transaction.prepare_cached("INSERT OR IGNORE INTO offline_ref(track_id, ref) VALUES (?, ?)")?.execute([id, &reason.key()])?;
            // Saving again tries again.
            transaction.prepare_cached("UPDATE offline_item SET state = 'QUEUED' WHERE track_id = ? AND state = 'FAILED'")?.execute([id])?;
        }
        transaction.commit()?;
        drop(db);
        (self.0.changed)(Change::Songs);
        self.kick(false);
        Ok(())
    }

    pub fn unsave(&self, reason: &Reason) -> Result<()> {
        {
            let db = self.0.db.lock().unwrap();
            match reason {
                Reason::Single(id) => db.execute("DELETE FROM offline_ref WHERE track_id = ? AND ref = ?", [id.as_str(), &reason.key()])?,
                _ => db.execute("DELETE FROM offline_ref WHERE ref = ?", [reason.key()])?,
            };
        }
        self.0.collect_orphans()?;
        self.kick(true);
        Ok(())
    }

    /// Saves a playlist, and from now on what is added to it.
    pub fn save_playlist(&self, id: &str, tracks: &[Track]) -> Result<()> {
        self.0.db.lock().unwrap().execute("INSERT OR IGNORE INTO offline_playlist(playlist_id) VALUES (?)", [id])?;
        self.playlist_changed(id, tracks)?;
        (self.0.changed)(Change::Songs);
        Ok(())
    }

    pub fn unsave_playlist(&self, id: &str) -> Result<()> {
        self.0.db.lock().unwrap().execute("DELETE FROM offline_playlist WHERE playlist_id = ?", [id])?;
        self.unsave(&Reason::Playlist(id.into()))
    }

    /// For the songs of a saved playlist: saves the new ones, and lets go of those that aren't in it any more.
    pub fn playlist_changed(&self, id: &str, tracks: &[Track]) -> Result<()> {
        let reason = Reason::Playlist(id.into());
        let known: HashSet<String> = {
            let db = self.0.db.lock().unwrap();
            let mut rows = db.prepare_cached("SELECT track_id FROM offline_ref WHERE ref = ?")?;
            rows.query_map([reason.key()], |row| row.get(0))?.collect::<Result<_>>()?
        };
        let new: Vec<Track> = tracks.iter().filter(|track| !known.contains(track.id.as_str())).cloned().collect();
        self.save(&new, &reason)?;
        let now: HashSet<&str> = tracks.iter().map(|track| track.id.as_str()).collect();
        let gone: Vec<&String> = known.iter().filter(|id| !now.contains(id.as_str())).collect();
        if !gone.is_empty() {
            {
                let mut db = self.0.db.lock().unwrap();
                let transaction = db.transaction()?;
                for id in gone {
                    transaction.prepare_cached("DELETE FROM offline_ref WHERE track_id = ? AND ref = ?")?.execute([id, &reason.key()])?;
                }
                transaction.commit()?;
            }
            self.0.collect_orphans()?;
            self.kick(true);
        }
        Ok(())
    }

    /// Deletes everything that is saved.
    pub fn clear(&self) -> Result<()> {
        let mut jobs = self.0.jobs.lock().unwrap();
        self.0.db.lock().unwrap().execute_batch("BEGIN; DELETE FROM offline_item; DELETE FROM offline_ref; DELETE FROM offline_playlist; COMMIT")?;
        jobs.stop_all();
        for file in std::fs::read_dir(&self.0.folder).into_iter().flatten().flatten() {
            // Whoever is still writing one deletes it when it notices.
            if !jobs.is_writing(&file.path(), &self.0) {
                let _ = std::fs::remove_file(file.path());
            }
        }
        drop(jobs);
        (self.0.changed)(Change::Songs);
        Ok(())
    }

    /// The saved song, ready to be read. One whose file is missing or can't be decrypted, perhaps because the key was
    /// lost, is downloaded again.
    pub fn open_song(&self, id: &TrackId) -> Option<SavedSong> {
        if !self.is_saved(id) {
            return None;
        }
        let path = self.0.file_of(id.as_str());
        let open = || {
            let mut song = Reader::new(self.0.key(), File::open(&path)?)?;
            // A wrong key or a damaged file fails right here.
            std::io::Read::read(&mut song, &mut [0])?;
            std::io::Seek::rewind(&mut song)?;
            std::io::Result::Ok(song)
        };
        open().inspect_err(|_| self.heal(id, &path)).ok()
    }

    fn heal(&self, id: &TrackId, path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = self.0.db.lock().unwrap().execute("UPDATE offline_item SET downloaded = 0, state = 'QUEUED' WHERE track_id = ?", [id.as_str()]);
        (self.0.changed)(Change::Songs);
        self.kick(false);
    }
}

/// Of all songs but one.
pub(crate) fn usage(db: &Connection, except: &str) -> Result<i64> {
    db.prepare_cached("SELECT CAST(coalesce(sum(downloaded), 0) AS INTEGER) FROM offline_item WHERE track_id != ?")?.query_row([except], |row| row.get(0))
}

impl Inner {
    /// Made once for this device. One that can't be read counts as lost.
    pub fn key(&self) -> Arc<Key> {
        let make = || {
            let known = self.secrets.get(KEY).and_then(|text| BASE64_STANDARD.decode(text).ok()?.try_into().ok());
            let bytes: [u8; 32] = known.unwrap_or_else(|| {
                let mut new = [0; 32];
                aws_lc_rs::rand::fill(&mut new).expect("the system has random numbers");
                let _ = self.secrets.put(KEY, &BASE64_STANDARD.encode(new));
                new
            });
            Arc::new(Key::new(&bytes))
        };
        self.key.get_or_init(make).clone()
    }

    pub fn file_of(&self, id: &str) -> PathBuf {
        let name: String = digest(&SHA256, id.as_bytes()).as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
        self.folder.join(name + ".blsm")
    }

    pub fn state(&self, id: &str) -> Result<Option<State>> {
        let db = self.db.lock().unwrap();
        let name: Option<String> = db.prepare_cached("SELECT state FROM offline_item WHERE track_id = ?")?.query_row([id], |row| row.get(0)).optional()?;
        Ok(name.and_then(|name| State::parse(&name)))
    }

    pub fn set_state(&self, id: &str, state: State) -> Result<()> {
        self.db.lock().unwrap().execute("UPDATE offline_item SET state = ? WHERE track_id = ?", params![state.name(), id])?;
        (self.changed)(Change::Songs);
        Ok(())
    }

    fn all(&self) -> Result<Vec<(String, bool)>> {
        let db = self.db.lock().unwrap();
        let mut rows = db.prepare("SELECT track_id, state = 'SAVED' FROM offline_item")?;
        rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
    }

    /// Links the files of songs that are saved but only in `old`. They never change, so both apps can have the same.
    fn adopt(&self, old: &Path) {
        let _ = std::fs::create_dir_all(&self.folder);
        for (id, _) in self.all().unwrap_or_default().into_iter().filter(|(_, saved)| *saved) {
            let file = self.file_of(&id);
            let theirs = old.join(file.file_name().expect("it has one"));
            if !file.exists() && theirs.exists() && std::fs::hard_link(&theirs, &file).is_err() {
                let _ = std::fs::copy(theirs, file);
            }
        }
    }

    /// Deletes files left by a deletion that was interrupted.
    fn sweep(&self) -> Result<()> {
        let known: HashSet<PathBuf> = self.all()?.iter().map(|(id, _)| self.file_of(id)).collect();
        for file in std::fs::read_dir(&self.folder).into_iter().flatten().flatten().map(|file| file.path()) {
            if file.is_file() && !known.contains(&file) {
                let _ = std::fs::remove_file(file);
            }
        }
        Ok(())
    }

    /// Deletes what nothing refers to any more.
    fn collect_orphans(&self) -> Result<()> {
        // Nothing can be started while this is held, so no file is deleted from under a new download.
        let mut jobs = self.jobs.lock().unwrap();
        let orphans: Vec<String> = {
            let db = self.db.lock().unwrap();
            let mut rows = db.prepare_cached("DELETE FROM offline_item WHERE track_id NOT IN (SELECT track_id FROM offline_ref) RETURNING track_id")?;
            rows.query_map([], |row| row.get(0))?.collect::<Result<_>>()?
        };
        for id in &orphans {
            if !jobs.stop(id) {
                let _ = std::fs::remove_file(self.file_of(id));
            }
        }
        drop(jobs);
        (self.changed)(Change::Songs);
        Ok(())
    }
}
