// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/{LrcLib,EnhancedLrc,ProviderLyrics}.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust; the parsers only.
//! The text formats the providers answer with: LRC, LRC with word stamps, QQ's and NetEase's karaoke lines, plain text.

use regex_lite::Captures;
use serde_json::Value;

use crate::line::{LyricAlignment, LyricLine, MIN_GAP_MS, len16, with_gaps};
use crate::runs::{TimedRun, joined, words_from_runs};
use crate::{markup, ttml};

macro_rules! regex {
    ($name:ident, $pattern:expr) => {
        static $name: std::sync::LazyLock<regex_lite::Regex> = std::sync::LazyLock::new(|| regex_lite::Regex::new($pattern).unwrap());
    };
}
pub(crate) use regex;

/// The last word of a song runs for this long past its stamp.
const TAIL_MS: i64 = 800;

/// Every line of a text, whichever way they were ended.
pub(crate) fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(['\n', '\r'])
}

pub(crate) fn untimed(text: &str) -> Vec<LyricLine> {
    lines_of(text).map(str::trim).filter(|l| !l.is_empty()).map(|l| LyricLine::new(0, l)).collect()
}

/// Minutes, seconds and a fraction of two (centiseconds) or three (milliseconds) digits, from groups 1 to 3.
fn stamp(at: &Captures) -> i64 {
    let number = |i: usize| at[i].parse::<i64>().unwrap_or(0);
    let fraction = if at[3].len() == 3 { number(3) } else { number(3) * 10 };
    number(1) * 60_000 + number(2) * 1_000 + fraction
}

/// `[mm:ss.xx] words`, with several stamps for a line sung more than once. A stamp with no words marks an instrumental
/// break, kept where it is long enough to be worth showing; one at the very end closes the final line.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    regex!(STAMP, r"\[(\d{1,2}):(\d{2})[.:](\d{2,3})\]");
    regex!(WORD_STAMP, r"<(\d{1,3}):(\d{2})[.:](\d{2,3})>");
    let mut all = Vec::new();
    for line in lines_of(lrc) {
        let mut stamps = Vec::new();
        let mut end = 0;
        for found in STAMP.captures_iter(line) {
            let whole = found.get(0).expect("the match");
            // Some writers put a space between the stamps; only words end the run.
            if !stamps.is_empty() && !line[end..whole.start()].trim().is_empty() {
                break;
            }
            end = whole.end();
            stamps.push(stamp(&found));
        }
        if stamps.is_empty() {
            continue;
        }
        let body = &line[end..];
        let (body, alignment) = body.strip_prefix("<R>").map_or((body, LyricAlignment::Start), |b| (b, LyricAlignment::End));
        let marks: Vec<_> = WORD_STAMP.captures_iter(body).map(|c| (stamp(&c), c.get(0).expect("the match").range())).collect();
        // Each run ends where the next one starts; the bare stamp that closes a line only ends the one before it.
        let run = |(i, (start, range)): (usize, &(i64, std::ops::Range<usize>))| {
            let next = marks.get(i + 1);
            TimedRun { start: *start, end: next.map_or(*start, |n| n.0), raw: body[range.end..next.map_or(body.len(), |n| n.1.start)].to_owned() }
        };
        let words = words_from_runs(&marks.iter().enumerate().map(run).collect::<Vec<_>>(), false);
        let text = WORD_STAMP.replace_all(body, "").trim().to_owned();
        all.extend(stamps.into_iter().map(|time| LyricLine { words: words.clone(), alignment, ..LyricLine::new(time, text.clone()) }));
    }
    all.sort_by_key(|l| l.time);
    let times: Vec<i64> = all.iter().map(|l| l.time).collect();
    let mut index = 0;
    all.retain(|line| {
        index += 1;
        !line.is_gap() || times.get(index).is_none_or(|next| next - line.time >= MIN_GAP_MS)
    });
    // LRC files start at the first sung word; a long run-up gets its own break.
    if all.first().is_some_and(|l| !l.is_gap() && l.time >= MIN_GAP_MS) {
        all.insert(0, LyricLine::default());
    }
    all
}

