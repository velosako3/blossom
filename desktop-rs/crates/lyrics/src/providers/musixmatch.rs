// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/Musixmatch.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! Musixmatch's web API: word timing where a track has it, whole lines otherwise. Requests are signed with a key its
//! own web client carries, and a guest token.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::finder::{Lookup, Song, url};
use crate::line::{LyricLine, with_gaps};
use crate::lrc::{parse_lrc, regex};
use crate::runs::{TimedRun, joined, words_from_runs};

const BASE: &str = "https://apic.musixmatch.com/ws/1.1";
const APP: (&str, Option<&str>) = ("app_id", Some("mobile-app-v1.0"));
const JSON: (&str, Option<&str>) = ("format", Some("json"));
const SEARCH_PAGE: &str = "https://www.musixmatch.com/search";
const BROWSER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// Used only while the page serving the key can't be read.
const FALLBACK_SECRET: &str = "f09016176ba43a1cfd1031fbd6b3d26c";

/// The signing key and the guest's token, once fetched.
#[derive(Default)]
pub struct Credentials {
    secret: Option<String>,
    token: Option<String>,
    guid: Option<String>,
}

#[derive(Deserialize)]
struct Envelope<T> {
    message: Message<T>,
}

#[derive(Deserialize)]
struct Message<T> {
    header: Header,
    body: Option<T>,
}

#[derive(Deserialize)]
struct Header {
    #[serde(default)]
    status_code: i32,
}

#[derive(Deserialize)]
struct Track {
    track_id: i64,
    track_name: String,
    #[serde(default)]
    artist_name: String,
    track_length: Option<i64>,
    has_subtitles: Option<i32>,
    has_richsync: Option<i32>,
}

fn body<T: DeserializeOwned>(answer: &str) -> Option<T> {
    serde_json::from_str::<Envelope<T>>(answer).ok()?.message.body
}

pub fn lyrics(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    #[derive(Deserialize)]
    struct Found {
        #[serde(default)]
        track_list: Vec<Wrapper>,
    }
    #[derive(Deserialize)]
    struct Wrapper {
        track: Track,
    }
    let search = signed(
        lookup,
        "track.search",
        &[
            ("q_track", Some(&song.title)),
            ("q_artist", Some(&song.artist)),
            ("f_has_lyrics", Some("1")),
            ("s_track_rating", Some("desc")),
            ("quorum_factor", Some("1")),
            ("page_size", Some("10")),
            ("page", Some("1")),
        ],
    )?;
    let mut tracks: Vec<Track> = body::<Found>(&search)?.track_list.into_iter().map(|w| w.track).collect();
    // The first of the best: a stable sort keeps the search's own order.
    tracks.sort_by_key(|t| -score(t, song));
    let track = tracks.first()?;
    let id = track.track_id.to_string();
    if track.has_richsync != Some(0)
        && let Some(lines) = signed(lookup, "track.richsync.get", &[("track_id", Some(&id))]).and_then(|a| rich(a.as_str()))
    {
        return Some(lines);
    }
    if track.has_subtitles == Some(0) {
        return None;
    }
    let answer: Value = body(&signed(lookup, "track.subtitle.get", &[("track_id", Some(&id)), ("subtitle_format", Some("mxm"))])?)?;
    Some(parse_lrc(&subtitle_to_lrc(answer.pointer("/subtitle/subtitle_body")?.as_str()?)?)).filter(|l| !l.is_empty())
}

fn rich(answer: &str) -> Option<Vec<LyricLine>> {
    let answer: Value = body(answer)?;
    let lines = parse_rich_sync(answer.pointer("/richsync/richsync_body")?.as_str()?)?;
    lines.iter().any(LyricLine::is_word_synced).then_some(lines)
}

fn score(track: &Track, song: &Song) -> i32 {
    let lower = |t: &str| t.trim().to_lowercase();
    let (name, title) = (lower(&track.track_name), lower(&song.title));
    let mut score = if name == title {
        80
    } else if name.contains(&title) || title.contains(&name) {
        40
    } else {
        0
    };
    if lower(&track.artist_name).contains(&lower(&song.artist)) {
        score += 40;
    }
    score
        + match track.track_length.map(|l| (l - song.duration_ms / 1_000).abs()) {
            Some(0..=2) => 30,
            Some(3..=5) => 15,
            Some(6..=10) => 5,
            Some(_) => -20,
            None => 0,
        }
}

