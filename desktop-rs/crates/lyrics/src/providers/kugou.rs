// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/KuGou.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! KuGou: whole lines from a Chinese catalogue that also carries a great many songs the others don't. The song is
//! searched for its fingerprint, that for lyrics, and a search by name alone catches what those two miss.

use base64::Engine;
use serde::{Deserialize, Deserializer};

use crate::finder::{Lookup, Song, url};
use crate::line::LyricLine;
use crate::lrc::{lines_of, parse_lrc, regex};
use crate::query::one_spaced;

const TOLERANCE_SECONDS: i64 = 8;

#[derive(Deserialize)]
struct Candidate {
    #[serde(deserialize_with = "text_or_number")]
    id: String,
    accesskey: String,
    #[serde(default)]
    song: String,
}

fn text_or_number<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(value.as_str().map_or_else(|| value.to_string(), str::to_owned))
}

pub fn lyrics(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    let bare = |name: &str| {
        regex!(BRACKETED, r"[(（].*?[)）]");
        let bare = BRACKETED.replace_all(name, "").trim().to_owned();
        if bare.is_empty() { name.to_owned() } else { bare }
    };
    let mut keyword = format!("{} - {}", bare(&song.title), bare(&song.artist));
    if let Some(album) = song.album.as_deref().filter(|a| !a.trim().is_empty()) {
        keyword = format!("{keyword} {album}");
    }
    let length = song.seconds().map(|s| s + "000");
    let by_hash = || songs(lookup, &keyword, song).into_iter().find_map(|hash| candidates(lookup, &[("hash", Some(&hash))]).into_iter().next());
    let by_name = || candidates(lookup, &[("keyword", Some(&keyword)), ("duration", length.as_deref())]).into_iter().find(|c| c.song.trim().is_empty() || same_title(&c.song, &song.title));
    let candidate = by_hash().or_else(by_name)?;
    #[derive(Deserialize)]
    struct Download {
        content: String,
    }
    let fixed = [("fmt", Some("lrc")), ("charset", Some("utf8")), ("client", Some("pc")), ("ver", Some("1")), ("id", Some(&candidate.id)), ("accesskey", Some(&candidate.accesskey))];
    let answer: Download = serde_json::from_str(&lookup.get(&url("https://lyrics.kugou.com/download", &fixed))?).ok()?;
    let lrc = strip_credits(&String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(answer.content.trim()).ok()?));
    Some(parse_lrc(&lrc)).filter(|l| !l.is_empty())
}

/// Fingerprints of the cuts close to the track in length and with its title, the closest first. KuGou answers a title
/// it doesn't have with the artist's other songs.
fn songs(lookup: &Lookup, keyword: &str, song: &Song) -> Vec<String> {
    #[derive(Deserialize)]
    struct Response {
        data: Data,
    }
    #[derive(Deserialize)]
    struct Data {
        info: Vec<Info>,
    }
    #[derive(Deserialize)]
    struct Info {
        hash: String,
        #[serde(default)]
        duration: i64,
        #[serde(default)]
        songname: String,
    }
    let query = [("version", Some("9108")), ("plat", Some("0")), ("pagesize", Some("8")), ("showtype", Some("0")), ("keyword", Some(keyword))];
    let answer = lookup.get(&url("https://mobileservice.kugou.com/api/v3/search/song", &query)).and_then(|a| serde_json::from_str::<Response>(&a).ok());
    let seconds = song.duration_ms / 1_000;
    let mut found = answer.map(|a| a.data.info).unwrap_or_default();
    found.retain(|i| (seconds <= 0 || (i.duration - seconds).abs() <= TOLERANCE_SECONDS) && same_title(&i.songname, &song.title));
    found.sort_by_key(|i| (i.duration - seconds).abs());
    found.into_iter().map(|i| i.hash).collect()
}

