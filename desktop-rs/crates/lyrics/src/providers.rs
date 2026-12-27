// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/{BetterLyrics,Unison}.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! One module per database. Each answers `None` for a miss and for a failure alike.

pub mod bini;
pub mod genius;
pub mod kugou;
pub mod lrc_red;
pub mod lrclib;
pub mod lyrics_plus;
pub mod musixmatch;
pub mod paxsenix;
pub mod youtube;

use serde::Deserialize;

use crate::finder::{Lookup, Song, url};
use crate::line::LyricLine;
use crate::{lrc, ttml};

/// Apple Music's TTML from the YouTube Music extension of the same name, or QQ Music's karaoke timings through the
/// same host's `portato` endpoint.
pub fn better_lyrics(lookup: &Lookup, song: &Song, portato: bool) -> Option<Vec<LyricLine>> {
    let base = if portato { "https://lyrics-api.boidu.dev/qq/getLyrics" } else { "https://lyrics-api.boidu.dev/getLyrics" };
    lrc::parse_any(&lookup.get(&url(base, &[("s", Some(&song.title)), ("a", Some(&song.artist)), ("d", song.seconds().as_deref()), ("al", song.album.as_deref())]))?)
}

/// Lyrics contributed by listeners: thin, and occasionally the only place a track exists.
pub fn unison(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    #[derive(Deserialize)]
    struct Response {
        success: Option<bool>,
        data: Option<Entry>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Entry {
        lyrics: Option<String>,
        format: Option<String>,
        sync_type: Option<String>,
    }
    let address = url(
        "https://unison.boidu.dev/lyrics",
        &[("song", Some(&song.title)), ("artist", Some(&song.artist)), ("album", song.album.as_deref()), ("duration", song.seconds().as_deref())],
    );
    let response: Response = serde_json::from_str(&lookup.get(&address)?).ok()?;
    let entry = response.data.filter(|_| response.success == Some(true))?;
    let text = entry.lyrics?;
    let is = |value: &Option<String>, name: &str| value.as_ref().is_some_and(|v| v.eq_ignore_ascii_case(name));
    let lines = if is(&entry.format, "ttml") {
        ttml::parse(&text)
    } else if is(&entry.sync_type, "plain") {
        lrc::untimed(&text)
    } else {
        let words = lrc::parse_enhanced(&text);
        if words.is_empty() { lrc::parse_lrc(&text) } else { words }
    };
    Some(lines).filter(|l| !l.is_empty())
}