fn ms(seconds: f64) -> i64 {
    (seconds * 1_000.0) as i64
}

/// Word offsets as Musixmatch files them. Fragments carry their own spacing: one with no space after it is a syllable
/// of a word that carries on.
fn parse_rich_sync(body: &str) -> Option<Vec<LyricLine>> {
    #[derive(Deserialize)]
    struct Entry {
        #[serde(rename = "ts")]
        start: f64,
        #[serde(rename = "te")]
        end: f64,
        #[serde(default, rename = "l")]
        fragments: Vec<Fragment>,
        #[serde(default, rename = "x")]
        text: String,
    }
    #[derive(Deserialize)]
    struct Fragment {
        #[serde(rename = "c")]
        text: String,
        #[serde(rename = "o")]
        offset: f64,
    }
    let line = |entry: Entry| {
        let start = ms(entry.start);
        let end = ms(entry.end).max(start);
        let mut from = start;
        let mut runs = Vec::new();
        for (i, fragment) in entry.fragments.iter().enumerate().filter(|(_, f)| !f.text.is_empty()) {
            from = from.max(ms(entry.start + fragment.offset));
            let next = entry.fragments.get(i + 1).map_or(end, |n| ms(entry.start + n.offset));
            runs.push(TimedRun { start: from, end: next.min(end).max(from), raw: fragment.text.clone() });
        }
        let words = words_from_runs(&runs, true);
        let text = Some(entry.text.trim().to_owned()).filter(|t| !t.is_empty()).unwrap_or_else(|| joined(&words));
        let time = words.first().map_or(start, |w| w.start.min(start));
        (!text.is_empty()).then(|| LyricLine { words, sung_until: (end > start).then_some(end), ..LyricLine::new(time, text) })
    };
    let mut lines: Vec<_> = serde_json::from_str::<Vec<Entry>>(body).ok()?.into_iter().filter_map(line).collect();
    lines.sort_by_key(|l| l.time);
    Some(with_gaps(lines))
}

fn subtitle_to_lrc(body: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Line {
        text: String,
        time: Time,
    }
    #[derive(Deserialize)]
    struct Time {
        total: f64,
    }
    let mut out = String::new();
    for line in serde_json::from_str::<Vec<Line>>(body).ok()?.iter().filter(|l| !l.text.trim().is_empty()) {
        let at = ms(line.time.total);
        out += &format!("[{:02}:{:02}.{:03}]{}\n", at / 60_000, at / 1_000 % 60, at % 1_000, line.text);
    }
    Some(out)
}

/// A signed request. An expired token comes back inside a successful answer; both credentials are then fetched anew,
/// once.
fn signed(lookup: &Lookup, method: &str, parameters: &[(&str, Option<&str>)]) -> Option<String> {
    let ask = || {
        let (secret, token) = credentials(lookup)?;
        let all: Vec<_> = [APP, JSON].into_iter().chain(parameters.iter().copied()).chain([("usertoken", Some(token.as_str()))]).collect();
        request(lookup, &sign(&url(&format!("{BASE}/{method}"), &all), &secret, now()), "application/json, text/plain, */*", None)
    };
    let refused = |answer: &String| serde_json::from_str::<Envelope<Value>>(answer).is_ok_and(|e| matches!(e.message.header.status_code, 401 | 402));
    if let Some(answer) = ask().filter(|a| !refused(a)) {
        return Some(answer);
    }
    {
        let mut kept = lookup.memory.musixmatch.lock().unwrap();
        (kept.secret, kept.token) = (None, None);
    }
    ask()
}

