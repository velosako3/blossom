// SPDX-License-Identifier: AGPL-3.0-or-later
//! `LrcParser.kt`: the `.lrc` files and lyrics tags people keep with their own music.
//!
//! `[mm:ss.xx]` line stamps (several per line allowed), `<mm:ss.xx>` word stamps, `[offset:±ms]` (positive = lyrics
//! earlier); the standard tags are ignored. A line ends where the next begins; the last ends at the track's end, or
//! 5 s later when the length is unknown.

use regex_lite::Captures;

use crate::line::{LyricLine, LyricWord};
use crate::lrc::{lines_of, regex};
use crate::{Lyrics, Timing};

const LAST_LINE_MS: i64 = 5_000;
/// A last word with no closing stamp is sung for at most this long.
const LAST_WORD_MS: i64 = 2_000;

fn stamp(at: &Captures) -> i64 {
    let number = |i: usize| at.get(i).map_or(0, |m| m.as_str().parse::<i64>().unwrap_or(0));
    let unit = [0, 100, 10, 1][at.get(3).map_or(0, |m| m.len())];
    number(1) * 60_000 + number(2) * 1_000 + number(3) * unit
}

struct Raw {
    start: i64,
    text: String,
    /// `None` starts with the line.
    words: Vec<(Option<i64>, String)>,
    closing: Option<i64>,
}

pub fn parse(text: &str, provider: &str, duration_ms: Option<i64>) -> Option<Lyrics> {
    regex!(LINE_STAMP, r"^\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]");
    regex!(WORD_STAMP, r"<(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?>");
    regex!(TAG, r"(?i)^\[(ar|ti|al|au|by|re|ve|la|id|length|offset|tool|#)\s*:(.*)\]\s*$");
    let source = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut offset = 0;
    let mut raws = Vec::new();
    for line in lines_of(source) {
        let mut rest = line.trim();
        if let Some(tag) = TAG.captures(rest) {
            if tag[1].eq_ignore_ascii_case("offset") {
                offset = tag[2].trim().trim_start_matches('+').parse().unwrap_or(0);
            }
            continue;
        }
        let mut stamps = Vec::new();
        while let Some(found) = LINE_STAMP.captures(rest) {
            stamps.push(stamp(&found));
            rest = &rest[found[0].len()..];
        }
        if stamps.is_empty() {
            continue;
        }
        let marks: Vec<_> = WORD_STAMP.captures_iter(rest).map(|c| (stamp(&c), c.get(0).expect("the match").range())).collect();
        let (mut words, mut closing) = (Vec::new(), None);
        if let Some((_, first)) = marks.first().filter(|(_, r)| !rest[..r.start].trim().is_empty()) {
            words.push((None, rest[..first.start].trim_start().to_owned()));
        }
        for (i, (at, range)) in marks.iter().enumerate() {
            let next = marks.get(i + 1);
            let word = &rest[range.end..next.map_or(rest.len(), |n| n.1.start)];
            if word.is_empty() && next.is_none() {
                closing = Some(*at);
            } else {
                words.push((Some(*at), word.to_owned()));
            }
        }
        let text = WORD_STAMP.replace_all(rest, "").trim().to_owned();
        raws.extend(stamps.into_iter().map(|start| Raw { start, text: text.clone(), words: words.clone(), closing }));
    }
    if raws.is_empty() {
        let plain = lines_of(source).filter(|l| !TAG.is_match(l.trim())).collect::<Vec<_>>().join("\n");
        let plain = plain.trim();
        return (!plain.is_empty()).then(|| Lyrics::plain(plain, provider));
    }
    // An offset may stand anywhere in the file; it applies to every stamp. Times never go below 0.
    let shift = |at: i64| (at - offset).max(0);
    raws.sort_by_key(|r| shift(r.start));
    let mut lines = Vec::with_capacity(raws.len());
    for (i, raw) in raws.iter().enumerate() {
        let start = shift(raw.start);
        let next = raws.get(i + 1).map(|r| shift(r.start)).or(duration_ms.filter(|d| *d > start));
        let end = next.unwrap_or(start + LAST_LINE_MS).max(start);
        let from = |at: Option<i64>| shift(at.unwrap_or(raw.start));
        let word = |(j, (at, text)): (usize, &(Option<i64>, String))| {
            let at = from(*at);
            let until = raw.words.get(j + 1).map(|w| from(w.0)).or(raw.closing.map(shift)).unwrap_or(end.min(at + LAST_WORD_MS));
            LyricWord::new(at, until.max(at), text.clone())
        };
        let words = raw.words.iter().enumerate().map(word).collect();
        lines.push(LyricLine { words, sung_until: Some(end), ..LyricLine::new(start, raw.text.clone()) });
    }
    let timing = if lines.iter().any(LyricLine::is_word_synced) { Timing::Words } else { Timing::Lines };
    Some(Lyrics { timing, provider: provider.to_owned(), lines })
}

