// SPDX-License-Identifier: AGPL-3.0-or-later
//! SoundCloud's public web API (api-v2), as the website uses it, without an account. The website's `client_id` is read
//! from its scripts, and read again when the API stops accepting it.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use regex_lite::Regex;
use reqwest::blocking::Client;
use serde_json::Value;
use url::Url;

use crate::import::{ImportError, ImportedPlaylist, ImportedTrack};
use crate::json::{list, object, string, whole};
use crate::{ArtistRef, Error, PlaylistOrigin, SourceKind, StreamInfo, Track, TrackId};

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
/// Signed addresses last a while; asking again before the hour is cheap.
const LIFETIME: Duration = Duration::from_secs(50 * 60);

pub struct SoundCloud {
    web: String,
    api: String,
    short: String,
    http: Client,
    client_id: Mutex<Option<String>>,
}

impl SoundCloud {
    pub fn new(http: Client) -> Self {
        let (web, api, short) = ("https://soundcloud.com", "https://api-v2.soundcloud.com", "https://on.soundcloud.com");
        Self { web: web.into(), api: api.into(), short: short.into(), http, client_id: Mutex::default() }
    }

    pub fn search(&self, query: &str) -> Result<Vec<Track>, Error> {
        let found = self.api("/search/tracks", &[("q", query), ("limit", "30")])?.unwrap_or_default();
        Ok(list(&found, "collection").iter().filter(|song| !is_preview(song)).filter_map(track).collect())
    }

    /// None only when the song is gone; trouble with the network is an error.
    pub fn track(&self, id: &str) -> Result<Option<Track>, Error> {
        Ok(self.api(&format!("/tracks/{id}"), &[])?.as_ref().and_then(track))
    }

