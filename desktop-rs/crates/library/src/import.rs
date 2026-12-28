// SPDX-License-Identifier: AGPL-3.0-or-later
//! `ImportJobRunner.kt`'s side of the database. An import is written down before it begins and goes on in windows, each
//! written with its results in one transaction: whenever the app stops, it goes on at the first song that is missing, and
//! the playlist ends up whole, in order and without doubles.

use std::collections::HashSet;

use blossom_sources::import::{ImportedPlaylist, ImportedTrack};
use blossom_sources::links::Service;
use blossom_sources::{Track, TrackId};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::matcher::Match;
use crate::op::{EntryStatus, Operation, now_ms};
use crate::{Library, NewEntry, Result, add, new_id};

/// Where the songs go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Target {
    /// A new playlist with this name, or that of the source.
    New { name: Option<String> },
    Existing { id: String },
    /// Only songs that aren't in the playlist; nothing is taken out.
    Update { id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NeedsLogin,
    NotFound,
    Unsupported,
}

impl Failure {
    const ALL: [(Self, &str); 3] = [(Self::NeedsLogin, "NEEDS_LOGIN"), (Self::NotFound, "NOT_FOUND"), (Self::Unsupported, "UNSUPPORTED")];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Reading,
    Matching,
    Done,
    Failed(Option<Failure>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub url: String,
    pub service: Service,
    pub target: Target,
    pub playlist: Option<String>,
    pub stage: Stage,
    pub created_at: i64,
    /// Known once the source was read.
    pub total: Option<usize>,
    pub done: usize,
    /// How many of those done are uncertain or were not found.
    pub attention: usize,
}

/// A song as `import_job_item` has it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    title: String,
    artists: Vec<String>,
    duration_ms: Option<i64>,
    isrc: Option<String>,
    native_track: Option<Track>,
    album: Option<String>,
    source_key: Option<String>,
}

impl From<ImportedTrack> for Stored {
    fn from(track: ImportedTrack) -> Self {
        let ImportedTrack { title, artists, duration_ms, isrc, native, album, source_key } = track;
        Self { title, artists, duration_ms, isrc, native_track: native, album, source_key }
    }
}

impl From<Stored> for ImportedTrack {
    fn from(track: Stored) -> Self {
        let Stored { title, artists, duration_ms, isrc, native_track, album, source_key } = track;
        Self { title, artists, duration_ms, isrc, native: native_track, album, source_key }
    }
}

/// A song that isn't written yet, and its place among all.
pub type Pending = (i64, ImportedTrack);

impl Library {
    pub fn start_import(&mut self, url: &str, service: Service, target: &Target) -> Result<String> {
        let id = new_id();
        let sql = "INSERT INTO import_job(id, url, service, target_json, playlist_id, state, total, created_at) VALUES (?, ?, ?, ?, NULL, 'READING', NULL, ?)";
        self.db.execute(sql, params![id, url, service.key(), serde_json::to_string(target)?, now_ms()])?;
        Ok(id)
    }

    /// Those the app was still at when it stopped, the oldest first.
    pub fn unfinished_imports(&self) -> Result<Vec<String>> {
        let mut query = self.db.prepare("SELECT id FROM import_job WHERE state IN ('READING', 'MATCHING') ORDER BY created_at")?;
        Ok(query.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn import(&self, id: &str) -> Result<Option<Job>> {
        let sql = "SELECT url, service, target_json, playlist_id, state, total, error, created_at,
                (SELECT coalesce(sum(written), 0) FROM import_job_item WHERE job_id = import_job.id),
                (SELECT count(*) FROM import_job_item WHERE job_id = import_job.id AND written = 1
                    AND (result_json LIKE '%\"status\":\"UNCERTAIN\"%' OR result_json LIKE '%\"status\":\"UNAVAILABLE\"%'))
            FROM import_job WHERE id = ?";
        type Row = (String, String, String, Option<String>, String, Option<i64>, Option<String>, i64, i64, i64);
        let read = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?));
        let row: Option<Row> = self.db.prepare_cached(sql)?.query_row([id], read).optional()?;
        let Some((url, service, target, playlist, state, total, error, created_at, done, attention)) = row else { return Ok(None) };
        let failure = || Failure::ALL.into_iter().find(|(_, name)| error.as_deref() == Some(name)).map(|(failure, _)| failure);
        Ok(Some(Job {
            id: id.into(),
            url,
            service: Service::of_key(&service).ok_or_else(|| format!("an import from {service}"))?,
            target: serde_json::from_str(&target)?,
            playlist,
            stage: match state.as_str() {
                "READING" => Stage::Reading,
                "MATCHING" => Stage::Matching,
                "DONE" => Stage::Done,
                _ => Stage::Failed(failure()),
            },
            created_at,
            total: total.map(|n| n as usize),
            done: done as usize,
            attention: attention as usize,
        }))
    }

