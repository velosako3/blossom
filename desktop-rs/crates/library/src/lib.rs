// SPDX-License-Identifier: AGPL-3.0-or-later
//! The library: playlists, likes, plays and synced settings, in the Kotlin app's SQLite database. Every change is an
//! operation in this device's log, and the tables are what the operations of all devices add up to.

pub mod import;
pub mod matcher;
pub mod op;
pub mod order;
pub mod plays;
mod project;
pub mod shelf;
pub mod stats;
pub mod wrapped;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use blossom_sources::{PlaylistOrigin, Track, TrackId};
use op::{EntryStatus, Envelope, Hlc, HybridClock, Operation, PlayEvent, now_ms};
use stats::{Period, PeriodStats, artist_key, compute};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

const SCHEMA: &str = include_str!("schema.sql");
const VERSION: i64 = 3;

/// `LibraryPlaylistSummary`.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub count: usize,
    /// Of the first four songs, as far as they have any.
    pub artwork: Vec<String>,
    pub origin: Option<PlaylistOrigin>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub track: Option<Track>,
    pub status: EntryStatus,
    pub source_title: String,
    pub source_artist: String,
    pub confidence: Option<f32>,
    pub added_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub entries: Vec<Entry>,
    pub origin: Option<PlaylistOrigin>,
}

/// An entry to add. It has no track when an import found nothing that plays.
#[derive(Clone, Debug)]
pub struct NewEntry {
    pub track: Option<Track>,
    pub status: EntryStatus,
    pub source_title: String,
    pub source_artist: String,
    pub confidence: Option<f32>,
}

impl From<Track> for NewEntry {
    fn from(track: Track) -> Self {
        Self { status: EntryStatus::Matched, source_title: track.title.clone(), source_artist: track.artist_names(), confidence: None, track: Some(track) }
    }
}

pub struct Library {
    db: Connection,
    device: String,
    clock: Arc<HybridClock>,
    /// Something was written here that other devices don't have.
    written: bool,
}

/// Opens the library a second time, for a thread of its own. Both give out times of the same clock.
#[derive(Clone)]
pub struct Opener {
    path: PathBuf,
    device: String,
    clock: Arc<HybridClock>,
}

impl Opener {
    pub fn open(&self) -> Result<Library> {
        let db = Connection::open(&self.path)?;
        set_up(&db)?;
        Ok(Library { db, device: self.device.clone(), clock: self.clock.clone(), written: false })
    }
}

/// `SyncedSettings`: those that follow you between devices. Never secrets, and never what belongs to one device.
pub const SYNCED_SETTINGS: [&str; 6] = ["ui.theme", "ui.reduceMotion", "player.crossfade", "player.autoplay", "untitledAutoSaveOffline", "library.organize"];

/// How many operations of others are taken in at once. Between two batches there is a chance for this device to write.
const BATCH: usize = 250;

/// A device that paired with this one.
#[derive(Clone, Debug, PartialEq)]
pub struct PeerDevice {
    pub id: String,
    pub name: String,
    pub last_seen: Option<i64>,
}

/// The table `lyrics_cache`, over a connection of its own: lyrics are looked up away from the library's thread.
///
/// Every `generation` of the app looks each song up again once, so that a lookup that was put right isn't hidden behind
/// what a broken one saved.
pub struct LyricsCache {
    db: Connection,
    generation: &'static str,
}

impl LyricsCache {
    /// The library itself has to have been opened before.
    pub fn open(path: &Path, generation: &'static str) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        db.busy_timeout(Duration::from_secs(10))?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        Ok(Self { db, generation })
    }

    fn key(&self, id: &TrackId) -> String {
        format!("{}:{}", self.generation, id.as_str())
    }

    /// What was stored, or nothing for "none found", and when, in Unix milliseconds.
    pub fn get(&self, id: &TrackId) -> Result<Option<(Option<String>, i64)>> {
        let query = "SELECT json, fetched_at FROM lyrics_cache WHERE track_id = ?";
        Ok(self.db.query_row(query, [self.key(id)], |row| Ok((row.get(0)?, row.get(1)?))).optional()?)
    }

