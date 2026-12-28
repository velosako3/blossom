// SPDX-License-Identifier: AGPL-3.0-or-later
//! `TrackerParser.kt`: reads a tab of a tracker as ArtistGrid's API and yetracker.cc serve it, songs under `eras` or in one
//! flat list.

use std::sync::LazyLock;

use regex_lite::Regex;
use serde_json::Value;

use super::{Era, TrackerSong};
use crate::json::{list, written};
use crate::text::is_symbol;

/// What the songs of a tab have in common. `edits` is for a tab of remixes: all of them are fan edits.
#[derive(Clone, Copy)]
pub struct Tab<'a> {
    pub artist: &'a str,
    pub source: &'a str,
    pub edits: bool,
}

fn field(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(written)
}

pub fn is_ye(artist: &str) -> bool {
    static YE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(kanye|ye\b)").unwrap());
    YE.is_match(artist.trim())
}

pub fn parse(root: &Value, tab: Tab) -> Vec<Era> {
    let unknown = || "Unknown".to_owned();
    let eras = list(root, "eras");
    if !eras.is_empty() {
        let read = |era: &Value| {
            let name = field(era, "name").map_or_else(unknown, |name| name.trim().to_owned());
            let artwork_url = field(era, "cover_art");
            let songs = list(era, "tracks").iter().filter_map(|song| read_song(song, &name, artwork_url.as_deref(), tab)).collect();
            Era { songs, description: field(era, "description"), artwork_url, name }
        };
        return eras.iter().filter(|era| era.is_object()).map(read).collect();
    }
    let mut found: Vec<Era> = Vec::new();
    for song in list(root, "tracks").iter().filter(|song| song.is_object()) {
        let name = field(song, "era").map_or_else(unknown, |name| name.trim().to_owned());
        let at = found.iter().position(|era| era.name == name).unwrap_or_else(|| {
            found.push(Era { name: name.clone(), ..Era::default() });
            found.len() - 1
        });
        found[at].songs.extend(read_song(song, &name, None, tab));
    }
    found
}

fn read_song(song: &Value, era: &str, artwork: Option<&str>, tab: Tab) -> Option<TrackerSong> {
    static EDIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\byedit|\bfan[\s-]?(?:made|edit|mix|bounce)|\bfanmade\b").unwrap());
    static MARKED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:yedit|fan\s*edit)\b").unwrap());
    let name = song.get("name").filter(|_| song.is_object());
    let of_name = |key| name.filter(|name| name.is_object()).and_then(|name| field(name, key));
    let raw = if name.is_some_and(Value::is_object) { of_name("raw") } else { name.and_then(written) }.unwrap_or_default();
    let credits = name.map_or(&[][..], |name| list(name, "credits")).iter().filter_map(written).collect::<Vec<_>>().join(" ");
    let mut title = clean_title(&of_name("title").unwrap_or_else(|| raw.clone()));
    // Rows like "[Unknown Reused Songs]" only group others.
    if title.is_empty() || title.starts_with('[') {
        return None;
    }
    let notes = field(song, "notes");
    let edit = tab.edits || EDIT.is_match(&raw) || notes.as_deref().is_some_and(|notes| EDIT.is_match(notes));
    if edit && !MARKED.is_match(&title) {
        title.push_str(if is_ye(tab.artist) { " [Yedit]" } else { " [Fan Edit]" });
    }
    let mut links: Vec<String> = Vec::new();
    let all = list(song, "links").iter().filter_map(|link| if link.is_object() { field(link, "url") } else { written(link) });
    for link in all.chain(field(song, "url").filter(|url| url.starts_with("http"))) {
        if !links.contains(&link) {
            links.push(link);
        }
    }
    Some(TrackerSong {
        title,
        artist: tab.artist.into(),
        era: era.into(),
        era_artwork_url: artwork.map(str::to_owned),
        credits: Some(credits).filter(|credits| !credits.trim().is_empty()),
        notes,
        duration_ms: length(&field(song, "track_length").unwrap_or_default()),
        kind: field(song, "available_length").map(|kind| kind.trim().to_owned()).unwrap_or_default(),
        quality: field(song, "quality").map(|quality| quality.trim().to_owned()),
        links,
        leak_date: field(song, "leak_date"),
        edit,
        source: tab.source.into(),
    })
}

