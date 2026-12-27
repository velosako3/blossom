// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/{LyricLine,LyricGaps,LyricSections}.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! A line of lyrics, and what every word of it does at a given moment of the song.
//!
//! Places in a text are counted in UTF-16 units, as the Kotlin apps store them and as Skia's paragraphs count.

use std::ops::Range;

/// One separately timed piece of a [`LyricWord`]: its characters `from` until `to`, sung from `start` to `end` (ms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LyricSyllable {
    pub start: i64,
    pub end: i64,
    pub from: usize,
    pub to: usize,
}

impl LyricSyllable {
    /// Tidies a word's syllables into what [`LyricWord::chars_sung_at`] expects: in order, end to end, and covering
    /// the whole of a `length`-character word. Empty when there is nothing to split: one syllable is just the word.
    pub fn normalized(parts: &[Self], length: usize) -> Vec<Self> {
        let mut usable: Vec<Self> = parts.iter().copied().filter(|p| p.to > p.from && p.from < length).collect();
        usable.sort_by_key(|p| p.from);
        if usable.len() < 2 {
            return Vec::new();
        }
        let ends: Vec<usize> = usable.iter().skip(1).map(|p| p.from).chain([length]).collect();
        let tidy = |(i, (part, to)): (usize, (&Self, usize))| Self { start: part.start, end: part.start.max(part.end), from: if i == 0 { 0 } else { part.from }, to };
        usable.iter().zip(ends).enumerate().map(tidy).collect()
    }
}

/// One word of a line, with the stretch of the song it is sung over. The syllables keep their own timing, which the
/// sweep follows: "e" is clipped and "nough" is held. Empty for a word nobody split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricWord {
    pub start: i64,
    pub end: i64,
    pub text: String,
    pub syllables: Vec<LyricSyllable>,
}

impl LyricWord {
    pub fn new(start: i64, end: i64, text: impl Into<String>) -> Self {
        Self { start, end, text: text.into(), syllables: Vec::new() }
    }

    /// How many of the word's characters have been sung at `at`. A pause between two syllables rests on the boundary.
    pub fn chars_sung_at(&self, at: i64) -> f32 {
        let length = len16(&self.text) as f32;
        if at <= self.start {
            return 0.0;
        }
        if at >= self.end {
            return length;
        }
        if self.syllables.is_empty() {
            return (at - self.start) as f32 / (self.end - self.start).max(1) as f32 * length;
        }
        for part in &self.syllables {
            if at < part.start {
                return part.from as f32;
            }
            if at < part.end {
                let through = (at - part.start) as f32 / (part.end - part.start).max(1) as f32;
                return part.from as f32 + through * (part.to - part.from) as f32;
            }
        }
        length
    }

    /// Without its brackets, `None` if nothing is left. The syllables keep the letters they had.
    fn without_brackets(&self) -> Option<Self> {
        let is_bracket = |c: &char| matches!(c, '(' | ')');
        // Where each UTF-16 unit goes, and one past the last.
        let mut moved = Vec::with_capacity(self.text.len() + 1);
        let mut kept = String::new();
        let mut units = 0;
        for c in self.text.chars() {
            moved.extend(std::iter::repeat_n(units, c.len_utf16()));
            if !is_bracket(&c) {
                kept.push(c);
                units += c.len_utf16();
            }
        }
        moved.push(units);
        let text = kept.trim();
        let lead = len16(&kept[..kept.len() - kept.trim_start().len()]);
        let length = len16(text);
        let part = |s: &LyricSyllable| LyricSyllable { from: moved[s.from].saturating_sub(lead), to: moved[s.to].saturating_sub(lead).min(length), ..*s };
        let syllables: Vec<_> = self.syllables.iter().map(part).collect();
        (!text.is_empty()).then(|| Self { text: text.into(), syllables: LyricSyllable::normalized(&syllables, length), ..self.clone() })
    }

    /// How far up the word goes, as a share of the full lift, from how long it is held.
    fn lift_height(&self) -> f32 {
        let held = (self.end - self.start) as f32;
        let through = ((held - LIFT_QUICK_MS) / (LIFT_HELD_MS - LIFT_QUICK_MS)).clamp(0.0, 1.0);
        LIFT_FLOOR + (1.0 - LIFT_FLOOR) * smooth(through)
    }

