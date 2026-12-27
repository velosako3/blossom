// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is asked of the network. Every request runs on a thread of its own and reports back.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blossom_lyrics::{Finder, Lyrics, Query, Unreachable};
use blossom_player::{Lookup, StreamCache, Streams};
use blossom_shell::model::SearchTab;
use blossom_sources::ytm::{AlbumPage, ArtistPage, HomeSection, PlaylistPage, Ytm};
use blossom_sources::{AudioQuality, Error, SearchFilter, SearchResults, Track, TrackId};

use crate::log;

pub enum Page {
    Album(AlbumPage),
    Artist(ArtistPage),
    Playlist(PlaylistPage),
}

/// Which page to load, by what it is and its ID.
pub enum Address {
    Album(String),
    Artist(String),
    Playlist(String),
}

pub struct Online {
    ytm: Ytm,
    streams: StreamCache,
    lyrics: Finder,
    /// Go on with similar songs when the queue ends.
    pub autoplay: AtomicBool,
}

impl Online {
    pub fn new(http: reqwest::blocking::Client) -> Self {
        let ytm = Ytm::new(http.clone());
        Self { lyrics: Finder::new(http, ytm.client()), ytm, streams: StreamCache::default(), autoplay: AtomicBool::new(true) }
    }

    pub fn home(&self) -> Result<Vec<HomeSection>, Error> {
        self.ytm.home()
    }

    pub fn lyrics(&self, query: &Query) -> Result<Option<Lyrics>, Unreachable> {
        self.lyrics.find(query)
    }

    pub fn page(&self, address: &Address) -> Result<Page, Error> {
        match address {
            Address::Album(id) => self.ytm.album(id).map(Page::Album),
            Address::Artist(id) => self.ytm.artist(id).map(Page::Artist),
            Address::Playlist(id) => self.ytm.playlist(id).map(Page::Playlist),
        }
    }

    pub fn search(&self, query: &str, tab: SearchTab) -> Result<SearchResults, Error> {
        let filter = match tab {
            SearchTab::Songs => SearchFilter::Songs,
            SearchTab::Albums => SearchFilter::Albums,
            SearchTab::Artists => SearchFilter::Artists,
            SearchTab::Playlists => SearchFilter::Playlists,
        };
        self.ytm.search(query, filter)
    }
}

impl Streams for Online {
    fn resolve(&self, track: &Track) -> Lookup {
        // For scripts/try-app.sh where YouTube doesn't answer. Not in a release.
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var("BLOSSOM_TEST_STREAM") {
            return Lookup::Ready(blossom_sources::StreamInfo { url, headers: Vec::new(), mime_type: "audio/webm".into(), bitrate_kbps: None, expires_at: None });
        }
        let found = self.streams.resolve(&track.id, || self.ytm.stream(&track.id, AudioQuality::High));
        if let Lookup::Unavailable(why) | Lookup::Failed(why) = &found {
            log::line(&format!("no stream for {}: {why}", track.id.as_str()));
        }
        found
    }

    fn invalidate(&self, id: &TrackId) {
        self.streams.invalidate(id);
    }

    fn radio(&self, last: &Track) -> Vec<Track> {
        if !self.autoplay.load(Ordering::Relaxed) {
            return Vec::new();
        }
        self.ytm.radio(&last.id).inspect_err(|e| log::line(&format!("no similar songs: {e:?}"))).unwrap_or_default()
    }
}

/// Runs `ask` away from the thread that draws.
pub fn ask<T: 'static>(online: &Arc<Online>, ask: impl FnOnce(&Online) -> T + Send + 'static, then: impl FnOnce(T) + Send + 'static) {
    let online = online.clone();
    std::thread::Builder::new().name("online".into()).spawn(move || then(ask(&online))).expect("a thread for a request");
}
