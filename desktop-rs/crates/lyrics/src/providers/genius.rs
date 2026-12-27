// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/lyrics/Genius.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! Genius: no timing, but an immense catalogue. Its open search names a page, and the page has the words.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::finder::{Lookup, Song, url};
use crate::line::LyricLine;
use crate::lrc::{lines_of, regex};
use crate::markup::{self, Element, Node};
use crate::query::one_spaced;

pub fn lyrics(lookup: &Lookup, song: &Song) -> Option<Vec<LyricLine>> {
    regex!(KANYE, r"(?i)\bkanye west\b");
    let as_ye = KANYE.replace_all(&song.artist, "Ye");
    page(lookup, &song.title, &song.artist).or_else(|| (as_ye != song.artist).then(|| page(lookup, &song.title, &as_ye))?)
}

fn page(lookup: &Lookup, title: &str, artist: &str) -> Option<Vec<LyricLine>> {
    let address = attempts(title, artist).into_iter().find_map(|(query, title, artist)| {
        let answer = get(lookup, &url("https://genius.com/api/search/multi", &[("q", Some(&query))]))?;
        best(&serde_json::from_str(&answer).ok()?, &title, &artist)
    })?;
    parse_page(&get(lookup, Some(address.as_str()).filter(|a| a.starts_with("https://genius.com/"))?)?)
}

/// What to search for, and the title and artist an answer must then have. A title may be "Artist - Title".
fn attempts(title: &str, artist: &str) -> Vec<(String, String, String)> {
    regex!(SEPARATOR, r"\s*[-–—:]\s*");
    regex!(BRACKETED, r"\s*[\(\[].*?[\)\]]");
    let (title, artist) = (clean(title), clean(artist));
    let (mut song, mut by) = (title.clone(), artist.clone());
    if let Some((left, right)) = SEPARATOR.find(&title).map(|m| (title[..m.start()].trim(), title[m.end()..].trim())) {
        let is_artist = |part: &str| part.to_lowercase() == artist.to_lowercase();
        if is_artist(left) {
            song = right.to_owned();
        } else if is_artist(right) {
            song = left.to_owned();
        } else {
            if !left.is_empty() && !right.is_empty() {
                song = right.to_owned();
            }
            if artist.is_empty() {
                by = left.to_owned();
            }
        }
    }
    let bare = one_spaced(&BRACKETED.replace_all(&song, " ").replace(|c: char| !c.is_alphanumeric() && !c.is_whitespace(), " "));
    let mut all = Vec::new();
    if !by.is_empty() && !song.is_empty() {
        all.push((format!("{by} {song}"), song.clone(), by.clone()));
    }
    if !by.is_empty() && !bare.is_empty() && bare != song {
        all.push((format!("{by} {bare}"), bare.clone(), by.clone()));
    }
    if title != song {
        all.push((format!("{artist} {title}").trim().to_owned(), title.clone(), artist));
        all.push((title, song.clone(), by.clone()));
    }
    let alone = if bare.is_empty() { song } else { bare };
    if !alone.is_empty() {
        all.push((alone.clone(), alone, by));
    }
    let mut distinct: Vec<(String, String, String)> = Vec::new();
    for attempt in all {
        if !distinct.iter().any(|(query, ..)| *query == attempt.0) {
            distinct.push(attempt);
        }
    }
    distinct
}

fn clean(text: &str) -> String {
    regex!(
        NOISE,
        r"(?i)\s*[(\[]\s*(?:from|feat\.?|ft\.?|featuring|with|prod\.?|produced by|official|lyrical|video|audio|remix|music video|visualizer|mv|hd|4k|hq|full song)[^)\]]*[)\]]|\s*\b(?:official\s+(?:music\s+)?(?:video|audio)|lyrical(?:\s+video)?|full\s+song|4k\s+video|hd\s+video|music\s+video)\b"
    );
    regex!(PRODUCER, r"(?i)\b(?:prod(?:uced)?\.?(?:\s+by)?)\s+.*$");
    const DECORATION: [char; 15] = ['♪', '♫', '★', '☆', '【', '】', '《', '》', '「', '」', '~', '_', '\u{FE0F}', '♬', '✦'];
    let bare = NOISE.replace_all(&text.replace(DECORATION, " "), " ").into_owned();
    let bare = PRODUCER.replace_all(&bare, " ");
    let bare = one_spaced(bare.split(" | ").next().unwrap_or_default());
    if bare.is_empty() { text.trim().to_owned() } else { bare }
}

