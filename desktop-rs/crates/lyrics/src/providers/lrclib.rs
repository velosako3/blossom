// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/LrcLib.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! LRCLIB: a free community database of whole lines, asked for the exact song and then searched.

use serde::Deserialize;

use crate::finder::{Lookup, Song, url};
use crate::line::LyricLine;
use crate::lrc::{parse_lrc, regex};
use crate::query::one_spaced;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    duration: Option<f64>,
    synced_lyrics: Option<String>,
}

pub fn lyrics(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    // LRCLIB files Kanye West's newer songs under "Ye".
    regex!(KANYE, r"(?i)\bkanye west\b");
    let as_ye = KANYE.replace_all(&song.artist, "Ye");
    lyrics_as(lookup, song, &song.artist).or_else(|| (as_ye != song.artist).then(|| lyrics_as(lookup, song, &as_ye))?)
}

fn lyrics_as(lookup: &Lookup, song: &Song, artist: &str) -> Option<Vec<LyricLine>> {
    let (title, artist) = (clean(&song.title), clean(artist));
    let seconds = song.duration_ms / 1_000;
    let get = |path: &str, duration: Option<&str>| {
        lookup.get(&url(&format!("https://lrclib.net/api/{path}"), &[("track_name", Some(&title)), ("artist_name", Some(&artist)), ("duration", duration)]))
    };
    let exact = get("get", Some(&seconds.to_string())).and_then(|a| serde_json::from_str::<Entry>(&a).ok()?.synced_lyrics);
    let searched = || {
        let mut hits: Vec<Entry> = serde_json::from_str(&get("search", None)?).ok()?;
        // The search is fuzzy; only the same song by the same artist counts, the closest in length first.
        hits.retain(|h| h.synced_lyrics.as_ref().is_some_and(|l| !l.trim().is_empty()) && same_song(&h.track_name, &h.artist_name, &title, &artist));
        let distance = |h: &Entry| (h.duration.unwrap_or(0.0) - seconds as f64).abs();
        hits.into_iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))?.synced_lyrics
    };
    Some(parse_lrc(&exact.or_else(searched)?)).filter(|l| !l.is_empty())
}

fn same_song(hit_title: &str, hit_artist: &str, title: &str, artist: &str) -> bool {
    regex!(BRACKETED, r"[(\[][^)\]]*[)\]]");
    let norm = |t: &str| one_spaced(&BRACKETED.replace_all(&t.to_lowercase(), " ").replace(|c: char| !c.is_alphanumeric(), " "));
    let hit = norm(hit_artist);
    norm(hit_title) == norm(title) && artist.split([',', '&']).map(norm).any(|a| !a.is_empty() && (hit.contains(&a) || a.contains(&hit)))
}

/// YouTube Music's titles are noisy, `(From "Raees")` and `| Official Video`, and LRCLIB matches the plain name.
fn clean(name: &str) -> String {
    regex!(
        NOISE,
        r"(?i)\((?:from|feat\.?|official|lyrical|video|audio|remix)[^)]*\)|\[[^\]]*\]|\b(?:official (?:video|audio|music video)|lyrical|full song|4k video)\b"
    );
    let bare = NOISE.replace_all(name, " ");
    let bare = one_spaced(bare.split(" | ").next().unwrap_or_default());
    if bare.is_empty() { name.to_owned() } else { bare }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_hits_must_be_the_same_song() {
        assert!(same_song("WW3", "Ye", "WW3", "Ye"));
        assert!(same_song("Runaway (feat. Pusha T)", "Kanye West", "Runaway", "Kanye West, Pusha T"));
        assert!(same_song("GAS CHAMBERS", "Ye", "Gas Chambers", "Ye"));
        assert!(!same_song("Nitrous", "Joji", "NITROUS", "Ye"));
        assert!(!same_song("So Much Money (WW3)", "Gucci Mane", "WW3", "Ye"));
    }

    #[test]
    fn noise_comes_off_titles() {
        assert_eq!(clean("Zaalima (From \"Raees\") | Official Video"), "Zaalima");
        assert_eq!(clean("[x]"), "[x]");
    }
}
