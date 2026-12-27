// SPDX-License-Identifier: AGPL-3.0-or-later
//! `core/model/sync`: every change to the library is an operation, kept in a log and synced. The JSON is the Kotlin apps'.

use std::cmp::Ordering;
use std::sync::Mutex;
use std::time::SystemTime;

use blossom_sources::{SourceKind, Track, TrackId};
use serde::{Deserialize, Serialize};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// A time of the hybrid logical clock: wall time, then counter, then device.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hlc {
    pub wall_ms: i64,
    pub counter: i32,
    pub device_id: String,
}

impl Hlc {
    /// Sorts as text like the time itself.
    pub fn encode(&self) -> String {
        format!("{:015}-{:06}-{}", self.wall_ms, self.counter, self.device_id)
    }
}

/// Gives out times that never go back, whatever the computer's clock does, and that come after all those received.
pub struct HybridClock {
    device: String,
    last: Mutex<(i64, i32)>,
    wall: Box<dyn Fn() -> i64 + Send + Sync>,
}

impl HybridClock {
    pub fn new(device: &str, wall: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        Self { device: device.into(), last: Mutex::new((0, 0)), wall: Box::new(wall) }
    }

    pub fn now(&self) -> Hlc {
        let mut last = self.last.lock().expect("clock");
        let wall = (self.wall)();
        *last = if wall > last.0 { (wall, 0) } else { (last.0, last.1 + 1) };
        self.stamp(*last)
    }

    pub fn receive(&self, remote: &Hlc) {
        let mut last = self.last.lock().expect("clock");
        let wall = last.0.max(remote.wall_ms).max((self.wall)());
        let counter = match (wall.cmp(&last.0), wall.cmp(&remote.wall_ms)) {
            (Ordering::Equal, Ordering::Equal) => last.1.max(remote.counter) + 1,
            (Ordering::Equal, _) => last.1 + 1,
            (_, Ordering::Equal) => remote.counter + 1,
            _ => 0,
        };
        *last = (wall, counter);
    }

    fn stamp(&self, (wall_ms, counter): (i64, i32)) -> Hlc {
        Hlc { wall_ms, counter, device_id: self.device.clone() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum EntryStatus {
    Matched,
    Uncertain,
    Unavailable,
}

impl EntryStatus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Matched => "MATCHED",
            Self::Uncertain => "UNCERTAIN",
            Self::Unavailable => "UNAVAILABLE",
        }
    }
}

/// Where an imported playlist came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistOrigin {
    pub source: Option<SourceKind>,
    pub service: String,
    pub url: String,
}

/// One time a song was listened to. `counted` follows the 30-second rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayEvent {
    pub id: String,
    pub track: Track,
    #[serde(with = "instant")]
    pub started_at: i64,
    pub played_ms: i64,
    pub counted: bool,
    pub device_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum Operation {
    PlaylistCreated { playlist_id: String, name: String, description: Option<String>, origin: Option<PlaylistOrigin> },
    PlaylistRenamed { playlist_id: String, name: String },
    PlaylistDescriptionSet { playlist_id: String, description: Option<String> },
    PlaylistDeleted { playlist_id: String },
    EntryAdded {
        playlist_id: String,
        entry_id: String,
        track: Option<Track>,
        status: EntryStatus,
        source_title: String,
        source_artist: String,
        position: String,
        match_confidence: Option<f32>,
    },
    EntryMoved { playlist_id: String, entry_id: String, position: String },
    EntryRemoved { playlist_id: String, entry_id: String },
    EntryTrackReplaced { playlist_id: String, entry_id: String, track: Track, status: EntryStatus },
    TrackLiked { track: Track },
    TrackUnliked { track_id: TrackId },
    PlayRecorded { event: PlayEvent },
    SettingChanged { key: String, json_value: String },
}

/// An operation as it is stored and synced. `seq` counts the operations of its device from 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub op_id: String,
    pub hlc: Hlc,
    pub device_id: String,
    pub seq: i64,
    pub op: Operation,
}

