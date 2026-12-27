// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/PaxSenix.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! PaxSenix: Apple Music's lyrics through a public proxy that is asked by Apple's own song ID, which Apple's catalogue
//! search names.

use std::time::Duration;

use serde_json::{Map, Value};

use crate::finder::{Lookup, Song, url};
use crate::line::{LyricLine, with_gaps};
use crate::lrc::{parse_any, regex};
use crate::runs::{TimedRun, joined, words_from_runs};

const MINIMUM_SCORE: i32 = 10;

pub fn lyrics(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    let token = apple_token(lookup)?;
    let words = format!("{} {}", song.title, song.artist);
    let search = url("https://amp-api.music.apple.com/v1/catalog/us/search", &[("term", Some(&words)), ("types", Some("songs")), ("limit", Some("10")), ("l", Some("en-US"))]);
    let bearer = format!("Bearer {token}");
    // A token without an origin is refused like a wrong one.
    let headers = [("Accept", "application/json"), ("Authorization", bearer.as_str()), ("Origin", "https://music.apple.com"), ("Referer", "https://music.apple.com/")];
    let found: Value = serde_json::from_str(&lookup.request(&search, &headers, Duration::from_secs(6))?).ok()?;
    let id = best(&found, song)?;
    let answer = lookup.get(&url("https://lyrics.paxsenix.org/apple-music/lyrics", &[("id", Some(&id)), ("ttml", Some("true"))]))?;
    parse_structured(&answer).or_else(|| parse_any(&answer))
}