fn candidates(lookup: &Lookup, by: &[(&str, Option<&str>)]) -> Vec<Candidate> {
    #[derive(Deserialize)]
    struct Response {
        #[serde(default)]
        candidates: Vec<Candidate>,
    }
    let query: Vec<_> = [("ver", Some("1")), ("man", Some("yes")), ("client", Some("pc"))].into_iter().chain(by.iter().copied()).collect();
    lookup.get(&url("https://lyrics.kugou.com/search", &query)).and_then(|a| serde_json::from_str::<Response>(&a).ok()).map(|r| r.candidates).unwrap_or_default()
}

/// The files open and close with stamped credits, "label: value", cut from either end up to the last such line within
/// the first and last 30, so that a colon deep in the song is left alone.
fn strip_credits(lrc: &str) -> String {
    regex!(STAMPED, r"^\[\d{2}:\d{2}\.\d{2,3}\].*$");
    // Also "Rick James/James Brown：" with nothing after: the full-width colon isn't used by lyrics themselves.
    regex!(CREDIT, r"^.+\][^\[]+(?:[:：].+|：\s*)$");
    let lines: Vec<&str> = lines_of(lrc).filter(|l| STAMPED.is_match(l)).collect();
    let head = lines.iter().take(31).rposition(|l| CREDIT.is_match(l)).map_or(0, |i| i + 1);
    let body = &lines[head..];
    let tail = body.iter().rev().take(31).position(|l| CREDIT.is_match(l)).map_or(0, |i| i + 1);
    body[..body.len() - tail].join("\n")
}

/// For a song without words these catalogues hand back a "pure music, please enjoy" as its lyrics.
pub fn is_instrumental_notice(lines: &[LyricLine]) -> bool {
    let mut sung = lines.iter().map(|l| l.text.trim()).filter(|t| !t.is_empty()).peekable();
    sung.peek().is_some() && sung.all(|t| t.find("纯音乐").is_some_and(|at| t[at..].contains("欣赏")))
}

/// Whether two titles name the same song, ignoring case, punctuation and bracketed extras.
fn same_title(found: &str, wanted: &str) -> bool {
    regex!(BRACKETED, r"[(\[（【].*?[)\]）】]");
    let norm = |t: &str| one_spaced(&BRACKETED.replace_all(&t.to_lowercase(), " ").replace(|c: char| !c.is_alphanumeric(), " "));
    let (a, b) = (norm(found), norm(wanted));
    !a.is_empty() && !b.is_empty() && (a == b || a.starts_with(&format!("{b} ")) || b.starts_with(&format!("{a} ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_title_is_the_song() {
        assert!(!same_title("Flashing Lights", "Nitrous"));
        assert!(!same_title("Bound 2", "Free My Kids"));
        assert!(same_title("Runaway (Explicit)", "Runaway"));
        assert!(same_title("Diddy Free", "diddy free"));
        assert!(!same_title("", "Nitrous"));
    }

    #[test]
    fn credits_come_off_both_ends() {
        let sung = (0..35).map(|i| format!("[00:{:02}.00]Sung {i}", i + 6)).collect::<Vec<_>>().join("\n");
        let lrc = format!("[ti:x]\n[00:00.10]Song - Someone\n[00:01.00]作词：Someone\n[00:02.00]Rick James：\n{sung}\n[00:59.00]Produced by: Someone");
        assert_eq!(strip_credits(&lrc), sung);
        assert_eq!(strip_credits("[00:06.00]Sung\n[00:07.00]Too"), "[00:06.00]Sung\n[00:07.00]Too");
        assert_eq!(strip_credits(""), "");
    }

    #[test]
    fn the_instrumental_notice_is_no_lyrics() {
        assert!(is_instrumental_notice(&[LyricLine::new(0, ""), LyricLine::new(5, "纯音乐，请欣赏")]));
        assert!(!is_instrumental_notice(&[LyricLine::new(5, "纯音乐，请欣赏"), LyricLine::new(9, "la")]));
        assert!(!is_instrumental_notice(&[]));
    }
}