    pub fn put(&self, id: &TrackId, json: Option<&str>, at: i64) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO lyrics_cache(track_id, json, fetched_at) VALUES (?, ?, ?)", params![self.key(id), json, at])?;
        Ok(())
    }

    pub fn clear(&self) -> Result<()> {
        self.db.execute("DELETE FROM lyrics_cache", [])?;
        Ok(())
    }

    /// Drops what other generations saved: it is never read again.
    pub fn prune(&self) -> Result<()> {
        self.db.execute("DELETE FROM lyrics_cache WHERE track_id NOT LIKE ?", [format!("{}:%", self.generation)])?;
        Ok(())
    }
}

/// Copies the database of another app, which may be running, to `to`.
pub fn copy(from: &Path, to: &Path) -> Result<()> {
    let source = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    source.busy_timeout(Duration::from_secs(5))?;
    let unfinished = to.with_added_extension("tmp");
    let _ = std::fs::remove_file(&unfinished);
    let mut target = Connection::open(&unfinished)?;
    rusqlite::backup::Backup::new(&source, &mut target)?.run_to_completion(1_000, Duration::ZERO, None)?;
    // A copied database is in WAL mode; it has to be one file to be moved.
    target.pragma_update(None, "journal_mode", "DELETE")?;
    target.close().map_err(|(_, e)| e)?;
    Ok(std::fs::rename(unfinished, to)?)
}

fn set_up(db: &Connection) -> Result<()> {
    db.pragma_update(None, "synchronous", "NORMAL")?;
    db.busy_timeout(Duration::from_secs(10))?;
    // In KB. SQLite would keep up to 2 MB, and there is little to gain from it.
    Ok(db.pragma_update(None, "cache_size", -512)?)
}

impl Library {
    pub fn open(path: &Path, device: &str) -> Result<Self> {
        Self::open_with(path, device, now_ms)
    }

    /// With another clock, for tests.
    pub fn open_with(path: &Path, device: &str, wall: impl Fn() -> i64 + Send + Sync + 'static) -> Result<Self> {
        Self::with(Connection::open(path)?, device, wall)
    }

