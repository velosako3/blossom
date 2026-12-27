// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/YouTubeLyrics.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! YouTube's own: the Lyrics tab of YouTube Music and the video's captions, both for the exact video playing.

use serde_json::Value;

use crate::finder::Lookup;
use crate::line::LyricLine;
use crate::lrc::{regex, untimed};

fn is_video(id: &str) -> bool {
    regex!(ID, r"^[A-Za-z0-9_-]{11}$");
    ID.is_match(id)
}

pub fn lyrics_tab(lookup: &Lookup, video: &str) -> Option<Vec<LyricLine>> {
    if !is_video(video) {
        return None;
    }
    let next = lookup.youtube.next(video).ok()?;
    let mut tabs = Vec::new();
    objects_named(&next, "tabRenderer", &mut tabs);
    let named = tabs.iter().find(|t| strings(t).iter().any(|s| s.eq_ignore_ascii_case("Lyrics")));
    let endpoint = named.and_then(|t| first_named(t, "browseEndpoint")).or_else(|| tabs.iter().skip(1).find_map(|t| first_named(t, "browseEndpoint")))?;
    let id = endpoint.get("browseId")?.as_str()?;
    let params = endpoint.get("params").and_then(Value::as_str);
    // Only the phone's client is answered with the timed lines; the web's always has the plain shelf.
    let mobile = lookup.youtube.browse_mobile(id, params).ok();
    let read = mobile.as_ref().and_then(|page| timed(page).or_else(|| plain(page)));
    read.or_else(|| plain(&lookup.youtube.browse_with(id, params).ok()?))
}

fn timed(page: &Value) -> Option<Vec<LyricLine>> {
    let number = |v: Option<&Value>| v.and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()));
    let line = |line: &Value| {
        let text = line.get("lyricLine")?.as_str()?.trim();
        let cue = line.get("cueRange")?;
        let start = number(cue.get("startTimeMilliseconds"))?;
        (!text.is_empty()).then(|| LyricLine { sung_until: number(cue.get("endTimeMilliseconds")), ..LyricLine::new(start, text) })
    };
    let mut lines: Vec<_> = first_array(page, "timedLyricsData")?.iter().filter_map(line).collect();
    lines.sort_by_key(|l| l.time);
    Some(lines).filter(|l| !l.is_empty())
}

fn plain(page: &Value) -> Option<Vec<LyricLine>> {
    let text = strings(first_named(page, "musicDescriptionShelfRenderer")?.get("description")?).concat();
    Some(untimed(&text)).filter(|l| !l.is_empty())
}

pub fn transcript(lookup: &Lookup, video: &str) -> Option<Vec<LyricLine>> {
    if !is_video(video) {
        return None;
    }
    cues(&lookup.youtube.transcript(video).ok()?)
}

fn cues(response: &Value) -> Option<Vec<LyricLine>> {
    let mut found = Vec::new();
    objects_named(response, "transcriptCueRenderer", &mut found);
    let line = |cue: &&Value| {
        let start = cue.get("startOffsetMs").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))?;
        let text = strings(cue.get("cue")?).concat();
        let text = text.trim_matches([' ', '\n', '♪']);
        (!text.is_empty()).then(|| LyricLine::new(start, text))
    };
    let mut lines: Vec<_> = found.iter().filter_map(line).collect();
    lines.sort_by_key(|l| l.time);
    Some(lines).filter(|l| !l.is_empty())
}

fn objects_named<'a>(value: &'a Value, name: &str, found: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if key == name && value.is_object() {
                    found.push(value);
                }
                objects_named(value, name, found);
            }
        }
        Value::Array(list) => list.iter().for_each(|v| objects_named(v, name, found)),
        _ => {}
    }
}

fn first_named<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    let mut found = Vec::new();
    objects_named(value, name, &mut found);
    found.into_iter().next()
}

fn first_array<'a>(value: &'a Value, name: &str) -> Option<&'a Vec<Value>> {
    match value {
        Value::Object(map) => map.get(name).and_then(Value::as_array).or_else(|| map.values().find_map(|v| first_array(v, name))),
        Value::Array(list) => list.iter().find_map(|v| first_array(v, name)),
        _ => None,
    }
}

/// The text of a renderer, however deep; an object's own `text` or `simpleText` stands for everything in it.
fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Number(number) => vec![number.to_string()],
        Value::Bool(flag) => vec![flag.to_string()],
        Value::Array(list) => list.iter().flat_map(strings).collect(),
        Value::Object(map) => match ["text", "simpleText"].iter().find_map(|key| map.get(*key)?.as_str()) {
            Some(text) => vec![text.to_owned()],
            None => map.values().flat_map(strings).collect(),
        },
        Value::Null => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn timed_and_plain_pages() {
        let page = json!({"a": [{"timedLyricsModel": {"lyricsData": {"timedLyricsData": [
            {"lyricLine": "Second", "cueRange": {"startTimeMilliseconds": "2000", "endTimeMilliseconds": "3000"}},
            {"lyricLine": "First", "cueRange": {"startTimeMilliseconds": "1000", "endTimeMilliseconds": "1900"}},
            {"lyricLine": " ", "cueRange": {"startTimeMilliseconds": "4000"}}]}}}]});
        let lines = timed(&page).unwrap();
        assert_eq!(lines.iter().map(|l| (l.time, l.text.as_str(), l.sung_until)).collect::<Vec<_>>(), [(1_000, "First", Some(1_900)), (2_000, "Second", Some(3_000))]);
        let page = json!({"musicDescriptionShelfRenderer": {"description": {"runs": [{"text": "One\n"}, {"text": "\nTwo"}]}}});
        assert_eq!(plain(&page).unwrap().len(), 2);
        assert_eq!(plain(&json!({})), None);
    }

    #[test]
    fn captions() {
        let answer = json!({"x": [{"transcriptCueRenderer": {"cue": {"simpleText": "♪ La la ♪"}, "startOffsetMs": "1500"}}, {"transcriptCueRenderer": {"cue": {"simpleText": "♪"}, "startOffsetMs": "9"}}]});
        assert_eq!(cues(&answer), Some(vec![LyricLine::new(1_500, "La la")]));
    }
}
