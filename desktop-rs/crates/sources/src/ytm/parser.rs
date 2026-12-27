// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/innertube/InnertubeParser.kt (GPL-3.0).
// Modified for blossom, 2026: returns blossom models; library, podcast and account parsing removed; in Rust.
//! YouTube Music (WEB_REMIX) JSON to blossom's models.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex_lite::Regex;
use serde_json::Value;

use super::json::{Json, best, collect, find_string, is_duration, is_not_square, parse_duration_ms};
use super::{AlbumPage, ArtistPage, HomeItem, HomeSection, PlaylistPage};
use crate::model::{AlbumRef, AlbumSummary, ArtistRef, ArtistSummary, PlaylistSummary, SearchResults, SourceKind, Track, TrackId};

pub const UNKNOWN: &str = "Unknown artist";
const HEADER_RENDERERS: [&str; 3] = ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer", "musicEditablePlaylistDetailHeaderRenderer"];
const HEADER_CREDIT_LINES: [&str; 2] = ["straplineTextOne", "subtitle"];
const TYPE_WORDS: [&str; 9] = ["song", "video", "album", "single", "ep", "artist", "playlist", "podcast", "episode"];
const ROW: &str = "musicResponsiveListItemRenderer";

static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{4}\b").unwrap());
static TALLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[\d.,]+\s*[KMB]?\s+(plays|views|likes|songs|tracks|subscribers|hours?|minutes?|seconds?)\b.*$").unwrap()
});

#[derive(Default)]
struct Credits {
    artists: Vec<ArtistRef>,
    album: Option<AlbumRef>,
}

/// A list row: the track, and whether YouTube considers it a video rather than a song.
struct Row {
    track: Track,
    is_video: bool,
}

pub fn search_songs(response: &Value) -> Vec<Track> {
    distinct(collect(response, ROW).into_iter().filter_map(parse_row).filter(|r| !r.is_video).map(|r| r.track))
}

/// Songs, albums, artists and playlists from any search.
pub fn search(response: &Value) -> SearchResults {
    let mut found = SearchResults::default();
    let mut seen = HashSet::new();
    for row in collect(response, ROW) {
        let r = Some(row);
        let Some(browse) = r.o("navigationEndpoint").o("browseEndpoint") else {
            if let Some(song) = parse_row(row).filter(|r| !r.is_video)
                && seen.insert(song.track.id.as_str().to_owned())
            {
                found.songs.push(song.track);
            }
            continue;
        };
        let Some(id) = Some(browse).s("browseId") else { continue };
        if !seen.insert(id.to_owned()) {
            continue;
        }
        let columns = r.a("flexColumns");
        let title = column_text(columns, 0).runs();
        let runs = column_text(columns, 1).a("runs");
        let subtitle = text_of(runs);
        let artwork_url = best(r.o("thumbnail").o("musicThumbnailRenderer").o("thumbnail").a("thumbnails"));
        if title.trim().is_empty() {
            continue;
        }
        let kind = page_type(browse);
        if kind.contains("ALBUM") {
            let artists = or_else(credits_of(runs).artists, || vec![ArtistRef::named(artist_from_subtitle(&subtitle))]);
            found.albums.push(AlbumSummary { id: id.into(), title, artists, year: year(&subtitle), artwork_url });
        } else if kind.contains("ARTIST") {
            found.artists.push(ArtistSummary { id: id.into(), name: title, artwork_url });
        } else if kind.contains("PLAYLIST") {
            found.playlists.push(PlaylistSummary { id: bare(id), title, author: Some(artist_from_subtitle(&subtitle)), artwork_url });
        }
    }
    found
}

pub fn home(response: &Value) -> Vec<HomeSection> {
    sections(response).iter().filter_map(|s| carousel(Some(s).o("musicCarouselShelfRenderer")?)).collect()
}