    /// How far it has lifted, 0 to 1: it rises over its own length and settles back over [`RISE_MS`] from its end.
    pub fn lift(&self, at: i64) -> f32 {
        let rise = ((self.end - self.start) as f32).clamp(RISE_MIN_MS, RISE_MS);
        let rising = ((at - self.start) as f32 / rise).clamp(0.0, 1.0);
        let falling = (1.0 - (at - self.end) as f32 / RISE_MS).clamp(0.0, 1.0);
        self.lift_height() * smooth(rising.min(falling))
    }

    /// How much of the lift is left: full while it is sung, easing to 0 after. What a word animated letter by letter
    /// comes to rest on.
    pub fn fall(&self, at: i64) -> f32 {
        let falling = (1.0 - (at - self.end) as f32 / RISE_MS).clamp(0.0, 1.0);
        self.lift_height() * smooth(falling)
    }

    /// Whether the word is held long enough, and is short enough, to be animated a letter at a time.
    fn can_grow(&self) -> bool {
        let length = len16(&self.text) as i64;
        let apart = |c: char| {
            let block = matches!(c, '一'..='鿿' | '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}' | '가'..='\u{D7AF}');
            let joined = matches!(c, '\u{0590}'..='\u{08FF}');
            c != '-' && !block && !joined
        };
        if length == 0 || length > GROW_MAX_CHARS || !self.text.chars().all(apart) {
            return false;
        }
        let held = self.end - self.start;
        match length {
            1 => held >= 1_100,
            2..=3 => held >= 1_360 + (length - 2) * 140,
            4 => held >= 1_050,
            _ => held >= 900 && held >= length * 200,
        }
    }
}

/// Which side of the panel a line is sung from; a duet reads as two people.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LyricAlignment {
    #[default]
    Start,
    End,
}

/// One synced line. A blank `text` is an instrumental stretch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LyricLine {
    /// When it starts, in milliseconds.
    pub time: i64,
    pub text: String,
    /// Only from the providers that carry word timing.
    pub words: Vec<LyricWord>,
    /// The line's own end where a provider states one.
    pub sung_until: Option<i64>,
    /// The answering vocal sung over the lead, on its own clock. Never nested.
    pub background: Option<Box<LyricLine>>,
    pub alignment: LyricAlignment,
}

impl LyricLine {
    pub fn new(time: i64, text: impl Into<String>) -> Self {
        Self { time, text: text.into(), ..Self::default() }
    }

    /// An answering vocal as it is shown, bare of the brackets that only marked it as one.
    pub fn without_brackets(&self) -> Self {
        let text = self.text.replace(['(', ')'], "").trim().into();
        Self { text, words: self.words.iter().filter_map(LyricWord::without_brackets).collect(), ..self.clone() }
    }

    pub fn is_gap(&self) -> bool {
        self.text.is_empty()
    }

    pub fn is_word_synced(&self) -> bool {
        !self.words.is_empty()
    }

    /// Where each word sits in the text. Walked from where the last one ended, so a repeated word lines up with its
    /// own occurrence.
    pub fn word_spans(&self) -> Vec<Range<usize>> {
        let (mut bytes, mut units) = (0, 0);
        let mut spans = Vec::with_capacity(self.words.len());
        for word in &self.words {
            let length = len16(&word.text);
            if let Some(found) = self.text[bytes..].find(&word.text) {
                units += len16(&self.text[bytes..bytes + found]);
                bytes += found + word.text.len();
            }
            spans.push(units..units + length);
            units += length;
        }
        spans
    }

    /// The timed pieces the highlight crosses at a steady pace: syllables, or the words nobody split.
    pub fn sweep_spans(&self, spans: &[Range<usize>]) -> Vec<Range<usize>> {
        let pieces = self.words.iter().zip(spans).flat_map(|(word, span)| {
            let whole = word.syllables.is_empty().then(|| span.clone());
            whole.into_iter().chain(word.syllables.iter().map(|s| span.start + s.from..span.start + s.to))
        });
        pieces.collect()
    }

    /// Whether any word is off the line.
    pub fn is_lifted(&self, growing: &[GrowingWord], at: i64) -> bool {
        let (Some(first), Some(last)) = (self.words.first(), self.words.last()) else { return false };
        at > first.start && (at < last.end + RISE_MS as i64 || growing.iter().any(|word| word.is_growing(at)))
    }

    /// Whether anything told us when the singing stops, rather than only when it starts.
    pub fn has_known_end(&self) -> bool {
        self.is_word_synced() || self.sung_until.is_some()
    }

    /// When the last word finishes, the answering vocal's included.
    pub fn end(&self) -> i64 {
        let lead = self.words.last().map(|w| w.end).or(self.sung_until).unwrap_or(self.time);
        self.background.as_ref().map_or(lead, |b| b.end().max(lead))
    }

