// SPDX-License-Identifier: AGPL-3.0-or-later
//! `OpLogCodec` and `SyncLayout`: what the shared files hold, and where they are.

use blossom_library::op::{Envelope, instant};
use serde::{Deserialize, Serialize};

const VERSION: i64 = 1;

/// Every operation this version understands.
const KNOWN: [&str; 12] = [
    "PlaylistCreated", "PlaylistRenamed", "PlaylistDescriptionSet", "PlaylistDeleted", "EntryAdded", "EntryMoved", "EntryRemoved", "EntryTrackReplaced",
    "TrackLiked", "TrackUnliked", "PlayRecorded", "SettingChanged",
];

#[derive(Debug, PartialEq)]
pub enum Line {
    Known(Box<Envelope>),
    /// From a newer blossom. It stays in the file and is never applied.
    Unknown,
    Corrupt(String),
}

/// One operation as a line of JSON, tagged `"v":1`.
pub fn encode(operation: &Envelope) -> String {
    let json = serde_json::to_string(operation).expect("an operation is plain data");
    format!("{{\"v\":{VERSION},{}", &json[1..])
}

pub fn decode(line: &str) -> Line {
    #[derive(Deserialize)]
    struct Head {
        v: Option<i64>,
        op: Option<Kind>,
    }
    #[derive(Deserialize)]
    struct Kind {
        r#type: Option<String>,
    }
    let head = match serde_json::from_str::<Head>(line) {
        Ok(head) => head,
        Err(e) => return Line::Corrupt(e.to_string()),
    };
    match head.v {
        None => return Line::Corrupt("no version".into()),
        Some(version) if version > VERSION => return Line::Unknown,
        _ => {}
    }
    if head.op.and_then(|op| op.r#type).is_some_and(|kind| !KNOWN.contains(&kind.as_str())) {
        return Line::Unknown;
    }
    serde_json::from_str(line).map_or_else(|e| Line::Corrupt(e.to_string()), |operation| Line::Known(Box::new(operation)))
}

/// The operations in `lines` this version understands.
pub fn known(lines: &str) -> Vec<Envelope> {
    let read = |line: &str| if let Line::Known(operation) = decode(line) { Some(*operation) } else { None };
    lines.lines().filter(|line| !line.trim().is_empty()).filter_map(read).collect()
}

pub const DEVICES: &str = "blossom/v1/devices";
pub const SEGMENT_MAX_BYTES: usize = 5 * 1024 * 1024;

pub fn manifest(device: &str) -> String {
    format!("{DEVICES}/{device}/manifest.json")
}

pub fn segment(device: &str, index: i32) -> String {
    format!("{DEVICES}/{device}/ops-{index}.jsonl")
}

/// A file of operations. Only the newest of a device ever changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub index: i32,
    pub bytes: i64,
    pub first_seq: i64,
    pub last_seq: i64,
}

/// What a device has published.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub device_id: String,
    pub device_name: String,
    pub segments: Vec<Segment>,
    pub last_seq: i64,
    #[serde(with = "instant")]
    pub updated_at: i64,
}

#[cfg(test)]
mod tests {
    use blossom_library::op::{EntryStatus, Hlc, Operation, PlayEvent};
    use blossom_sources::{AlbumRef, ArtistRef, PlaylistOrigin, SourceKind, Track, TrackId};

    use super::*;

