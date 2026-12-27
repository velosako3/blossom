// SPDX-License-Identifier: AGPL-3.0-or-later
//! `OnlineProviders.kt` and `ArtistAliases.kt`: what the lyrics sites would call a song. Uploads carry the artist in the
//! title, labels the sites never use, and an uploader's name where the artist should be.

use blossom_sources::{SourceKind, Track};
use regex_lite::Regex;
use std::sync::LazyLock;

use crate::lrc::regex;

/// What the providers are asked. `video` lets YouTube's own sources match the exact upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: i64,
    pub video: Option<String>,
}

/// At most this many more asks for a song nobody knew at first.
const MAX_RETRIES: usize = 3;

/// The queries for a track, one after the other until one is answered.
pub fn queries(track: &Track) -> Vec<Query> {
    let kind = track.id.kind();
    let uploaded = matches!(kind, SourceKind::Untitled | SourceKind::Soundcloud | SourceKind::Youtube);
    let tracker = kind == SourceKind::Tracker;
    let asked = Query {
        title: track.title.clone(),
        artists: track.artists.iter().map(|a| a.name.clone()).collect(),
        // A tracker's "album" is an era ("DONDA [V1]"), not something the sites file songs under.
        album: track.album.as_ref().filter(|_| !tracker).map(|a| a.title.clone()),
        duration_ms: track.duration_ms,
        video: matches!(kind, SourceKind::YoutubeMusic | SourceKind::Youtube).then(|| track.id.source_id().to_owned()),
    };
    // Tracker titles, "John Legend - Flashlights", name whose song it is, like uploads do.
    let mut query = tidy(&asked, uploaded || tracker);
    if uploaded {
        // Uploaders named after the artist ("cartileaks") ask as the artist.
        for artist in &mut query.artists {
            if let Some(name) = uploader_artist(artist) {
                *artist = name.to_owned();
            }
        }
    }
    let mut all = vec![query.clone()];
    if !uploaded && !tracker {
        return all;
    }
    // Unreleased songs again: by the song's other names, then as the artist the title names, or, for untitled, where
    // unreleased Ye lives under fans' names, as Ye.
    let mut retries: Vec<Query> = Vec::new();
    let titles = alternate_titles(&query.title);
    retries.extend(titles.iter().map(|t| Query { title: t.clone(), ..query.clone() }));
    if !tracker {
        let places = [Some(track.title.as_str()), track.album.as_ref().map(|a| a.title.as_str())];
        let named = places.into_iter().flatten().chain(track.artists.iter().map(|a| a.name.as_str())).find_map(artist_named_in);
        if let Some(who) = named.or((kind == SourceKind::Untitled).then_some("Ye")).filter(|who| !query.artists.iter().any(|a| known_as(a) == known_as(who))) {
            let as_them = Query { artists: vec![who.to_owned()], ..query };
            retries.push(as_them.clone());
            retries.extend(titles.first().map(|t| Query { title: t.clone(), ..as_them }));
        }
    }
    let mut kept: Vec<Query> = Vec::new();
    for retry in retries {
        if !kept.contains(&retry) {
            kept.push(retry);
        }
    }
    all.extend(kept.into_iter().take(MAX_RETRIES));
    all
}

/// The artist name the sites know: every uploader named after Ye becomes "Ye"; Yeat and Yelawolf are left alone.
pub fn known_as(name: &str) -> &str {
    regex!(
        YE,
        r"(?i)^(?:kanye(?:\s*west)?|ye)(?:[\s._-]*(?:break|leaks?|archive|vault|hub|news|updates?|daily|world|central|music|unreleased|snippets?|tv|files))*$"
    );
    if YE.is_match(name.trim()) || name.to_ascii_lowercase().contains("kanye") { "Ye" } else { name }
}

const NOISE_WORDS: &str = r"prod|produced|feat|ft|with|v\s*\d+|version|snippet|leak(?:ed)?|cdq|hq|lq|og|demo|unreleased|yedit|edit|official|video|audio|lyrics?|visuali[sz]er|music\s*video|mv|hd|4k|remaster(?:ed)?|explicit|clean|extended|full|session|reference|ref|mastered|unmastered|sequenced|mixed|unmixed|alt(?:ernate)?|early|final|solo|mono|stereo|filtered|instrumental\s*version";