/// `LrcParserTest.kt`.
#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Lyrics {
        parse(text, "p", None).unwrap()
    }

    fn times(lyrics: &Lyrics) -> Vec<i64> {
        lyrics.lines.iter().map(|l| l.time).collect()
    }

    #[test]
    fn lines() {
        let l = read("[00:12.50]Hello\n[00:15.00]World");
        assert_eq!((l.timing, times(&l)), (Timing::Lines, vec![12_500, 15_000]));
        assert_eq!((l.lines[0].text.as_str(), l.lines[0].sung_until), ("Hello", Some(15_000)));
        assert_eq!(times(&read("[01:02.345]x")), [62_345]);
        assert_eq!(times(&read("[00:12.00][00:45.00]Chorus")), [12_000, 45_000]);
    }

    #[test]
    fn offsets_and_tags() {
        assert_eq!(times(&read("[offset:+500]\n[00:10.00]A")), [9_500]);
        assert_eq!(times(&read("\u{FEFF}[offset:+200]\n[00:10.00]A")), [9_800]);
        let l = read("[ar:Someone]\n[ti:Title]\n[00:01.00]Only");
        assert_eq!((l.lines.len(), l.lines[0].sung_until), (1, Some(6_000)));
        assert_eq!(parse("[00:01.00]Only", "p", Some(200_000)).unwrap().lines[0].sung_until, Some(200_000));
        let l = read("[offset:+5000]\n[00:01.00]A\n[00:03.00]B\n[00:09.00]C");
        assert!(l.lines.iter().all(|l| l.sung_until.unwrap() >= l.time));
    }

    #[test]
    fn words() {
        let l = read("[00:01.00]<00:01.00>Hel<00:01.40>lo");
        assert_eq!((l.timing, l.lines[0].text.as_str(), l.lines[0].words.len()), (Timing::Words, "Hello", 2));
        assert_eq!((l.lines[0].words[0].start, l.lines[0].words[0].end), (1_000, 1_400));
        let l = read("[00:01.00]Oh <00:01.50>yeah<00:02.00>");
        assert_eq!(l.lines[0].words.iter().map(|w| (w.start, w.text.as_str())).collect::<Vec<_>>(), [(1_000, "Oh "), (1_500, "yeah")]);
        let l = read("[00:01.00]<00:01.00>Hi <00:01.30>there\n[00:20.00]Next");
        assert!(l.lines[0].words.last().unwrap().end <= 3_300);
    }

    #[test]
    fn plain_and_blank() {
        assert_eq!(read("Just words\nno stamps").timing, Timing::None);
        assert_eq!(read("[ar:Someone]\n[Chorus: x2]\nla la").text(), "[Chorus: x2]\nla la");
        assert!(parse("", "p", None).is_none());
        assert!(parse("   \n ", "p", None).is_none());
    }
}
