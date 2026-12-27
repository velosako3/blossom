// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/TtmlLyrics.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust, on its own small XML reader.
//! Apple Music's word-timed lyric format: a `<p>` per sung line holding a `<span>` per syllable. Syllables of one word
//! are adjacent spans with no whitespace between them, so whitespace, not the span boundary, separates words.

use std::collections::HashMap;

use crate::line::{LyricLine, LyricSyllable, LyricWord, len16, with_gaps};
use crate::markup::{self, Element, Node};
use crate::runs::{alignments, joined};

enum Piece {
    Text(String),
    Timed { text: String, start: i64, end: i64 },
}

/// Empty when there are no sung lines in it.
pub fn parse(ttml: &str) -> Vec<LyricLine> {
    let document = markup::parse(ttml, false);
    let mut sung: Vec<(LyricLine, Option<String>)> = Vec::new();
    for paragraph in document.find_all(&|e| e.name == "p") {
        let singer = Some(paragraph.attribute("ttm:agent").to_owned()).filter(|s| !s.is_empty());
        sung.extend(line_from(paragraph).map(|line| (line, singer)));
    }
    sung.sort_by_key(|(line, _)| line.time);
    let (mut lines, singers): (Vec<_>, Vec<_>) = sung.into_iter().unzip();
    for (line, side) in lines.iter_mut().zip(alignments(&singers, &agent_types(&document))) {
        line.alignment = side;
    }
    with_gaps(lines)
}

/// The voices declared in the head, as id to type.
fn agent_types(document: &Element) -> HashMap<String, String> {
    let agents = document.find_all(&|e| e.name == "ttm:agent" || e.name == "agent");
    let types = agents.iter().map(|a| (a.attribute("xml:id").to_owned(), a.exactly("type").to_owned()));
    types.filter(|(id, kind)| !id.is_empty() && !kind.is_empty()).collect()
}

fn line_from(paragraph: &Element) -> Option<LyricLine> {
    let (mut lead, mut backing) = (Vec::new(), Vec::new());
    collect(paragraph, &mut lead, &mut backing, false);
    let words = merge(&lead);
    let begin = time(paragraph.exactly("begin"));
    if words.is_empty() {
        // Line-synced: a stamp and bare text. The paragraph's own end is what says when the singing stops.
        let (text, begin) = (paragraph.text().trim().to_owned(), begin?);
        let end = time(paragraph.exactly("end")).filter(|end| *end > begin);
        return (!text.is_empty()).then(|| LyricLine { sung_until: end, ..LyricLine::new(begin, text) });
    }
    let answer = merge(&backing);
    let background = (!answer.is_empty()).then(|| Box::new(LyricLine { words: answer.clone(), ..LyricLine::new(answer[0].start, joined(&answer)) }));
    // Apple sets the paragraph's stamp a hair before the first syllable on lines that open softly; that lead-in is
    // when the line should appear.
    let first = words[0].start;
    Some(LyricLine { time: begin.map_or(first, |b| b.min(first)), text: joined(&words), words, background, ..LyricLine::default() })
}

/// Flattens a paragraph into timed spans and the text between them. Nested spans give way to their timed leaves; the
/// answering vocal (`x-bg`) goes to `backing`; translations and romanisations are left out.
fn collect(element: &Element, lead: &mut Vec<Piece>, backing: &mut Vec<Piece>, answering: bool) {
    for child in &element.children {
        match child {
            Node::Element(child) => {
                let role = child.attribute("ttm:role");
                if matches!(role, "x-translation" | "x-roman") {
                    continue;
                }
                let answering = answering || role == "x-bg";
                match (time(child.exactly("begin")), time(child.exactly("end"))) {
                    (Some(start), Some(end)) if !has_timed_child(child) => {
                        let piece = Piece::Timed { text: child.text(), start, end };
                        if answering { backing.push(piece) } else { lead.push(piece) }
                    }
                    _ => collect(child, lead, backing, answering),
                }
            }
            Node::Text(text) => {
                if answering { backing.push(Piece::Text(text.clone())) } else { lead.push(Piece::Text(text.clone())) }
            }
        }
    }
}

fn has_timed_child(element: &Element) -> bool {
    element.elements().any(|child| !child.exactly("begin").is_empty() || has_timed_child(child))
}