/// The token Apple's web player carries in its script.
fn apple_token(lookup: &Lookup) -> Option<String> {
    regex!(INDEX_SCRIPT, r#"/assets/index~[^"]+\.js"#);
    regex!(TOKEN, r"eyJ[A-Za-z0-9_-]+\.eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+");
    let mut kept = lookup.memory.apple_token.lock().unwrap();
    if kept.is_none() {
        let page = lookup.get("https://music.apple.com/us/new")?;
        let script = lookup.get(&format!("https://music.apple.com{}", INDEX_SCRIPT.find(&page)?.as_str()))?;
        *kept = Some(TOKEN.find(&script)?.as_str().to_owned());
    }
    kept.clone()
}

/// The ID of the best match among everything in the answer that looks like a song.
fn best(root: &Value, song: &Song) -> Option<String> {
    let mut found: Option<(i32, String)> = None;
    collect(root, &mut |id, title, artist, duration| {
        let mut score = text_score(title, &song.title, 20, 10) + text_score(artist, &song.artist, 15, 5);
        if song.duration_ms > 0 && duration > 0 {
            score += match (duration - song.duration_ms).abs() {
                0..3_000 => 10,
                3_000..10_000 => 5,
                _ => 0,
            };
        }
        if found.as_ref().is_none_or(|(best, _)| score > *best) {
            found = Some((score, id));
        }
    });
    found.filter(|(score, _)| *score >= MINIMUM_SCORE).map(|(_, id)| id)
}

fn text_score(candidate: &str, wanted: &str, exact: i32, partial: i32) -> i32 {
    let (candidate, wanted) = (candidate.to_lowercase(), wanted.to_lowercase());
    if candidate.trim().is_empty() || wanted.trim().is_empty() {
        0
    } else if candidate == wanted {
        exact
    } else if candidate.contains(&wanted) || wanted.contains(&candidate) {
        partial
    } else {
        0
    }
}

fn collect(value: &Value, each: &mut dyn FnMut(String, &str, &str, i64)) {
    match value {
        Value::Array(list) => list.iter().for_each(|v| collect(v, each)),
        Value::Object(map) => {
            let details = map.get("attributes").and_then(Value::as_object).unwrap_or(map);
            let text = |of: &Map<String, Value>, keys: &[&str]| {
                let read = |v: &Value| v.as_str().map(|s| s.trim().to_owned()).or_else(|| v.as_i64().map(|n| n.to_string()));
                keys.iter().filter_map(|k| of.get(*k)).filter_map(read).find(|t| !t.is_empty())
            };
            const IDS: [&str; 4] = ["id", "trackId", "track_id", "realId"];
            if let (Some(id), Some(title)) = (text(map, &IDS).or_else(|| text(details, &IDS)), text(details, &["name", "title", "trackName", "track_name"])) {
                let artist = text(details, &["artistName", "artist_name"]).unwrap_or_default();
                let duration = ["durationInMillis", "durationMs", "duration_ms", "duration"].iter().find_map(|k| details.get(*k)?.as_i64()).unwrap_or(0).max(0);
                each(id, &title, &artist, if duration < 10_000 { duration * 1_000 } else { duration });
            }
            map.values().for_each(|v| collect(v, each));
        }
        _ => {}
    }
}

/// PaxSenix's own shape: rows of syllables, `part` marking one that runs straight into the next.
fn parse_structured(answer: &str) -> Option<Vec<LyricLine>> {
    let root: Value = serde_json::from_str(answer).ok()?;
    let rows = timed_rows(&root)?;
    let line = |(i, row): (usize, &Value)| {
        let start = row.get("timestamp")?.as_i64()?;
        let words = row.get("text")?.as_array()?;
        let texts: Vec<&str> = words.iter().filter_map(|w| w.get("text")?.as_str()).collect();
        if texts.is_empty() {
            return None;
        }
        let next = rows.get(i + 1).and_then(|r| r.get("timestamp")?.as_i64());
        let run = |(j, word): (usize, &Value)| {
            let text = word.get("text")?.as_str()?.trim();
            let start = word.get("timestamp")?.as_i64()?;
            let end = word.get("endtime").and_then(Value::as_i64).or_else(|| words.get(j + 1)?.get("timestamp")?.as_i64()).or(next).unwrap_or(start + 800);
            let joins = word.get("part").and_then(Value::as_bool) == Some(true);
            (!text.is_empty()).then(|| TimedRun { start, end, raw: if joins { text.to_owned() } else { format!("{text} ") } })
        };
        let runs: Vec<_> = words.iter().enumerate().filter_map(run).collect();
        // A syllable with no stamp leaves nothing to time the line by.
        let timed = runs.len() == texts.iter().filter(|t| !t.trim().is_empty()).count();
        let words = if timed { words_from_runs(&runs, true) } else { Vec::new() };
        let text = if timed { joined(&words) } else { texts.iter().map(|t| t.trim()).collect::<Vec<_>>().join(" ") };
        let time = words.first().map_or(start, |w| w.start.min(start));
        Some(LyricLine { words, sung_until: next, ..LyricLine::new(time, text) })
    };
    let lines = with_gaps(rows.iter().enumerate().filter_map(line).collect());
    lines.iter().any(|l| !l.text.trim().is_empty()).then_some(lines)
}

fn timed_rows(value: &Value) -> Option<&Vec<Value>> {
    match value {
        Value::Object(map) => {
            let rows = map.get("content").and_then(Value::as_array).filter(|rows| rows.iter().any(|r| r.get("timestamp").is_some_and(|t| !t.is_null())));
            rows.or_else(|| map.values().find_map(timed_rows))
        }
        Value::Array(list) => list.iter().find_map(timed_rows),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_best_song_of_a_search() {
        let song = Song { title: "Dracula".into(), artist: "Tame Impala".into(), album: None, duration_ms: 205_000, video: String::new(), isrc: None };
        let answer = json!({"results": {"songs": {"data": [
            {"id": "1", "attributes": {"name": "Dracula (Remix)", "artistName": "Tame Impala", "durationInMillis": 205_100}},
            {"id": "2", "attributes": {"name": "Dracula", "artistName": "Tame Impala", "durationInMillis": 206_000}}]}}});
        assert_eq!(best(&answer, &song).as_deref(), Some("2"));
        assert_eq!(best(&json!([{"id": "3", "name": "Other", "artistName": "Else"}]), &song), None);
    }

    #[test]
    fn structured_rows_split_words_where_part_says() {
        let answer = json!({"content": [{"timestamp": 1000, "text": [{"text": "e", "part": true, "timestamp": 1000, "endtime": 1100}, {"text": "nough", "part": false, "timestamp": 1100, "endtime": 1500}]},
            {"timestamp": 2000, "text": [{"text": "un"}, {"text": "timed"}]}]});
        let lines = parse_structured(&answer.to_string()).unwrap();
        assert_eq!((lines[0].text.as_str(), lines[0].words.len(), lines[0].words[0].syllables.len()), ("enough", 1, 2));
        assert_eq!((lines[1].text.as_str(), lines[1].words.len()), ("un timed", 0));
        assert_eq!(parse_structured("<tt/>"), None);
    }
}