    /// From here until [`Self::animates_until`] something drawn for the line moves; outside it the line looks the same
    /// on every frame.
    pub fn animates_from(&self) -> i64 {
        self.words.first().map_or(self.time, |w| w.start.min(self.time))
    }

    pub fn animates_until(&self, growing: &[GrowingWord]) -> i64 {
        let settled = self.words.last().map_or(self.end(), |w| w.end + RISE_MS as i64);
        growing.iter().map(|g| g.rests_at).fold(self.end().max(settled), i64::max)
    }

    /// How far the singing has got, as a fractional character of the text. The space between two words fills over the
    /// pause between them. `spans` is [`Self::word_spans`].
    pub fn revealed_chars(&self, spans: &[Range<usize>], at: i64) -> f32 {
        let length = len16(&self.text) as f32;
        if self.words.is_empty() {
            return if at >= self.time { length } else { 0.0 };
        }
        for (i, word) in self.words.iter().enumerate() {
            let span = &spans[i];
            if at < word.start {
                return span.start as f32;
            }
            if at < word.end {
                return span.start as f32 + word.chars_sung_at(at);
            }
            if let Some(next) = self.words.get(i + 1).filter(|next| at < next.start) {
                let through = (at - word.end) as f32 / (next.start - word.end).max(1) as f32;
                return span.end as f32 + through * (spans[i + 1].start - span.end) as f32;
            }
        }
        length
    }

    /// The words held long enough to be animated letter by letter. Most lines have none.
    pub fn growing_words(&self) -> Vec<GrowingWord> {
        self.words.iter().enumerate().filter(|(_, w)| w.can_grow()).map(|(i, w)| GrowingWord::new(i, w)).collect()
    }
}

/// Where one letter of a [`GrowingWord`] is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharGrowth {
    /// Swell, about the letter's own centre.
    pub scale: f32,
    /// Lean away from the middle of the word, in ems.
    pub shift: f32,
    /// Lift, in multiples of the ordinary sung word's.
    pub rise: f32,
    pub bloom: f32,
}

/// One word held long enough to be animated a letter at a time: each letter swells up and forward, holds, then settles
/// back, starting a little after the one before it. Later letters of a long word, and all letters of one only just
/// held long enough, move and light less.
#[derive(Clone, Debug)]
pub struct GrowingWord {
    /// Which of the line's words this is.
    pub index: usize,
    pub start: i64,
    pub end: i64,
    /// When the last letter has finished moving and is just sitting lifted.
    pub rests_at: i64,
    peaks: Vec<CharGrowth>,
}

impl GrowingWord {
    fn new(index: usize, word: &LyricWord) -> Self {
        let chars = len16(&word.text);
        let held = (word.end - word.start).max(1) as f32;
        // Cubed, so the difference between a word held for one second and for three is most of the range.
        let earned = ((held - 400.0) / (3_000.0 - 400.0)).clamp(0.0, 1.0).powi(3);
        let decay = decay_rate(chars, held);
        let bloom_pace = (held / 1_500.0).min(1.1);
        let bloom_spread = if chars <= 3 { 0.85 } else if chars >= 6 { 1.1 } else { 1.0 };
        // Short words swell a little more, having fewer letters to do it with.
        let base = if chars <= 3 { 0.05 } else { 0.04 };
        let lift_pace = (held / 2_000.0).clamp(0.3, 1.0);
        let peak = |i: usize| {
            let place = if chars > 1 { i as f32 / (chars - 1) as f32 } else { 0.0 };
            let reach = earned * (1.0 - place * decay);
            let scale = 1.0 + base + reach * 0.08;
            let centre = (i as f32 + 0.5) / chars as f32;
            CharGrowth {
                scale: scale * GROW_SCALE_TRIM,
                bloom: (0.35 + reach * 0.45) * bloom_pace * bloom_spread,
                rise: ((scale - 1.0) / 0.1) * lift_pace,
                shift: (centre - 0.5) * 2.0 * (scale - 1.0) * GROW_SHIFT_EM * GROW_SCALE_TRIM,
            }
        };
        let last = chars.saturating_sub(1) as f32 * GROW_STAGGER + GROW_SPAN;
        Self { index, start: word.start, end: word.end, rests_at: word.start + (held * last) as i64, peaks: (0..chars).map(peak).collect() }
    }

    pub fn is_growing(&self, at: i64) -> bool {
        (self.start..=self.rests_at).contains(&at)
    }

