// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/{SyllableRuns,LyricAlignments,BackgroundVocals}.kt
// (GPL-3.0). Modified for blossom, 2026: in Rust.
//! What every provider's lines go through: syllables into words, voices onto sides, answers under their lines.

use std::collections::HashMap;

use crate::line::{LyricAlignment, LyricLine, LyricSyllable, LyricWord, len16};

/// One stamped run of text as a provider wrote it. Its whitespace is the only thing saying where one word stops.
pub(crate) struct TimedRun {
    pub start: i64,
    pub end: i64,
    pub raw: String,
}

/// Glues runs into words, each one keeping its runs as syllables. A run that neither ends in whitespace nor is
/// followed by one starting with it is the front of a word that carries on; a blank run ends the word in hand.
///
/// A missing space says nothing in scripts written without spaces, nor in a line that has none at all, unless
/// `explicit` says the caller rebuilt the spacing from a flag of its own.
pub(crate) fn words_from_runs(runs: &[TimedRun], explicit: bool) -> Vec<LyricWord> {
    let glue = explicit || runs.iter().any(|r| r.raw.contains(char::is_whitespace));
    let mut words = Vec::new();
    let mut current = String::new();
    let mut parts: Vec<LyricSyllable> = Vec::new();
    let (mut start, mut end) = (0, 0);
    let flush = |current: &mut String, parts: &mut Vec<LyricSyllable>, start: i64, end: i64, words: &mut Vec<LyricWord>| {
        if !current.is_empty() {
            let text = std::mem::take(current);
            let syllables = LyricSyllable::normalized(parts, len16(&text));
            words.push(LyricWord { start, end: end.max(start), text, syllables });
        }
        parts.clear();
    };
    for run in runs {
        let content = run.raw.trim();
        let (Some(first), Some(last)) = (content.chars().next(), run.raw.chars().last()) else {
            flush(&mut current, &mut parts, start, end, &mut words);
            continue;
        };
        let joins = glue && !run.raw.starts_with(char::is_whitespace) && !unspaced(first) && current.chars().last().is_some_and(|c| !unspaced(c));
        if !joins {
            flush(&mut current, &mut parts, start, end, &mut words);
        }
        if current.is_empty() {
            (start, end) = (run.start, run.start);
        }
        let from = len16(&current);
        current.push_str(content);
        let run_end = run.start.max(run.end);
        parts.push(LyricSyllable { start: run.start, end: run_end, from, to: len16(&current) });
        end = end.max(run_end);
        if !glue || last.is_whitespace() {
            flush(&mut current, &mut parts, start, end, &mut words);
        }
    }
    flush(&mut current, &mut parts, start, end, &mut words);
    words
}

pub(crate) fn joined(words: &[LyricWord]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// Han, kana, CJK punctuation, full-width forms and Thai.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9FFF}' | '\u{3040}'..='\u{30FF}' | '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FFEF}' | '\u{0E00}'..='\u{0E7F}')
}

/// Past this share of lines on the right, the whole song is flipped.
const MOSTLY_RIGHT: f32 = 0.85;

/// Which side each line is sung from. The sides alternate every time the voice changes, which keeps a three-way song
/// reading as a conversation; a line sung by everyone stays on the left without disturbing whose turn it is. `types`
/// maps a voice to `person`, `group` or `other`.
pub(crate) fn alignments(singers: &[Option<String>], types: &HashMap<String, String>) -> Vec<LyricAlignment> {
    use LyricAlignment::{End, Start};
    let mut left = true;
    let mut last: Option<&str> = None;
    let (mut rightward, mut placed) = (0, 0);
    let mut sides = Vec::with_capacity(singers.len());
    for singer in singers {
        let Some(singer) = singer.as_deref().filter(|s| !s.is_empty()) else {
            sides.push(Start);
            continue;
        };
        // Apple's two reserved voices carry no declaration: everyone at once, and the other singer.
        let reserved = match singer {
            "v1000" => "group",
            "v2000" => "other",
            _ => "person",
        };
        let kind = types.get(singer).map_or(reserved, String::as_str);
        placed += 1;
        if kind == "group" {
            sides.push(Start);
            continue;
        }
        match last {
            None => left = kind != "other",
            Some(voice) if voice != singer => left = !left,
            Some(_) => {}
        }
        last = Some(singer);
        rightward += i32::from(!left);
        sides.push(if left { Start } else { End });
    }
    if placed > 0 && rightward as f32 / placed as f32 >= MOSTLY_RIGHT {
        for side in &mut sides {
            *side = if *side == Start { End } else { Start };
        }
    }
    sides
}