    /// Writes down what the source has. A new playlist is made together with the note that it belongs to this import, so
    /// that none is ever left over.
    pub fn import_was_read(&mut self, job: &Job, source: ImportedPlaylist) -> Result<()> {
        let ImportedPlaylist { name, description, origin, mut tracks } = source;
        let key = |title: &str, artist: &str| (title.trim().to_lowercase(), artist.trim().to_lowercase());
        if let Target::Update { id } = &job.target {
            let entries = self.playlist(id)?.map(|list| list.entries).unwrap_or_default();
            let known: HashSet<_> = entries.iter().map(|entry| key(&entry.source_title, &entry.source_artist)).collect();
            let ids: HashSet<&TrackId> = entries.iter().filter_map(|entry| entry.track.as_ref()).map(|track| &track.id).collect();
            tracks.retain(|track| !known.contains(&key(&track.title, &track.artists.join(", "))) && track.native.as_ref().is_none_or(|native| !ids.contains(&native.id)));
        }
        self.change(|db| {
            let (made, playlist) = match &job.target {
                Target::New { name: given } => {
                    let id = new_id();
                    let name = given.clone().unwrap_or(name);
                    (vec![Operation::PlaylistCreated { playlist_id: id.clone(), name, description, origin: Some(origin) }], id)
                }
                Target::Existing { id } | Target::Update { id } => (Vec::new(), id.clone()),
            };
            let total = tracks.len() as i64;
            for (i, track) in tracks.into_iter().enumerate() {
                let sql = "INSERT OR IGNORE INTO import_job_item(job_id, idx, imported_json) VALUES (?, ?, ?)";
                db.prepare_cached(sql)?.execute(params![job.id, i as i64, serde_json::to_string(&Stored::from(track))?])?;
            }
            db.execute("UPDATE import_job SET playlist_id = ?, total = ?, state = 'MATCHING' WHERE id = ?", params![playlist, total, job.id])?;
            Ok((made, ()))
        })
    }

    /// The next songs to match and write.
    pub fn pending_imports(&self, id: &str, count: usize) -> Result<Vec<Pending>> {
        let mut query = self.db.prepare_cached("SELECT idx, imported_json FROM import_job_item WHERE job_id = ? AND written = 0 ORDER BY idx LIMIT ?")?;
        let rows = query.query_map(params![id, count as i64], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
        rows.map(|row| row.map_err(Into::into).and_then(|(i, json)| Ok((i, serde_json::from_str::<Stored>(&json)?.into())))).collect()
    }

    /// Adds matched songs to the playlist and notes that they are done.
    pub fn write_imports(&mut self, job: &str, playlist: &str, found: Vec<(Pending, Match)>) -> Result<()> {
        self.change(|db| {
            let mut entries = Vec::new();
            for ((i, imported), result) in found {
                let sql = "UPDATE import_job_item SET result_json = ?, written = 1 WHERE job_id = ? AND idx = ?";
                db.prepare_cached(sql)?.execute(params![serde_json::to_string(&result)?, job, i])?;
                entries.push(NewEntry {
                    track: result.track,
                    status: result.status,
                    source_title: imported.title,
                    source_artist: imported.artists.join(", "),
                    confidence: imported.native.is_none().then_some(result.confidence),
                });
            }
            Ok((add(db, playlist, entries, None)?.0, ()))
        })
    }

    pub fn finish_import(&mut self, id: &str) -> Result<()> {
        self.db.execute("UPDATE import_job SET state = 'DONE' WHERE id = ?", [id])?;
        Ok(())
    }

    pub fn fail_import(&mut self, id: &str, why: Failure) -> Result<()> {
        let why = Failure::ALL.into_iter().find(|(failure, _)| *failure == why).expect("all are listed").1;
        self.db.execute("UPDATE import_job SET state = 'FAILED', error = ? WHERE id = ?", [why, id])?;
        Ok(())
    }
}

/// A song that plays as it is.
pub fn native(track: Track) -> Match {
    Match { track: Some(track), confidence: 1.0, status: EntryStatus::Matched }
}

#[cfg(test)]
mod tests {
    use blossom_sources::{PlaylistOrigin, SourceKind};

    use super::*;
    use crate::testing::{device, track};

    const URL: &str = "https://music.youtube.com/playlist?list=PLx";

    fn source(songs: usize) -> ImportedPlaylist {
        let origin = PlaylistOrigin { source: Some(SourceKind::YoutubeMusic), service: "YouTube Music".into(), url: URL.into() };
        ImportedPlaylist { name: "Imported".into(), description: None, origin, tracks: (0..songs).map(|n| track(n).into()).collect() }
    }

    fn step(library: &mut Library, id: &str) -> usize {
        let job = library.import(id).unwrap().unwrap();
        let found: Vec<_> = library.pending_imports(id, 10).unwrap().into_iter().map(|pending| (pending.clone(), native(pending.1.native.unwrap()))).collect();
        let n = found.len();
        library.write_imports(id, &job.playlist.unwrap(), found).unwrap();
        n
    }

    fn whole(library: &mut Library, songs: usize, target: &Target) -> Job {
        let id = library.start_import(URL, Service::YoutubeMusic, target).unwrap();
        let job = library.import(&id).unwrap().unwrap();
        library.import_was_read(&job, source(songs)).unwrap();
        while step(library, &id) > 0 {}
        library.finish_import(&id).unwrap();
        library.import(&id).unwrap().unwrap()
    }

