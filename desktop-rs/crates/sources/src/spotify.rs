// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/spotify/{SpotifyImporter,SpotifyLibrary}.kt (GPL-3.0).
// Modified for blossom, 2026: blossom's ImportedPlaylist with durations and albums; albums and single tracks; playlists
// of any size; signed-in private playlists and Liked Songs; the token from the account's cookie; in Rust.
//! Spotify playlists, albums and songs. Public links need no sign-in: the embed page carries the item (its first 100
//! songs) and an anonymous token, and the web player's GraphQL has the rest.

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac;
use regex_lite::Regex;
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{Value, json};

use crate::import::{ImportError, ImportedPlaylist, ImportedTrack};
use crate::json::{list, object, string, whole};
use crate::{Error, PlaylistOrigin};

const SERVICE: &str = "Spotify";
/// Stands for the Liked Songs of the account.
pub const LIKED_SONGS: &str = "spotify:collection:tracks";
const EMBED_LIMIT: usize = 100;
const PAGE: usize = 100;
const FETCH_PLAYLIST: &str = "21ea11a6ac75a5f3e01fd365d29c18e0a4a8b7dc09f89bbb5d73910190c6acaf";
const FETCH_LIBRARY_TRACKS: &str = "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
const SIGN_IN_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct Spotify {
    open: String,
    api: String,
    http: Client,
    cookie: Box<dyn Fn() -> Option<String> + Send + Sync>,
    session: Mutex<Session>,
}

#[derive(Default)]
struct Session {
    /// The cookie it is for, the token, and until when it is good.
    token: Option<(String, String, Instant)>,
    secrets: Vec<Secret>,
}

impl Spotify {
    /// `cookie` is the account's `sp_dc`, if there is one.
    pub fn new(http: Client, cookie: impl Fn() -> Option<String> + Send + Sync + 'static) -> Self {
        Self { open: "https://open.spotify.com".into(), api: "https://api-partner.spotify.com".into(), http, cookie: Box::new(cookie), session: Mutex::default() }
    }

    pub fn import(&self, url: &str) -> Result<ImportedPlaylist, ImportError> {
        if url == LIKED_SONGS {
            return self.liked();
        }
        let (kind, id) = parse(url).ok_or(ImportError::NotFound)?;
        let origin = PlaylistOrigin { source: None, service: SERVICE.into(), url: format!("https://open.spotify.com/{kind}/{id}") };
        let page = self.embed(&kind, &id)?.ok_or(ImportError::NotFound)?;
        let Some(entity) = object(&page, &["props", "pageProps", "state", "data", "entity"]) else {
            // Private, or deleted. An account may still be able to read it.
            if kind != "playlist" {
                return Err(ImportError::NotFound);
            }
            let mut tracks = Vec::new();
            self.pages(&id, &self.signed_in()?, 0, &mut tracks)?;
            return Ok(ImportedPlaylist { name: SERVICE.into(), description: None, origin, tracks });
        };
        let name = string(entity, "name").or_else(|| string(entity, "title")).unwrap_or(SERVICE).to_owned();
        if kind == "track" {
            let track = ImportedTrack {
                title: name.clone(),
                artists: list(entity, "artists").iter().filter_map(|artist| string(artist, "name")).map(str::to_owned).collect(),
                duration_ms: whole(entity, "duration"),
                isrc: None,
                native: None,
                album: None,
                source_key: string(entity, "uri").map(str::to_owned),
            };
            return Ok(ImportedPlaylist { name, description: None, origin, tracks: vec![track] });
        }
        let album = (kind == "album").then_some(name.as_str());
        let raw = list(entity, "trackList");
        let mut tracks: Vec<ImportedTrack> = raw.iter().filter_map(|item| embedded(item, album)).collect();
        // The embed page stops at 100. What follows is counted from there, also if some could not be read.
        if kind == "playlist" && raw.len() >= EMBED_LIMIT {
            let token = object(&page, &["props", "pageProps", "state", "settings", "session"]).and_then(|session| string(session, "accessToken"));
            let token = token.ok_or_else(|| ImportError::Failed("Spotify gave no token to read past the first 100 songs".into()))?;
            self.pages(&id, &[("Authorization", format!("Bearer {token}"))], raw.len(), &mut tracks)?;
        }
        let description = string(entity, "subtitle").filter(|_| kind == "playlist").map(str::to_owned);
        Ok(ImportedPlaylist { name, description, origin, tracks })
    }