/// Enhanced ("A2") LRC: a stamp in front of each word. Empty when there are no word stamps, so the caller can read the
/// file as an ordinary one.
pub fn parse_enhanced(lrc: &str) -> Vec<LyricLine> {
    regex!(LINE, r"^\[(\d{1,3}):(\d{2})[.:](\d{2,3})\](.*)$");
    regex!(WORD, r"<(\d{1,3}):(\d{2})[.:](\d{2,3})>([^<]*)");
    let row = |line: &str| {
        let found = LINE.captures(line.trim())?;
        let words: Vec<(i64, String)> = WORD.captures_iter(&found[4]).map(|w| (stamp(&w), markup::decode(&w[4]))).collect();
        Some((stamp(&found), words, markup::decode(found[4].trim())))
    };
    let mut rows: Vec<_> = lines_of(lrc).filter_map(row).collect();
    if rows.iter().all(|(_, words, _)| words.is_empty()) {
        return Vec::new();
    }
    rows.sort_by_key(|r| r.0);
    let mut lines = Vec::with_capacity(rows.len());
    for (i, (time, words, plain)) in rows.iter().enumerate() {
        let Some(last) = words.last() else {
            if !plain.is_empty() {
                lines.push(LyricLine::new(*time, plain.clone()));
            }
            continue;
        };
        let line_end = rows.get(i + 1).map_or(last.0 + TAIL_MS, |next| next.0);
        let run = |(j, (start, raw)): (usize, &(i64, String))| TimedRun { start: *start, end: words.get(j + 1).map_or(line_end, |w| w.0), raw: raw.clone() };
        let words = words_from_runs(&words.iter().enumerate().map(run).collect::<Vec<_>>(), false);
        if let Some(first) = words.first() {
            lines.push(LyricLine { time: first.start.min(*time), text: joined(&words), words, ..LyricLine::default() });
        }
    }
    with_gaps(lines)
}

regex!(KARAOKE_LINE, r"^\[(\d{1,8}),(\d{1,8})\](.*)$");
regex!(PREFIX_WORD, r"\((\d{1,8}),(\d{1,8})(?:,\d{1,8})?\)([^()]*)");
regex!(SUFFIX_WORD, r"([^()]*)\((\d{1,8}),(\d{1,8})(?:,\d{1,8})?\)");

