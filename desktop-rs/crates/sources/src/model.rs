// SPDX-License-Identifier: AGPL-3.0-or-later
//! `core/model` and `source/api`: songs, where they come from, and what a source answers with.

use std::fmt;
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// The prefix is the first part of every [`TrackId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SourceKind {
    YoutubeMusic,
    Youtube,
    Soundcloud,
    Untitled,
    Local,
    /// Unreleased songs from the community trackers; the source ID is the audio link.
    Tracker,
}

impl SourceKind {
    const ALL: [Self; 6] = [Self::YoutubeMusic, Self::Youtube, Self::Soundcloud, Self::Untitled, Self::Local, Self::Tracker];

    pub fn prefix(self) -> &'static str {
        match self {
            Self::YoutubeMusic => "ytm",
            Self::Youtube => "yt",
            Self::Soundcloud => "sc",
            Self::Untitled => "untitled",
            Self::Local => "local",
            Self::Tracker => "tk",
        }
    }
}

/// `<prefix>:<source id>`, e.g. `ytm:dQw4w9WgXcQ`. The source ID may itself contain colons.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TrackId(Arc<str>);

impl TrackId {
    pub fn new(kind: SourceKind, source_id: &str) -> Self {
        Self(format!("{}:{source_id}", kind.prefix()).into())
    }

    pub fn parse(value: &str) -> Option<Self> {
        let (prefix, id) = value.split_once(':')?;
        (!id.is_empty() && SourceKind::ALL.iter().any(|k| k.prefix() == prefix)).then(|| Self(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn parts(&self) -> (&str, &str) {
        self.0.split_once(':').expect("checked when made")
    }

    pub fn kind(&self) -> SourceKind {
        let prefix = self.parts().0;
        SourceKind::ALL.into_iter().find(|k| k.prefix() == prefix).expect("checked when made")
    }

    pub fn source_id(&self) -> &str {
        self.parts().1
    }
}

impl Serialize for TrackId {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for TrackId {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        Self::parse(&text).ok_or_else(|| de::Error::custom(format!("not a track ID: {text}")))
    }
}

impl fmt::Debug for TrackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistRef {
    pub id: Option<String>,
    pub name: String,
}

impl ArtistRef {
    pub fn named(name: impl Into<String>) -> Self {
        Self { id: None, name: name.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRef {
    pub id: Option<String>,
    pub title: String,
}

/// Its JSON is what the Kotlin apps store and sync, so names and nulls are theirs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub album: Option<AlbumRef>,
    /// 0 when the source didn't say.
    pub duration_ms: i64,
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub explicit: bool,
}

impl Track {
    pub fn artist_names(&self) -> String {
        names(&self.artists)
    }
}

/// Where an imported playlist came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistOrigin {
    pub source: Option<SourceKind>,
    pub service: String,
    pub url: String,
}

pub fn names(artists: &[ArtistRef]) -> String {
    artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchFilter {
    Songs,
    Albums,
    Artists,
    Playlists,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumSummary {
    pub id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub year: Option<i32>,
    pub artwork_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistSummary {
    pub id: String,
    pub name: String,
    pub artwork_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistSummary {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub artwork_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub songs: Vec<Track>,
    pub albums: Vec<AlbumSummary>,
    pub artists: Vec<ArtistSummary>,
    pub playlists: Vec<PlaylistSummary>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioQuality {
    Low,
    Normal,
    High,
}

/// A stream that can be played: the URL plus the headers every request for it must carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub mime_type: String,
    pub bitrate_kbps: Option<i32>,
    pub expires_at: Option<SystemTime>,
}

#[derive(Debug)]
pub enum Error {
    /// The song itself can't be played: removed, region-locked, age-restricted.
    Unavailable(String),
    /// The way there failed: no connection, a timeout, an answer that isn't one.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unavailable(why) | Error::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // The address can carry a visitor or a signature; it has no place in a message.
        let e = e.without_url();
        let cause = std::iter::successors(std::error::Error::source(&e), |e| e.source()).last();
        Error::Failed(cause.map_or_else(|| e.to_string(), |cause| format!("{e}: {cause}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_ids_keep_colons_and_refuse_strangers() {
        let id = TrackId::parse("tk:https://pillows.su/f/a").unwrap();
        assert_eq!((id.kind(), id.source_id()), (SourceKind::Tracker, "https://pillows.su/f/a"));
        assert_eq!(TrackId::new(SourceKind::YoutubeMusic, "dQw4w9WgXcQ").as_str(), "ytm:dQw4w9WgXcQ");
        for bad in ["dQw4w9WgXcQ", "ytm:", ":x", "nope:x"] {
            assert!(TrackId::parse(bad).is_none(), "{bad}");
        }
    }
}