    pub fn stream(&self, id: &str) -> Result<StreamInfo, Error> {
        let gone = |why: &str| Error::Unavailable(why.into());
        let song = self.api(&format!("/tracks/{id}"), &[])?.ok_or_else(|| gone("removed from SoundCloud"))?;
        if is_preview(&song) {
            return Err(gone("only a preview without Go+"));
        }
        static BITRATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)k").unwrap());
        let all = transcodings(&song);
        let chosen = choose(&all).ok_or_else(|| gone("no stream"))?;
        let url = self.stream_url(chosen.url, string(&song, "track_authorization"))?;
        let hls = chosen.protocol == "hls";
        Ok(StreamInfo {
            url,
            headers: Vec::new(),
            mime_type: if hls { "application/vnd.apple.mpegurl" } else { chosen.mime_type.split(';').next().unwrap_or_default() }.into(),
            bitrate_kbps: BITRATE.captures(chosen.preset).and_then(|found| found[1].parse().ok()),
            expires_at: Some(SystemTime::now() + LIFETIME),
        })
    }

    pub fn import(&self, url: &str) -> Result<ImportedPlaylist, ImportError> {
        let canonical = self.canonical(url)?;
        let item = self.api("/resolve", &[("url", &canonical)])?.ok_or(ImportError::NotFound)?;
        let origin = PlaylistOrigin { source: Some(SourceKind::Soundcloud), service: "SoundCloud".into(), url: canonical };
        let name = string(&item, "title").unwrap_or_default().to_owned();
        match string(&item, "kind") {
            Some("track") => Ok(ImportedPlaylist { name, description: None, origin, tracks: vec![imported(&item)] }),
            Some("playlist" | "system-playlist") => {
                // Sets give their first few songs in full and of the rest only the IDs.
                let songs = list(&item, "tracks");
                let is_full = |song: &Value| string(song, "title").is_some();
                let missing: Vec<String> = songs.iter().filter(|song| !is_full(song)).filter_map(|song| whole(song, "id")).map(|id| id.to_string()).collect();
                let mut fetched = HashMap::new();
                for ids in missing.chunks(50) {
                    let answer = self.api("/tracks", &[("ids", &ids.join(","))])?.unwrap_or_default();
                    fetched.extend(answer.as_array().into_iter().flatten().filter_map(|song| Some((whole(song, "id")?, song.clone()))));
                }
                let find = |song: &Value| if is_full(song) { Some(imported(song)) } else { fetched.get(&whole(song, "id")?).map(imported) };
                let description = object(&item, &["user"]).and_then(|user| string(user, "username")).map(str::to_owned);
                Ok(ImportedPlaylist { name, description, origin, tracks: songs.iter().filter_map(find).collect() })
            }
            _ => Err(ImportError::NotFound),
        }
    }

    /// Follows short links and drops what only tracks who shared it.
    fn canonical(&self, url: &str) -> Result<String, ImportError> {
        let unreadable = |e: url::ParseError| ImportError::Unsupported(e.to_string());
        let mut url = Url::parse(url.trim()).map_err(unreadable)?;
        if url.host_str() == Some("on.soundcloud.com") {
            // Only here a redirect is wanted, not where it leads.
            let http = Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(30)).build()?;
            let response = http.get(format!("{}/{}", self.short, url.path().trim_matches('/'))).header("User-Agent", USER_AGENT).send()?;
            let to = response.headers().get("Location").and_then(|to| to.to_str().ok());
            let to = to.ok_or_else(|| ImportError::Failed(format!("the short link led nowhere ({})", response.status())))?;
            url = url.join(to).map_err(unreadable)?;
        }
        Ok(format!("https://soundcloud.com{}", url.path().trim_end_matches('/')))
    }

    /// `rejected` is the ID the API just refused, so that of several callers only one looks for the new one.
    fn client_id(&self, rejected: Option<&str>) -> Result<String, Error> {
        static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<script crossorigin src="([^"]+\.js)""#).unwrap());
        static CLIENT_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"client_id\s*:\s*"([A-Za-z0-9]{32})""#).unwrap());
        let mut known = self.client_id.lock().unwrap();
        if let Some(id) = known.as_deref().filter(|id| Some(*id) != rejected) {
            return Ok(id.into());
        }
        let text = |url: &str| Ok::<_, Error>(self.http.get(url).header("User-Agent", USER_AGENT).send()?.error_for_status()?.text()?);
        let home = text(&format!("{}/", self.web))?;
        let scripts: Vec<&str> = SCRIPT.captures_iter(&home).map(|found| found.get(1).expect("a group").as_str()).collect();
        // It is in one of the last.
        for script in scripts.into_iter().rev() {
            if let Some(found) = CLIENT_ID.captures(&text(script)?) {
                return Ok(known.insert(found[1].into()).clone());
            }
        }
        Err(Error::Failed("SoundCloud's client ID was not found".into()))
    }

    /// None if it is not there. Tried again once with a new ID.
    fn get(&self, address: &str, parameters: &[(&str, &str)]) -> Result<Option<Value>, Error> {
        let mut rejected: Option<String> = None;
        loop {
            let id = self.client_id(rejected.as_deref())?;
            let request = self.http.get(address).query(parameters).query(&[("client_id", &id)]).header("User-Agent", USER_AGENT);
            let response = request.send()?;
            match response.status().as_u16() {
                401 | 403 if rejected.is_none() => rejected = Some(id),
                404 => return Ok(None),
                200..=299 => return serde_json::from_slice(&response.bytes()?).map(Some).map_err(|e| Error::Failed(format!("SoundCloud: {e}"))),
                code => return Err(Error::Failed(format!("SoundCloud HTTP {code}"))),
            }
        }
    }

    fn api(&self, path: &str, parameters: &[(&str, &str)]) -> Result<Option<Value>, Error> {
        self.get(&format!("{}{path}", self.api), parameters)
    }

    fn stream_url(&self, transcoding: &str, authorization: Option<&str>) -> Result<String, Error> {
        let parameters: Vec<(&str, &str)> = authorization.map(|key| ("track_authorization", key)).into_iter().collect();
        let answer = self.get(transcoding, &parameters)?;
        answer.as_ref().and_then(|answer| string(answer, "url")).map(str::to_owned).ok_or_else(|| Error::Failed("SoundCloud gave no stream".into()))
    }
}