    /// Where letter `index` has got to.
    pub fn sample(&self, index: usize, at: i64) -> CharGrowth {
        let span = (self.end - self.start).max(1) as f32;
        let elapsed = (at - self.start) as f32 - index as f32 * span * GROW_STAGGER;
        let phase = (elapsed / (span * GROW_SPAN)).clamp(0.0, 1.0);
        let peak = self.peaks[index];
        if phase < GROW_IN {
            let t = smooth(phase / GROW_IN);
            CharGrowth { scale: 1.0 + (peak.scale - 1.0) * t, shift: peak.shift * t, rise: peak.rise * t, bloom: peak.bloom * t }
        } else if phase < GROW_HOLD {
            peak
        } else if phase < GROW_OUT {
            let t = smooth((phase - GROW_HOLD) / (GROW_OUT - GROW_HOLD));
            CharGrowth {
                scale: peak.scale + (1.0 - peak.scale) * t,
                shift: peak.shift * (1.0 - t),
                rise: peak.rise + (1.0 - peak.rise) * t,
                bloom: peak.bloom * (1.0 - t),
            }
        } else {
            CharGrowth { scale: 1.0, shift: 0.0, rise: 1.0, bloom: 0.0 }
        }
    }
}

/// How much of the movement is taken back off the later letters of a word.
fn decay_rate(length: usize, held: f32) -> f32 {
    let mut strength = 0.0_f32;
    if length > 5 {
        strength += ((length - 5) as f32 / 5.0).min(1.0) * 0.4;
    }
    if held < 1_200.0 {
        strength += (1.0 - (held - 800.0) / 400.0).max(0.0) * if length > 3 { 0.3 } else { 0.1 };
    }
    strength.min(0.7)
}

fn smooth(fraction: f32) -> f32 {
    fraction * fraction * (3.0 - 2.0 * fraction)
}

pub fn len16(text: &str) -> usize {
    if text.is_ascii() { text.len() } else { text.chars().map(char::len_utf16).sum() }
}

/// How long a word takes to rise, and to settle back down once it is past.
const RISE_MS: f32 = 700.0;
/// The quickest a word ever rises: a 90 ms syllable snapping up reads as a twitch.
const RISE_MIN_MS: f32 = 250.0;
const LIFT_QUICK_MS: f32 = 150.0;
const LIFT_HELD_MS: f32 = 900.0;
const LIFT_FLOOR: f32 = 0.25;
/// Longest word worth running a wave through.
const GROW_MAX_CHARS: i64 = 7;
/// Each letter starts this share of the word's length after the one before it.
const GROW_STAGGER: f32 = 0.09;
/// The whole move runs half again as long as the word is held.
const GROW_SPAN: f32 = 1.5;
const GROW_IN: f32 = 0.25;
const GROW_HOLD: f32 = 0.30;
const GROW_OUT: f32 = 0.75;
const GROW_SCALE_TRIM: f32 = 0.98;
/// Lean, as a share of the font size at full swell.
const GROW_SHIFT_EM: f32 = 25.0 / 34.0;

/// Shorter instrumental breaks aren't worth interrupting the line for.
pub(crate) const MIN_GAP_MS: i64 = 4_000;

/// Marks the instrumental stretches with blank lines, the way an LRC file marks them with a bare timestamp. A break is
/// only drawn where the line before it says when its singing stopped.
pub(crate) fn with_gaps(lines: Vec<LyricLine>) -> Vec<LyricLine> {
    let mut out = Vec::with_capacity(lines.len() + 4);
    // Nothing stands for the intro, so the run-up gets its own break.
    if lines.first().is_some_and(|l| l.time >= MIN_GAP_MS) {
        out.push(LyricLine::default());
    }
    let mut lines = lines.into_iter().peekable();
    while let Some(line) = lines.next() {
        let (known, start, end) = (line.has_known_end(), line.time, line.end());
        out.push(line);
        // A marker sharing its line's stamp would sit on top of the line it belongs to.
        if known && end > start && lines.peek().is_some_and(|next| next.time - end >= MIN_GAP_MS) {
            out.push(LyricLine::new(end, ""));
        }
    }
    out
}

