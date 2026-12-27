// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/LrcRed.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! lrc.red: Apple Music TTML, per syllable, filed by ISRC, so a known recording can't come back as the wrong edit.

use std::collections::HashSet;

use serde::Deserialize;

use crate::finder::{Lookup, Song, url};
use crate::line::LyricLine;
use crate::lrc::regex;
use crate::query::one_spaced;
use crate::ttml;

/// How far a hit's length may be from the playing track's, in seconds.
const TOLERANCE: f64 = 3.0;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Hit {
    pub isrc: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration: Option<f64>,
}

pub fn lyrics(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    let document = |address: &str| Some(ttml::parse(&lookup.document(address)?)).filter(|l| !l.is_empty());
    let known = song.isrc.as_deref().and_then(document_url);
    if let Some(lines) = known.as_deref().and_then(document) {
        return Some(lines);
    }
    // The same song is often catalogued under a sibling release's code.
    #[derive(Deserialize)]
    struct Response {
        hits: Vec<Hit>,
    }
    let words = format!("{} {}", song.title, song.artist);
    let response: Response = serde_json::from_str(&lookup.get(&url("https://lrc.red/search.json", &[("q", Some(words.trim()))]))?).ok()?;
    let hit = best(response.hits, &song.title, &song.artist, song.duration_ms)?;
    let found = hit.isrc.as_deref().and_then(document_url).filter(|f| known.as_ref() != Some(f))?;
    document(&found)
}

fn document_url(isrc: &str) -> Option<String> {
    regex!(ISRC, r"^[A-Z]{2}[A-Z0-9]{3}\d{7}$");
    let isrc = isrc.trim().to_ascii_uppercase();
    ISRC.is_match(&isrc).then(|| format!("https://lrc.red/s/{isrc}.ttml"))
}

/// The hit that is this recording, or `None` if none is sure to be: the same title outside its brackets, the same
/// version words inside them, a shared artist and a length close by. The closest in length wins.
pub fn best(hits: Vec<Hit>, title: &str, artist: &str, duration_ms: i64) -> Option<Hit> {
    let (wanted, version, artists) = (core_of(title), version_of(title), artists_of(artist));
    let distance = |hit: &Hit| hit.duration.filter(|_| duration_ms > 0).map_or(0.0, |d| (d - duration_ms as f64 / 1_000.0).abs());
    let is_it = |hit: &Hit| {
        let Some(name) = &hit.title else { return false };
        hit.isrc.as_deref().and_then(document_url).is_some()
            && core_of(name) == wanted
            && version_of(name) == version
            && (artists.is_empty() || !artists.is_disjoint(&artists_of(hit.artist.as_deref().unwrap_or_default())))
            && distance(hit) <= TOLERANCE
    };
    hits.into_iter().filter(is_it).min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

regex!(BRACKETED, r"[(\[][^)\]]*[)\]]");

/// "Song (Live) - 2011 Remaster" is "song".
fn core_of(title: &str) -> String {
    let bare = BRACKETED.replace_all(title, " ");
    let core = normalized(bare.split_once(" - ").map_or(&*bare, |(name, _)| name));
    if core.is_empty() { normalized(title) } else { core }
}

/// The words in the parts [`core_of`] throws away that make it a different recording, not a different label.
fn version_of(title: &str) -> HashSet<String> {
    const WORDS: [&str; 22] = [
        "live", "remix", "remixed", "mix", "acoustic", "unplugged", "instrumental", "karaoke", "cappella", "acapella", "demo", "edit", "version", "cover", "sped", "slowed",
        "reverb", "nightcore", "lofi", "orchestral", "extended", "",
    ];
    let brackets = BRACKETED.find_iter(title).map(|m| m.as_str());
    let extras = brackets.chain(title.split_once(" - ").map(|(_, rest)| rest)).collect::<Vec<_>>().join(" ");
    normalized(&extras).split(' ').filter(|w| !w.is_empty() && WORDS.contains(w)).map(str::to_owned).collect()
}

fn artists_of(artist: &str) -> HashSet<String> {
    regex!(SEPARATORS, r"(?i)\s*(?:,|&|;|/|\s+and\s+|\s+x\s+|\s+with\s+|\s+feat\.?\s+|\s+ft\.?\s+)\s*");
    SEPARATORS.split(artist).map(normalized).filter(|a| !a.is_empty()).collect()
}

/// Lower case, accents off, and only letters and digits.
fn normalized(value: &str) -> String {
    let apart = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize(value);
    let mark = |c: &char| matches!(c, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}');
    let plain: String = apart.chars().filter(|c| !mark(c)).flat_map(char::to_lowercase).map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    one_spaced(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(isrc: &str, title: &str, artist: &str, duration: f64) -> Hit {
        Hit { isrc: Some(isrc.into()), title: Some(title.into()), artist: Some(artist.into()), duration: Some(duration) }
    }

    #[test]
    fn only_the_same_recording_counts() {
        let hits = || {
            vec![
                hit("GBUM71029601", "Bohemian Rhapsody (Operatic Section / 2011 A Cappella Mix)", "Queen", 354.0),
                hit("GBUM71029602", "Bohemian Rhapsody (Live)", "Queen", 354.0),
                hit("GBUM71029603", "Bohemian Rhapsody (Remastered 2011)", "Queen", 356.5),
                hit("GBUM71029604", "Bohemian Rhapsody", "Queen & Someone", 354.4),
                hit("bad", "Bohemian Rhapsody", "Queen", 354.0),
            ]
        };
        let found = |title: &str, artist: &str, ms| best(hits(), title, artist, ms).and_then(|h| h.isrc);
        assert_eq!(found("Bohemian Rhapsody", "Queen", 354_000).as_deref(), Some("GBUM71029604"));
        assert_eq!(found("Bohemian Rhapsody - Live", "Queen", 354_000).as_deref(), Some("GBUM71029602"));
        assert_eq!(found("Bohemian Rhapsody", "Queen", 200_000), None);
        assert_eq!(found("Bohemian Rhapsody", "Someone Else", 354_000), None);
    }

    #[test]
    fn names_are_compared_without_accents_and_case() {
        assert_eq!(normalized("ROSÉ  & Beyoncé!"), "rose beyonce");
        assert_eq!(document_url(" gbum71029604 ").as_deref(), Some("https://lrc.red/s/GBUM71029604.ttml"));
        assert_eq!(document_url("../etc"), None);
    }
}
