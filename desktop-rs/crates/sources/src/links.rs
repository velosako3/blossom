// SPDX-License-Identifier: AGPL-3.0-or-later
//! `ImportRouter.kt`: recognizes links to Spotify, YouTube, SoundCloud and untitled. Short links only show what they lead to
//! after a redirect; they count as playlists and the importer follows them.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};

use crate::{spotify, untitled};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Service {
    Spotify,
    YoutubeMusic,
    Soundcloud,
    Untitled,
}

impl Service {
    const ALL: [(Self, &str); 4] = [(Self::Spotify, "SPOTIFY"), (Self::YoutubeMusic, "YOUTUBE_MUSIC"), (Self::Soundcloud, "SOUNDCLOUD"), (Self::Untitled, "UNTITLED")];

    /// What it is called in the database.
    pub fn key(self) -> &'static str {
        Self::ALL.into_iter().find(|(service, _)| *service == self).expect("all are listed").1
    }

    pub fn of_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|(_, name)| *name == key).map(|(service, _)| service)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Track,
    Playlist,
    Album,
}

/// A pasted link without what tracks who shared it: one address for each item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub service: Service,
    pub kind: Kind,
    pub url: String,
}

impl Link {
    fn new(service: Service, kind: Kind, url: String) -> Option<Self> {
        Some(Self { service, kind, url })
    }

    pub fn detect(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if text == spotify::LIKED_SONGS {
            return Link::new(Service::Spotify, Kind::Playlist, text.into());
        }
        if text.starts_with("spotify:") {
            return spotify_link(text);
        }
        let url = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
        let parts = Parts::of(&url)?;
        match parts.host.as_str() {
            "open.spotify.com" | "play.spotify.com" => {
                // Nothing may follow the ID.
                static WHOLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^/(?:intl-[a-z]{2}(?:-[a-z]{2})?/)?(track|album|playlist)/([A-Za-z0-9]+)/?$").unwrap());
                let found = WHOLE.captures(&parts.path)?;
                spotify_link(&format!("spotify:{}:{}", found[1].to_lowercase(), &found[2]))
            }
            "music.youtube.com" | "youtube.com" => youtube(&parts),
            "youtu.be" => {
                let video = parts.path.trim_matches('/');
                is_video(video).then_some(())?;
                list_link(&parts).or_else(|| video_link(video))
            }
            "soundcloud.com" => {
                const PAGES: [&str; 8] = ["discover", "search", "you", "stream", "upload", "charts", "pages", "settings"];
                let names: Vec<&str> = parts.path.split('/').filter(|name| !name.is_empty()).collect();
                match names[..] {
                    [user, song] if !PAGES.contains(&user) => Self::new(Service::Soundcloud, Kind::Track, format!("https://soundcloud.com/{user}/{song}")),
                    [user, "sets", set] => Self::new(Service::Soundcloud, Kind::Playlist, format!("https://soundcloud.com/{user}/sets/{set}")),
                    _ => None,
                }
            }
            "on.soundcloud.com" => {
                let code = Some(parts.path.trim_matches('/')).filter(|code| !code.is_empty())?;
                Self::new(Service::Soundcloud, Kind::Playlist, format!("https://on.soundcloud.com/{code}"))
            }
            "untitled.stream" => untitled_link(&parts.path),
            _ => None,
        }
    }
}

struct Parts {
    host: String,
    path: String,
    query: HashMap<String, String>,
}

impl Parts {
    fn of(url: &str) -> Option<Self> {
        static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?i:https?)://([^/?#]*)([^?#]*)(?:\?([^#]*))?(?:#.*)?$").unwrap());
        let found = URL.captures(url.trim())?;
        let host = found[1].rsplit('@').next()?.split(':').next()?.to_lowercase();
        if host.is_empty() || host.contains(char::is_whitespace) {
            return None;
        }
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let host = host.strip_prefix("m.").unwrap_or(host).to_owned();
        // A broken escape spoils only its own parameter.
        let parameter = |part: &str| part.split_once('=').and_then(|(name, value)| Some((decode(name)?, decode(value)?)));
        let query = found.get(3).map_or("", |query| query.as_str()).split('&').filter_map(parameter).collect();
        Some(Self { host, path: found[2].into(), query })
    }
}

fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        rest = after;
        match first {
            b'+' => bytes.push(b' '),
            b'%' => {
                let digits = after.get(..2).filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))?;
                bytes.push(u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?);
                rest = &after[2..];
            }
            byte => bytes.push(*byte),
        }
    }
    String::from_utf8(bytes).ok()
}

