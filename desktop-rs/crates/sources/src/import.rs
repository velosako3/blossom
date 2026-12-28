// SPDX-License-Identifier: AGPL-3.0-or-later
//! `PlaylistImporter.kt`: what a playlist somewhere else contains.

use std::fmt;

use crate::{Error, PlaylistOrigin, Track};

#[derive(Clone, Debug, PartialEq)]
pub struct ImportedTrack {
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: Option<i64>,
    pub isrc: Option<String>,
    /// Set when blossom plays the song itself, so that nothing has to be matched.
    pub native: Option<Track>,
    pub album: Option<String>,
    /// The service's own key for this song.
    pub source_key: Option<String>,
}

impl From<Track> for ImportedTrack {
    fn from(track: Track) -> Self {
        Self {
            title: track.title.clone(),
            artists: track.artists.iter().map(|artist| artist.name.clone()).collect(),
            duration_ms: Some(track.duration_ms),
            isrc: None,
            album: track.album.as_ref().map(|album| album.title.clone()),
            source_key: Some(track.id.as_str().into()),
            native: Some(track),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportedPlaylist {
    pub name: String,
    pub description: Option<String>,
    pub origin: PlaylistOrigin,
    pub tracks: Vec<ImportedTrack>,
}

#[derive(Debug, PartialEq)]
pub enum ImportError {
    NeedsLogin,
    NotFound,
    /// An answer that can't be read, or a link that isn't one.
    Unsupported(String),
    /// Worth another try later.
    Failed(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedsLogin => f.write_str("not signed in"),
            Self::NotFound => f.write_str("not found"),
            Self::Unsupported(why) | Self::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for ImportError {}

impl From<Error> for ImportError {
    fn from(e: Error) -> Self {
        match e {
            Error::Unavailable(_) => Self::NotFound,
            Error::Failed(why) => Self::Failed(why),
        }
    }
}

impl From<reqwest::Error> for ImportError {
    fn from(e: reqwest::Error) -> Self {
        Error::from(e).into()
    }
}