    /// Whether the cookie in use is good.
    pub fn is_signed_in(&self) -> bool {
        self.token().is_some()
    }

    fn embed(&self, kind: &str, id: &str) -> Result<Option<Value>, ImportError> {
        static NEXT_DATA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<script id="__NEXT_DATA__" type="application/json">(.*?)</script>"#).unwrap());
        let response = self.http.get(format!("{}/embed/{kind}/{id}", self.open)).header("User-Agent", USER_AGENT).send()?;
        if response.status() == 404 {
            return Ok(None);
        }
        let html = response.error_for_status()?.text()?;
        // Private items look like a page without data.
        let data = NEXT_DATA.captures(&html).and_then(|found| serde_json::from_str(&found[1]).ok());
        Ok(Some(data.unwrap_or_default()))
    }

    /// The songs of a playlist from `start` on.
    fn pages(&self, id: &str, headers: &[(&str, String)], start: usize, into: &mut Vec<ImportedTrack>) -> Result<(), ImportError> {
        let mut offset = start;
        loop {
            let variables = format!(r#"{{"uri":"spotify:playlist:{id}","offset":{offset},"limit":{PAGE},"enableWatchFeedEntrypoint":false}}"#);
            let extensions = format!(r#"{{"persistedQuery":{{"version":1,"sha256Hash":"{FETCH_PLAYLIST}"}}}}"#);
            let parameters = [("operationName", "fetchPlaylist"), ("variables", &variables), ("extensions", &extensions)];
            let answer = ask(self.http.get(format!("{}/pathfinder/v1/query", self.api)).query(&parameters), headers)?;
            let Some(content) = object(&answer, &["data", "playlistV2", "content"]) else { return Ok(()) };
            let items = list(content, "items");
            into.extend(items.iter().filter_map(|item| object(item, &["itemV2", "data"])).filter_map(queried));
            offset += items.len();
            if items.is_empty() || whole(content, "totalCount").is_none_or(|total| offset as i64 >= total) {
                return Ok(());
            }
        }
    }

    fn liked(&self) -> Result<ImportedPlaylist, ImportError> {
        let headers = self.signed_in()?;
        let (mut tracks, mut offset) = (Vec::new(), 0);
        loop {
            let body = json!({
                "variables": { "offset": offset, "limit": PAGE },
                "operationName": "fetchLibraryTracks",
                "extensions": { "persistedQuery": { "version": 1, "sha256Hash": FETCH_LIBRARY_TRACKS } },
            });
            let request = self.http.post(format!("{}/pathfinder/v2/query", self.api)).header("Content-Type", "application/json").body(body.to_string());
            let answer = ask(request, &headers)?;
            let Some(page) = object(&answer, &["data", "me", "library", "tracks"]) else { break };
            let items = list(page, "items");
            tracks.extend(items.iter().filter_map(|item| object(item, &["track", "data"])).filter_map(queried));
            offset += items.len();
            if items.is_empty() || whole(page, "totalCount").is_none_or(|total| offset as i64 >= total) {
                break;
            }
        }
        let origin = PlaylistOrigin { source: None, service: SERVICE.into(), url: LIKED_SONGS.into() };
        Ok(ImportedPlaylist { name: "Spotify Liked Songs".into(), description: None, origin, tracks })
    }

    fn signed_in(&self) -> Result<Vec<(&'static str, String)>, ImportError> {
        let token = self.token().ok_or(ImportError::NeedsLogin)?;
        let own = |text: &str| text.to_owned();
        Ok(vec![("Authorization", format!("Bearer {token}")), ("Origin", own("https://open.spotify.com")), ("Referer", own("https://open.spotify.com/"))])
    }

    /// `SpotifyCookieAuth.kt`: the token the web player gets for the cookie, with a one-time password made from a secret in
    /// its code. Spotify changes that secret, so the current ones are read from the player's scripts.
    fn token(&self) -> Option<String> {
        let mut session = self.session.lock().unwrap();
        let cookie = (self.cookie)().map(|cookie| cookie.trim().to_owned()).filter(|cookie| !cookie.is_empty());
        let Some(cookie) = cookie else {
            session.token = None;
            return None;
        };
        if let Some((for_cookie, token, until)) = &session.token
            && *for_cookie == cookie
            && *until > Instant::now() + Duration::from_secs(60)
        {
            return Some(token.clone());
        }
        if session.secrets.is_empty() {
            let mut secrets = self.scrape().unwrap_or_default();
            secrets.push(fallback());
            secrets.sort_by_key(|secret| std::cmp::Reverse(secret.version));
            secrets.dedup_by_key(|secret| secret.version);
            session.secrets = secrets;
        }
        let get = |address: String, cookie: Option<&str>| -> Option<Value> {
            let mut request = self.http.get(address).header("User-Agent", SIGN_IN_USER_AGENT).header("Accept", "application/json");
            if let Some(cookie) = cookie {
                request = request.header("Cookie", format!("sp_dc={cookie}"));
            }
            serde_json::from_slice(&request.send().ok()?.error_for_status().ok()?.bytes().ok()?).ok()
        };
        let server_ms = get(format!("{}/api/server-time", self.open), None).and_then(|answer| whole(&answer, "serverTime")).map(|seconds| seconds * 1000);
        for secret in session.secrets.iter().take(3) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
            let of_server = server_ms.map_or_else(|| "unavailable".into(), |ms| one_time_password(&secret.key(), ms));
            let mine = one_time_password(&secret.key(), now);
            let address = format!("{}/api/token?reason=init&productType=web-player&totp={mine}&totpServer={of_server}&totpVer={}", self.open, secret.version);
            let Some(answer) = get(address, Some(&cookie)) else { continue };
            let Some(token) = string(&answer, "accessToken") else { continue };
            // An anonymous token means the cookie is wrong or was signed out.
            if answer.get("isAnonymous").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let lasts = whole(&answer, "accessTokenExpirationTimestampMs").map_or(3_000_000, |until| until - now).max(0);
            session.token = Some((cookie, token.into(), Instant::now() + Duration::from_millis(lasts as u64)));
            return Some(token.into());
        }
        None
    }

    fn scrape(&self) -> Result<Vec<Secret>, Error> {
        static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https://open[a-z.-]*spotifycdn\.com/cdn/build/web-player/[^"']+\.js"#).unwrap());
        let text = |url: &str| Ok::<_, Error>(self.http.get(url).header("User-Agent", SIGN_IN_USER_AGENT).send()?.text()?);
        let page = text(&format!("{}/", self.open))?;
        let mut scripts: Vec<&str> = SCRIPT.find_iter(&page).map(|found| found.as_str()).collect();
        scripts.dedup();
        Ok(scripts.into_iter().filter_map(|script| text(script).ok()).flat_map(|script| secrets(&script)).collect())
    }
}

fn ask(request: RequestBuilder, headers: &[(&str, String)]) -> Result<Value, ImportError> {
    let request = request.header("User-Agent", USER_AGENT).header("App-platform", "WebPlayer").header("Accept", "application/json");
    let response = headers.iter().fold(request, |request, (name, value)| request.header(*name, value)).send()?;
    if response.status() == 401 {
        return Err(ImportError::NeedsLogin);
    }
    serde_json::from_slice(&response.error_for_status()?.bytes()?).map_err(|e| ImportError::Unsupported(format!("Spotify: {e}")))
}

/// What a link leads to: its kind and ID.
pub fn parse(url: &str) -> Option<(String, String)> {
    static URI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^spotify:(track|album|playlist):([A-Za-z0-9]+)$").unwrap());
    static WEB: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^https?://(?:open|play)\.spotify\.com/(?:intl-[a-z]{2}(?:-[a-z]{2})?/)?(track|album|playlist)/([A-Za-z0-9]+)").unwrap());
    let url = url.trim();
    let found = URI.captures(url).or_else(|| WEB.captures(url))?;
    Some((found[1].to_lowercase(), found[2].into()))
}

fn embedded(item: &Value, album: Option<&str>) -> Option<ImportedTrack> {
    let title = string(item, "title").or_else(|| string(item, "name"))?;
    // The page joins artists with commas, so "Tyler, The Creator" falls in two; the matcher copes with that.
    let artists = string(item, "subtitle").unwrap_or_default().split(", ").map(str::trim).filter(|name| !name.is_empty());
    Some(ImportedTrack {
        title: title.trim().into(),
        artists: artists.map(str::to_owned).collect(),
        duration_ms: whole(item, "duration"),
        isrc: None,
        native: None,
        album: album.map(str::to_owned),
        source_key: string(item, "uri").map(str::to_owned),
    })
}

fn queried(item: &Value) -> Option<ImportedTrack> {
    let title = string(item, "name").map(str::trim).filter(|title| !title.is_empty())?;
    let artists = object(item, &["artists"]).map_or(&[][..], |artists| list(artists, "items"));
    let length = object(item, &["trackDuration"]).or_else(|| object(item, &["duration"]));
    Some(ImportedTrack {
        title: title.into(),
        artists: artists.iter().filter_map(|artist| string(object(artist, &["profile"])?, "name")).map(str::to_owned).collect(),
        duration_ms: length.and_then(|length| whole(length, "totalMilliseconds")),
        isrc: None,
        native: None,
        album: object(item, &["albumOfTrack"]).and_then(|album| string(album, "name")).map(str::to_owned),
        source_key: string(item, "uri").map(str::to_owned),
    })
}

/// A secret as the web player ships it, and its number.
#[derive(Clone, Debug, PartialEq)]
struct Secret {
    raw: String,
    version: u32,
}

/// The one of 2026-11-25.
fn fallback() -> Secret {
    Secret { raw: ",7/*F(\"rLJ2oxaKL^f+E1xvP@N".into(), version: 61 }
}

impl Secret {
    /// Each character XOR its place (modulo 33, plus 9), the numbers written one after another.
    fn key(&self) -> String {
        self.raw.encode_utf16().enumerate().map(|(i, c)| (usize::from(c) ^ (i % 33 + 9)).to_string()).collect()
    }
}

fn secrets(script: &str) -> Vec<Secret> {
    static SECRET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\{secret:(?:'((?:\\.|[^'\\])*)'|"((?:\\.|[^"\\])*)"),version:(\d+)\}"#).unwrap());
    static ESCAPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(.)").unwrap());
    let read = |found: regex_lite::Captures| {
        let raw = found.get(1).or_else(|| found.get(2))?.as_str();
        Some(Secret { raw: ESCAPED.replace_all(raw, "$1").into_owned(), version: found[3].parse().ok()? })
    };
    SECRET.captures_iter(script).filter_map(read).collect()
}