fn credentials(lookup: &Lookup) -> Option<(String, String)> {
    let mut kept = lookup.memory.musixmatch.lock().unwrap();
    let secret = kept.secret.get_or_insert_with(|| scrape_secret(lookup).unwrap_or_else(|| FALLBACK_SECRET.to_owned())).clone();
    if kept.token.is_none() {
        let guid = kept.guid.get_or_insert_with(|| uuid::Uuid::new_v4().to_string()).clone();
        let address = sign(&url(&format!("{BASE}/token.get"), &[APP, ("guid", Some(&guid)), JSON]), &secret, now());
        let answer: Value = body(&request(lookup, &address, "application/json, text/plain, */*", None)?)?;
        kept.token = Some(answer.get("user_token")?.as_str()?.to_owned());
    }
    Some((secret, kept.token.clone()?))
}

/// The signing key, out of the script the current web client links.
fn scrape_secret(lookup: &Lookup) -> Option<String> {
    regex!(APP_SCRIPT, r#"(?i)src=["']([^"']*/_next/static/chunks/pages/_app-[^"']+\.js)["']"#);
    regex!(ENCODED_SECRET, r#"from\(\s*["']([^"']+)["']\s*\.split"#);
    let browse = |address: &str, accept: &str| request(lookup, address, accept, Some("mxm_bab=AB"));
    let page = browse(SEARCH_PAGE, "text/html,application/xhtml+xml")?;
    let script = reqwest::Url::parse(SEARCH_PAGE).ok()?.join(&APP_SCRIPT.captures(&page)?[1]).ok()?;
    let script = browse(script.as_str(), "*/*")?;
    let encoded: String = ENCODED_SECRET.captures(&script)?[1].chars().rev().collect();
    String::from_utf8(STANDARD.decode(encoded).ok()?).ok().filter(|s| !s.trim().is_empty())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The address followed by the UTC date, under HMAC-SHA256.
fn sign(address: &str, secret: &str, unix: u64) -> String {
    let address = address.replace("%20", "+");
    let key = aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, secret.as_bytes());
    let signature = STANDARD.encode(aws_lc_rs::hmac::sign(&key, format!("{address}{}", date(unix)).as_bytes()));
    url(&address, &[("signature", Some(&signature)), ("signature_protocol", Some("sha256"))])
}

/// `yyyymmdd` of a Unix time in UTC (Howard Hinnant's `civil_from_days`).
fn date(unix: u64) -> String {
    let days = unix / 86_400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    format!("{:04}{month:02}{:02}", year + era * 400 + u64::from(month <= 2), of_year - (153 * shifted + 2) / 5 + 1)
}

fn request(lookup: &Lookup, address: &str, accept: &str, cookie: Option<&str>) -> Option<String> {
    let mut headers = vec![("User-Agent", BROWSER_AGENT), ("Accept", accept), ("Accept-Language", "en-US,en;q=0.9")];
    headers.extend(cookie.map(|c| ("Cookie", c)));
    lookup.request(address, &headers, Duration::from_secs(8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_signatures() {
        assert_eq!([0, 951_782_400, 1_798_329_600].map(date), ["19700101", "20000229", "20261227"]);
        let signed = sign("https://x.y/z?a=b%20c&d=e", "key", 0);
        assert!(signed.starts_with("https://x.y/z?a=b+c&d=e&signature=") && signed.ends_with("&signature_protocol=sha256"), "{signed}");
    }

    #[test]
    fn rich_sync_keeps_words_and_ends() {
        let body = r#"[{"ts":1.0,"te":3.0,"l":[{"c":"Hel","o":0},{"c":"lo","o":0.5},{"c":" ","o":0.7},{"c":"you","o":1.0}],"x":"Hello you"},{"ts":9.0,"te":9.0,"x":"End"}]"#;
        let lines = parse_rich_sync(body).unwrap();
        assert_eq!(lines.iter().map(|l| (l.time, l.text.as_str())).collect::<Vec<_>>(), [(1_000, "Hello you"), (3_000, ""), (9_000, "End")]);
        assert_eq!(lines[0].words.iter().map(|w| (w.start, w.end, w.syllables.len())).collect::<Vec<_>>(), [(1_000, 1_700, 2), (2_000, 3_000, 0)]);
        assert_eq!(subtitle_to_lrc(r#"[{"text":"Hi","time":{"total":61.25}},{"text":" ","time":{"total":70}}]"#).as_deref(), Some("[01:01.250]Hi\n"));
    }
}