/// "3:45" or "1:02:03" in milliseconds; 0 for anything else.
pub fn length(text: &str) -> i64 {
    let parts: Option<Vec<i64>> = text.trim().split(':').map(|part| part.trim().parse().ok().filter(|n| (0..1_000_000).contains(n))).collect();
    match parts.as_deref() {
        Some([m, s]) => (m * 60 + s) * 1000,
        Some([h, m, s]) => (h * 3600 + m * 60 + s) * 1000,
        _ => 0,
    }
}

/// The first line without the trackers' emoji (✨ ⭐ 🤖 🏆 …). Versions like `[V2]` stay.
pub fn clean_title(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let plain: String = line.chars().filter(|&c| !is_symbol(c) && c != '\u{200d}' && c != '\u{fe0f}').collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn sample(artist: &str) -> Vec<Era> {
        let root = serde_json::json!({ "name": "Ye Tracker", "eras": [{ "name": "DONDA [V1]", "cover_art": "https://img/donda.jpg", "tracks": [
            { "name": { "raw": "✨ Nitrous [V2]\n(prod. Kanye West)", "title": "✨ Nitrous [V2]", "credits": ["(prod. Kanye West)"] },
              "track_length": "3:21", "available_length": "OG File", "quality": "CD Quality",
              "links": [{ "url": "https://pillowcase.su/f/1c9a56f5a295f8080d01b6d2ce14a697" }] },
            { "name": { "raw": "Up From The Ashes", "title": "Up From The Ashes" }, "available_length": "Snippet",
              "links": [{ "url": "https://youtu.be/ze-Bcx39V14?t=276" }] },
            { "name": { "raw": "Wolves [V3]", "title": "Wolves [V3]" }, "notes": "A fanmade completed mix.", "available_length": "Full",
              "links": [{ "url": "https://imgur.gg/f/PIN1e9g" }] },
            { "name": { "raw": "Rumoured Song", "title": "Rumoured Song" }, "available_length": "Rumored", "links": [{ "url": "https://x.com/a/status/1" }] },
            { "name": { "raw": "[Unknown Reused Songs]", "title": "[Unknown Reused Songs]" } },
        ] }] });
        parse(&root, Tab { artist, source: "ArtistGrid", edits: false })
    }

    #[test]
    fn eras_songs_and_links() {
        let eras = sample("Kanye West");
        let songs = &eras[0].songs;
        assert_eq!(songs.iter().map(|song| song.title.as_str()).collect::<Vec<_>>(), ["Nitrous [V2]", "Up From The Ashes", "Wolves [V3] [Yedit]", "Rumoured Song"]);
        let nitrous = &songs[0];
        assert_eq!((nitrous.era.as_str(), nitrous.duration_ms, nitrous.credits.as_deref()), ("DONDA [V1]", 201_000, Some("(prod. Kanye West)")));
        assert_eq!(nitrous.track_id().unwrap().as_str(), "tk:https://pillows.su/f/1c9a56f5a295f8080d01b6d2ce14a697");
        assert!(nitrous.is_full() && !songs[1].is_full() && songs[2].edit);
        assert_eq!(songs[3].track_id(), None, "a tweet doesn't play");
        assert_eq!(sample("Playboi Carti")[0].songs[2].title, "Wolves [V3] [Fan Edit]");
    }

    #[test]
    fn a_flat_list_is_put_into_eras() {
        let root = serde_json::json!({ "tracks": [{ "era": "A", "name": "One" }, { "era": "B", "name": "Two", "url": "https://x/y.mp3" }, { "era": "A", "name": "Three" }, { "name": "Four" }] });
        let eras = parse(&root, Tab { artist: "X", source: "s", edits: true });
        let names = |era: &Era| era.songs.iter().map(|song| song.title.clone()).collect::<Vec<_>>().join(",");
        assert_eq!(eras.iter().map(|era| (era.name.as_str(), names(era))).collect::<Vec<_>>(), [("A", "One [Fan Edit],Three [Fan Edit]".into()), ("B", "Two [Fan Edit]".into()), ("Unknown", "Four [Fan Edit]".into())]);
        assert_eq!(eras[1].songs[0].links, ["https://x/y.mp3"]);
    }

    #[test]
    fn lengths() {
        assert_eq!(["3:45", "1:02:03", "N/A", "", "99999999999999999999:1"].map(length), [225_000, 3_723_000, 0, 0, 0]);
    }
}
