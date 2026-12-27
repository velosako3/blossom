// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lyrics: where they are found, how they are read, and what every word does at a moment of the song.

mod finder;
pub mod line;
mod local;
mod lrc;
mod markup;
mod providers;
mod query;
mod runs;
mod stored;
mod ttml;
mod uncensor;

pub use finder::Finder;
pub use line::{CharGrowth, GrowingWord, LyricAlignment, LyricLine, LyricSyllable, LyricWord, is_section_header, len16};
pub use local::parse as parse_local;

use blossom_sources::{SourceKind, Track, TrackId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    Words,
    Lines,
    /// Words to be scrolled by hand; every line's time is 0.
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lyrics {
    pub timing: Timing,
    /// Where they came from, as shown.
    pub provider: String,
    pub lines: Vec<LyricLine>,
}

impl Lyrics {
    pub fn plain(text: &str, provider: &str) -> Self {
        Self { timing: Timing::None, provider: provider.to_owned(), lines: text.lines().map(|l| LyricLine::new(0, l.trim())).collect() }
    }

    /// `None` when there is no text at all.
    pub(crate) fn of(mut lines: Vec<LyricLine>, provider: &str) -> Option<Self> {
        if lines.iter().all(|l| l.text.trim().is_empty()) {
            return None;
        }
        let words = lines.iter().any(LyricLine::is_word_synced);
        if words || lines.iter().any(|l| l.time > 0) {
            lines.sort_by_key(|l| l.time);
            return Some(Self { timing: if words { Timing::Words } else { Timing::Lines }, provider: provider.to_owned(), lines });
        }
        // Genius's [Verse 1] and [Chorus] are page structure, not words anyone sings.
        let mut text: Vec<&str> = Vec::new();
        for line in lines.iter().filter(|l| !line::is_section_header(&l.text)) {
            if !line.text.is_empty() || text.last().is_some_and(|l| !l.is_empty()) {
                text.push(&line.text);
            }
        }
        let text = text.join("\n");
        Some(Self::plain(text.trim(), provider)).filter(|l| !l.text().is_empty())
    }

    pub fn is_synced(&self) -> bool {
        self.timing != Timing::None
    }

    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    /// Roughly what they take in memory.
    pub fn bytes(&self) -> usize {
        fn of(line: &LyricLine) -> usize {
            let words = line.words.iter().map(|w| size_of::<LyricWord>() + w.text.len() + size_of_val(&w.syllables[..])).sum::<usize>();
            size_of::<LyricLine>() + line.text.len() + words + line.background.as_deref().map_or(0, of)
        }
        self.lines.iter().map(of).sum()
    }
}

/// Lyrics found earlier. `None` inside means "none found"; the number is when, in Unix milliseconds.
pub trait Cache {
    fn get(&self, id: &TrackId) -> Option<(Option<Lyrics>, i64)>;
    fn put(&self, id: &TrackId, lyrics: Option<&Lyrics>, at: i64);
}

/// The way to every provider failed: that says nothing about whether the song has lyrics.
#[derive(Debug, PartialEq, Eq)]
pub struct Unreachable;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// `LyricsResolver.kt`: `local` (sidecar files and tags, for local songs), then the cache, then `online`.
///
/// Timed lyrics are kept for good. Plain ones are asked for again after a day, keeping the plain copy if nothing
/// better is found, and so is "none found". A lookup that failed is not kept at all.
pub fn resolve(
    track: &Track,
    local: impl FnOnce() -> Option<Lyrics>,
    cache: &dyn Cache,
    online: impl Fn(&query::Query) -> Result<Option<Lyrics>, Unreachable>,
    now: i64,
) -> Option<Lyrics> {
    if track.id.kind() == SourceKind::Local
        && let Some(found) = local()
    {
        cache.put(&track.id, Some(&found), now);
        return Some(found.uncensored());
    }
    let kept = match cache.get(&track.id) {
        Some((Some(lyrics), at)) if lyrics.is_synced() || now - at < DAY_MS => return Some(lyrics.uncensored()),
        Some((None, at)) if now - at < DAY_MS => return None,
        Some((kept, _)) => kept,
        None => None,
    };
    let mut found = None;
    for query in query::queries(track) {
        match online(&query) {
            Ok(None) => {}
            Ok(lyrics) => {
                found = lyrics;
                break;
            }
            Err(Unreachable) => return kept.map(Lyrics::uncensored),
        }
    }
    let keep = found.or(kept);
    cache.put(&track.id, keep.as_ref(), now);
    keep.map(Lyrics::uncensored)
}

pub use query::Query;
pub use stored::{read as read_stored, write as write_stored};

/// `LyricsResolverTest.kt`.
#[cfg(test)]
mod tests {
    use super::*;
    use blossom_sources::ArtistRef;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    const HOUR: i64 = 60 * 60 * 1000;

    #[derive(Default)]
    struct Memory(RefCell<HashMap<TrackId, (Option<Lyrics>, i64)>>);

    impl Cache for Memory {
        fn get(&self, id: &TrackId) -> Option<(Option<Lyrics>, i64)> {
            self.0.borrow().get(id).cloned()
        }

        fn put(&self, id: &TrackId, lyrics: Option<&Lyrics>, at: i64) {
            self.0.borrow_mut().insert(id.clone(), (lyrics.cloned(), at));
        }
    }

    fn track(kind: SourceKind) -> Track {
        Track { id: TrackId::new(kind, "v1"), title: "Runaway".into(), artists: vec![ArtistRef::named("Kanye West")], album: None, duration_ms: 547_000, artwork_url: None, explicit: false }
    }

    fn plain() -> Lyrics {
        Lyrics::plain("words", "Genius")
    }

    fn timed() -> Lyrics {
        Lyrics::of(vec![LyricLine { words: vec![LyricWord::new(0, 1_000, "w")], ..LyricLine::new(0, "w") }], "lrc.red").unwrap()
    }

    /// Resolves at each time in turn, the provider giving each answer in turn; the results and how often it was asked.
    fn at(times: &[i64], answers: &[Result<Option<Lyrics>, Unreachable>], cache: &Memory) -> (Vec<Option<Lyrics>>, usize) {
        let asked = Cell::new(0);
        let online = |_: &Query| {
            let i = asked.replace(asked.get() + 1);
            match &answers[i.min(answers.len() - 1)] {
                Ok(lyrics) => Ok(lyrics.clone()),
                Err(Unreachable) => Err(Unreachable),
            }
        };
        let results = times.iter().map(|t| resolve(&track(SourceKind::YoutubeMusic), || None, cache, online, *t)).collect();
        (results, asked.get())
    }

    #[test]
    fn timed_lyrics_are_kept_for_good() {
        assert_eq!(at(&[0, 30 * 24 * HOUR], &[Ok(Some(timed()))], &Memory::default()), (vec![Some(timed()); 2], 1));
    }

    #[test]
    fn plain_ones_are_asked_for_again_after_a_day() {
        let (found, asked) = at(&[0, 12 * HOUR, 25 * HOUR], &[Ok(Some(plain())), Ok(Some(timed()))], &Memory::default());
        assert_eq!((found, asked), (vec![Some(plain()), Some(plain()), Some(timed())], 2));
        let (found, _) = at(&[0, 48 * HOUR], &[Ok(Some(plain())), Err(Unreachable)], &Memory::default());
        assert_eq!(found[1], Some(plain()));
    }

    #[test]
    fn none_found_is_kept_for_a_day_and_a_failure_not_at_all() {
        assert_eq!(at(&[0, 23 * HOUR, 25 * HOUR], &[Ok(None)], &Memory::default()).1, 2);
        let cache = Memory::default();
        assert_eq!(at(&[0], &[Err(Unreachable)], &cache).0, [None]);
        assert!(cache.0.borrow().is_empty());
    }

    #[test]
    fn a_local_file_comes_first_even_after_a_miss() {
        let cache = Memory::default();
        cache.put(&track(SourceKind::Local).id, None, 0);
        let never = |_: &Query| panic!("asked online");
        assert_eq!(resolve(&track(SourceKind::Local), || Some(plain()), &cache, never, 0), Some(plain()));
        assert_eq!(resolve(&track(SourceKind::Local), || None, &Memory::default(), |_| Ok(Some(timed())), 0), Some(timed()));
    }

    #[test]
    fn section_labels_are_not_lyrics() {
        let lines = ["[Verse 1]", "Hello", "", "[Chorus]", "World"].map(|l| LyricLine::new(0, l)).to_vec();
        assert_eq!(Lyrics::of(lines, "Genius").unwrap().text(), "Hello\n\nWorld");
        assert_eq!(Lyrics::of(vec![LyricLine::new(0, "[Intro]")], "Genius"), None);
    }
}