    fn all() -> Vec<Operation> {
        let track = Track {
            id: TrackId::new(SourceKind::Untitled, "proj/trk"),
            title: "Kanye West – Song (Yedit) ✦".into(),
            artists: vec![ArtistRef { id: Some("a1".into()), name: "Uploader".into() }],
            album: Some(AlbumRef { id: None, title: "Proj".into() }),
            duration_ms: 105_290,
            artwork_url: Some("https://x/y.jpg".into()),
            explicit: true,
        };
        let (playlist_id, entry_id) = (|| "p1".to_owned(), || "e1".to_owned());
        let origin = PlaylistOrigin { source: Some(SourceKind::YoutubeMusic), service: "YouTube Music".into(), url: "https://music.youtube.com/playlist?list=PL".into() };
        let event = PlayEvent { id: "pe".into(), track: track.clone(), started_at: 1_800_000_000_123, played_ms: 31_000, counted: true, device_id: "dev".into() };
        let added = |track, status, match_confidence| {
            Operation::EntryAdded { playlist_id: playlist_id(), entry_id: entry_id(), track, status, source_title: "S".into(), source_artist: "U".into(), position: "V".into(), match_confidence }
        };
        vec![
            Operation::PlaylistCreated { playlist_id: playlist_id(), name: "Road trip".into(), description: Some("Summer 2026".into()), origin: Some(origin) },
            Operation::PlaylistRenamed { playlist_id: playlist_id(), name: "Road trip 2".into() },
            Operation::PlaylistDescriptionSet { playlist_id: playlist_id(), description: None },
            Operation::PlaylistDeleted { playlist_id: playlist_id() },
            added(Some(track.clone()), EntryStatus::Uncertain, Some(0.72)),
            added(None, EntryStatus::Unavailable, None),
            Operation::EntryMoved { playlist_id: playlist_id(), entry_id: entry_id(), position: "Va".into() },
            Operation::EntryRemoved { playlist_id: playlist_id(), entry_id: entry_id() },
            Operation::EntryTrackReplaced { playlist_id: playlist_id(), entry_id: entry_id(), track: track.clone(), status: EntryStatus::Matched },
            Operation::TrackLiked { track: track.clone() },
            Operation::TrackUnliked { track_id: track.id },
            Operation::PlayRecorded { event },
            Operation::SettingChanged { key: "theme".into(), json_value: "\"dark\"".into() },
        ]
    }

    #[test]
    fn every_operation_reads_back() {
        let mut kinds = Vec::new();
        for (seq, op) in (0..).zip(all()) {
            let envelope = Envelope { op_id: format!("op{seq}"), hlc: Hlc { wall_ms: 1_800_000_000_000 + seq, counter: 1, device_id: "dev".into() }, device_id: "dev".into(), seq, op };
            let line = encode(&envelope);
            assert!(line.starts_with("{\"v\":1,\"opId\":") && !line.contains('\n'));
            let kind = line.split_once("\"op\":{\"type\":\"").unwrap().1.split_once('"').unwrap().0;
            if !kinds.contains(&kind.to_owned()) {
                kinds.push(kind.to_owned());
            }
            assert_eq!(decode(&line), Line::Known(Box::new(envelope)));
        }
        assert_eq!(kinds, KNOWN);
    }

    #[test]
    fn newer_lines_are_left_alone_and_broken_ones_told_apart() {
        let line = r#"{"v":1,"opId":"a","hlc":{"wallMs":1,"counter":0,"deviceId":"d"},"deviceId":"d","seq":1,"op":{"type":"PlaylistRenamed","playlistId":"p","name":"n","new":1},"more":2}"#;
        assert!(matches!(decode(line), Line::Known(_)));
        assert_eq!(decode(&line.replace("PlaylistRenamed", "MoodSet")), Line::Unknown);
        assert_eq!(decode(&line.replace("\"v\":1", "\"v\":2")), Line::Unknown);
        for broken in [&line[..line.len() - 10], "hello", "[]", r#"{"opId":"a"}"#, r#"{"v":1,"opId":"a","op":{"type":"PlaylistRenamed"}}"#] {
            assert!(matches!(decode(broken), Line::Corrupt(_)), "{broken}");
        }
        assert_eq!(known(&format!("{line}\n\nhello\n{line}")).len(), 2);
    }

    #[test]
    fn a_manifest_looks_as_kotlin_writes_it() {
        let json = r#"{"deviceId":"dev","deviceName":"Desktop","segments":[{"index":0,"bytes":5000000,"firstSeq":0,"lastSeq":9999},{"index":1,"bytes":1234,"firstSeq":10000,"lastSeq":10020}],"lastSeq":10020,"updatedAt":"2027-01-15T08:00:00Z"}"#;
        let read: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!((read.segments.len(), read.updated_at), (2, 1_800_000_000_000));
        assert_eq!(serde_json::to_string(&read).unwrap(), json);
        assert_eq!((manifest("dev").as_str(), segment("dev", 1).as_str()), ("blossom/v1/devices/dev/manifest.json", "blossom/v1/devices/dev/ops-1.jsonl"));
    }
}