fn is_id(text: &str, lengths: std::ops::RangeInclusive<usize>) -> bool {
    lengths.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_video(id: &str) -> bool {
    is_id(id, 1..=32)
}

fn video_link(id: &str) -> Option<Link> {
    is_video(id).then_some(())?;
    Link::new(Service::YoutubeMusic, Kind::Track, format!("https://music.youtube.com/watch?v={id}"))
}

fn list_link(parts: &Parts) -> Option<Link> {
    let list = parts.query.get("list").filter(|list| is_id(list, 2..=64))?;
    Link::new(Service::YoutubeMusic, Kind::Playlist, format!("https://music.youtube.com/playlist?list={list}"))
}

fn youtube(parts: &Parts) -> Option<Link> {
    let path = parts.path.as_str();
    match path {
        "/playlist" => list_link(parts),
        "/watch" => list_link(parts).or_else(|| video_link(parts.query.get("v")?)),
        _ if path.starts_with("/browse/MPRE") => Link::new(Service::YoutubeMusic, Kind::Album, format!("https://music.youtube.com{}", path.trim_end_matches('/'))),
        _ => video_link(path.strip_prefix("/shorts/")?.trim_matches('/')),
    }
}

fn spotify_link(uri: &str) -> Option<Link> {
    let (kind, id) = spotify::parse(uri)?;
    let which = match kind.as_str() {
        "track" => Kind::Track,
        "album" => Kind::Album,
        _ => Kind::Playlist,
    };
    Link::new(Service::Spotify, which, format!("https://open.spotify.com/{kind}/{id}"))
}

fn untitled_link(path: &str) -> Option<Link> {
    const BASE: &str = "https://untitled.stream";
    let (kind, url) = match untitled::Link::parse(&format!("{BASE}{path}"))? {
        untitled::Link::Track { slug, project: Some(project) } => (Kind::Track, format!("{BASE}/library/project/{project}/track/{slug}")),
        untitled::Link::Track { slug, project: None } => (Kind::Track, format!("{BASE}/library/track/{slug}")),
        untitled::Link::Project(slug) => (Kind::Album, format!("{BASE}/library/project/{slug}")),
        untitled::Link::Invite(code) => (Kind::Playlist, format!("{BASE}/invite/{code}")),
    };
    Link::new(Service::Untitled, kind, url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_link() {
        use Kind::{Album, Playlist, Track};
        use Service::{Soundcloud, Spotify, Untitled, YoutubeMusic};
        for (text, service, kind, url) in [
            ("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc", Spotify, Playlist, "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"),
            ("https://open.spotify.com/intl-de/album/xyz", Spotify, Album, "https://open.spotify.com/album/xyz"),
            ("spotify:track:abc", Spotify, Track, "https://open.spotify.com/track/abc"),
            ("https://music.youtube.com/playlist?list=PLx", YoutubeMusic, Playlist, "https://music.youtube.com/playlist?list=PLx"),
            ("https://www.youtube.com/watch?v=abc&list=PLx", YoutubeMusic, Playlist, "https://music.youtube.com/playlist?list=PLx"),
            ("https://youtu.be/abc", YoutubeMusic, Track, "https://music.youtube.com/watch?v=abc"),
            ("youtube.com/shorts/abc/", YoutubeMusic, Track, "https://music.youtube.com/watch?v=abc"),
            ("https://music.youtube.com/browse/MPREb_x", YoutubeMusic, Album, "https://music.youtube.com/browse/MPREb_x"),
            ("https://soundcloud.com/artist/track", Soundcloud, Track, "https://soundcloud.com/artist/track"),
            ("https://soundcloud.com/artist/sets/name", Soundcloud, Playlist, "https://soundcloud.com/artist/sets/name"),
            ("https://on.soundcloud.com/AbC12", Soundcloud, Playlist, "https://on.soundcloud.com/AbC12"),
            ("https://untitled.stream/library/project/AbCdEfGhIjKlMnOpQrStU", Untitled, Album, "https://untitled.stream/library/project/AbCdEfGhIjKlMnOpQrStU"),
            ("https://untitled.stream/library/project/AbCdEfGhIjKlMnOpQrStU/track/WxYzWxYzWxYzWxYz", Untitled, Track, "https://untitled.stream/library/project/AbCdEfGhIjKlMnOpQrStU/track/WxYzWxYzWxYzWxYz"),
            ("https://untitled.stream/library/track/QrStUvWxYzAbCdEfGhIjK", Untitled, Track, "https://untitled.stream/library/track/QrStUvWxYzAbCdEfGhIjK"),
            ("https://untitled.stream/library/track/QrStUvWxYzAbCdEfGhIjK/embed", Untitled, Track, "https://untitled.stream/library/track/QrStUvWxYzAbCdEfGhIjK"),
            ("https://untitled.stream/invite/abc123", Untitled, Playlist, "https://untitled.stream/invite/abc123"),
            ("  https://open.spotify.com/track/t1?utm_source=x&si=y  ", Spotify, Track, "https://open.spotify.com/track/t1"),
            ("https://music.youtube.com/watch?v=v1&feature=share", YoutubeMusic, Track, "https://music.youtube.com/watch?v=v1"),
            ("https://open.spotify.com/track/t1?si=%", Spotify, Track, "https://open.spotify.com/track/t1"),
        ] {
            assert_eq!(Link::detect(text), Some(Link { service, kind, url: url.into() }), "{text}");
        }
    }

    #[test]
    fn the_liked_songs_of_the_account() {
        let link = Link::detect("spotify:collection:tracks").unwrap();
        assert_eq!((link.service, link.kind, link.url.as_str()), (Service::Spotify, Kind::Playlist, "spotify:collection:tracks"));
    }

    #[test]
    fn what_is_no_link() {
        for text in ["not a link", "https://example.com/playlist/1", "", "https://music.youtube.com/watch?v=%zz", "https://music.youtube.com/watch?v=abc%26list%3Devil", "https://soundcloud.com/discover/x", "ftp://youtu.be/abc"] {
            assert_eq!(Link::detect(text), None, "{text}");
        }
    }
}
