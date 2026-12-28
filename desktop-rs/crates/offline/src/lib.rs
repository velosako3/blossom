// SPDX-License-Identifier: AGPL-3.0-or-later
//! `core/offline`: songs kept on this device, encrypted, for as long as something refers to them: the song itself, a
//! playlist it is in, or its import. The tables are the Kotlin app's.

mod cipher;
mod download;
mod store;

use blossom_sources::{AudioQuality, Error, StreamInfo, Track, TrackId};

pub use store::{Offline, Result, Saved, SavedSong, Setup};

/// `OfflineState`; a song that isn't saved has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Queued,
    Downloading,
    Saved,
    PausedStorage,
    PausedNetwork,
    Failed,
}

impl State {
    const ALL: [Self; 6] = [Self::Queued, Self::Downloading, Self::Saved, Self::PausedStorage, Self::PausedNetwork, Self::Failed];

    fn name(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Downloading => "DOWNLOADING",
            Self::Saved => "SAVED",
            Self::PausedStorage => "PAUSED_STORAGE",
            Self::PausedNetwork => "PAUSED_NETWORK",
            Self::Failed => "FAILED",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.name() == name)
    }
}

/// Why a song is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    Single(TrackId),
    Playlist(String),
    /// Links of untitled can vanish, so its songs are saved as they are imported.
    Untitled,
}

impl Reason {
    fn key(&self) -> String {
        match self {
            Self::Single(_) => "single".into(),
            Self::Playlist(id) => format!("playlist:{id}"),
            Self::Untitled => "untitled".into(),
        }
    }
}

/// `OfflineSettings`. Computers have no metered networks here, so "Wi-Fi only" is kept but holds nothing back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub wifi_only: bool,
    pub quality: AudioQuality,
    pub limit_bytes: Option<i64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { wifi_only: false, quality: AudioQuality::High, limit_bytes: None }
    }
}

/// Finds the stream to save. `fresh` is set when the last address stopped working.
pub type Find = dyn Fn(&Track, AudioQuality, bool) -> std::result::Result<StreamInfo, Error> + Send + Sync;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Some song is in another state, or a playlist is saved or no longer.
    Songs,
    /// More of a song is here.
    Bytes,
}

#[cfg(test)]
mod tests;