/// Pulls the answering vocal, written as a bracket closing the line, out of the lead and hangs it underneath with its
/// own timings. A source that marked its own is left alone.
pub(crate) fn split_background(mut line: LyricLine) -> LyricLine {
    if line.background.is_some() || line.is_gap() {
        return line;
    }
    let Some(open) = bracket_start(&line.text) else { return line };
    let (lead, backing) = (line.text[..open].trim_end(), line.text[open..].trim());
    if lead.is_empty() || !backing.contains(char::is_alphanumeric) {
        return line;
    }
    let (lead, backing) = (lead.to_owned(), backing.to_owned());
    if line.words.is_empty() {
        line.background = Some(Box::new(LyricLine { sung_until: line.sung_until, ..LyricLine::new(line.time, backing) }));
        line.text = lead;
        return line;
    }
    // The text is the words joined by single spaces, so the bracket sits at a word's start unless it opens mid-word.
    let mut at = 0;
    let split = line.words.iter().position(|word| {
        let here = at == open;
        at += word.text.len() + 1;
        here
    });
    if let Some(split) = split.filter(|s| *s > 0) {
        let words = line.words.split_off(split);
        line.background = Some(Box::new(LyricLine { words: words.clone(), ..LyricLine::new(words[0].start, backing) }));
        line.text = lead;
    }
    line
}

/// Where the bracket that closes the line opens, counting depth; `None` without one or when the line is all bracket.
fn bracket_start(text: &str) -> Option<usize> {
    if !text.ends_with(')') {
        return None;
    }
    let mut depth = 0;
    for (i, c) in text.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return (i > 0).then_some(i);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(of: &[(i64, i64, &str)]) -> Vec<TimedRun> {
        of.iter().map(|&(start, end, raw)| TimedRun { start, end, raw: raw.into() }).collect()
    }

    #[test]
    fn syllables_join_where_no_space_was_left() {
        let words = words_from_runs(&runs(&[(0, 10, "e"), (10, 40, "nough "), (50, 60, "now")]), false);
        assert_eq!(words.iter().map(|w| (w.start, w.end, w.text.as_str(), w.syllables.len())).collect::<Vec<_>>(), [(0, 40, "enough", 2), (50, 60, "now", 0)]);
    }

    #[test]
    fn a_line_without_any_spaces_keeps_its_runs_apart() {
        assert_eq!(words_from_runs(&runs(&[(0, 1, "one"), (1, 2, "two")]), false).len(), 2);
        assert_eq!(words_from_runs(&runs(&[(0, 1, "one"), (1, 2, "two")]), true).len(), 1);
        assert_eq!(words_from_runs(&runs(&[(0, 1, "天"), (1, 2, "空 ")]), false).len(), 2);
    }

    #[test]
    fn voices_take_turns_and_a_song_all_on_the_right_is_flipped() {
        use LyricAlignment::{End, Start};
        let sing = |who: &[&str]| who.iter().map(|w| Some((*w).to_owned())).collect::<Vec<_>>();
        assert_eq!(alignments(&sing(&["v1", "v2", "v1000", "v2", "v3"]), &HashMap::new()), [Start, End, Start, End, Start]);
        assert_eq!(alignments(&sing(&["v2000", "v2000"]), &HashMap::new()), [Start, Start]);
    }

    #[test]
    fn a_closing_bracket_becomes_the_answer() {
        let words = ["I'm", "patient", "(Foolishly", "patient)"].iter().enumerate().map(|(i, w)| LyricWord::new(i as i64 * 100, i as i64 * 100 + 90, *w)).collect::<Vec<_>>();
        let line = split_background(LyricLine { text: joined(&words), words, ..Default::default() });
        assert_eq!((line.text.as_str(), line.words.len()), ("I'm patient", 2));
        let answer = line.background.unwrap();
        assert_eq!((answer.time, answer.text.as_str(), answer.words.len()), (200, "(Foolishly patient)", 2));
        assert!(split_background(LyricLine::new(0, "(all of it)")).background.is_none());
        assert_eq!(split_background(LyricLine::new(5, "la (oh)")).text, "la");
    }
}
