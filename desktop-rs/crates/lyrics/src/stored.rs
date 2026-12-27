// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SqlLyricsCache.kt`: lyrics as the library's `lyrics_cache` keeps them.

use serde::{Deserialize, Serialize};

use crate::line::{LyricAlignment, LyricLine, LyricSyllable, LyricWord};
use crate::{Lyrics, Timing};

#[derive(Serialize, Deserialize)]
struct Stored {
    provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plain: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lines: Vec<Line>,
}

#[derive(Serialize, Deserialize)]
struct Line {
    t: i64,
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    words: Vec<Word>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<Box<Line>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    end: bool,
}

#[derive(Serialize, Deserialize)]
struct Word {
    s: i64,
    e: i64,
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    syl: Vec<(i64, i64, usize, usize)>,
}

impl From<&LyricLine> for Line {
    fn from(line: &LyricLine) -> Self {
        let word = |w: &LyricWord| Word { s: w.start, e: w.end, text: w.text.clone(), syl: w.syllables.iter().map(|p| (p.start, p.end, p.from, p.to)).collect() };
        Self {
            t: line.time,
            text: line.text.clone(),
            words: line.words.iter().map(word).collect(),
            until: line.sung_until,
            background: line.background.as_deref().map(|b| Box::new(b.into())),
            end: line.alignment == LyricAlignment::End,
        }
    }
}

impl From<Line> for LyricLine {
    fn from(line: Line) -> Self {
        let syllable = |(start, end, from, to)| LyricSyllable { start, end, from, to };
        let word = |w: Word| LyricWord { start: w.s, end: w.e, text: w.text, syllables: w.syl.into_iter().map(syllable).collect() };
        Self {
            time: line.t,
            text: line.text,
            words: line.words.into_iter().map(word).collect(),
            sung_until: line.until,
            background: line.background.map(|b| Box::new((*b).into())),
            alignment: if line.end { LyricAlignment::End } else { LyricAlignment::Start },
        }
    }
}

pub fn write(lyrics: &Lyrics) -> String {
    let stored = match lyrics.timing {
        Timing::None => Stored { provider: lyrics.provider.clone(), plain: Some(lyrics.text()), lines: Vec::new() },
        _ => Stored { provider: lyrics.provider.clone(), plain: None, lines: lyrics.lines.iter().map(Line::from).collect() },
    };
    serde_json::to_string(&stored).expect("strings and numbers")
}

/// `None` for something that can't be read, which is a miss rather than "none found".
pub fn read(json: &str) -> Option<Lyrics> {
    let stored: Stored = serde_json::from_str(json).ok()?;
    match stored.plain {
        Some(text) => Some(Lyrics::plain(&text, &stored.provider)),
        None => Lyrics::of(stored.lines.into_iter().map(LyricLine::from).collect(), &stored.provider),
    }
}

/// `StoredLyricsTest.kt`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_the_view_uses_survives() {
        let syllables = vec![LyricSyllable { start: 1_000, end: 1_200, from: 0, to: 3 }, LyricSyllable { start: 1_200, end: 1_400, from: 3, to: 5 }];
        let words = vec![LyricWord { start: 1_000, end: 1_400, text: "Hello ".into(), syllables }, LyricWord::new(1_400, 2_000, "there")];
        let answer = LyricLine { words: vec![LyricWord::new(1_200, 1_600, "(oh)")], ..LyricLine::new(1_200, "(oh)") };
        let line = LyricLine { words, sung_until: Some(2_100), background: Some(Box::new(answer)), alignment: LyricAlignment::End, ..LyricLine::new(1_000, "Hello there") };
        let lyrics = Lyrics { timing: Timing::Words, provider: "lrc.red".into(), lines: vec![line, LyricLine::new(3_000, "")] };
        assert_eq!(read(&write(&lyrics)), Some(lyrics));
        let plain = Lyrics::plain("a\nb", "Genius");
        assert_eq!(write(&plain), r#"{"provider":"Genius","plain":"a\nb"}"#);
        assert_eq!(read(&write(&plain)), Some(plain));
        assert_eq!(read("{"), None);
    }
}