#[derive(Default)]
struct Word {
    text: String,
    syllables: Vec<LyricSyllable>,
    start: i64,
    end: i64,
}

impl Word {
    /// Untimed text can't carry a word of its own: a word needs a span to get its timing from.
    fn finish(&mut self, words: &mut Vec<LyricWord>) {
        let word = std::mem::take(self);
        let text = word.text.trim();
        if !text.is_empty() && !word.syllables.is_empty() {
            let syllables = LyricSyllable::normalized(&word.syllables, len16(text));
            words.push(LyricWord { start: word.start, end: word.end, text: text.to_owned(), syllables });
        }
    }
}

fn merge(pieces: &[Piece]) -> Vec<LyricWord> {
    let mut words = Vec::new();
    let mut word = Word::default();
    for piece in pieces {
        match piece {
            Piece::Text(text) if text.trim().is_empty() => word.finish(&mut words),
            // Trailing punctuation belongs to the word it follows.
            Piece::Text(text) => {
                if !word.syllables.is_empty() {
                    word.text.push_str(text);
                }
            }
            Piece::Timed { text, start, end } => {
                if text.trim().is_empty() {
                    continue;
                }
                if text.starts_with(char::is_whitespace) {
                    word.finish(&mut words);
                }
                if word.text.is_empty() {
                    word.start = *start;
                }
                let from = len16(&word.text);
                word.text.push_str(text.trim());
                word.syllables.push(LyricSyllable { start: *start, end: *end, from, to: len16(&word.text) });
                word.end = *end;
                if text.ends_with(char::is_whitespace) {
                    word.finish(&mut words);
                }
            }
        }
    }
    word.finish(&mut words);
    words
}

/// TTML clock values in milliseconds: `27.395`, `1:05.20`, `1:02:03.4`, or a plain number with `s` or `ms`.
pub fn time(value: &str) -> Option<i64> {
    let value = value.trim();
    if let Some(ms) = value.strip_suffix("ms") {
        return Some(ms.parse::<f64>().ok()? as i64);
    }
    let parts: Vec<f64> = value.strip_suffix('s').unwrap_or(value).split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let seconds = match parts[..] {
        [s] => s,
        [m, s] => m * 60.0 + s,
        [h, m, s] => h * 3600.0 + m * 60.0 + s,
        _ => return None,
    };
    Some((seconds * 1000.0) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::LyricAlignment;

    const DUET: &str = r#"<tt xmlns:ttm="x"><head><metadata><ttm:agent type="person" xml:id="v1"/><ttm:agent type="person" xml:id="v2"/></metadata></head><body><div>
      <p begin="1.0" end="3.0" ttm:agent="v1"><span begin="1.1" end="1.2">e</span><span begin="1.2" end="1.9">nough,</span> <span begin="2.0" end="2.5">now</span><span ttm:role="x-bg"><span begin="2.4" end="2.6">(oh</span> <span begin="2.6" end="3.4">yeah)</span></span><span ttm:role="x-translation">genug</span></p>
      <p begin="9.0" end="10.0" ttm:agent="v2">Plain line</p></div></body></tt>"#;

    #[test]
    fn words_syllables_answers_and_sides() {
        let lines = parse(DUET);
        assert_eq!(lines.iter().map(|l| (l.time, l.text.as_str())).collect::<Vec<_>>(), [(1_000, "enough, now"), (3_400, ""), (9_000, "Plain line")]);
        let first = &lines[0];
        assert_eq!(first.words[0].syllables, [LyricSyllable { start: 1_100, end: 1_200, from: 0, to: 1 }, LyricSyllable { start: 1_200, end: 1_900, from: 1, to: 7 }]);
        let answer = first.background.as_ref().unwrap();
        assert_eq!((answer.time, answer.text.as_str()), (2_400, "(oh yeah)"));
        assert_eq!((first.alignment, lines[2].alignment), (LyricAlignment::Start, LyricAlignment::End));
        assert_eq!(lines[2].sung_until, Some(10_000));
        assert!(parse("<html>not lyrics</html>").is_empty());
    }

    #[test]
    fn clock_values() {
        assert_eq!(["27.395", "1:05.20", "1:02:03.4", "12s", "250ms", "", "x"].map(time), [Some(27_395), Some(65_200), Some(3_723_400), Some(12_000), Some(250), None, None]);
    }
}
