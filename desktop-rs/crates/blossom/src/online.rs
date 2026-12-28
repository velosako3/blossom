// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is asked of the network. Every request runs on a thread of its own and reports back.

use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use blossom_local::Local;
use blossom_lyrics::{Finder, Lyrics, Query, Unreachable};
use blossom_offline::Offline;
use blossom_player::{Lookup, Media, StreamCache, Streams};
use blossom_shell::model::SearchTab;
use blossom_sources::ytm::{AlbumPage, ArtistPage, HomeSection, PlaylistPage, Ytm};
use blossom_sources::{AudioQuality, Error, SearchFilter, SearchResults, SourceKind, StreamInfo, Track, TrackId};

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
    /// Whether there is a network.
    connected: AtomicBool,
    saved: OnceLock<Offline>,
    local: OnceLock<Local>,
    /// Go on with similar songs when the queue ends.
    pub autoplay: AtomicBool,
}

impl Online {
    pub fn new(http: reqwest::blocking::Client) -> Self {
        let ytm = Ytm::new(http.clone());
        Self { lyrics: Finder::new(http, ytm.client()), ytm, streams: StreamCache::default(), connected: AtomicBool::new(true), saved: OnceLock::new(), local: OnceLock::new(), autoplay: AtomicBool::new(true) }
    }

    /// What is on this device.
    pub fn use_files(&self, saved: Option<Offline>, local: Local) {
        let _ = saved.map(|saved| self.saved.set(saved));
        let _ = self.local.set(local);
    }

    /// Whether that is news.
    pub fn set_connected(&self, connected: bool) -> bool {
        self.connected.swap(connected, Ordering::Relaxed) != connected
    }

    /// Finds the stream of a song; `fresh` if the last address stopped working.
    pub fn stream(&self, track: &Track, quality: AudioQuality, fresh: bool) -> Result<StreamInfo, Error> {
        if fresh {
            self.streams.invalidate(&track.id);
        }
        // For scripts/try-app.sh where YouTube doesn't answer. Not in a release.
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var("BLOSSOM_TEST_STREAM") {
            return Ok(StreamInfo { url, headers: Vec::new(), mime_type: "audio/webm".into(), bitrate_kbps: None, expires_at: None });
        }
        self.ytm.stream(&track.id, quality)
    }

    /// Those kept with a music file.
    pub fn lyrics_of_file(&self, track: &Track) -> Option<Lyrics> {
        let path = self.local.get()?.path(&track.id)?;
        blossom_local::lyrics(&path, |text| blossom_lyrics::parse_local(text, "local", Some(track.duration_ms)))
    }

    pub fn home(&self) -> Result<Vec<HomeSection>, Error> {
        self.ytm.home()
    }

    pub fn lyrics(&self, query: &Query) -> Result<Option<Lyrics>, Unreachable> {
        if !self.is_online() {
            return Err(Unreachable);
        }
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
        if track.id.kind() == SourceKind::Local {
            return self.local.get().and_then(|local| local.path(&track.id)).map_or(Lookup::Missing, |path| Lookup::Ready(Media::File(path)));
        }
        if let Some(saved) = self.saved.get().filter(|saved| saved.is_saved(&track.id)) {
            let (saved, id, duration_ms) = (saved.clone(), track.id.clone(), Some(track.duration_ms));
            return Lookup::Ready(Media::Open(Arc::new(move || {
                let song = saved.open_song(&id).ok_or_else(|| std::io::Error::other("the saved song can't be read"))?;
                let length = song.length();
                Ok(blossom_audio::Opened::new(song, length, duration_ms))
            })));
        }
        if !self.is_online() {
            return Lookup::Missing;
        }
        let found = self.streams.resolve(&track.id, || self.stream(track, AudioQuality::High, false));
        match found {
            Lookup::Unavailable(why) | Lookup::Failed(why) if !self.is_online() => {
                log::line(&format!("offline, no stream for {}: {why}", track.id.as_str()));
                Lookup::Missing
            }
            found => {
                if let Lookup::Unavailable(why) | Lookup::Failed(why) = &found {
                    log::line(&format!("no stream for {}: {why}", track.id.as_str()));
                }
                found
            }
        }
    }

    fn invalidate(&self, id: &TrackId) {
        self.streams.invalidate(id);
    }

    fn radio(&self, last: &Track) -> Vec<Track> {
        if !self.autoplay.load(Ordering::Relaxed) || !self.is_online() {
            return Vec::new();
        }
        self.ytm.radio(&last.id).inspect_err(|e| log::line(&format!("no similar songs: {e:?}"))).unwrap_or_default()
    }

    fn is_online(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }
}

/// Runs `ask` away from the thread that draws.
pub fn ask<T: 'static>(online: &Arc<Online>, ask: impl FnOnce(&Online) -> T + Send + 'static, then: impl FnOnce(T) + Send + 'static) {
    let online = online.clone();
    std::thread::Builder::new().name("online".into()).spawn(move || then(ask(&online))).expect("a thread for a request");
}