/// RFC 6238 with SHA-1, steps of 30 seconds and 6 digits.
fn one_time_password(key: &str, at_ms: i64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key.as_bytes());
    let tag = hmac::sign(&key, &(at_ms / 1000 / 30).to_be_bytes());
    let bytes = tag.as_ref();
    let at = usize::from(bytes[bytes.len() - 1] & 15);
    let number = u32::from_be_bytes([bytes[at] & 0x7f, bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    format!("{:06}", number % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Server, client, ok, serve, status};

    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!("../../../../source/spotify/src/commonTest/resources/fixtures/spotify/", $name))
        };
    }

    fn spotify(cookie: Option<&'static str>) -> (Spotify, Server) {
        let server = serve(move |request, _| match request.url.path() {
            "/embed/playlist/FixturePlaylist000000" => ok(fixture!("embed_playlist.html")),
            "/embed/album/4LH4d3cOWNNsVw41Gqt2kv" => ok(fixture!("embed_album.html")),
            "/embed/track/0VjIjW4GlUZAMYd2vXMi3b" => ok(fixture!("embed_track.html")),
            "/embed/playlist/BusyPlaylist0000000000" => status(429),
            "/embed/playlist/PrivatePlaylist0000000" => ok("<html><body>no data</body></html>"),
            "/api/server-time" => ok(r#"{"serverTime":1764000000}"#),
            "/api/token" => {
                assert_eq!(request.query("totpServer").as_deref(), Some("592788"));
                ok(format!(r#"{{"accessToken":"MINE","isAnonymous":{}}}"#, request.header("cookie") != Some("sp_dc=good")))
            }
            "/pathfinder/v1/query" => {
                let variables: Value = serde_json::from_str(&request.query("variables").unwrap()).unwrap();
                match variables["offset"].as_i64() {
                    Some(100) => ok(fixture!("pathfinder_playlist_100.json")),
                    Some(200) => ok(fixture!("pathfinder_playlist_200.json")),
                    _ => ok("{}"),
                }
            }
            _ => status(404),
        });
        let mut spotify = Spotify::new(client(), move || cookie.map(str::to_owned));
        (spotify.open, spotify.api) = (server.base.clone(), server.base.clone());
        (spotify, server)
    }

    #[test]
    fn a_playlist_of_several_pages() {
        let (spotify, server) = spotify(None);
        let found = spotify.import("https://open.spotify.com/playlist/FixturePlaylist000000").unwrap();
        assert_eq!((found.name.as_str(), found.tracks.len()), ("Fixture 80s", 250));
        let first = &found.tracks[0];
        assert_eq!((first.title.as_str(), first.artists.join(","), first.duration_ms), ("Thriller", "Michael Jackson".into(), Some(358_807)));
        assert_eq!((found.tracks[100].title.as_str(), found.tracks[249].title.as_str()), ("Fixture Track 101", "Fixture Track 250"));
        let keys: std::collections::HashSet<_> = found.tracks.iter().map(|track| &track.source_key).collect();
        assert_eq!(keys.len(), 250);
        let requests = server.requests.lock().unwrap();
        let query = requests.iter().find(|request| request.url.path() == "/pathfinder/v1/query").unwrap();
        assert_eq!(query.header("authorization"), Some("Bearer FAKE_ANON_TOKEN"));
    }

    #[test]
    fn albums_and_songs() {
        let (spotify, _server) = spotify(None);
        let album = spotify.import("https://open.spotify.com/album/4LH4d3cOWNNsVw41Gqt2kv").unwrap();
        assert!(album.tracks.len() >= 9 && album.tracks.iter().all(|track| track.album.as_ref() == Some(&album.name)));
        assert_eq!(album.tracks[0].title, "Speak to Me");
        let one = spotify.import("spotify:track:0VjIjW4GlUZAMYd2vXMi3b").unwrap().tracks.pop().unwrap();
        assert_eq!((one.title.as_str(), one.artists.join(","), one.duration_ms), ("Blinding Lights", "The Weeknd".into(), Some(200_040)));
    }

    #[test]
    fn private_deleted_and_busy() {
        let (guest, _server) = spotify(None);
        let import = |id: &str| guest.import(&format!("https://open.spotify.com/playlist/{id}"));
        assert_eq!(import("PrivatePlaylist0000000"), Err(ImportError::NeedsLogin));
        assert_eq!(import("DeletedPlaylist0000000"), Err(ImportError::NotFound));
        assert!(matches!(import("BusyPlaylist0000000000"), Err(ImportError::Failed(_))));
        let (stale, _server) = spotify(Some("signed out"));
        assert!(!stale.is_signed_in());
        let (member, server) = spotify(Some(" good "));
        assert!(member.is_signed_in() && member.import("https://open.spotify.com/playlist/PrivatePlaylist0000000").is_ok());
        assert_eq!(server.requests.lock().unwrap().iter().filter(|request| request.url.path() == "/api/token").count(), 1, "the token is kept");
    }

    #[test]
    fn links() {
        assert!(parse("https://open.spotify.com/intl-de/playlist/abc?si=x").is_some() && parse("spotify:album:abc").is_some());
        assert!(parse("https://music.youtube.com/playlist?list=PL").is_none());
    }

    #[test]
    fn one_time_passwords() {
        // RFC 6238, appendix B, at 59 seconds.
        assert_eq!(one_time_password("12345678901234567890", 59_000), "287082");
        assert!(fallback().key().starts_with("37613638753845989388"));
        assert_eq!(one_time_password(&fallback().key(), 1_764_000_000_000), "592788");
    }

    #[test]
    fn secrets_are_read_from_the_script() {
        let script = r#"let ej=[{secret:',7/*F("rLJ2oxaKL^f+E1xvP@N',version:61},{secret:'OmE{ZA.J^":0FG\\Uz?[@WW',version:60},{secret:"{iOFn;4}<1PFYKPV?5{%u14]M>/V0hDH",version:59}].map(e=>e)"#;
        let found = secrets(script);
        assert_eq!(found.iter().map(|secret| secret.version).collect::<Vec<_>>(), [61, 60, 59]);
        assert_eq!((&found[0], found[1].raw.as_str()), (&fallback(), "OmE{ZA.J^\":0FG\\Uz?[@WW"));
    }
}
