// SPDX-License-Identifier: AGPL-3.0-or-later
//! `TrackerHosts.kt` and `TrackerLinks.kt`: what a tracker's link plays as. Every host here serves the file itself:
//! - pillows.su `/f/<hash>` from `api.pillows.su/api/download/<hash>`
//! - imgur.gg `/f/<id>` from the `cdnUrl` of `imgur.gg/api/file/<id>`
//! - pixeldrain `/u/<id>` from `/api/file/<id>`, `/d/<id>` from `/api/filesystem/<id>`
//! - music.froste.lol `/song/<id>/…` from `/song/<id>/download`
//! - archive.org `/download/…`, juicewrldapi.com and plain audio files as they are

use std::sync::LazyLock;

use regex_lite::Regex;
use reqwest::blocking::Client;
use serde_json::Value;

use super::USER_AGENT;
use crate::json::string;
use crate::untitled::Link;
use crate::{Error, SourceKind, StreamInfo, TrackId};

static PILLOWS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/f/([0-9a-fA-F]{16,64})").unwrap());
static IMGUR_GG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/f/([A-Za-z0-9_-]+)").unwrap());
static PIXELDRAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/([ud])/([A-Za-z0-9]+)").unwrap());
static FROSTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/song/([0-9a-fA-F]{16,64})").unwrap());
static AUDIO_FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(mp3|m4a|aac|flac|wav|ogg|opus)(?:[?#].*)?$").unwrap());

pub struct Hosts {
    http: Client,
}

impl Hosts {
    pub fn new(http: Client) -> Self {
        Self { http }
    }

    pub fn stream(&self, link: &str) -> Result<StreamInfo, Error> {
        let gone = |why: &str| Error::Unavailable(why.into());
        let url = normalize(link).ok_or_else(|| gone("not a link"))?;
        let one = |pattern: &Regex, why| pattern.captures(&url).map(|found| found[1].to_owned()).ok_or_else(|| gone(why));
        let (address, mime_type) = match host(&url).as_str() {
            "pillows.su" => (format!("https://api.pillows.su/api/download/{}", one(&PILLOWS, "a pillows.su link without a file")?), "audio/mpeg".into()),
            "imgur.gg" => {
                let id = one(&IMGUR_GG, "an imgur.gg link without a file")?;
                let response = self.http.get(format!("https://imgur.gg/api/file/{id}")).send()?;
                if matches!(response.status().as_u16(), 404 | 410) {
                    return Err(gone("the file was removed"));
                }
                let answer: Value = serde_json::from_slice(&response.error_for_status()?.bytes()?).map_err(|e| Error::Failed(format!("imgur.gg: {e}")))?;
                let file = string(&answer, "cdnUrl").ok_or_else(|| gone("the imgur.gg file has no download"))?;
                (file.to_owned(), string(&answer, "type").unwrap_or_else(|| mime_type(file)).to_owned())
            }
            "pixeldrain.com" => {
                let found = PIXELDRAIN.captures(&url).ok_or_else(|| gone("a pixeldrain list, not a file"))?;
                let api = if &found[1] == "d" { "filesystem" } else { "file" };
                (format!("https://pixeldrain.com/api/{api}/{}", &found[2]), mime_type(&url).to_owned())
            }
            "music.froste.lol" => (format!("https://music.froste.lol/song/{}/download", one(&FROSTE, "a froste link without a song")?), "audio/mpeg".into()),
            _ => (url.clone(), mime_type(&url).to_owned()),
        };
        Ok(StreamInfo { url: address, headers: vec![("User-Agent".into(), USER_AGENT.into())], mime_type, bitrate_kbps: None, expires_at: None })
    }
}

fn mime_type(url: &str) -> &'static str {
    match AUDIO_FILE.captures(url).map(|found| found[1].to_lowercase()).as_deref() {
        Some("m4a" | "aac") => "audio/mp4",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("opus") => "audio/ogg; codecs=opus",
        _ => "audio/mpeg",
    }
}

fn can_stream(url: &str, host: &str) -> bool {
    match host {
        "pillows.su" => PILLOWS.is_match(url),
        "imgur.gg" => IMGUR_GG.is_match(url),
        "pixeldrain.com" => PIXELDRAIN.is_match(url),
        "music.froste.lol" => FROSTE.is_match(url),
        "juicewrldapi.com" => true,
        "archive.org" => url.contains("/download/") && AUDIO_FILE.is_match(url),
        _ => url.split_once("://").and_then(|(_, rest)| rest.split_once('/')).is_some_and(|(_, path)| AUDIO_FILE.is_match(path)),
    }
}

/// The song a tracker's link plays as. Links to untitled and YouTube play through those; others keep their address. A
/// tweet, an article or a picture is none.
pub fn track_id(raw: &str) -> Option<TrackId> {
    let url = normalize(raw)?;
    let host = host(&url);
    if let Some(Link::Track { slug, project }) = Link::parse(&url) {
        return Some(TrackId::new(SourceKind::Untitled, &project.map_or_else(|| slug.clone(), |project| format!("{project}/{slug}"))));
    }
    if let Some(video) = youtube(&url, &host) {
        return Some(TrackId::new(SourceKind::Youtube, &video));
    }
    can_stream(&url, &host).then(|| TrackId::new(SourceKind::Tracker, &url))
}

/// pillowcase.su was renamed.
pub fn normalize(raw: &str) -> Option<String> {
    let url = raw.trim();
    let is_link = url.starts_with("http://") || url.starts_with("https://");
    is_link.then(|| url.replace("://pillowcase.su/", "://pillows.su/").replace("://www.pillowcase.su/", "://pillows.su/"))
}

fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default().to_lowercase();
    host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
}