/// Splits "artist – title" where the left side is one of the artists, or the song was `uploaded`, and drops labels
/// from the title: producer, featured artists, versions, snippet and leak tags, "Official Video" and the like.
fn tidy(query: &Query, uploaded: bool) -> Query {
    regex!(ARTIST_TITLE, r"^\s*(.+?)\s+[-–—]\s+(.+)$");
    regex!(ARTIST_JOIN, r"(?i)\s*(?:,|&|\bx\b|\band\b|\bfeat\.?|\bft\.?)\s*");
    static NOISE_GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)\s*[(\[{{【][^)\]}}】]*\b(?:{NOISE_WORDS})\b[^)\]}}】]*[)\]}}】]")).unwrap());
    regex!(
        TRAILING_NOISE,
        r"(?i)(?:\s+(?:prod\.?|produced by|feat\.?|ft\.?)\s+.*$|\s+\|.*$|\s+[-–—]\s+(?:remaster(?:ed)?|official|lyrics?|audio|video|snippet|leak(?:ed)?|cdq|v\s*\d+)\b.*$|_v?\d+$)"
    );
    const SYMBOLS: [char; 12] = ['✦', '★', '☆', '♪', '♫', '🔥', '💯', '🎵', '🎶', '✨', '⭐', '\u{FE0F}'];
    let mut title = query.title.replace(SYMBOLS, " ");
    let mut artists = query.artists.clone();
    let parts = ARTIST_TITLE.captures(&title).map(|c| (c[1].trim().to_owned(), c[2].trim().to_owned()));
    if let Some((left, right)) = parts {
        let lower = left.to_lowercase();
        let known = artists.iter().map(|a| a.to_lowercase()).any(|a| !a.trim().is_empty() && (lower.contains(&a) || a.contains(&lower)));
        if !right.is_empty() && (uploaded || known || known_as(&left) == "Ye") {
            title = right;
            let named: Vec<String> = ARTIST_JOIN.split(&left).map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned).collect();
            if !named.is_empty() {
                artists = named;
            }
        }
    }
    // Groups may be nested or repeated.
    for _ in 0..3 {
        title = NOISE_GROUP.replace_all(&title, " ").into_owned();
    }
    let title = one_spaced(&TRAILING_NOISE.replace_all(&title, ""));
    let title = title.trim_matches([' ', '-', '–', '—', '|', ':', '.', '*']);
    Query { title: if title.is_empty() { query.title.clone() } else { title.to_owned() }, artists, ..query.clone() }
}

pub(crate) fn one_spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Artists whose unreleased songs circulate as uploads under fans' names. The first list is safe to spot anywhere in a
/// title; the second could be someone else on their own (Travis the band), so it counts only in an uploader's name
/// with a leak-ish word after it ("travis leaks").
const KNOWN: &[(&str, &[&str], &[&str])] = &[
    ("Playboi Carti", &["playboi carti", "carti"], &[]),
    ("Lil Uzi Vert", &["lil uzi vert", "lil uzi", "uzi vert"], &["uzi"]),
    ("Chief Keef", &["chief keef", "keef"], &["sosa"]),
    ("Kendrick Lamar", &["kendrick lamar", "kendrick"], &["kdot", "k dot", "k.dot"]),
    ("Juice WRLD", &["juice wrld", "juicewrld"], &["juice", "999"]),
    ("Travis Scott", &["travis scott"], &["travis", "la flame"]),
    ("Ken Carson", &["ken carson"], &[]),
    ("Destroy Lonely", &["destroy lonely"], &[]),
    ("Frank Ocean", &["frank ocean"], &["frank"]),
    ("Tyler, The Creator", &["tyler, the creator", "tyler the creator"], &["tyler"]),
    ("Drake", &["drake"], &["drizzy"]),
    ("Future", &[], &["future", "pluto"]),
    ("Young Thug", &["young thug", "thugger"], &["thug", "slime"]),
    ("XXXTENTACION", &["xxxtentacion"], &[]),
    ("Lil Peep", &["lil peep"], &["peep"]),
    ("Yeat", &["yeat"], &[]),
    ("Don Toliver", &["don toliver"], &[]),
    ("Trippie Redd", &["trippie redd", "trippie"], &[]),
    ("Pop Smoke", &["pop smoke"], &[]),
    ("The Weeknd", &["the weeknd", "weeknd"], &[]),
    ("Lil Wayne", &["lil wayne"], &["wayne", "weezy"]),
    ("Kid Cudi", &["kid cudi", "cudi"], &[]),
    ("Gunna", &["gunna"], &[]),
    ("NAV", &[], &["nav"]),
    ("Rihanna", &["rihanna"], &[]),
];