fn karaoke_content(raw: &str) -> String {
    regex!(CONTENT, r#"(?i)LyricContent\s*=\s*"([^"]*)""#);
    CONTENT.captures(raw).map_or_else(|| raw.to_owned(), |c| markup::decode(&c[1]))
}

fn is_karaoke(raw: &str) -> bool {
    lines_of(&karaoke_content(raw)).any(|line| KARAOKE_LINE.captures(line.trim()).is_some_and(|c| PREFIX_WORD.is_match(&c[3]) || SUFFIX_WORD.is_match(&c[3])))
}

/// QQ's QRC and NetEase's YRC: millisecond line and word ranges, the word's before or after its text.
fn parse_karaoke(raw: &str) -> Vec<LyricLine> {
    regex!(WORD_TIME, r"\(\d{1,8},\d{1,8}(?:,\d{1,8})?\)");
    let ms = |text: &str| text.parse::<i64>().unwrap_or(0);
    let run = |text: &str, start: &str, length: &str| TimedRun { start: ms(start), end: ms(start) + ms(length), raw: markup::decode(text) };
    let content = karaoke_content(raw);
    let line = |line: &str| {
        let found = KARAOKE_LINE.captures(line.trim())?;
        let (start, length, body) = (ms(&found[1]), ms(&found[2]), &found[3]);
        let before = words_from_runs(&PREFIX_WORD.captures_iter(body).map(|w| run(&w[3], &w[1], &w[2])).collect::<Vec<_>>(), false);
        let after = words_from_runs(&SUFFIX_WORD.captures_iter(body).map(|w| run(&w[1], &w[2], &w[3])).collect::<Vec<_>>(), false);
        let size = |words: &[crate::line::LyricWord]| words.iter().map(|w| len16(&w.text)).sum::<usize>();
        let words = if size(&before) >= size(&after) { before } else { after };
        let time = words.first()?.start.min(start);
        let text = markup::decode(&WORD_TIME.replace_all(body, "")).trim().to_owned();
        (!text.is_empty()).then(|| LyricLine { sung_until: (length > 0).then_some(start + length), words, ..LyricLine::new(time, text) })
    };
    let mut lines: Vec<_> = lines_of(&content).filter_map(line).collect();
    lines.sort_by_key(|l| l.time);
    with_gaps(lines)
}

/// Whatever a provider sent: any of the formats, perhaps inside one or two JSON envelopes. `None` without any words.
pub fn parse_any(raw: &str) -> Option<Vec<LyricLine>> {
    regex!(TT, r"(?i)<tt(?:\s|>)");
    regex!(NO_LYRICS, r"(?i)\b(?:lyrics? (?:not found|unavailable)|error)\b");
    regex!(TAG, r"^\[[A-Za-z]+:.*\]$");
    let mut content = unwrap(raw)?;
    if content.to_ascii_lowercase().contains("&lt;tt") {
        content = markup::decode(&content);
    }
    let lines = if TT.is_match(&content) || content.contains("http://www.w3.org/ns/ttml") {
        ttml::parse(&content)
    } else if is_karaoke(&content) {
        parse_karaoke(&content)
    } else if content.starts_with('<') {
        Vec::new()
    } else {
        let read = [parse_enhanced, parse_lrc].iter().map(|parse| parse(&content)).find(|lines| !lines.is_empty());
        read.unwrap_or_else(|| {
            let mut plain = if NO_LYRICS.is_match(&content) { Vec::new() } else { untimed(&content) };
            plain.retain(|l| !TAG.is_match(&l.text));
            plain
        })
    };
    lines.iter().any(|l| !l.text.trim().is_empty()).then_some(lines)
}

fn unwrap(raw: &str) -> Option<String> {
    let raw = raw.replace('\u{FEFF}', "");
    let mut value = raw.trim();
    if value.starts_with("```") {
        value = value.split_once('\n').map_or("", |(_, rest)| rest).trim_end();
        value = value.strip_suffix("```").unwrap_or(value).trim();
    }
    let content = match serde_json::from_str::<Value>(value) {
        Ok(json) => extract(&json)?,
        Err(_) => value.to_owned(),
    };
    Some(content.trim().to_owned()).filter(|c| !c.is_empty())
}

fn extract(value: &Value) -> Option<String> {
    const CONTENT_KEYS: [&str; 14] =
        ["ttml", "ttmlContent", "lyrics", "lrc", "content", "text", "plainLyrics", "syncedLyrics", "line", "lines", "lyric", "data", "result", "response"];
    match value {
        Value::String(text) => match serde_json::from_str::<Value>(text.trim()) {
            Ok(nested) if nested.is_object() || nested.is_array() => extract(&nested),
            _ => Some(text.trim().to_owned()),
        },
        Value::Array(list) => Some(list.iter().filter_map(extract).collect::<Vec<_>>().join("\n")).filter(|t| !t.trim().is_empty()),
        Value::Object(map) => {
            let failed = map.get("error").is_some_and(|e| !matches!(e, Value::Null | Value::Bool(false)) && e != "");
            if failed || map.get("isError") == Some(&Value::Bool(true)) || map.get("ok") == Some(&Value::Bool(false)) {
                return None;
            }
            let inside = CONTENT_KEYS.iter().filter_map(|key| map.get(*key)).find_map(extract);
            inside.or_else(|| map.get("metadata").filter(|m| m.is_object()).and_then(extract)).or_else(|| map.get("words").and_then(extract))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(lines: &[LyricLine]) -> Vec<(i64, &str)> {
        lines.iter().map(|l| (l.time, l.text.as_str())).collect()
    }

    #[test]
    fn plain_lrc_with_breaks_and_a_repeated_chorus() {
        let lines = parse_lrc("[ar:Someone]\n[00:12.00][00:45.00]Chorus\n[00:20.00]\n[00:22.00]Verse\n[00:30.5]\n[00:50.00]");
        assert_eq!(times(&lines), [(0, ""), (12_000, "Chorus"), (22_000, "Verse"), (45_000, "Chorus"), (50_000, "")]);
    }

    #[test]
    fn word_stamps_make_words_and_syllables() {
        let lines = parse_enhanced("[00:01.00]<00:01.00>I <00:01.50>e<00:01.70>nough\n[00:03.00]&#x27;Cause");
        assert_eq!(times(&lines), [(1_000, "I enough"), (3_000, "'Cause")]);
        assert_eq!((lines[0].words[1].start, lines[0].words[1].end, lines[0].words[1].syllables.len()), (1_500, 3_000, 2));
        assert!(parse_enhanced("[00:01.00]Only lines").is_empty());
    }

    #[test]
    fn karaoke_lines_stamp_words_before_or_after() {
        let qrc = parse_any("[1000,2000]Hel(1000,300)lo (1300,200)you(1500,500)").unwrap();
        assert_eq!(times(&qrc), [(1_000, "Hello you")]);
        assert_eq!((qrc[0].words.len(), qrc[0].sung_until), (2, Some(3_000)));
        let yrc = parse_any("[1000,2000](1000,300,0)Hello (1500,500,0)you").unwrap();
        assert_eq!(yrc[0].words.iter().map(|w| w.start).collect::<Vec<_>>(), [1_000, 1_500]);
    }

    #[test]
    fn lyrics_inside_envelopes() {
        assert_eq!(times(&parse_any(r#"{"data":{"lyrics":"{\"syncedLyrics\":\"[00:01.00]Hi\"}"}}"#).unwrap()), [(1_000, "Hi")]);
        assert_eq!(parse_any(r#"{"error":"not found"}"#), None);
        assert_eq!(parse_any("Lyrics not found"), None);
        assert_eq!(times(&parse_any("```\none\ntwo\n```").unwrap()), [(0, "one"), (0, "two")]);
        assert_eq!(parse_any("<html><body>nope</body></html>"), None);
    }
}
