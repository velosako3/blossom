// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/LyricsPlus.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! LyricsPlus, the open backend behind YouLy+: the finest timing of the lot on volunteer mirrors that come and go. All
//! of them are asked at once, and the one that answered goes first the next time.

use std::collections::HashMap;
use std::sync::mpsc;

use serde::Deserialize;
use serde_json::Value;

use crate::finder::{Lookup, Song, url};
use crate::line::{LyricAlignment, LyricLine, with_gaps};
use crate::runs::{TimedRun, alignments, joined, words_from_runs};

const MIRRORS: [&str; 6] = [
    "https://lyricsplus.prjktla.my.id",
    "https://lyricsplus.atomix.one",
    "https://lyricsplus.binimum.org",
    "https://lyricsplus.prjktla.workers.dev",
    "https://lyricsplus-seven.vercel.app",
    "https://lyrics-plus-backend.vercel.app",
];

pub fn lyrics(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    let last = *lookup.memory.mirror.lock().unwrap();
    // The mirror that was up a minute ago, before paying for the race again.
    if let Some(lines) = last.and_then(|mirror| fetch(lookup, mirror, song)) {
        return Some(lines);
    }
    let (send, answers) = mpsc::channel();
    for mirror in MIRRORS.into_iter().filter(|m| Some(*m) != last) {
        let (send, song) = (send.clone(), song.clone());
        lookup.spawn(move |lookup| {
            let _ = send.send(fetch(lookup, mirror, &song).map(|lines| (mirror, lines)));
        });
    }
    drop(send);
    let (mirror, lines) = answers.iter().flatten().next()?;
    *lookup.memory.mirror.lock().unwrap() = Some(mirror);
    Some(lines)
}

fn fetch(lookup: &Lookup, mirror: &str, song: &Song) -> Option<Vec<LyricLine>> {
    let address = url(
        &format!("{mirror}/v2/lyrics/get"),
        &[
            ("title", Some(&song.title)),
            ("artist", Some(&song.artist)),
            ("duration", song.seconds().as_deref()),
            ("album", song.album.as_deref()),
            // Alongside the name: of the catalogues behind it, those without an ISRC index still need one.
            ("isrc", song.isrc.as_deref()),
        ],
    );
    Some(parse(serde_json::from_str(&lookup.get(&address)?).ok()?)).filter(|l| !l.is_empty())
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    lyrics: Vec<Line>,
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct Metadata {
    #[serde(default)]
    agents: HashMap<String, Agent>,
}

#[derive(Deserialize)]
struct Agent {
    #[serde(rename = "type")]
    kind: Option<String>,
    alias: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    time: Option<i64>,
    duration: Option<i64>,
    text: Option<String>,
    #[serde(default)]
    syllabus: Vec<Syllable>,
    /// An object naming the singer, or in the older shape a list of tags, one of which may be the side.
    #[serde(default)]
    element: Value,
}

#[derive(Deserialize)]
struct Syllable {
    time: Option<i64>,
    duration: Option<i64>,
    text: Option<String>,
}

fn parse(response: Response) -> Vec<LyricLine> {
    let run = |s: Syllable| {
        let start = s.time?;
        Some(TimedRun { start, end: start + s.duration.unwrap_or(0), raw: s.text? })
    };
    let read = |line: Line| {
        let start = line.time?;
        // The spacing is the word boundary: "e" then "nough " are one word.
        let words = words_from_runs(&line.syllabus.into_iter().filter_map(run).collect::<Vec<_>>(), true);
        let sung = match words.first() {
            Some(first) => LyricLine { text: joined(&words), time: first.start.min(start), words, ..LyricLine::default() },
            None => {
                let text = line.text.as_deref().map(str::trim).filter(|t| !t.is_empty())?;
                LyricLine { sung_until: line.duration.filter(|d| *d > 0).map(|d| start + d), ..LyricLine::new(start, text) }
            }
        };
        Some((sung, line.element))
    };
    let mut sung: Vec<_> = response.lyrics.into_iter().filter_map(read).collect();
    sung.sort_by_key(|(line, _)| line.time);
    let agents = response.metadata.map(|m| m.agents).unwrap_or_default();
    let types = agents.into_iter().filter_map(|(id, agent)| Some((agent.alias.unwrap_or(id), agent.kind?))).collect();
    let singers: Vec<_> = sung.iter().map(|(_, e)| e.get("singer").and_then(Value::as_str).map(str::to_owned)).collect();
    let sides = alignments(&singers, &types);
    let place = |((mut line, element), side): ((LyricLine, Value), LyricAlignment)| {
        let opposite = element.as_array().is_some_and(|tags| tags.iter().any(|t| t == "opposite" || t == "right"));
        line.alignment = if opposite { LyricAlignment::End } else { side };
        line
    };
    with_gaps(sung.into_iter().zip(sides).map(place).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllables_voices_and_whole_lines() {
        let json = r#"{"type":"Word","metadata":{"agents":{"x":{"type":"person","alias":"v1"},"y":{"type":"person","alias":"v2"}}},"lyrics":[
            {"time":1000,"duration":900,"text":"e","syllabus":[{"time":1000,"duration":100,"text":"e"},{"time":1100,"duration":300,"text":"nough "},{"time":1500,"duration":400,"text":"now"}],"element":{"singer":"v1"}},
            {"time":3000,"duration":500,"text":" Whole ","element":{"singer":"v2"}},
            {"time":9000,"text":"Old","element":["opposite"]}]}"#;
        let lines = parse(serde_json::from_str(json).unwrap());
        assert_eq!(lines.iter().map(|l| (l.time, l.text.as_str())).collect::<Vec<_>>(), [(1_000, "enough now"), (3_000, "Whole"), (3_500, ""), (9_000, "Old")]);
        assert_eq!(lines[0].words[0].syllables.len(), 2);
        assert_eq!([0, 1, 3].map(|i| lines[i].alignment), [LyricAlignment::Start, LyricAlignment::End, LyricAlignment::End]);
    }
}