fn youtube(url: &str, host: &str) -> Option<String> {
    static WATCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[?&]v=([A-Za-z0-9_-]{11})").unwrap());
    static SHORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^https?://(?:www\.)?youtu\.be/([A-Za-z0-9_-]{11})").unwrap());
    let pattern = match host {
        "youtu.be" => &SHORT,
        "youtube.com" | "m.youtube.com" | "music.youtube.com" => &WATCH,
        _ => return None,
    };
    pattern.captures(url).map(|found| found[1].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_that_play() {
        let id = |url| track_id(url).map(|id| id.as_str().to_owned());
        assert_eq!(id("https://untitled.stream/library/track/abcdefghij12").as_deref(), Some("untitled:abcdefghij12"));
        assert_eq!(id("https://untitled.stream/library/project/proj1234567/track/abcdefghij12").as_deref(), Some("untitled:proj1234567/abcdefghij12"));
        assert_eq!(id("https://youtu.be/ze-Bcx39V14?t=276").as_deref(), Some("yt:ze-Bcx39V14"));
        for link in ["https://pixeldrain.com/u/6FnzgMMM", "http://music.froste.lol/song/45a8b27e78a1ef66c36d98a7a89c1496/play", "https://archive.org/download/item/01%20Song.mp3"] {
            assert_eq!(id(link), Some(format!("tk:{link}")));
        }
        for link in ["https://pixeldrain.com/l/abcdef", "https://www.complex.com/music/article", "https://i.ibb.co/42MyTwK/grad.jpg", "song.mp3"] {
            assert_eq!(id(link), None, "{link}");
        }
    }

    #[test]
    fn where_the_files_are() {
        let hosts = Hosts::new(crate::testing::client());
        let stream = |link| hosts.stream(link).map(|stream| (stream.url, stream.mime_type)).unwrap();
        assert_eq!(stream("https://pillowcase.su/f/1c9a56f5a295f8080d01b6d2ce14a697"), ("https://api.pillows.su/api/download/1c9a56f5a295f8080d01b6d2ce14a697".into(), "audio/mpeg".into()));
        assert_eq!(stream("https://pixeldrain.com/d/abc").0, "https://pixeldrain.com/api/filesystem/abc");
        assert_eq!(stream("https://archive.org/download/x/a.FLAC").1, "audio/flac");
        assert!(matches!(hosts.stream("https://pixeldrain.com/l/abc"), Err(Error::Unavailable(_))));
    }
}