    #[test]
    fn an_import_goes_on_where_it_stopped() {
        let mut library = device("A", 0).library;
        let id = library.start_import(URL, Service::YoutubeMusic, &Target::New { name: None }).unwrap();
        assert_eq!(library.unfinished_imports().unwrap(), [id.as_str()]);
        let job = library.import(&id).unwrap().unwrap();
        assert_eq!((job.stage, job.total, &job.target), (Stage::Reading, None, &Target::New { name: None }));
        library.import_was_read(&job, source(35)).unwrap();
        assert_eq!((step(&mut library, &id), step(&mut library, &id)), (10, 10));
        let job = library.import(&id).unwrap().unwrap();
        assert_eq!((job.stage, job.total, job.done, job.attention), (Stage::Matching, Some(35), 20, 0));
        while step(&mut library, &id) > 0 {}
        library.finish_import(&id).unwrap();
        let list = library.playlist(&job.playlist.unwrap()).unwrap().unwrap();
        assert_eq!(list.entries.iter().map(|entry| entry.track.clone().unwrap().id).collect::<Vec<_>>(), (0..35).map(|n| track(n).id).collect::<Vec<_>>());
        assert_eq!((list.name.as_str(), list.origin.unwrap().url.as_str(), library.playlists().unwrap().len()), ("Imported", URL, 1));
        assert!(library.unfinished_imports().unwrap().is_empty());
    }

    #[test]
    fn a_refresh_adds_only_what_is_new() {
        let mut library = device("A", 0).library;
        let list = whole(&mut library, 5, &Target::New { name: Some("Mine".into()) }).playlist.unwrap();
        let again = whole(&mut library, 8, &Target::Update { id: list.clone() });
        assert_eq!((again.total, again.playlist.as_deref()), (Some(3), Some(list.as_str())));
        let entries = library.playlist(&list).unwrap().unwrap().entries;
        assert_eq!(entries.iter().map(|entry| entry.track.clone().unwrap().id).collect::<Vec<_>>(), (0..8).map(|n| track(n).id).collect::<Vec<_>>());
        whole(&mut library, 2, &Target::Existing { id: list.clone() });
        assert_eq!(library.playlist(&list).unwrap().unwrap().entries.len(), 10);
    }

    #[test]
    fn failures_leave_no_playlist() {
        let mut library = device("A", 0).library;
        let id = library.start_import(URL, Service::Spotify, &Target::New { name: None }).unwrap();
        library.fail_import(&id, Failure::NeedsLogin).unwrap();
        assert_eq!(library.import(&id).unwrap().unwrap().stage, Stage::Failed(Some(Failure::NeedsLogin)));
        assert!(library.playlists().unwrap().is_empty() && library.unfinished_imports().unwrap().is_empty());
    }

    #[test]
    fn what_needs_attention_is_counted() {
        let mut library = device("A", 0).library;
        let id = library.start_import(URL, Service::Spotify, &Target::New { name: None }).unwrap();
        let job = library.import(&id).unwrap().unwrap();
        library.import_was_read(&job, source(3)).unwrap();
        let playlist = library.import(&id).unwrap().unwrap().playlist.unwrap();
        let mut results = vec![Match { track: None, confidence: 0.1, status: EntryStatus::Unavailable }, Match { track: Some(track(7)), confidence: 0.6, status: EntryStatus::Uncertain }, native(track(2))];
        let found = library.pending_imports(&id, 50).unwrap().into_iter().map(|mut song| { song.1.native = None; (song, results.remove(0)) }).collect();
        library.write_imports(&id, &playlist, found).unwrap();
        let job = library.import(&id).unwrap().unwrap();
        assert_eq!((job.done, job.attention), (3, 2));
        let entry = &library.playlist(&playlist).unwrap().unwrap().entries[0];
        assert_eq!((entry.status, entry.confidence, entry.source_title.as_str()), (EntryStatus::Unavailable, Some(0.1), track(0).title.as_str()));
    }

    /// The Kotlin app reads and writes the same rows.
    #[test]
    fn the_stored_form() {
        assert_eq!(serde_json::to_string(&Target::New { name: None }).unwrap(), r#"{"type":"new","name":null}"#);
        assert_eq!(serde_json::from_str::<Target>(r#"{"type":"update","id":"x"}"#).unwrap(), Target::Update { id: "x".into() });
        let track = ImportedTrack { title: "T".into(), artists: vec!["A".into()], duration_ms: Some(5), isrc: None, native: None, album: None, source_key: Some("k".into()) };
        let stored = r#"{"title":"T","artists":["A"],"durationMs":5,"isrc":null,"nativeTrack":null,"album":null,"sourceKey":"k"}"#;
        assert_eq!(serde_json::to_string(&Stored::from(track)).unwrap(), stored);
        let result = serde_json::to_string(&Match { track: None, confidence: 0.0, status: EntryStatus::Unavailable }).unwrap();
        assert_eq!(result, r#"{"track":null,"confidence":0.0,"status":"UNAVAILABLE"}"#);
    }
}