/// `kotlin.time.Instant` as text, such as `2026-11-21T10:00:00.120Z`, for a time in milliseconds.
mod instant {
    use serde::{Deserialize, Deserializer, Serializer, de};

    pub fn serialize<S: Serializer>(ms: &i64, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&super::write_instant(*ms))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<i64, D::Error> {
        let text = String::deserialize(from)?;
        super::read_instant(&text).ok_or_else(|| de::Error::custom(format!("not a time: {text}")))
    }
}

const DAY_MS: i64 = 86_400_000;

fn write_instant(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(DAY_MS), ms.rem_euclid(DAY_MS));
    // Days to a date, after Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let fraction = if rest % 1000 == 0 { String::new() } else { format!(".{:03}", rest % 1000) };
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}{fraction}Z", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60)
}

fn read_instant(text: &str) -> Option<i64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let number = |text: &str| text.parse::<i64>().ok();
    let mut date = date.splitn(3, '-').map(number);
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (time, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut time = time.split(':').map(number);
    let (hour, minute, second) = (time.next()??, time.next()??, time.next().unwrap_or(Some(0))?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let ms = number(&format!("{fraction:0<3}")[..3])?;
    // A date to days, after days_from_civil.
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * DAY_MS + (hour * 3600 + minute * 60 + second) * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

    use super::*;

    fn time(wall_ms: i64, counter: i32, device: &str) -> Hlc {
        Hlc { wall_ms, counter, device_id: device.into() }
    }

    #[test]
    fn the_clock_never_goes_back() {
        let wall = Arc::new(AtomicI64::new(1000));
        let clock = HybridClock::new("d", { let wall = wall.clone(); move || wall.load(Relaxed) });
        assert_eq!((clock.now(), clock.now()), (time(1000, 0, "d"), time(1000, 1, "d")));
        wall.store(900, Relaxed);
        assert_eq!(clock.now(), time(1000, 2, "d"));
        let remote = time(5000, 3, "other");
        clock.receive(&remote);
        assert!(clock.now() > remote);
    }

    #[test]
    fn times_sort_as_text_like_themselves() {
        let times = [time(1, 9, "z"), time(2, 0, "a"), time(2, 0, "z"), time(2, 1, "a"), time(2, 1, "b"), time(1_800_000_000_000, 0, "a")];
        assert!(times.is_sorted() && times.iter().map(Hlc::encode).is_sorted());
    }

    #[test]
    fn instants_read_back() {
        for (ms, text) in [(0, "1970-01-01T00:00:00Z"), (1_800_000_000_120, "2027-01-15T08:00:00.120Z"), (951_782_400_000, "2000-02-29T00:00:00Z"), (-1, "1969-12-31T23:59:59.999Z")] {
            assert_eq!((write_instant(ms).as_str(), read_instant(text)), (text, Some(ms)));
        }
        assert_eq!(read_instant("2027-01-15T08:00:00.123456789Z"), Some(1_800_000_000_123));
        assert_eq!(read_instant("yesterday"), None);
    }

    #[test]
    fn operations_look_as_kotlin_writes_them() {
        let json = r#"{"type":"EntryAdded","playlistId":"p","entryId":"e","track":{"id":"ytm:v","title":"T","artists":[{"id":null,"name":"A"}],"album":null,"durationMs":1,"artworkUrl":null,"explicit":false},"status":"MATCHED","sourceTitle":"T","sourceArtist":"A","position":"V","matchConfidence":0.87}"#;
        let op: Operation = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&op).unwrap(), json);
        let origin = r#"{"type":"PlaylistCreated","playlistId":"p","name":"N","description":null,"origin":{"source":"YOUTUBE_MUSIC","service":"s","url":"u"}}"#;
        assert_eq!(serde_json::to_string(&serde_json::from_str::<Operation>(origin).unwrap()).unwrap(), origin);
    }
}