const LEAKY: &str = "break|leaks?|archive|vault|hub|news|updates?|daily|world|central|music|unreleased|snippets?|tv|files|fan|fans|stash|tracker|cdq";

/// An alias with anything loose between its words. The patterns are made when asked for and not kept: there are many,
/// and they are asked once a song.
fn loose(alias: &str) -> String {
    alias.split([' ', '.', ',']).filter(|p| !p.is_empty()).map(regex_lite::escape).collect::<Vec<_>>().join(r"[\s._,.-]*")
}

/// The artist an uploader's name stands for ("cartileaks", "Uzi Vault").
pub fn uploader_artist(uploader: &str) -> Option<&'static str> {
    let is = |alias: &str, times: char| Regex::new(&format!(r"(?i)^{}(?:[\s._-]*(?:{LEAKY})){times}$", loose(alias))).unwrap().is_match(uploader.trim());
    KNOWN.iter().find(|(_, names, nicknames)| names.iter().any(|n| is(n, '*')) || nicknames.iter().any(|n| is(n, '+'))).map(|k| k.0)
}

/// The first known artist a text names outright ("XO Tour Llif3 (Lil Uzi Vert unreleased)").
pub fn artist_named_in(text: &str) -> Option<&'static str> {
    let place = |alias: &str| Some(Regex::new(&format!(r"(?i)\b{}\b", loose(alias))).unwrap().find(text)?.start());
    let all = [("Ye", "kanye")].into_iter().chain(KNOWN.iter().flat_map(|(name, aliases, _)| aliases.iter().map(move |a| (*name, *a))));
    all.filter_map(|(name, alias)| Some((place(alias)?, name))).min_by_key(|(at, _)| *at).map(|(_, name)| name)
}

/// Other names a song goes by: the title without its brackets, what's in them ("Nitrous (Feel The Love)"), and each
/// side of a slash. Trackers list songs this way; the sites file one of them.
fn alternate_titles(title: &str) -> Vec<String> {
    regex!(BRACKETS, r"\s*[(\[{]([^)\]}]+)[)\]}]");
    let sides: Vec<String> = title.split(" / ").map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    if sides.len() > 1 {
        return sides;
    }
    let mut names = vec![one_spaced(&BRACKETS.replace_all(title, " "))];
    for group in BRACKETS.captures_iter(title) {
        let group = group[1].trim();
        if group.chars().count() >= 2 && !group.chars().all(|c| c.is_numeric() || c == '?') && !names.iter().any(|n| n == group) {
            names.push(group.to_owned());
        }
    }
    if names.len() == 1 {
        return Vec::new();
    }
    names.retain(|n| !n.is_empty() && n != title);
    names
}

/// A YouTube title as a lyrics database would have indexed it: credits and packaging come off; anything that names a
/// different recording ("(Remix)", "(Live)") stays.
pub fn title_for_search(title: &str) -> String {
    regex!(BRACKETED_CREDITS, r"(?i)\s*[(\[]\s*(feat|ft|featuring|with)\b[^)\]]*[)\]]");
    regex!(TRAILING_CREDITS, r"(?i)\s+(feat|ft|featuring)\.?\s+.*$");
    regex!(PACKAGING, r"(?i)\s*[(\[]\s*(official\s*)?(music\s*)?(video|audio|visuali[sz]er|lyrics?\s*video|lyrics?|m/?v|hd|hq|4k|full\s*song)\s*[)\]]");
    regex!(OFFICIAL, r"(?i)\s*[(\[]\s*official\s*[)\]]");
    let mut name = title.to_owned();
    for pattern in [&BRACKETED_CREDITS, &TRAILING_CREDITS, &PACKAGING, &OFFICIAL] {
        name = pattern.replace_all(&name, " ").into_owned();
    }
    let name = one_spaced(&name);
    let name = name.trim_end_matches([',', '-', '–', '—']).trim();
    if name.is_empty() { title.trim().to_owned() } else { name.to_owned() }
}

