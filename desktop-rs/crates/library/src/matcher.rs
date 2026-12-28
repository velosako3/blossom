// SPDX-License-Identifier: AGPL-3.0-or-later
//! `TrackMatcher.kt`: which of the songs found is the imported one. The score is half the likeness of the titles (by edit
//! distance), 0.35 the artists in common, and 0.15 the length: all of it within 3 seconds, none from 10 on, half if unknown.
//! From 0.8 and within 3 seconds it is a match, from 0.55 one to look at. An equal ISRC is always a match.

use std::collections::HashSet;
use std::sync::LazyLock;

use blossom_sources::Track;
use blossom_sources::import::ImportedTrack;
use blossom_sources::text::{is_letter, is_mark, is_number, words};
use icu_normalizer::ComposingNormalizer;
use regex_lite::Regex;
use serde::Serialize;

use crate::op::EntryStatus;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Match {
    pub track: Option<Track>,
    pub confidence: f32,
    pub status: EntryStatus,
}

fn normalize(text: &str) -> String {
    let text = ComposingNormalizer::new_nfc().normalize(text).to_lowercase();
    // Marks stay: Devanagari vowels are some.
    words(&text, |c| is_letter(c) || is_mark(c) || is_number(c))
}

/// The title without what isn't part of it, and all artists, those after "feat." included.
fn clean(title: &str, artists: &[&str]) -> (String, HashSet<String>) {
    // Only a version at the end ("- Remastered 2011"), never words that merely contain one.
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s+-\s+(\d{4}\s+)?(remaster(ed)?(\s+\d{4})?(\s+version)?|mono|stereo(\s+version)?|single version|radio edit|\d{4} (re)?mix)\s*$").unwrap()
    });
    static BRACKET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s*[(\[][^)\]]*\b(remaster(ed)?|official (music )?(audio|video)|lyrics?( video)?|audio|visuali[sz]er|hd|hq)\b[^)\]]*[)\]]").unwrap()
    });
    // "(with X)" only after a title, so that "(With or Without You)" stays one.
    static FEATURED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(\S)\s*[(\[]\s*(?:feat\.?|ft\.?|featuring|with)\s+([^)\]]+)[)\]]").unwrap());
    static FEATURED_LAST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+(?:feat\.?|ft\.?|featuring)\s+(.+)$").unwrap());
    static BETWEEN_ARTISTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*(?:,|&| x | and |\+)\s*").unwrap());
    let mut all: Vec<String> = artists.iter().map(|&artist| artist.to_owned()).collect();
    all.extend(FEATURED.captures_iter(title).map(|found| found[2].to_owned()));
    let mut title = FEATURED.replace_all(title, "$1").into_owned();
    if let Some(found) = FEATURED_LAST.captures(&title) {
        all.push(found[1].to_owned());
        let end = found.get(0).expect("the whole match").start();
        title.truncate(end);
    }
    let title = BRACKET.replace_all(&VERSION.replace_all(&title, ""), "").into_owned();
    let artists = all.iter().flat_map(|artist| BETWEEN_ARTISTS.split(artist)).map(normalize).filter(|name| !name.is_empty()).collect();
    (normalize(&title), artists)
}

fn similarity(a: &str, b: &str) -> f32 {
    // A title of nothing but symbols says nothing; artist and length alone are no match.
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (a, b): (Vec<u16>, Vec<u16>) = (a.encode_utf16().collect(), b.encode_utf16().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let change = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(diagonal + 1);
        }
    }
    1.0 - row[b.len()] as f32 / a.len().max(b.len()) as f32
}

fn apart(imported: &ImportedTrack, candidate: &Track) -> Option<i64> {
    let length = imported.duration_ms.filter(|ms| *ms > 0 && candidate.duration_ms > 0)?;
    Some((length - candidate.duration_ms).abs())
}

fn score(imported: &ImportedTrack, candidate: &Track) -> f32 {
    let (title, artists) = clean(&imported.title, &imported.artists.iter().map(String::as_str).collect::<Vec<_>>());
    let (other, others) = clean(&candidate.title, &candidate.artists.iter().map(|artist| artist.name.as_str()).collect::<Vec<_>>());
    let common = artists.intersection(&others).count() as f32;
    let shared = if common == 0.0 { 0.0 } else { common / artists.union(&others).count() as f32 };
    let length = match apart(imported, candidate) {
        None => 0.5,
        Some(..=3_000) => 1.0,
        Some(10_000..) => 0.0,
        Some(ms) => 1.0 - (ms - 3_000) as f32 / 7_000.0,
    };
    0.5 * similarity(&title, &other) + 0.35 * shared + 0.15 * length
}