/// The page of the song with both this title and this artist: another song by the same artist, or the same title by
/// someone else, is the wrong lyrics.
fn best(answer: &Value, title: &str, artist: &str) -> Option<String> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Song {
        title: String,
        artist_names: String,
        path: String,
        url: Option<String>,
    }
    // Genius files Kanye West as "Ye".
    let named = |artist: &str| artist.to_lowercase().replace("kanye west", "ye");
    let (title, artist) = (title.to_lowercase(), named(artist));
    let alike = |a: &str, b: &str| a.contains(b) || b.contains(a);
    let score = |song: &Song| {
        let (name, by, path) = (song.title.to_lowercase(), named(&song.artist_names), song.path.to_lowercase());
        let by_them = !artist.trim().is_empty() && alike(&by, &artist);
        if title.trim().is_empty() || !alike(&name, &title) || (!artist.trim().is_empty() && !by_them) || (is_ai_page(&name, &path) && !is_ai_page(&title, "")) {
            return 0;
        }
        let mut score = if name == title { 50 } else { 25 };
        if by_them {
            score += if by == artist { 40 } else { 20 };
        }
        if path.contains("translation") && !title.contains("translation") {
            score -= 30;
        }
        if path.contains("türkçe") || path.contains("polskie-tlumaczenie") {
            score -= 40;
        }
        if path.contains("tracklist") || path.contains("album-art") {
            score -= 50;
        }
        score
    };
    let section = answer.pointer("/response/sections")?.as_array()?.iter().find(|s| s.get("type").is_some_and(|t| t == "song"))?;
    let hits = section.get("hits")?.as_array()?.iter().filter_map(|hit| serde_json::from_value::<Song>(hit.get("result")?.clone()).ok());
    let mut found: Option<(i32, Option<String>)> = None;
    for song in hits {
        let score = score(&song);
        if score > found.as_ref().map_or(0, |f| f.0) {
            found = Some((score, song.url));
        }
    }
    found?.1
}

/// A page for an AI-made song, with someone else's words, by its title's tag or its address.
fn is_ai_page(title: &str, path: &str) -> bool {
    regex!(TAG, r"(?i)[(\[]\s*ai\s*[)\]]");
    TAG.is_match(title) || path.to_lowercase().ends_with("-ai-lyrics")
}

fn get(lookup: &Lookup, address: &str) -> Option<String> {
    // Under its own name: Cloudflare challenges a browser's when the connection doesn't look like that browser.
    let headers = [("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,application/json,*/*;q=0.8"), ("Accept-Language", "en-US,en;q=0.9")];
    lookup.request(address, &headers, Duration::from_secs(8))
}

fn parse_page(html: &str) -> Option<Vec<LyricLine>> {
    let has_class = |e: &Element, name: &str| e.exactly("class").split_whitespace().any(|c| c == name);
    let document = markup::parse(html, true);
    let mut containers = document.find_all(&|e| e.name == "div" && e.exactly("data-lyrics-container") == "true");
    if containers.is_empty() {
        containers = document.find_all(&|e| e.name == "div" && has_class(e, "lyrics"));
    }
    /// The text as laid out, without the headers, buttons and adverts between the words.
    fn write(element: &Element, out: &mut String) {
        for child in &element.children {
            match child {
                Node::Text(text) => out.push_str(text),
                Node::Element(child) => {
                    const FURNITURE: [&str; 3] = ["LyricsHeader__Container", "SongBioPreview__Container", "InreadAd__Container"];
                    let class = child.exactly("class");
                    let furniture = class.split_whitespace().any(|c| FURNITURE.iter().any(|f| c.starts_with(f)));
                    if furniture || child.exactly("data-exclude-from-selection") == "true" || matches!(child.name.as_str(), "button" | "script" | "style") {
                        continue;
                    }
                    if matches!(child.name.as_str(), "br" | "p") {
                        out.push('\n');
                    }
                    write(child, out);
                }
            }
        }
    }
    let mut text = String::new();
    for container in containers {
        write(container, &mut text);
        text.push('\n');
    }
    Some(to_lines(&text)).filter(|l| !l.is_empty())
}

