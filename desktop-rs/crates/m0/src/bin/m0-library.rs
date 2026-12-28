// SPDX-License-Identifier: AGPL-3.0-or-later
//! `m0-library DIR PORT`: an app folder for `scripts/measure-app`. A playlist of 1,000 songs, each with a cover of its
//! own from the `m0-server` at that port, and the first ones with lyrics timed word by word.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use blossom_library::{Library, LyricsCache, NewEntry};
use blossom_lyrics::{LyricLine, LyricWord, Lyrics, Timing, write_stored};
use blossom_sources::model::{ArtistRef, SourceKind, Track, TrackId};

const SONGS: usize = 1_000;
/// More than half an hour of songs of 30 seconds.
const WITH_LYRICS: usize = 100;
const SONG_MS: i64 = 30_008;
const WORDS: [&str; 24] = [
    "every", "colour", "drifts", "slowly", "over", "quiet", "water", "while", "evening", "settles", "around", "silver", "windows", "nobody", "remembers",
    "closing", "softly", "burning", "petals", "gather", "underneath", "a", "blossom", "tree",
];
const PER_LINE: usize = 6;
const WORD_MS: i64 = 400;

/// A line every 2.7 seconds, each word lit up while it is sung.
fn lyrics(song: usize) -> Lyrics {
    let line_ms = (PER_LINE as i64) * WORD_MS + 300;
    let lines = (0..SONG_MS / line_ms).map(|line| {
        let start = line * line_ms;
        let words: Vec<_> = (0..PER_LINE)
            .map(|at| {
                let from = start + at as i64 * WORD_MS;
                LyricWord::new(from, from + WORD_MS, WORDS[(song * 7 + line as usize * PER_LINE + at * 5) % WORDS.len()])
            })
            .collect();
        let text = words.iter().map(|word| &*word.text).collect::<Vec<_>>().join(" ");
        LyricLine { words, sung_until: Some(start + line_ms - 300), ..LyricLine::new(start, text) }
    });
    Lyrics { timing: Timing::Words, provider: "test".into(), lines: lines.collect() }
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, port] = args.as_slice() else { return Err("usage: m0-library DIR PORT".into()) };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("preferences.properties"),
        "ui.onboarded=true\nui.theme=DARK\nui.glass=FULL\nui.reduceMotion=false\nplayer.autoplay=false\ndevice.id=measure\n",
    )?;
    let database = dir.join("blossom.db");
    let songs: Vec<Track> = (0..SONGS)
        .map(|n| Track {
            id: TrackId::new(SourceKind::YoutubeMusic, &format!("measured{n:03}")),
            title: format!("Song {}", n + 1),
            artists: vec![ArtistRef { name: format!("Artist {}", n % 40 + 1), id: None }],
            album: None,
            duration_ms: SONG_MS,
            artwork_url: Some(format!("http://127.0.0.1:{port}/cover/{n}")),
            explicit: false,
        })
        .collect();
    let mut library = Library::open(&database, "measure")?;
    let playlist = library.create_playlist("A thousand covers", None, None)?;
    library.add_entries(&playlist, songs.iter().cloned().map(NewEntry::from).collect(), None)?;
    let cache = LyricsCache::open(&database, concat!("rs-", env!("CARGO_PKG_VERSION")))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    for (n, song) in songs.iter().take(WITH_LYRICS).enumerate() {
        cache.put(&song.id, Some(&write_stored(&lyrics(n))), now)?;
    }
    println!("{SONGS} songs in {}", database.display());
    Ok(())
}