/// Whether a plain line is one of Genius's section markers, `[Chorus]` or `[Verse 2: Artist]`.
pub fn is_section_header(text: &str) -> bool {
    let text = text.trim();
    text.starts_with('[') && text.ends_with(']') && (3..=60).contains(&len16(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_loses_its_brackets_and_keeps_its_syllables_on_their_letters() {
        let word = |start, text: &str, syllables: &[(usize, usize)]| {
            let part = |(i, (from, to)): (usize, &(usize, usize))| LyricSyllable { start: start + i as i64 * 100, end: start + 100 + i as i64 * 100, from: *from, to: *to };
            LyricWord { start, end: start + 200, text: text.into(), syllables: syllables.iter().enumerate().map(part).collect() }
        };
        let line = LyricLine { words: vec![word(0, "(ooh", &[(0, 2), (2, 4)]), word(300, "🌸yeah)", &[(0, 4), (4, 7)]), word(600, "()", &[])], ..LyricLine::new(0, "(ooh 🌸yeah) ()") };
        let bare = line.without_brackets();
        assert_eq!(bare.text, "ooh 🌸yeah");
        assert_eq!(bare.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["ooh", "🌸yeah"]);
        let spans = bare.word_spans();
        assert_eq!(spans, [0..3, 4..10]);
        assert_eq!(bare.sweep_spans(&spans), [0..1, 1..3, 4..8, 8..10]);
        let whole = LyricLine { words: vec![word(0, "ooh", &[])], ..LyricLine::new(0, "ooh") };
        assert_eq!(whole.sweep_spans(&whole.word_spans()), whole.word_spans(), "a word nobody split is one piece");
    }

    #[test]
    fn a_line_is_lifted_until_its_last_word_is_down() {
        let word = LyricWord { start: 1_000, end: 1_200, text: "hey".into(), syllables: vec![] };
        let line = LyricLine { words: vec![word], ..LyricLine::new(1_000, "hey") };
        assert!(!line.is_lifted(&[], 1_000));
        assert!(line.is_lifted(&[], 1_001));
        assert!(!line.is_lifted(&[], 1_200 + RISE_MS as i64));
        assert!(!LyricLine::new(0, "hey").is_lifted(&[], 500), "it has no words that could be");
    }

    #[test]
    fn a_split_word_is_swept_syllable_by_syllable() {
        let parts = [LyricSyllable { start: 0, end: 100, from: 0, to: 1 }, LyricSyllable { start: 200, end: 1_200, from: 1, to: 6 }];
        let word = LyricWord { start: 0, end: 1_200, text: "enough".into(), syllables: LyricSyllable::normalized(&parts, 6) };
        assert_eq!(word.chars_sung_at(50), 0.5);
        assert_eq!(word.chars_sung_at(150), 1.0, "a pause rests on the boundary");
        assert_eq!(word.chars_sung_at(700), 3.5);
        assert_eq!(word.chars_sung_at(1_200), 6.0);
    }

    #[test]
    fn the_space_between_two_words_fills_over_the_pause() {
        let line = LyricLine { time: 0, text: "oh é oh".into(), words: vec![LyricWord::new(0, 100, "oh"), LyricWord::new(200, 300, "é"), LyricWord::new(300, 400, "oh")], ..Default::default() };
        let spans = line.word_spans();
        assert_eq!(spans, [0..2, 3..4, 5..7]);
        assert_eq!(line.revealed_chars(&spans, 150), 2.5);
        assert_eq!(line.revealed_chars(&spans, 250), 3.5);
        assert_eq!(line.revealed_chars(&spans, 900), 7.0);
    }

    #[test]
    fn a_held_word_swells_one_letter_after_another_and_comes_to_rest() {
        let line = LyricLine { time: 0, text: "gold".into(), words: vec![LyricWord::new(0, 2_000, "gold")], ..Default::default() };
        let growing = line.growing_words();
        let word = &growing[0];
        assert!(word.sample(0, 400).scale > word.sample(3, 400).scale);
        assert_eq!(word.sample(3, word.rests_at), CharGrowth { scale: 1.0, shift: 0.0, rise: 1.0, bloom: 0.0 });
        assert_eq!(line.animates_until(&growing), word.rests_at);
        assert!(LyricLine { words: vec![LyricWord::new(0, 700, "gold")], ..line }.growing_words().is_empty());
    }

    #[test]
    fn breaks_are_marked_only_where_the_singing_is_known_to_stop() {
        let sung = |time, until| LyricLine { sung_until: until, ..LyricLine::new(time, "la") };
        let times = |lines| with_gaps(lines).iter().map(|l: &LyricLine| (l.time, l.is_gap())).collect::<Vec<_>>();
        assert_eq!(times(vec![sung(5_000, Some(6_000)), sung(12_000, None), sung(30_000, None)]), [(0, true), (5_000, false), (6_000, true), (12_000, false), (30_000, false)]);
    }
}