/// The best of `candidates`, if any is good enough.
pub fn find(imported: &ImportedTrack, candidates: Vec<Track>) -> Match {
    let scored = candidates.into_iter().map(|track| (score(imported, &track), track));
    // The first of equals.
    let best = scored.reduce(|best, next| if next.0 > best.0 { next } else { best });
    let Some((confidence, track)) = best else { return Match { track: None, confidence: 0.0, status: EntryStatus::Unavailable } };
    let status = match apart(imported, &track) {
        // A match needs its length checked.
        Some(..=3_000) if confidence >= 0.8 => EntryStatus::Matched,
        _ if confidence >= 0.55 => EntryStatus::Uncertain,
        _ => EntryStatus::Unavailable,
    };
    Match { track: (status != EntryStatus::Unavailable).then_some(track), confidence, status }
}

#[cfg(test)]
mod tests {
    use blossom_sources::{ArtistRef, SourceKind, TrackId};

    use super::*;

    fn found(title: &str, artists: &[&str], duration_ms: i64) -> Track {
        let artists = artists.iter().map(|name| ArtistRef::named(*name)).collect();
        Track { id: TrackId::new(SourceKind::YoutubeMusic, title), title: title.into(), artists, album: None, duration_ms, artwork_url: None, explicit: false }
    }

    fn imported(title: &str, artists: &[&str], duration_ms: Option<i64>) -> ImportedTrack {
        let artists = artists.iter().map(|name| (*name).to_owned()).collect();
        ImportedTrack { title: title.into(), artists, duration_ms, isrc: None, native: None, album: None, source_key: None }
    }

    #[test]
    fn the_cases_of_the_kotlin_tests() {
        use EntryStatus::{Matched, Uncertain, Unavailable};
        type Song<'a> = (&'a str, &'a [&'a str], i64);
        let cases: [(Song, Song, EntryStatus); 9] = [
            (("Blinding Lights", &["The Weeknd"], 200_000), ("Blinding Lights", &["The Weeknd"], 200_000), Matched),
            // Without a length it can't be checked.
            (("Blinding Lights", &["The Weeknd"], 0), ("Blinding Lights", &["The Weeknd"], 200_000), Uncertain),
            (("Song - Remastered 2011", &["A"], 181_000), ("Song", &["A"], 180_000), Matched),
            (("Song (feat. B)", &["A"], 180_000), ("Song", &["A", "B"], 180_500), Matched),
            (("Hello", &["Adele"], 295_000), ("Hello", &["Lionel Richie"], 330_000), Unavailable),
            (("Song", &["A"], 188_000), ("Song", &["A"], 180_000), Uncertain),
            (("(With or Without You)", &["U2"], 296_000), ("With or Without You", &["U2"], 296_000), Matched),
            (("तुम ही हो", &["Arijit Singh"], 262_000), ("तुम ही हो", &["Arijit Singh"], 262_000), Matched),
            (("Song ft. B & C", &["A"], 180_000), ("Song (Official Video)", &["A", "b", "c"], 180_000), Matched),
        ];
        for ((title, artists, ms), other, status) in cases {
            let result = find(&imported(title, artists, Some(ms)), vec![found(other.0, other.1, other.2)]);
            assert_eq!(result.status, status, "{title}: {result:?}");
            assert_eq!(result.track.is_some(), status != Unavailable);
        }
        assert_eq!(find(&imported("x", &[], None), Vec::new()).status, Unavailable);
    }

    #[test]
    fn what_must_not_match() {
        for (title, other) in [("Song - Stereo Hearts", "Song"), ("!!!", "???")] {
            assert_ne!(find(&imported(title, &["A"], Some(180_000)), vec![found(other, &["A"], 180_000)]).status, EntryStatus::Matched, "{title}");
        }
        let tum = imported("तुम ही हो", &["Arijit Singh"], Some(262_000));
        assert!(score(&tum, &found("तम ह ह", &["Arijit Singh"], 262_000)) < 0.95);
        assert!(score(&imported("Blinding Lights", &["The Weeknd"], Some(200_000)), &found("Blinding Lights", &["The Weeknd"], 200_000)) >= 0.95);
    }

    #[test]
    fn the_best_is_chosen() {
        let all = vec![found("Yellow (Live)", &["Coldplay"], 300_000), found("Yellow", &["Coldplay"], 267_000), found("yellow", &["Coldplay"], 267_000)];
        assert_eq!(find(&imported("Yellow", &["Coldplay"], Some(266_000)), all).track.unwrap().id.source_id(), "Yellow");
    }
}