/// One way to stream a song.
struct Transcoding<'a> {
    url: &'a str,
    preset: &'a str,
    protocol: &'a str,
    mime_type: &'a str,
    snipped: bool,
}

fn transcodings(song: &Value) -> Vec<Transcoding<'_>> {
    let all = object(song, &["media"]).map_or(&[][..], |media| list(media, "transcodings"));
    all.iter().filter_map(transcoding).collect()
}

fn transcoding(way: &Value) -> Option<Transcoding<'_>> {
    let format = way.get("format").unwrap_or(&Value::Null);
    Some(Transcoding {
        url: string(way, "url")?,
        preset: string(way, "preset").unwrap_or_default(),
        protocol: string(format, "protocol").unwrap_or_default(),
        mime_type: string(format, "mime_type").unwrap_or_default(),
        snipped: way.get("snipped").and_then(Value::as_bool).unwrap_or_default(),
    })
}

/// Plain files of MP3 or Opus first, then HLS, never a preview of 30 seconds.
fn choose<'a, 'b>(all: &'b [Transcoding<'a>]) -> Option<&'b Transcoding<'a>> {
    let rank = |way: &Transcoding| {
        let is = |kind| way.mime_type.contains(kind);
        match way.protocol {
            "progressive" if is("mpeg") || is("opus") || is("ogg") => 0,
            "progressive" => 1,
            "hls" if is("mp4") => 2,
            "hls" => 3,
            _ => 9,
        }
    };
    all.iter().filter(|way| !way.snipped && rank(way) < 9).min_by_key(|way| rank(way))
}

/// Without a Go+ subscription only 30 seconds play.
fn is_preview(song: &Value) -> bool {
    let ways = transcodings(song);
    string(song, "policy") == Some("SNIP") || (!ways.is_empty() && ways.iter().all(|way| way.snipped))
}

fn artist(song: &Value) -> String {
    let given = object(song, &["publisher_metadata"]).and_then(|about| string(about, "artist")).filter(|name| !name.trim().is_empty());
    given.or_else(|| object(song, &["user"]).and_then(|user| string(user, "username"))).unwrap_or_default().into()
}

fn track(song: &Value) -> Option<Track> {
    let picture = string(song, "artwork_url").or_else(|| object(song, &["user"]).and_then(|user| string(user, "avatar_url")));
    Some(Track {
        id: TrackId::new(SourceKind::Soundcloud, &whole(song, "id")?.to_string()),
        title: string(song, "title")?.into(),
        artists: vec![ArtistRef::named(artist(song))],
        album: None,
        duration_ms: whole(song, "full_duration").or_else(|| whole(song, "duration")).unwrap_or_default(),
        // "-large" is 100 pixels wide; there is one of 500.
        artwork_url: picture.map(|url| url.replace("-large.", "-t500x500.")),
        explicit: false,
    })
}