/// Lines and the gaps between stanzas, without what the site puts among the words.
fn to_lines(raw: &str) -> Vec<LyricLine> {
    regex!(ALSO_LIKE, r"(?i)\d*You might also like");
    regex!(EMBED, r"(?i)\d*Embed\s*$");
    let text = raw.replace(['\u{A0}', '\u{200B}', '\u{FEFF}'], " ");
    let text = ALSO_LIKE.replace_all(&text, "");
    let mut lines: Vec<LyricLine> = Vec::new();
    for line in lines_of(&text) {
        let line = EMBED.replace(line.trim(), "").trim().to_owned();
        if !line.is_empty() || lines.last().is_some_and(|l| !l.is_gap()) {
            lines.push(LyricLine::new(0, line));
        }
    }
    if lines.last().is_some_and(LyricLine::is_gap) {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ai_pages_are_not_the_song() {
        assert!(is_ai_page("gas chambers [ai]", "/Ye-gas-chambers-ai-lyrics"));
        assert!(is_ai_page("Gas Chambers", "/Ye-gas-chambers-ai-lyrics"));
        assert!(!is_ai_page("nitrous", "/Ye-nitrous-lyrics"));
        assert!(!is_ai_page("Chained", "/Ye-chained-lyrics"));
    }

    #[test]
    fn title_and_artist_must_both_match() {
        let song = |title: &str, artist: &str, path: &str| json!({"result": {"title": title, "artist_names": artist, "path": path, "url": format!("https://genius.com{path}")}});
        let answer = |hits: Vec<Value>| json!({"response": {"sections": [{"type": "top_hit", "hits": []}, {"type": "song", "hits": hits}]}});
        let hits = vec![song("Nitrous", "Joji", "/a"), song("NITROUS (Demo)", "Ye", "/b"), song("NITROUS", "Ye", "/c"), song("NITROUS [AI]", "Ye", "/Ye-nitrous-ai-lyrics")];
        assert_eq!(best(&answer(hits), "Nitrous", "Kanye West").as_deref(), Some("https://genius.com/c"));
        assert_eq!(best(&answer(vec![song("Nitrous", "Joji", "/a")]), "Nitrous", "Ye"), None);
    }

    #[test]
    fn a_page_gives_lines_and_gaps() {
        let html = r#"<html><script>var a = "<div data-lyrics-container='true'>";</script><div data-lyrics-container="true" class="Lyrics__Container-sc"><div data-exclude-from-selection="true" class="LyricsHeader__Container-sc">12 Contributors</div>[Verse 1]<br/>Hello &amp; <a href="/x"><span>welcome</span></a><br><br>Again</div><div data-lyrics-container="true">World3Embed</div></html>"#;
        let text: Vec<String> = parse_page(html).unwrap().into_iter().map(|l| l.text).collect();
        assert_eq!(text, ["[Verse 1]", "Hello & welcome", "", "Again", "World"]);
        assert_eq!(parse_page("<p>nothing</p>"), None);
    }

    #[test]
    fn searches_for_a_title_that_names_its_artist() {
        let queries = |title: &str, artist: &str| attempts(title, artist).into_iter().map(|a| a.0).collect::<Vec<_>>();
        assert_eq!(queries("Runaway (feat. Pusha T)", "Kanye West"), ["Kanye West Runaway", "Runaway"]);
        assert_eq!(queries("Ye - Nitrous", "Ye"), ["Ye Nitrous", "Ye Ye - Nitrous", "Ye - Nitrous", "Nitrous"]);
    }
}
