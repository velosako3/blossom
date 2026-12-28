// SPDX-License-Identifier: AGPL-3.0-or-later
//! YouTube Music, as a guest: `YtmSource.kt` and `YtmBrowse.kt`.

mod client;
mod import;
pub(crate) mod json;
pub mod parser;
mod streams;

use std::sync::Arc;

pub use client::{Client, Cookie, is_account};
pub use streams::Streams;

use crate::model::{AlbumSummary, ArtistRef, ArtistSummary, AudioQuality, Error, PlaylistSummary, SearchFilter, SearchResults, StreamInfo, Track, TrackId};

/// One card in a home or artist carousel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeItem {
    Song(Track),
    Album(AlbumSummary),
    Artist(ArtistSummary),
    Playlist(PlaylistSummary),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeSection {
    pub title: String,
    pub items: Vec<HomeItem>,
    pub strapline: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumPage {
    pub id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub year: Option<i32>,
    pub artwork_url: Option<String>,
    pub tracks: Vec<Track>,
    pub playlist_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistPage {
    pub id: String,
    pub name: String,
    pub artwork_url: Option<String>,
    pub description: Option<String>,
    pub top_songs: Vec<Track>,
    pub sections: Vec<HomeSection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistPage {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub artwork_url: Option<String>,
    pub tracks: Vec<Track>,
    pub continuation: Option<String>,
}

/// Search params YouTube Music's own filter chips send.
fn params(filter: SearchFilter) -> &'static str {
    match filter {
        SearchFilter::Songs => "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
        SearchFilter::Albums => "EgWKAQIYAWoKEAkQBRAKEAMQBA%3D%3D",
        SearchFilter::Artists => "EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D",
        SearchFilter::Playlists => "EgeKAQQoAEABagoQCRAFEAoQAxAE",
    }
}

const MAX_PAGES: usize = 200;

/// Every call waits for the network: never call it from the thread that draws.
#[derive(Clone)]
pub struct Ytm {
    client: Arc<Client>,
    streams: Arc<Streams>,
}

impl Ytm {
    pub fn new(http: reqwest::blocking::Client, cookie: Cookie) -> Self {
        let client = Arc::new(Client::new(http.clone(), cookie));
        Self { streams: Arc::new(Streams::new(http, client.clone())), client }
    }

    /// For what else asks YouTube Music: the lyrics.
    pub fn client(&self) -> Arc<Client> {
        self.client.clone()
    }

    pub fn search(&self, query: &str, filter: SearchFilter) -> Result<SearchResults, Error> {
        let response = self.client.search(query, Some(params(filter)))?;
        Ok(match filter {
            SearchFilter::Songs => SearchResults { songs: parser::search_songs(&response), ..Default::default() },
            _ => SearchResults { songs: Vec::new(), ..parser::search(&response) },
        })
    }

    pub fn home(&self) -> Result<Vec<HomeSection>, Error> {
        Ok(parser::home(&self.client.browse("FEmusic_home")?))
    }

    pub fn album(&self, id: &str) -> Result<AlbumPage, Error> {
        Ok(parser::album(id, &self.client.browse(id)?))
    }

    pub fn artist(&self, id: &str) -> Result<ArtistPage, Error> {
        Ok(parser::artist(id, &self.client.browse(id)?))
    }

    /// The whole playlist, however many pages it has.
    pub fn playlist(&self, id: &str) -> Result<PlaylistPage, Error> {
        let address = if id.starts_with("VL") || id.starts_with("MPRE") { id.to_owned() } else { format!("VL{id}") };
        let mut page = parser::playlist(id, &self.client.browse(&address)?);
        let mut seen: std::collections::HashSet<TrackId> = page.tracks.iter().map(|t| t.id.clone()).collect();
        for _ in 0..MAX_PAGES {
            let Some(token) = page.continuation.take() else { break };
            let (more, next) = parser::continuation_tracks(&self.client.browse_continuation(&token)?);
            if more.is_empty() {
                break;
            }
            page.tracks.extend(more.into_iter().filter(|t| seen.insert(t.id.clone())));
            page.continuation = next;
        }
        page.continuation = None;
        Ok(page)
    }

    /// What YouTube Music would play after `seed`.
    pub fn radio(&self, seed: &TrackId) -> Result<Vec<Track>, Error> {
        let mut queue = parser::watch_queue(&self.client.next(seed.source_id())?);
        queue.retain(|t| t.id != *seed);
        Ok(queue)
    }

    pub fn stream(&self, id: &TrackId, quality: AudioQuality) -> Result<StreamInfo, Error> {
        self.streams.resolve(id.source_id(), quality)
    }
}
