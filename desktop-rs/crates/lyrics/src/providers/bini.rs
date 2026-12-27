// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/BiniLyrics.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! BiniLyrics: lrc.red's documents behind a search that also names the ISRC of the recording it matched.

use std::time::Duration;

use serde::Deserialize;

use super::lrc_red;
use crate::finder::{Lookup, Song, url};
use crate::line::LyricLine;
use crate::ttml;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Hit {
    #[serde(rename = "track_name")]
    title: Option<String>,
    #[serde(rename = "artist_name")]
    artist: Option<String>,
    duration: Option<f64>,
    pub isrc: Option<String>,
    #[serde(rename = "lyricsUrl")]
    lyrics_url: Option<String>,
}

/// Which recording this is, without fetching its words.
pub fn identify(lookup: &Lookup, song: &Song, timeout: Duration) -> Option<Hit> {
    #[derive(Deserialize)]
    struct Response {
        results: Vec<Hit>,
    }
    const BASE: &str = "https://lyrics-api.binimum.org/";
    let address = match &song.isrc {
        // Nothing else is worth sending: a title alongside could only disagree with the recording.
        Some(isrc) => url(BASE, &[("isrc", Some(isrc))]),
        None => url(BASE, &[("track", Some(&song.title)), ("artist", Some(&song.artist)), ("album", song.album.as_deref()), ("duration", song.seconds().as_deref())]),
    };
    let response: Response = serde_json::from_str(&lookup.request(&address, &[("Accept", "application/json")], timeout)?).ok()?;
    if song.isrc.is_some() { response.results.into_iter().next() } else { best(response.results, song) }
}

/// A search by name can put a different recording first, so a hit has to pass lrc.red's checks.
fn best(results: Vec<Hit>, song: &Song) -> Option<Hit> {
    let hits = results.iter().map(|h| lrc_red::Hit { isrc: h.isrc.clone(), title: h.title.clone(), artist: h.artist.clone(), duration: h.duration });
    let isrc = lrc_red::best(hits.collect(), &song.title, &song.artist, song.duration_ms)?.isrc;
    results.into_iter().find(|h| h.isrc == isrc)
}

/// The recording and its lines. `hit` is what an earlier [`identify`] found.
pub fn lyrics(lookup: &Lookup, song: &Song, hit: Option<&Hit>) -> Option<(Option<String>, Vec<LyricLine>)> {
    let hit = match hit {
        Some(hit) => hit.clone(),
        None => identify(lookup, song, Duration::from_secs(6))?,
    };
    let lines = ttml::parse(&lookup.document(hit.lyrics_url.as_deref().filter(|u| u.starts_with("https://"))?)?);
    (!lines.is_empty()).then_some((hit.isrc, lines))
}