/// YouTube's own artist channels are called "… - Topic".
pub fn artist_for_search(artist: &str) -> &str {
    let name = artist.strip_suffix(" - Topic").unwrap_or(artist).trim();
    if name.is_empty() { artist.trim() } else { name }
}

/// `LyricsResolverTest.kt`, the parts about queries.
#[cfg(test)]
mod tests {
    use super::*;
    use blossom_sources::{AlbumRef, ArtistRef, TrackId};

    fn track(kind: SourceKind, title: &str, artist: &str) -> Track {
        let artists = vec![ArtistRef::named(artist)];
        Track { id: TrackId::new(kind, "v1"), title: title.into(), artists, album: None, duration_ms: 180_000, artwork_url: None, explicit: false }
    }

    fn asked(track: &Track) -> Vec<(String, Vec<String>)> {
        queries(track).into_iter().map(|q| (q.title, q.artists)).collect()
    }

    fn is(title: &str, artists: &[&str]) -> (String, Vec<String>) {
        (title.into(), artists.iter().map(|a| (*a).to_owned()).collect())
    }

    #[test]
    fn a_catalogue_song_is_asked_once_with_its_video() {
        let mut song = track(SourceKind::YoutubeMusic, "Runaway", "Kanye West");
        song.artists.push(ArtistRef::named("Pusha T"));
        assert_eq!(asked(&song), [is("Runaway", &["Kanye West", "Pusha T"])]);
        assert_eq!(queries(&song)[0].video.as_deref(), Some("v1"));
    }

    #[test]
    fn uploads_are_tried_as_the_artist_they_name_or_as_ye() {
        assert_eq!(asked(&track(SourceKind::Untitled, "MOON ROCK (prod. X) [CDQ]", "some_uploader")), [is("MOON ROCK", &["some_uploader"]), is("MOON ROCK", &["Ye"])]);
        let title = "XO Tour Llif3 (Lil Uzi Vert unreleased)";
        assert_eq!(asked(&track(SourceKind::Untitled, title, "someone")), [is("XO Tour Llif3", &["someone"]), is("XO Tour Llif3", &["Lil Uzi Vert"])]);
        assert_eq!(asked(&track(SourceKind::Soundcloud, "Sky 2 [v1]", "cartileaks"))[0], is("Sky 2", &["Playboi Carti"]));
    }

    #[test]
    fn tracker_songs_go_by_their_other_names_and_not_by_an_era() {
        let mut song = track(SourceKind::Tracker, "Nitrous (Feel The Love) [V2] [Yedit]", "Kanye West");
        song.album = Some(AlbumRef { id: None, title: "DONDA [V1]".into() });
        let ye: &[&str] = &["Kanye West"];
        assert_eq!(asked(&song), [is("Nitrous (Feel The Love)", ye), is("Nitrous", ye), is("Feel The Love", ye)]);
        assert!(queries(&song).iter().all(|q| q.album.is_none()));
        assert_eq!(asked(&track(SourceKind::Tracker, "John Legend - Flashlights [V2]", "Kanye West"))[0], is("Flashlights", &["John Legend"]));
    }

    #[test]
    fn artists_behind_uploaders() {
        for name in ["YeBreak", "YEBREAK", "Ye Leaks", "yeleaks", "Ye Archive", "KanyeLeaks", "Kanye West", "kanye", "Ye", "YE"] {
            assert_eq!(known_as(name), "Ye", "{name}");
        }
        for name in ["Yeat", "Yeah Yeah Yeahs", "Yelawolf", "Yes", "King Combs", "Joji", "Yeezus Fan"] {
            assert_eq!(known_as(name), name);
        }
        let expected = [
            ("cartileaks", "Playboi Carti"),
            ("Carti", "Playboi Carti"),
            ("Uzi Vault", "Lil Uzi Vert"),
            ("sosa archive", "Chief Keef"),
            ("Juice WRLD", "Juice WRLD"),
            ("juicewrld unreleased", "Juice WRLD"),
            ("Kendrick", "Kendrick Lamar"),
            ("travis leaks", "Travis Scott"),
        ];
        for (uploader, artist) in expected {
            assert_eq!(uploader_artist(uploader), Some(artist), "{uploader}");
        }
        for name in ["Travis", "Uzi", "Frank", "The Beatles", "some_uploader", "Kanye West"] {
            assert_eq!(uploader_artist(name), None, "{name}");
        }
    }