fn imported(song: &Value) -> ImportedTrack {
    let about = song.get("publisher_metadata").unwrap_or(&Value::Null);
    ImportedTrack {
        title: string(song, "title").unwrap_or_default().into(),
        artists: Some(artist(song)).filter(|name| !name.trim().is_empty()).into_iter().collect(),
        duration_ms: whole(song, "full_duration").or_else(|| whole(song, "duration")),
        isrc: string(about, "isrc").map(str::to_owned),
        // Previews are looked for on YouTube Music.
        native: if is_preview(song) { None } else { track(song) },
        album: string(about, "album_title").map(str::to_owned),
        source_key: whole(song, "id").map(|id| format!("sc:{id}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Answer, Server, client, ok, serve, status};

    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!("../../../../source/soundcloud/src/commonTest/resources/fixtures/soundcloud/", $name))
        };
    }

    fn soundcloud() -> (SoundCloud, Server) {
        let server = serve(|request, base| {
            let path = request.url.path();
            let ok = |body: &str| ok(body.replace("{API}", base).replace("{WEB}", base));
            if ["/resolve", "/tracks", "/media", "/search"].iter().any(|start| path.starts_with(start)) && request.query("client_id").as_deref() != Some("FAKECLIENTID0000000000000000FAKE") {
                return status(401);
            }
            match path {
                "/" => ok(fixture!("home.html")),
                "/assets/49-def.js" => ok(fixture!("app.js")),
                "/assets/0-abc.js" => ok("var x=1;"),
                "/AbC12" => Answer { status: 302, location: Some("https://soundcloud.com/newpunjabisongs2027/sets/study-lofi?si=x&utm_source=clipboard"), body: String::new() },
                "/resolve" => match request.query("url").as_deref() {
                    Some("https://soundcloud.com/newpunjabisongs2027/sets/study-lofi") => ok(fixture!("set.json")),
                    Some("https://soundcloud.com/some/snippet") => ok(fixture!("snip_track.json")),
                    _ => status(404),
                },
                "/tracks" => ok(fixture!("tracks_by_ids.json")),
                "/tracks/404" => status(404),
                path if path.starts_with("/tracks/") => ok(fixture!("mixed_track.json")),
                path if path.starts_with("/media/") => ok(&format!(r#"{{"url":"https://cf-media.example/{}.mp3"}}"#, path.rsplit('/').next().unwrap())),
                _ => status(404),
            }
        });
        let at = || server.base.clone();
        (SoundCloud { web: at(), api: at(), short: at(), http: client(), client_id: Mutex::default() }, server)
    }

    #[test]
    fn a_set_comes_whole_and_in_order() {
        let (soundcloud, _server) = soundcloud();
        *soundcloud.client_id.lock().unwrap() = Some("an old one".into());
        let found = soundcloud.import("https://soundcloud.com/newpunjabisongs2027/sets/study-lofi").unwrap();
        assert_eq!((found.tracks.len(), found.origin.service.as_str()), (7, "SoundCloud"));
        for song in &found.tracks {
            assert_eq!(song.native.as_ref().unwrap().id.kind(), SourceKind::Soundcloud);
            assert!(!song.title.trim().is_empty() && song.duration_ms.unwrap() > 0);
        }
        assert_eq!(soundcloud.import("https://soundcloud.com/a/b"), Err(ImportError::NotFound));
    }

    #[test]
    fn a_short_link_is_followed() {
        let (soundcloud, _server) = soundcloud();
        assert_eq!(soundcloud.canonical("https://on.soundcloud.com/AbC12").unwrap(), "https://soundcloud.com/newpunjabisongs2027/sets/study-lofi");
    }

    #[test]
    fn a_preview_is_left_to_the_matcher() {
        let (soundcloud, _server) = soundcloud();
        let song = soundcloud.import("https://soundcloud.com/some/snippet").unwrap().tracks.pop().unwrap();
        assert!(song.native.is_none() && song.duration_ms.unwrap() > 30_000, "the length of the whole song");
    }

    #[test]
    fn plain_files_come_before_hls() {
        let (soundcloud, server) = soundcloud();
        let stream = soundcloud.stream("123").unwrap();
        assert_eq!((stream.mime_type.as_str(), stream.url.as_str()), ("audio/mpeg", "https://cf-media.example/progressive.mp3"));
        assert!(server.requests.lock().unwrap().iter().any(|request| request.url.path().ends_with("/stream/progressive")));
        let way = |url, preset, protocol, mime_type, snipped| Transcoding { url, preset, protocol, mime_type, snipped };
        let hls = [way("u2", "abr_sq", "hls", "audio/mpegurl", false), way("u1", "aac_160k", "hls", "audio/mp4; codecs=\"mp4a.40.2\"", false)];
        assert_eq!(choose(&hls).unwrap().url, "u1");
        assert!(choose(&[way("u3", "mp3_0_0", "progressive", "audio/mpeg", true)]).is_none());
        assert_eq!(soundcloud.track("404").unwrap(), None);
    }
}