fn sections(response: &Value) -> &[Value] {
    let tab = Some(response).o("contents").o("singleColumnBrowseResultsRenderer").and_then(|r| r.get("tabs")?.get(0));
    tab.o("tabRenderer").o("content").o("sectionListRenderer").and_then(|l| l.get("contents")).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn carousel(carousel: &Value) -> Option<HomeSection> {
    let header = Some(carousel).o("header").o("musicCarouselShelfBasicHeaderRenderer");
    let title = header.o("title").runs();
    let song = |item| parse_row(Some(item).o(ROW)?).filter(|r| !r.is_video).map(|r| HomeItem::Song(r.track));
    let items: Vec<_> = Some(carousel)
        .a("contents")
        .iter()
        .filter_map(|item| Some(item).o("musicTwoRowItemRenderer").and_then(parse_two_row_item).or_else(|| song(item)))
        .collect();
    (!title.trim().is_empty() && !items.is_empty()).then(|| HomeSection { title, items, strapline: filled(header.o("strapline").runs()) })
}

fn parse_two_row_item(item: &Value) -> Option<HomeItem> {
    let r = Some(item);
    let title = filled(r.o("title").runs())?;
    let endpoint = r.o("navigationEndpoint");
    let browse = endpoint.o("browseEndpoint");
    let video = endpoint.o("watchEndpoint").s("videoId");
    let thumbnails = r.o("thumbnailRenderer").o("musicThumbnailRenderer").o("thumbnail").a("thumbnails");
    let runs = r.o("subtitle").a("runs");
    let subtitle = r.o("subtitle").runs();
    let artwork_url = best(thumbnails);
    let Some(id) = browse.s("browseId") else {
        let video = video?;
        if is_not_square(thumbnails) {
            return None; // a music video's card
        }
        let credits = credits_of(runs);
        return Some(HomeItem::Song(Track {
            id: TrackId::new(SourceKind::YoutubeMusic, video),
            title,
            artists: or_else(credits.artists, || vec![ArtistRef::named(artist_from_subtitle(&subtitle))]),
            album: credits.album,
            duration_ms: 0,
            artwork_url,
            explicit: false,
        }));
    };
    let kind = browse.map(page_type).unwrap_or_default();
    if kind.contains("ALBUM") {
        Some(HomeItem::Album(AlbumSummary { id: id.into(), title, artists: credits_of(runs).artists, year: year(&subtitle), artwork_url }))
    } else if kind.contains("ARTIST") {
        Some(HomeItem::Artist(ArtistSummary { id: id.into(), name: title, artwork_url }))
    } else if kind.contains("PLAYLIST") || id.starts_with("VL") {
        let author = filled(artist_from_subtitle(&subtitle));
        Some(HomeItem::Playlist(PlaylistSummary { id: bare(id), title, author, artwork_url }))
    } else {
        None
    }
}

fn page_header(response: &Value) -> Option<&Value> {
    HEADER_RENDERERS.iter().find_map(|name| collect(response, name).first().copied())
}

fn header_artwork(header: Option<&Value>) -> Option<String> {
    let thumbnail = header.and_then(|h| collect(h, "musicThumbnailRenderer").first().copied());
    best(thumbnail.o("thumbnail").a("thumbnails"))
}

pub fn album(id: &str, response: &Value) -> AlbumPage {
    let header = page_header(response);
    let title = header.o("title").runs();
    let runs: Vec<Value> = HEADER_CREDIT_LINES.iter().flat_map(|line| header.o(line).a("runs").to_vec()).collect();
    let credit_text = HEADER_CREDIT_LINES.map(|line| header.o(line).runs()).join(" • ");
    let artwork_url = header_artwork(header);
    let artists = or_else(credits_of(&runs).artists, || vec![ArtistRef::named(artist_from_subtitle(&credit_text))]);
    let rows = collect(response, ROW).into_iter().filter_map(parse_row).map(|r| Track {
        album: Some(AlbumRef { id: Some(id.into()), title: title.clone() }),
        artists: if is_unknown(&r.track.artists) { artists.clone() } else { r.track.artists },
        artwork_url: r.track.artwork_url.or_else(|| artwork_url.clone()),
        ..r.track
    });
    let tracks = distinct(rows);
    AlbumPage { id: id.into(), title, year: year(&credit_text), tracks, playlist_id: album_playlist_id(response), artists, artwork_url }
}

pub fn artist(id: &str, response: &Value) -> ArtistPage {
    let header = Some(response).o("header");
    let header = header.o("musicImmersiveHeaderRenderer").or_else(|| header.o("musicVisualHeaderRenderer"));
    let name = header.o("title").runs();
    let mut songs = Vec::new();
    let mut shelves = Vec::new();
    for section in sections(response) {
        for row in Some(section).o("musicShelfRenderer").a("contents") {
            if let Some(mut row) = Some(row).o(ROW).and_then(parse_row).filter(|r| !r.is_video) {
                if is_unknown(&row.track.artists) {
                    row.track.artists = vec![ArtistRef { id: Some(id.into()), name: name.clone() }];
                }
                songs.push(row.track);
            }
        }
        shelves.extend(Some(section).o("musicCarouselShelfRenderer").and_then(carousel));
    }
    let picture = header.o("thumbnail").or_else(|| header.o("foregroundThumbnail"));
    let artwork_url = best(picture.o("musicThumbnailRenderer").o("thumbnail").a("thumbnails"));
    let description = filled(header.o("description").runs());
    ArtistPage { id: id.into(), name, artwork_url, description, top_songs: distinct(songs.into_iter()), sections: shelves }
}

pub fn playlist(id: &str, response: &Value) -> PlaylistPage {
    let header = page_header(response);
    let (tracks, continuation) = continuation_tracks(response);
    PlaylistPage {
        id: id.into(),
        title: header.o("title").runs(),
        author: filled(header.o("straplineTextOne").runs()).or_else(|| filled(header.o("subtitle").runs())),
        artwork_url: header_artwork(header),
        tracks: distinct(tracks.into_iter()),
        continuation,
    }
}

/// Tracks of one page of a playlist, and the token for the next.
pub fn continuation_tracks(response: &Value) -> (Vec<Track>, Option<String>) {
    let tracks = collect(response, ROW).into_iter().filter_map(parse_row).map(|r| r.track).collect();
    (tracks, continuation_token(response))
}

/// The "up next" radio queue from a `next` response.
pub fn watch_queue(response: &Value) -> Vec<Track> {
    distinct(collect(response, "playlistPanelVideoRenderer").into_iter().filter_map(|item| {
        let r = Some(item);
        let video = r.s("videoId")?;
        let title = filled(r.o("title").runs())?;
        let runs = r.o("longBylineText").a("runs");
        let artist: String = runs.iter().map(|run| Some(run).s("text").unwrap_or_default()).take_while(|t| !t.contains('•')).collect();
        let credits = credits_of(runs);
        let artist = filled(artist.trim().to_owned()).unwrap_or_else(|| UNKNOWN.into());
        Some(Track {
            id: TrackId::new(SourceKind::YoutubeMusic, video),
            title,
            artists: or_else(credits.artists, || vec![ArtistRef::named(artist)]),
            album: credits.album,
            duration_ms: parse_duration_ms(&r.o("lengthText").runs()).unwrap_or(0),
            artwork_url: best(r.o("thumbnail").a("thumbnails")),
            explicit: has_explicit_badge(item),
        })
    }))
}

pub fn continuation_token(root: &Value) -> Option<String> {
    let endpoint = collect(root, "continuationItemRenderer").first().copied().o("continuationEndpoint");
    let command = endpoint.o("continuationCommand");
    let command = command.or_else(|| endpoint.o("commandExecutorCommand").a("commands").iter().find_map(|c| Some(c).o("continuationCommand")));
    let old = || collect(root, "nextContinuationData").first().copied().s("continuation").map(str::to_owned);
    command.s("token").map(str::to_owned).or_else(old)
}

fn parse_row(row: &Value) -> Option<Row> {
    let r = Some(row);
    let button = || {
        r.o("overlay")
            .o("musicItemThumbnailOverlayRenderer")
            .o("content")
            .o("musicPlayButtonRenderer")
            .o("playNavigationEndpoint")
            .o("watchEndpoint")
            .s("videoId")
    };
    let video = r.o("playlistItemData").s("videoId").or_else(button)?;
    let columns = r.a("flexColumns");
    let title = filled(column_text(columns, 0).runs())?;
    let subtitle_runs = column_text(columns, 1).a("runs");
    let subtitle = text_of(subtitle_runs);
    let parts: Vec<&str> = subtitle.split(" • ").filter(|p| !p.trim().is_empty()).collect();
    let fixed = || {
        r.a("fixedColumns").iter().map(|c| Some(c).o("musicResponsiveListItemFixedColumnRenderer").o("text").runs()).find(|t| is_duration(t))
    };
    let duration = parts.last().filter(|p| is_duration(p)).map(|p| (*p).to_owned()).or_else(fixed);
    let row_type = parts.iter().map(|p| p.to_lowercase()).find(|p| TYPE_WORDS.contains(&p.as_str()));
    if row_type.as_deref() == Some("episode") || find_string(row, "musicVideoType") == Some("MUSIC_VIDEO_TYPE_PODCAST_EPISODE") {
        return None;
    }
    let plain_artist = || parts.iter().find(|p| !is_duration(p) && !is_type_word(p) && !TALLY.is_match(p));
    let all_runs: Vec<Value> = (0..columns.len()).flat_map(|i| column_text(columns, i).a("runs").to_vec()).collect();
    let credits = credits_of(&all_runs);
    let artists = or_else(credits.artists, || {
        let from_runs = artist_names_from_runs(subtitle_runs);
        if !from_runs.is_empty() {
            return from_runs.into_iter().map(ArtistRef::named).collect();
        }
        vec![ArtistRef::named(plain_artist().copied().unwrap_or(UNKNOWN))]
    });
    let thumbnails = r.o("thumbnail").o("musicThumbnailRenderer").o("thumbnail").a("thumbnails");
    Some(Row {
        track: Track {
            id: TrackId::new(SourceKind::YoutubeMusic, video),
            title,
            artists,
            album: credits.album,
            duration_ms: duration.and_then(|d| parse_duration_ms(&d)).unwrap_or(0),
            artwork_url: best(thumbnails),
            explicit: has_explicit_badge(row),
        },
        is_video: row_type.as_deref() == Some("video") || is_not_square(thumbnails),
    })
}

fn column_text(columns: &[Value], index: usize) -> Option<&Value> {
    columns.get(index)?.get("musicResponsiveListItemFlexColumnRenderer")?.get("text")
}

fn text_of(runs: &[Value]) -> String {
    runs.iter().filter_map(|r| Some(r).s("text")).collect()
}

fn page_type(browse: &Value) -> &str {
    let config = browse.get("browseEndpointContextSupportedConfigs").and_then(|c| c.get("browseEndpointContextMusicConfig"));
    config.and_then(|c| c.get("pageType")).and_then(Value::as_str).unwrap_or_default()
}

fn credits_of(runs: &[Value]) -> Credits {
    let mut credits = Credits::default();
    for run in runs {
        let Some(browse) = run.get("navigationEndpoint").and_then(|n| n.get("browseEndpoint")) else { continue };
        let Some(id) = Some(browse).s("browseId") else { continue };
        let kind = page_type(browse);
        let name = Some(run).s("text").unwrap_or_default();
        if kind.contains("ARTIST") || kind.contains("USER_CHANNEL") {
            if !name.trim().is_empty() && credits.artists.iter().all(|a| a.id.as_deref() != Some(id)) {
                credits.artists.push(ArtistRef { id: Some(id.into()), name: name.into() });
            }
        } else if kind.contains("ALBUM") && credits.album.is_none() {
            credits.album = Some(AlbumRef { id: Some(id.into()), title: name.into() });
        }
    }
    credits
}

/// Names in the credit group of a "Song • Artist & Artist • Album • 3:45" line.
fn artist_names_from_runs(runs: &[Value]) -> Vec<String> {
    let is_artist = |run: &Value| run.get("navigationEndpoint").and_then(|n| n.get("browseEndpoint")).is_some_and(|b| page_type(b).contains("ARTIST"));
    let mut groups = runs.split(|run| Some(run).s("text").map(str::trim) == Some("•"));
    let Some(group) = groups.find(|g| g.iter().any(is_artist)) else { return Vec::new() };
    let mut names: Vec<String> = Vec::new();
    for name in group.iter().step_by(2).filter_map(|run| Some(run).s("text")).map(str::trim).filter(|n| !n.is_empty()) {
        if names.iter().all(|n| n != name) {
            names.push(name.into());
        }
    }
    names.join(", ").split(", ").filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

fn album_playlist_id(root: &Value) -> Option<String> {
    let of_button = |button: &Value| {
        let endpoint = button.get("playNavigationEndpoint")?;
        let id = |key: &str| endpoint.get(key)?.get("playlistId")?.as_str().map(str::to_owned);
        id("watchEndpoint").or_else(|| id("watchPlaylistEndpoint"))
    };
    if let Some(id) = collect(root, "musicPlayButtonRenderer").into_iter().find_map(of_button) {
        return Some(id);
    }
    let address = Some(root).o("microformat").o("microformatDataRenderer").s("urlCanonical").map(str::to_owned)?;
    let id = address.split_once("list=")?.1.split('&').next()?;
    filled(id.to_owned())
}

pub fn artist_from_subtitle(subtitle: &str) -> String {
    let is_year = |p: &str| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit());
    let mut parts = subtitle.split(" • ").map(str::trim).filter(|p| !p.is_empty());
    parts.find(|p| !is_type_word(p) && !TALLY.is_match(p) && !is_duration(p) && !is_year(p)).unwrap_or(subtitle).to_owned()
}

fn is_type_word(text: &str) -> bool {
    TYPE_WORDS.contains(&text.to_lowercase().as_str())
}

fn is_unknown(artists: &[ArtistRef]) -> bool {
    matches!(artists, [only] if only.name == UNKNOWN)
}

fn has_explicit_badge(node: &Value) -> bool {
    match node {
        Value::String(s) => s == "MUSIC_EXPLICIT_BADGE",
        Value::Array(list) => list.iter().any(has_explicit_badge),
        Value::Object(map) => map.values().any(has_explicit_badge),
        _ => false,
    }
}

fn year(text: &str) -> Option<i32> {
    YEAR.find_iter(text).last()?.as_str().parse().ok()
}

fn bare(id: &str) -> String {
    id.strip_prefix("VL").unwrap_or(id).to_owned()
}

fn filled(text: String) -> Option<String> {
    (!text.trim().is_empty()).then_some(text)
}

fn or_else<T>(list: Vec<T>, other: impl FnOnce() -> Vec<T>) -> Vec<T> {
    if list.is_empty() { other() } else { list }
}

fn distinct(tracks: impl Iterator<Item = Track>) -> Vec<Track> {
    let mut seen = HashSet::new();
    tracks.filter(|t| seen.insert(t.id.clone())).collect()
}