    #[test]
    fn artists_named_in_a_title() {
        assert_eq!(artist_named_in("XO Tour Llif3 (Lil Uzi Vert unreleased)"), Some("Lil Uzi Vert"));
        assert_eq!(artist_named_in("Kanye - Bye Bye Baby"), Some("Ye"));
        assert_eq!(artist_named_in("carti x uzi - Pissy Pamper"), Some("Playboi Carti"));
        assert_eq!(artist_named_in("Self Control"), None);
        assert_eq!(artist_named_in("Frank's Track"), None, "a bare first name is not enough");
    }

    #[test]
    fn tidied_titles() {
        let cleaned = |title: &str, artist: &str, uploaded| {
            let q = tidy(&Query { title: title.into(), artists: vec![artist.into()], album: None, duration_ms: 0, video: None }, uploaded);
            (q.title, q.artists)
        };
        assert_eq!(cleaned("Kanye West – Never Abandon Your Family (Yedit)", "fake_uploader", true), is("Never Abandon Your Family", &["Kanye West"]));
        assert_eq!(cleaned("Ye - NITROUS (prod. Ojivolta) [v2]", "donda.wav", true), is("NITROUS", &["Ye"]));
        assert_eq!(cleaned("Kanye West & The Weeknd - Hurricane [CDQ] ✦", "leaks", true), is("Hurricane", &["Kanye West", "The Weeknd"]));
        assert_eq!(cleaned("FREE DIDDY (Snippet) prod. Kanye", "YeBreak", true), is("FREE DIDDY", &["YeBreak"]));
        assert_eq!(cleaned("The Weeknd - Blinding Lights (Official Video)", "The Weeknd", false), is("Blinding Lights", &["The Weeknd"]));
        assert_eq!(cleaned("Hey Jude - Remastered 2015", "The Beatles", false), is("Hey Jude", &["The Beatles"]));
        assert_eq!(cleaned("Runaway (feat. Pusha T)", "Kanye West", false), is("Runaway", &["Kanye West"]));
        assert_eq!(cleaned("Ain't No Mountain High Enough - Live", "Marvin Gaye", false), is("Ain't No Mountain High Enough - Live", &["Marvin Gaye"]));
        assert_eq!(cleaned("Love Lockdown (Remix)", "Kanye West", false), is("Love Lockdown (Remix)", &["Kanye West"]));
        assert_eq!(cleaned("Carti - 123_v2", "Playboi Carti", true), is("123", &["Carti"]));
        assert_eq!(cleaned("Too Much Cabbage*", "Lil Uzi Vert", false), is("Too Much Cabbage", &["Lil Uzi Vert"]));
        assert_eq!(cleaned("Location [SEQUENCED]", "Playboi Carti", false), is("Location", &["Playboi Carti"]));
    }

    #[test]
    fn other_names_of_a_song() {
        assert_eq!(alternate_titles("Nitrous (Feel The Love)"), ["Nitrous", "Feel The Love"]);
        assert_eq!(alternate_titles("Can't Tell Me Nothing / Hold On"), ["Can't Tell Me Nothing", "Hold On"]);
        assert!(alternate_titles("Self Control").is_empty());
        assert_eq!(alternate_titles("Bankroll {Song 1}"), ["Bankroll", "Song 1"]);
    }

    #[test]
    fn titles_as_catalogued() {
        assert_eq!(title_for_search("Dracula (feat. JENNIE) [Official Music Video]"), "Dracula");
        assert_eq!(title_for_search("Song ft. Someone Else"), "Song");
        assert_eq!(title_for_search("Song (Live)"), "Song (Live)");
        assert_eq!(title_for_search("(Official Video)"), "(Official Video)");
        assert_eq!(artist_for_search("Tame Impala - Topic"), "Tame Impala");
    }
}
