// SPDX-License-Identifier: AGPL-3.0-or-later
//! Unreleased songs from the community trackers: the catalogues, and the file hosts their links lead to.

mod catalog;
mod hosts;
mod parser;

use serde::{Deserialize, Serialize};

pub use catalog::{Catalogs, curated};
pub use hosts::{Hosts, track_id};

use crate::{AlbumRef, ArtistRef, Track, TrackId};

/// The hosts turn unknown programs away.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0";

/// An artist and the IDs of their trackers: ArtistGrid's, a Google Sheet's, or the name of a site.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackerArtist {
    pub name: String,
    pub trackers: Vec<String>,
}

/// One song on a tracker. `kind` is what the tracker calls "Available Length": OG File, Full, Snippet and so on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackerSong {
    pub title: String,
    pub artist: String,
    pub era: String,
    pub era_artwork_url: Option<String>,
    pub credits: Option<String>,
    pub notes: Option<String>,
    pub duration_ms: i64,
    pub kind: String,
    pub quality: Option<String>,
    pub links: Vec<String>,
    pub leak_date: Option<String>,
    pub edit: bool,
    /// "ArtistGrid", "yetracker.cc" or "archive.org".
    pub source: String,
}

impl TrackerSong {
    /// The first link blossom can play.
    pub fn track_id(&self) -> Option<TrackId> {
        self.links.iter().find_map(|link| track_id(link))
    }

    pub fn is_full(&self) -> bool {
        is_full(&self.kind)
    }

    pub fn track(&self) -> Option<Track> {
        Some(Track {
            id: self.track_id()?,
            title: self.title.clone(),
            artists: vec![ArtistRef::named(&self.artist)],
            album: Some(AlbumRef { id: None, title: self.era.clone() }),
            duration_ms: self.duration_ms,
            artwork_url: self.era_artwork_url.clone(),
            explicit: false,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Era {
    pub name: String,
    pub artwork_url: Option<String>,
    pub description: Option<String>,
    pub songs: Vec<TrackerSong>,
}

/// Every unreleased song known of an artist, by era.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistCatalog {
    pub artist: String,
    pub eras: Vec<Era>,
    pub fetched_at_ms: i64,
}

/// A complete song, not a snippet or a part.
fn is_full(kind: &str) -> bool {
    let kind = kind.trim().to_lowercase();
    if ["snippet", "partial", "beat", "lost"].iter().any(|part| kind.contains(part)) {
        return false;
    }
    kind.starts_with("og") || kind.starts_with("full") || kind == "tagged" || kind.ends_with("bounce") || kind == "complete"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_a_full_song() {
        for kind in ["OG File", "Full", "Full HQ", "Full Lossless", "Tagged", "Stem Bounce", "Self-Bounce"] {
            assert!(is_full(kind), "{kind}");
        }
        for kind in ["Snippet", "HQ Snippet", "Partial", "Beat Only", "Confirmed", "Rumored", "Lost", ""] {
            assert!(!is_full(kind), "{kind}");
        }
    }
}
