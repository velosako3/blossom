// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where music comes from: searching, browsing and finding the stream behind a song.

mod explicit;
pub mod hls;
pub mod import;
pub mod json;
pub mod links;
pub mod model;
pub mod soundcloud;
pub mod spotify;
#[cfg(test)]
mod testing;
pub mod text;
pub mod trackers;
pub mod untitled;
mod youtube;
pub mod ytm;

pub use model::*;

use reqwest::blocking::Client;

use import::{ImportError, ImportedPlaylist};
use links::{Link, Service};

/// The HTTP client all sources share: `Http.kt`'s limits.
pub fn http_client() -> reqwest::Result<Client> {
    let limit = std::time::Duration::from_secs;
    // A connection that has been quiet for long may be dead without anyone having said so.
    Client::builder().connect_timeout(limit(15)).timeout(limit(30)).pool_max_idle_per_host(2).pool_idle_timeout(limit(20)).build()
}

/// All places songs come from. Every call waits for the network.
pub struct Sources {
    pub ytm: ytm::Ytm,
    pub untitled: untitled::Untitled,
    pub soundcloud: soundcloud::SoundCloud,
    pub spotify: spotify::Spotify,
    pub trackers: trackers::Hosts,
    youtube: youtube::YouTube,
    explicit: explicit::ExplicitVersions,
}

impl Sources {
    /// The cookies are those of accounts that are signed in: `sp_dc` for Spotify, all of them for YouTube Music.
    pub fn new(http: Client, spotify_cookie: impl Fn() -> Option<String> + Send + Sync + 'static, ytm_cookie: ytm::Cookie) -> Self {
        Self {
            spotify: spotify::Spotify::new(http.clone(), spotify_cookie),
            ytm: ytm::Ytm::new(http.clone(), ytm_cookie),
            untitled: untitled::Untitled::new(http.clone()),
            soundcloud: soundcloud::SoundCloud::new(http.clone()),
            trackers: trackers::Hosts::new(http.clone()),
            youtube: youtube::YouTube::new(http),
            explicit: explicit::ExplicitVersions::default(),
        }
    }

    pub fn stream(&self, track: &Track, quality: AudioQuality) -> Result<StreamInfo, Error> {
        match track.id.kind() {
            SourceKind::YoutubeMusic => {
                let id = self.explicit.of(track, |query| Ok(self.ytm.search(query, SearchFilter::Songs)?.songs));
                self.ytm.stream(&id, quality)
            }
            // The same addresses lead to plain uploads.
            SourceKind::Youtube => self.ytm.stream(&track.id, quality),
            SourceKind::Soundcloud => self.soundcloud.stream(track.id.source_id()),
            SourceKind::Untitled => self.untitled.stream(track.id.source_id()),
            SourceKind::Tracker => self.trackers.stream(track.id.source_id()),
            SourceKind::Local => Err(Error::Unavailable("a file of another device".into())),
        }
    }

    /// Everything a link leads to.
    pub fn import(&self, link: &Link) -> Result<ImportedPlaylist, ImportError> {
        match link.service {
            Service::Spotify => self.spotify.import(&link.url),
            Service::YoutubeMusic => self.ytm.import(link),
            Service::Soundcloud => self.soundcloud.import(&link.url),
            Service::Untitled => self.untitled.import(&link.url),
        }
    }

    /// Whether the song is still there, for those whose links vanish.
    pub fn is_there(&self, id: &TrackId) -> Option<bool> {
        match id.kind() {
            SourceKind::Soundcloud => self.soundcloud.track(id.source_id()).ok().map(|track| track.is_some()),
            SourceKind::Untitled => self.untitled.track(id.source_id()).ok().map(|track| track.is_some()),
            _ => None,
        }
    }

    /// Uploads that may stand in for a song that is gone: from YouTube and SoundCloud, where re-uploads end up.
    pub fn replacements(&self, query: &str) -> Vec<Track> {
        let (youtube, soundcloud) = std::thread::scope(|scope| {
            let youtube = scope.spawn(|| self.youtube.search(query).unwrap_or_default());
            let soundcloud = self.soundcloud.search(query).unwrap_or_default();
            (youtube.join().unwrap_or_default(), soundcloud)
        });
        youtube.into_iter().take(15).chain(soundcloud.into_iter().take(15)).collect()
    }
}
