// SPDX-License-Identifier: AGPL-3.0-or-later
//! `LibraryProjector`: from operations to tables, whatever order they come in and however often. Every field remembers the
//! time it was written at, and only a later one replaces it. A deletion stays, and plays add up.

use blossom_sources::Track;
use rusqlite::{Connection, ToSql, params};

use crate::Result;
use crate::op::{Envelope, Operation};

pub fn apply(db: &Connection, envelope: &Envelope) -> Result<()> {
    let (hlc, at) = (&envelope.hlc.encode(), envelope.hlc.wall_ms);
    let run = |sql: &str, values: &[&dyn ToSql]| -> Result<usize> { Ok(db.prepare_cached(sql)?.execute(values)?) };
    let json = |track: &Track| serde_json::to_string(track);

    let playlist = |id: &str| {
        let sql = "INSERT OR IGNORE INTO playlist(id, name, name_hlc, description, description_hlc, origin_json, created_hlc, deleted_hlc, created_at, updated_at)
            VALUES (?, '', '', NULL, '', NULL, '', NULL, 0, 0)";
        run(sql, params![id])
    };
    let entry = |id: &str, entry: &str| {
        let sql = "INSERT OR IGNORE INTO playlist_entry(playlist_id, entry_id, track_json, status, source_title, source_artist, position, position_hlc,
            track_hlc, added_hlc, removed_hlc, added_at, match_confidence) VALUES (?, ?, NULL, 'MATCHED', '', '', '', '', '', '', NULL, 0, NULL)";
        playlist(id)?;
        run(sql, params![id, entry])
    };
    let rename = |id: &str, name: &str| {
        run("UPDATE playlist SET name = ?1, name_hlc = ?2, updated_at = max(updated_at, ?3) WHERE id = ?4 AND name_hlc < ?2", params![name, hlc, at, id])
    };
    let describe = |id: &str, description: &Option<String>| {
        let sql = "UPDATE playlist SET description = ?1, description_hlc = ?2, updated_at = max(updated_at, ?3) WHERE id = ?4 AND description_hlc < ?2";
        run(sql, params![description, hlc, at, id])
    };
    let place = |id: &str, entry: &str, position: &str| {
        let sql = "UPDATE playlist_entry SET position = ?1, position_hlc = ?2 WHERE playlist_id = ?3 AND entry_id = ?4 AND position_hlc < ?2";
        run(sql, params![position, hlc, id, entry])
    };
    let set_track = |id: &str, entry: &str, track: Option<String>, status: &str| {
        let sql = "UPDATE playlist_entry SET track_json = ?1, status = ?2, track_hlc = ?3 WHERE playlist_id = ?4 AND entry_id = ?5 AND track_hlc < ?3";
        run(sql, params![track, status, hlc, id, entry])
    };
    let touch = |id: &str| run("UPDATE playlist SET updated_at = max(updated_at, ?) WHERE id = ?", params![at, id]);
    let like = |id: &str, liked: i64| {
        run("UPDATE liked_track SET liked = ?1, hlc = ?2, liked_at = ?3 WHERE track_id = ?4 AND hlc < ?2", params![liked, hlc, at, id])
    };
    let ensure_like = |id: &str, track: &str| run("INSERT OR IGNORE INTO liked_track(track_id, track_json, liked, hlc, liked_at) VALUES (?, ?, 0, '', 0)", params![id, track]);

    match &envelope.op {
        Operation::PlaylistCreated { playlist_id: id, name, description, origin } => {
            let origin = origin.as_ref().map(serde_json::to_string).transpose()?;
            playlist(id)?;
            let sql = "UPDATE playlist SET created_hlc = ?1, origin_json = ?2, created_at = ?3 WHERE id = ?4 AND (created_hlc = '' OR created_hlc > ?1)";
            run(sql, params![hlc, origin, at, id])?;
            rename(id, name)?;
            describe(id, description)?;
        }
        Operation::PlaylistRenamed { playlist_id: id, name } => {
            playlist(id)?;
            rename(id, name)?;
        }
        Operation::PlaylistDescriptionSet { playlist_id: id, description } => {
            playlist(id)?;
            describe(id, description)?;
        }
        Operation::PlaylistDeleted { playlist_id: id } => {
            playlist(id)?;
            run("UPDATE playlist SET deleted_hlc = ?1 WHERE id = ?2 AND (deleted_hlc IS NULL OR deleted_hlc > ?1)", params![hlc, id])?;
        }
        Operation::EntryAdded { playlist_id: id, entry_id, track, status, source_title, source_artist, position, match_confidence } => {
            entry(id, entry_id)?;
            let sql = "UPDATE playlist_entry SET source_title = ?1, source_artist = ?2, match_confidence = ?3, added_at = ?4, added_hlc = ?5
                WHERE playlist_id = ?6 AND entry_id = ?7 AND (added_hlc = '' OR added_hlc > ?5)";
            run(sql, params![source_title, source_artist, match_confidence, at, hlc, id, entry_id])?;
            place(id, entry_id, position)?;
            set_track(id, entry_id, track.as_ref().map(json).transpose()?, status.name())?;
            touch(id)?;
        }
        Operation::EntryMoved { playlist_id: id, entry_id, position } => {
            entry(id, entry_id)?;
            place(id, entry_id, position)?;
        }
        Operation::EntryRemoved { playlist_id: id, entry_id } => {
            entry(id, entry_id)?;
            let sql = "UPDATE playlist_entry SET removed_hlc = ?1 WHERE playlist_id = ?2 AND entry_id = ?3 AND (removed_hlc IS NULL OR removed_hlc > ?1)";
            run(sql, params![hlc, id, entry_id])?;
            touch(id)?;
        }
        Operation::EntryTrackReplaced { playlist_id: id, entry_id, track, status } => {
            entry(id, entry_id)?;
            set_track(id, entry_id, Some(json(track)?), status.name())?;
        }
        Operation::TrackLiked { track } => {
            let (id, track) = (track.id.as_str(), json(track)?);
            ensure_like(id, &track)?;
            if like(id, 1)? > 0 {
                run("UPDATE liked_track SET track_json = ? WHERE track_id = ?", params![track, id])?;
            }
        }
        Operation::TrackUnliked { track_id } => {
            ensure_like(track_id.as_str(), "")?;
            like(track_id.as_str(), 0)?;
        }
        Operation::PlayRecorded { event } => {
            let values = params![event.id, event.track.id.as_str(), json(&event.track)?, event.started_at, event.played_ms, event.counted as i64, event.device_id];
            run("INSERT OR IGNORE INTO play_event VALUES (?, ?, ?, ?, ?, ?, ?)", values)?;
        }
        Operation::SettingChanged { key, json_value } => {
            run("INSERT OR IGNORE INTO setting(key, json_value, hlc) VALUES (?, '', '')", params![key])?;
            run("UPDATE setting SET json_value = ?1, hlc = ?2 WHERE key = ?3 AND hlc < ?2", params![json_value, hlc, key])?;
        }
    }
    Ok(())
}