    pub fn with(mut db: Connection, device: &str, wall: impl Fn() -> i64 + Send + Sync + 'static) -> Result<Self> {
        db.pragma_update(None, "journal_mode", "WAL")?;
        set_up(&db)?;
        // Everything is made or migrated together with the version, or not at all.
        let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = change.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => change.execute_batch(SCHEMA)?,
            VERSION => {}
            1 | 2 => {
                if version == 1 {
                    change.execute_batch("ALTER TABLE import_job ADD COLUMN error TEXT;")?;
                }
                change.execute_batch("CREATE TABLE track_length (track_id TEXT NOT NULL PRIMARY KEY, duration_ms INTEGER NOT NULL);")?;
            }
            newer => return Err(format!("the library was written by a newer blossom (version {newer})").into()),
        }
        change.pragma_update(None, "user_version", VERSION)?;
        change.commit()?;
        let clock = HybridClock::new(device, wall);
        let latest = "SELECT hlc_wall, hlc_counter, device_id FROM op_log ORDER BY hlc_wall DESC, hlc_counter DESC LIMIT 1";
        let latest = db.query_row(latest, [], |row| Ok(Hlc { wall_ms: row.get(0)?, counter: row.get(1)?, device_id: row.get(2)? })).optional()?;
        if let Some(latest) = latest {
            clock.receive(&latest);
        }
        Ok(Self { db, device: device.into(), clock: clock.into(), written: false })
    }

    /// None for a library in memory: there is no way to open that twice.
    pub fn opener(&self) -> Option<Opener> {
        let path = self.db.path().filter(|path| !path.is_empty())?;
        Some(Opener { path: path.into(), device: self.device.clone(), clock: self.clock.clone() })
    }

    /// Whether anything was changed on this device since the last time this was asked.
    pub fn take_written(&mut self) -> bool {
        std::mem::take(&mut self.written)
    }

    // Changing

    /// Works out operations from the database, then logs and applies them, all in one transaction.
    fn change<T>(&mut self, build: impl FnOnce(&Transaction) -> Result<(Vec<Operation>, T)>) -> Result<T> {
        let change = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (operations, result) = build(&change)?;
        let next = last_seq(&change, &self.device)? + 1;
        self.written |= !operations.is_empty();
        for (seq, op) in (next..).zip(operations) {
            let envelope = Envelope { op_id: new_id(), hlc: self.clock.now(), device_id: self.device.clone(), seq, op };
            log(&change, &envelope)?;
            project::apply(&change, &envelope)?;
        }
        change.commit()?;
        Ok(result)
    }

    fn run(&mut self, op: Operation) -> Result<()> {
        self.change(|_| Ok((vec![op], ())))
    }

    pub fn create_playlist(&mut self, name: &str, description: Option<String>, origin: Option<PlaylistOrigin>) -> Result<String> {
        let id = new_id();
        self.run(Operation::PlaylistCreated { playlist_id: id.clone(), name: name.into(), description, origin })?;
        Ok(id)
    }

    pub fn rename_playlist(&mut self, id: &str, name: &str) -> Result<()> {
        self.run(Operation::PlaylistRenamed { playlist_id: id.into(), name: name.into() })
    }

    pub fn set_description(&mut self, id: &str, description: Option<String>) -> Result<()> {
        self.run(Operation::PlaylistDescriptionSet { playlist_id: id.into(), description })
    }

    pub fn delete_playlist(&mut self, id: &str) -> Result<()> {
        self.run(Operation::PlaylistDeleted { playlist_id: id.into() })
    }

    /// Adds entries before the one now at `at`, or at the end. Returns their IDs.
    pub fn add_entries(&mut self, id: &str, entries: Vec<NewEntry>, at: Option<usize>) -> Result<Vec<String>> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        self.change(|db| add(db, id, entries, at))
    }

    /// Moves an entry to where it is `to` among the entries.
    pub fn move_entry(&mut self, id: &str, entry: &str, to: usize) -> Result<()> {
        self.change(|db| {
            let others: Vec<String> = positions(db, id)?.into_iter().filter(|(other, _)| other != entry).map(|(_, position)| position).collect();
            let (before, after) = neighbors(&others, to);
            let position = order::between(before, after);
            Ok((vec![Operation::EntryMoved { playlist_id: id.into(), entry_id: entry.into(), position }], ()))
        })
    }

    pub fn remove_entry(&mut self, id: &str, entry: &str) -> Result<()> {
        self.run(Operation::EntryRemoved { playlist_id: id.into(), entry_id: entry.into() })
    }

    pub fn replace_track(&mut self, id: &str, entry: &str, track: Track, status: EntryStatus) -> Result<()> {
        self.run(Operation::EntryTrackReplaced { playlist_id: id.into(), entry_id: entry.into(), track, status })
    }

    pub fn like(&mut self, track: Track) -> Result<()> {
        self.run(Operation::TrackLiked { track })
    }

    pub fn unlike(&mut self, id: &TrackId) -> Result<()> {
        self.run(Operation::TrackUnliked { track_id: id.clone() })
    }

    /// Goes by what is stored and returns what is true afterwards.
    pub fn toggle_like(&mut self, track: &Track) -> Result<bool> {
        self.change(|db| {
            let liked = is_liked(db, &track.id)?;
            let op = if liked { Operation::TrackUnliked { track_id: track.id.clone() } } else { Operation::TrackLiked { track: track.clone() } };
            Ok((vec![op], !liked))
        })
    }

    /// The same play twice is one.
    pub fn record_play(&mut self, event: PlayEvent) -> Result<()> {
        self.run(Operation::PlayRecorded { event })
    }

    /// `json_value` is the setting's text as a JSON string.
    pub fn change_setting(&mut self, key: &str, json_value: String) -> Result<()> {
        self.run(Operation::SettingChanged { key: key.into(), json_value })
    }

    /// Keeps the length of a song whose source gave none. This device only.
    pub fn remember_length(&mut self, id: &TrackId, duration_ms: i64) -> Result<()> {
        if duration_ms > 0 {
            self.db.prepare_cached("INSERT OR REPLACE INTO track_length(track_id, duration_ms) VALUES (?, ?)")?.execute(params![id.as_str(), duration_ms])?;
        }
        Ok(())
    }

    // Reading

    pub fn playlists(&self) -> Result<Vec<Summary>> {
        let live = "SELECT p.id, p.name, p.origin_json, p.created_at, p.updated_at,
              (SELECT count(*) FROM playlist_entry e WHERE e.playlist_id = p.id AND e.added_hlc != '' AND e.removed_hlc IS NULL)
            FROM playlist p WHERE p.deleted_hlc IS NULL AND p.created_hlc != '' ORDER BY p.created_at, p.id";
        let first = "SELECT track_json FROM playlist_entry
            WHERE playlist_id = ? AND added_hlc != '' AND removed_hlc IS NULL AND track_json IS NOT NULL ORDER BY position, entry_id LIMIT 4";
        let mut first = self.db.prepare_cached(first)?;
        let mut summaries = Vec::new();
        let mut query = self.db.prepare_cached(live)?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let tracks = first.query_map([&id], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let artwork = tracks.iter().filter_map(|json| read_track(json)?.artwork_url).collect();
            let origin = row.get::<_, Option<String>>(2)?.and_then(|json| serde_json::from_str(&json).ok());
            summaries.push(Summary { id, name: row.get(1)?, origin, created_at: row.get(3)?, updated_at: row.get(4)?, count: row.get::<_, i64>(5)? as usize, artwork });
        }
        Ok(summaries)
    }

    pub fn playlist(&self, id: &str) -> Result<Option<Playlist>> {
        let live = "SELECT name, description, origin_json FROM playlist WHERE id = ? AND deleted_hlc IS NULL AND created_hlc != ''";
        let about = self.db.prepare_cached(live)?.query_row([id], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<String>>(2)?))).optional()?;
        let Some((name, description, origin)) = about else { return Ok(None) };
        let lengths = self.lengths()?;
        let entries = "SELECT entry_id, track_json, status, source_title, source_artist, match_confidence, added_at FROM playlist_entry
            WHERE playlist_id = ? AND added_hlc != '' AND removed_hlc IS NULL ORDER BY position, entry_id";
        let entry = |row: &rusqlite::Row| {
            Ok(Entry {
                id: row.get(0)?,
                track: row.get::<_, Option<String>>(1)?.and_then(|json| read_track(&json)).map(|track| with_length(track, &lengths)),
                status: match row.get::<_, String>(2)?.as_str() {
                    "UNCERTAIN" => EntryStatus::Uncertain,
                    "UNAVAILABLE" => EntryStatus::Unavailable,
                    _ => EntryStatus::Matched,
                },
                source_title: row.get(3)?,
                source_artist: row.get(4)?,
                confidence: row.get(5)?,
                added_at: row.get(6)?,
            })
        };
        let entries = self.db.prepare_cached(entries)?.query_map([id], entry)?.collect::<rusqlite::Result<_>>()?;
        Ok(Some(Playlist { id: id.into(), name, description, entries, origin: origin.and_then(|json| serde_json::from_str(&json).ok()) }))
    }

    /// The latest first.
    pub fn liked(&self) -> Result<Vec<Track>> {
        let lengths = self.lengths()?;
        let mut query = self.db.prepare_cached("SELECT track_json FROM liked_track WHERE liked = 1 ORDER BY liked_at DESC, track_id")?;
        let rows = query.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.iter().filter_map(|json| read_track(json)).map(|track| with_length(track, &lengths)).collect())
    }

    pub fn is_liked(&self, id: &TrackId) -> Result<bool> {
        is_liked(&self.db, id)
    }

    /// Plays that started in this range of times, oldest first.
    pub fn plays(&self, from: i64, to: i64) -> Result<Vec<PlayEvent>> {
        let query = "SELECT id, track_json, started_at, played_ms, counted, device_id FROM play_event WHERE started_at >= ? AND started_at < ? ORDER BY started_at";
        let mut query = self.db.prepare_cached(query)?;
        let mut rows = query.query([from, to])?;
        let mut plays = Vec::new();
        while let Some(row) = rows.next()? {
            let Some(track) = read_track(&row.get::<_, String>(1)?) else { continue };
            plays.push(PlayEvent { id: row.get(0)?, track, started_at: row.get(2)?, played_ms: row.get(3)?, counted: row.get::<_, i64>(4)? == 1, device_id: row.get(5)? });
        }
        Ok(plays)
    }

    /// `StatsViewModel.statsFor`: None if nothing was listened to in the period.
    pub fn stats(&self, period: &Period) -> Result<Option<PeriodStats>> {
        let plays = self.plays(period.start(), period.end())?;
        if plays.is_empty() {
            return Ok(None);
        }
        let mut firsts = HashMap::new();
        let mut query = self.db.prepare_cached("SELECT track_json, min(started_at) FROM play_event WHERE counted = 1 GROUP BY track_id")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let (Some(track), at) = (read_track(&row.get::<_, String>(0)?), row.get::<_, i64>(1)?) else { continue };
            for artist in &track.artists {
                firsts.entry(artist_key(artist)).and_modify(|first| *first = at.min(*first)).or_insert(at);
            }
        }
        let before = "SELECT coalesce(sum(played_ms), 0) FROM play_event WHERE started_at >= ? AND started_at < ?";
        let before = self.db.prepare_cached(before)?.query_row([period.previous().start(), period.start()], |row| row.get(0))?;
        Ok(Some(compute(period, &plays, &firsts, before)))
    }

    /// A synced setting, as the JSON string it is stored as.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.prepare_cached("SELECT json_value FROM setting WHERE key = ? AND hlc != ''")?.query_row([key], |row| row.get(0)).optional()?)
    }

    fn lengths(&self) -> Result<HashMap<String, i64>> {
        let mut query = self.db.prepare_cached("SELECT track_id, duration_ms FROM track_length")?;
        Ok(query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    // The log

    pub fn operations(&self) -> Result<Vec<Envelope>> {
        self.read_log("", "", 0)
    }

    pub fn operations_since(&self, device: &str, seq: i64) -> Result<Vec<Envelope>> {
        self.read_log("WHERE device_id = ? AND seq > ? ORDER BY seq", device, seq)
    }

    fn read_log(&self, which: &str, device: &str, seq: i64) -> Result<Vec<Envelope>> {
        let mut query = self.db.prepare(&format!("SELECT op_id, device_id, seq, hlc_wall, hlc_counter, payload FROM op_log {which}"))?;
        let mut rows = if which.is_empty() { query.query([])? } else { query.query(params![device, seq])? };
        let mut log = Vec::new();
        while let Some(row) = rows.next()? {
            let device_id: String = row.get(1)?;
            let hlc = Hlc { wall_ms: row.get(3)?, counter: row.get(4)?, device_id: device_id.clone() };
            log.push(Envelope { op_id: row.get(0)?, hlc, device_id, seq: row.get(2)?, op: serde_json::from_str(&row.get::<_, String>(5)?)? });
        }
        Ok(log)
    }

    /// The last operation known of every device.
    pub fn known_devices(&self) -> Result<HashMap<String, i64>> {
        let mut query = self.db.prepare("SELECT device_id, max(seq) FROM op_log GROUP BY device_id")?;
        Ok(query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes in operations of other devices and returns how many were new. Of each device only the unbroken run after
    /// what is here already is kept: the next sync asks for what follows the last one, so a gap would stay for good.
    /// Settings that don't follow you are kept in the log, but change nothing here.
    pub fn receive(&mut self, operations: Vec<Envelope>) -> Result<usize> {
        let mut by_device: HashMap<String, Vec<Envelope>> = HashMap::new();
        for operation in operations.into_iter().filter(|op| op.device_id != self.device) {
            by_device.entry(operation.device_id.clone()).or_default().push(operation);
        }
        let mut taken = 0;
        for (device, mut operations) in by_device {
            operations.sort_by_key(|op| op.seq);
            operations.dedup_by_key(|op| op.seq);
            for batch in operations.chunks(BATCH) {
                taken += self.receive_run(&device, batch)?;
            }
        }
        Ok(taken)
    }

    fn receive_run(&mut self, device: &str, operations: &[Envelope]) -> Result<usize> {
        let change = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let first = last_seq(&change, device)? + 1;
        let mut taken = 0;
        for (next, operation) in (first..).zip(operations.iter().filter(|op| op.seq >= first)) {
            if operation.seq != next {
                break;
            }
            if log(&change, operation)? {
                self.clock.receive(&operation.hlc);
                if !matches!(&operation.op, Operation::SettingChanged { key, .. } if !SYNCED_SETTINGS.contains(&key.as_str())) {
                    project::apply(&change, operation)?;
                }
                taken += 1;
            }
        }
        change.commit()?;
        Ok(taken)
    }

    // Paired devices

    /// `fingerprint` is that of the key both devices share.
    pub fn trust(&mut self, id: &str, name: &str, fingerprint: &str, now: i64) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO sync_peer(device_id, name, cert_sha256, last_seen) VALUES (?, ?, ?, ?)", params![id, name, fingerprint, now])?;
        Ok(())
    }

    pub fn forget(&mut self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM sync_peer WHERE device_id = ?", [id])?;
        Ok(())
    }

    pub fn saw(&mut self, id: &str, now: i64) -> Result<()> {
        self.db.execute("UPDATE sync_peer SET last_seen = ? WHERE device_id = ?", params![now, id])?;
        Ok(())
    }

    pub fn paired(&self) -> Result<Vec<PeerDevice>> {
        let mut query = self.db.prepare("SELECT device_id, name, last_seen FROM sync_peer ORDER BY name")?;
        Ok(query.query_map([], |row| Ok(PeerDevice { id: row.get(0)?, name: row.get(1)?, last_seen: row.get(2)? }))?.collect::<rusqlite::Result<_>>()?)
    }
}

/// The operations that add entries before the one now at `at`, or at the end, and the IDs of the entries.
fn add(db: &Connection, playlist: &str, entries: Vec<NewEntry>, at: Option<usize>) -> Result<(Vec<Operation>, Vec<String>)> {
    let positions: Vec<String> = positions(db, playlist)?.into_iter().map(|(_, position)| position).collect();
    let (before, after) = neighbors(&positions, at.unwrap_or(positions.len()));
    let keys = order::n_between(before, after, entries.len());
    let ids: Vec<String> = entries.iter().map(|_| new_id()).collect();
    let add = |((entry, position), entry_id): ((NewEntry, String), &String)| Operation::EntryAdded {
        playlist_id: playlist.into(),
        entry_id: entry_id.clone(),
        track: entry.track,
        status: entry.status,
        source_title: entry.source_title,
        source_artist: entry.source_artist,
        position,
        match_confidence: entry.confidence,
    };
    Ok((entries.into_iter().zip(keys).zip(&ids).map(add).collect(), ids))
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A song kept in the library at `path` whose cover has an address with this in it. For any thread.
pub fn song_with_cover(path: &Path, cover: &str) -> Option<TrackId> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let find = |table: &str| {
        let json = db.query_row(&format!("SELECT track_json FROM {table} WHERE instr(track_json, ?) > 0 LIMIT 1"), [cover], |row| row.get::<_, String>(0));
        read_track(&json.ok()?).map(|track| track.id)
    };
    ["playlist_entry", "liked_track", "offline_item", "play_event"].into_iter().find_map(find)
}

fn read_track(json: &str) -> Option<Track> {
    serde_json::from_str(json).ok()
}

fn with_length(mut track: Track, lengths: &HashMap<String, i64>) -> Track {
    if track.duration_ms <= 0 {
        track.duration_ms = lengths.get(track.id.as_str()).copied().unwrap_or(track.duration_ms);
    }
    track
}

fn is_liked(db: &Connection, id: &TrackId) -> Result<bool> {
    let liked = db.prepare_cached("SELECT liked FROM liked_track WHERE track_id = ?")?.query_row([id.as_str()], |row| row.get::<_, i64>(0)).optional()?;
    Ok(liked == Some(1))
}

fn last_seq(db: &Connection, device: &str) -> Result<i64> {
    Ok(db.prepare_cached("SELECT coalesce(max(seq), 0) FROM op_log WHERE device_id = ?")?.query_row([device], |row| row.get(0))?)
}

/// False if it was there already.
fn log(db: &Connection, operation: &Envelope) -> Result<bool> {
    let Envelope { op_id, hlc, device_id, seq, op } = operation;
    let mut insert = db.prepare_cached("INSERT OR IGNORE INTO op_log VALUES (?, ?, ?, ?, ?, ?)")?;
    Ok(insert.execute(params![op_id, device_id, seq, hlc.wall_ms, hlc.counter, serde_json::to_string(op)?])? > 0)
}

/// The entries of a playlist in order, with their order keys.
fn positions(db: &Connection, id: &str) -> Result<Vec<(String, String)>> {
    let query = "SELECT entry_id, position FROM playlist_entry WHERE playlist_id = ? AND added_hlc != '' AND removed_hlc IS NULL ORDER BY position, entry_id";
    Ok(db.prepare_cached(query)?.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// The keys around a place. Two devices can have given the same key; what comes after then skips all that are equal, so
/// there is always room.
fn neighbors(sorted: &[String], at: usize) -> (Option<&str>, Option<&str>) {
    let at = at.min(sorted.len());
    let before = at.checked_sub(1).map(|i| sorted[i].as_str());
    (before, sorted[at..].iter().map(String::as_str).find(|key| before.is_none_or(|before| *key > before)))
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
