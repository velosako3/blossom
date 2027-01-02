// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is asked of the network. Every request runs on a thread of its own and reports back.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use blossom_local::Local;
use blossom_lyrics::{Finder, Lyrics, Query, Unreachable};
use blossom_offline::Offline;
use blossom_player::{Lookup, Media, StreamCache, Streams};
use blossom_shell::model::SearchTab;
use blossom_sources::import::{ImportError, ImportedPlaylist};
use blossom_sources::links::Link;
use blossom_sources::trackers::{ArtistCatalog, Catalogs, TrackerArtist, curated};
use blossom_sources::ytm::{AlbumPage, ArtistPage, HomeSection, PlaylistPage};
use blossom_sources::{AudioQuality, Error, SearchFilter, SearchResults, SourceKind, Sources, StreamInfo, Track, TrackId};

use crate::accounts::{self, Accounts};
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
    sources: Sources,
    catalogs: Option<Catalogs>,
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
    /// `trackers` is the folder for their catalogues.
    pub fn new(http: reqwest::blocking::Client, trackers: Option<PathBuf>, accounts: Arc<Accounts>) -> Self {
        let ytm = accounts.clone();
        let sources = Sources::new(http.clone(), move || accounts.get(accounts::SPOTIFY), Box::new(move || ytm.get(accounts::YOUTUBE_MUSIC)));
        let catalogs = trackers.map(|folder| Catalogs::new(http.clone(), folder));
        Self { lyrics: Finder::new(http, sources.ytm.client()), sources, catalogs, streams: StreamCache::default(), connected: AtomicBool::new(true), saved: OnceLock::new(), local: OnceLock::new(), autoplay: AtomicBool::new(true) }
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
        // For scripts/try-app.sh where YouTube doesn't answer, and for scripts/measure-app. Not in ordinary use.
        if let Ok(url) = std::env::var("BLOSSOM_TEST_STREAM")
            && (cfg!(debug_assertions) || std::env::var_os("BLOSSOM_SCRIPT").is_some())
        {
            return Ok(StreamInfo { url, headers: Vec::new(), mime_type: "audio/webm".into(), bitrate_kbps: None, expires_at: None });
        }
        self.sources.stream(track, quality)
    }

    pub fn import(&self, link: &Link) -> Result<ImportedPlaylist, ImportError> {
        self.sources.import(link)
    }

    /// The songs of YouTube Music for these words. None if it doesn't answer.
    pub fn songs(&self, query: &str) -> Option<Vec<Track>> {
        self.sources.ytm.search(query, SearchFilter::Songs).map(|found| found.songs).ok()
    }

    /// Songs for the place of one that is missing: `uploads`, or those of YouTube Music.
    pub fn replacements(&self, query: &str, uploads: bool) -> Vec<Track> {
        if uploads {
            return self.sources.replacements(query);
        }
        self.songs(query).unwrap_or_default().into_iter().take(15).collect()
    }

    pub fn is_there(&self, id: &TrackId) -> Option<bool> {
        self.sources.is_there(id)
    }

    pub fn unreleased_artists(&self) -> Vec<TrackerArtist> {
        self.catalogs.as_ref().map_or_else(curated, Catalogs::artists)
    }

    pub fn unreleased_songs(&self, artist: &str, refresh: bool) -> Result<ArtistCatalog, Error> {
        let catalogs = self.catalogs.as_ref().ok_or_else(|| Error::Failed("no folder for catalogues".into()))?;
        let known = catalogs.artists().into_iter().chain(curated()).find(|other| other.name == artist);
        catalogs.catalog(&known.unwrap_or_else(|| TrackerArtist { name: artist.into(), trackers: Vec::new() }), refresh)
    }

    /// Another address for a cover that can't be had at the one that is kept with its song. `data` is the app's folder.
    pub fn other_cover(&self, data: &Path, url: &str) -> Option<String> {
        if url.starts_with("file:") {
            // Kept by another device, or by the app when its folder was elsewhere: `<song>-<picture>.img` has the same name here.
            let name = url.rsplit('/').next()?;
            let song = name.split_once('-')?.0;
            let here = data.join("artwork");
            let same = Some(here.join(name)).filter(|path| path.is_file());
            let of_song = || std::fs::read_dir(&here).ok()?.flatten().map(|entry| entry.path()).find(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&format!("{song}-"))));
            return url::Url::from_file_path(same.or_else(of_song)?).ok().map(Into::into);
        }
        // untitled signs the addresses of its covers for a while only. The page of the song has a new one.
        let (path, _) = url.split_once('?').filter(|(path, _)| path.contains("untitled.stream/storage/v1/object/sign/"))?;
        let song = blossom_library::song_with_cover(&data.join("blossom.db"), path).filter(|song| song.kind() == SourceKind::Untitled)?;
        self.sources.untitled.track(song.source_id()).ok()??.artwork_url
    }

    /// Those kept with a music file.
    pub fn lyrics_of_file(&self, track: &Track) -> Option<Lyrics> {
        let path = self.local.get()?.path(&track.id)?;
        blossom_local::lyrics(&path, |text| blossom_lyrics::parse_local(text, "local", Some(track.duration_ms)))
    }

    pub fn home(&self) -> Result<Vec<HomeSection>, Error> {
        self.sources.ytm.home()
    }

    pub fn lyrics(&self, query: &Query) -> Result<Option<Lyrics>, Unreachable> {
        if !self.is_online() {
            return Err(Unreachable);
        }
        self.lyrics.find(query)
    }

    pub fn page(&self, address: &Address) -> Result<Page, Error> {
        match address {
            Address::Album(id) => self.sources.ytm.album(id).map(Page::Album),
            Address::Artist(id) => self.sources.ytm.artist(id).map(Page::Artist),
            Address::Playlist(id) => self.sources.ytm.playlist(id).map(Page::Playlist),
        }
    }

    pub fn search(&self, query: &str, tab: SearchTab) -> Result<SearchResults, Error> {
        let filter = match tab {
            SearchTab::Songs => SearchFilter::Songs,
            SearchTab::Albums => SearchFilter::Albums,
            SearchTab::Artists => SearchFilter::Artists,
            SearchTab::Playlists => SearchFilter::Playlists,
        };
        self.sources.ytm.search(query, filter)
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
        if !self.autoplay.load(Ordering::Relaxed) || !self.is_online() || last.id.kind() != SourceKind::YoutubeMusic {
            return Vec::new();
        }
        self.sources.ytm.radio(&last.id).inspect_err(|e| log::line(&format!("no similar songs: {e:?}"))).unwrap_or_default()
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
