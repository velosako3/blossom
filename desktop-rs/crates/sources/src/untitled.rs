// SPDX-License-Identifier: AGPL-3.0-or-later
//! untitled.stream's public page data and storage signing, as its web player uses them. No account: links are public; a
//! private or removed one answers 204. Cloudflare in front of the site challenges unknown user agents, so every request
//! carries a desktop browser's.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use regex_lite::Regex;
use reqwest::blocking::Client;
use serde_json::Value;
use url::Url;

use crate::import::{ImportError, ImportedPlaylist, ImportedTrack};
use crate::json::{list, number, object, string, whole};
use crate::{AlbumRef, ArtistRef, Error, PlaylistOrigin, SourceKind, StreamInfo, Track, TrackId};

const BASE: &str = "https://untitled.stream";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
/// Each song of a project would otherwise fetch it again.
const REMEMBERED: Duration = Duration::from_secs(600);

#[derive(Debug, PartialEq)]
pub enum Link {
    Project(String),
    /// A song inside a project has no page of its own.
    Track { slug: String, project: Option<String> },
    /// Leads somewhere only by its redirect.
    Invite(String),
}

impl Link {
    pub fn parse(url: &str) -> Option<Self> {
        static PROJECT_TRACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/library/project/([A-Za-z0-9]{10,40})/track/([A-Za-z0-9]{10,40})(?:/embed)?/?$").unwrap());
        static PROJECT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/library/project/([A-Za-z0-9]{10,40})(?:/embed)?/?$").unwrap());
        static TRACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/library/track/([A-Za-z0-9]{10,40})(?:/embed)?/?$").unwrap());
        static EMBED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/embed/([A-Za-z0-9]{10,40})/?$").unwrap());
        static INVITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/invite/([A-Za-z0-9_-]+)/?$").unwrap());
        let url = Url::parse(url.trim()).ok()?;
        let host = url.host_str()?;
        if host.strip_prefix("www.").unwrap_or(host) != "untitled.stream" {
            return None;
        }
        let path = url.path();
        if let Some(found) = PROJECT_TRACK.captures(path) {
            return Some(Self::Track { slug: found[2].into(), project: Some(found[1].into()) });
        }
        let one = |pattern: &Regex| pattern.captures(path).map(|found| found[1].to_owned());
        one(&PROJECT).map(Self::Project).or_else(|| one(&TRACK).or_else(|| one(&EMBED)).map(|slug| Self::Track { slug, project: None })).or_else(|| one(&INVITE).map(Self::Invite))
    }
}

enum Trouble {
    /// Private, removed or never there.
    Gone,
    Failed(String),
}

impl From<reqwest::Error> for Trouble {
    fn from(e: reqwest::Error) -> Self {
        Self::Failed(Error::from(e).to_string())
    }
}

impl From<Trouble> for Error {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Gone => Error::Unavailable("the untitled link is private or was removed".into()),
            Trouble::Failed(why) => Error::Failed(why),
        }
    }
}

impl From<Trouble> for ImportError {
    fn from(trouble: Trouble) -> Self {
        Error::from(trouble).into()
    }
}

pub struct Untitled {
    base: String,
    http: Client,
    projects: Mutex<HashMap<String, (Instant, Arc<Value>)>>,
}

impl Untitled {
    pub fn new(http: Client) -> Self {
        Self::at(BASE, http)
    }

    fn at(base: &str, http: Client) -> Self {
        Self { base: base.into(), http, projects: Mutex::default() }
    }

    /// None if it is gone; trouble with the network is an error.
    pub fn track(&self, id: &str) -> Result<Option<Track>, Error> {
        let found = self.data(id).and_then(|(project, data)| {
            let Some(slug) = project else { return Ok(track(&data, None, None, None)) };
            let page = self.project(slug)?;
            let about = page.get("project").unwrap_or(&Value::Null);
            Ok(track(&data, Some(slug), string(about, "title"), string(about, "artwork_signed_url")))
        });
        match found {
            Err(Trouble::Gone) => Ok(None),
            found => Ok(found?),
        }
    }

    pub fn stream(&self, id: &str) -> Result<StreamInfo, Error> {
        let data = self.data(id)?.1;
        // The transcoded MP3 if there is one, else what was uploaded.
        let transcoded = string(&data, "audio_fallback_url").filter(|_| string(&data, "transcoding_state") == Some("transcoded"));
        let storage = transcoded.or_else(|| string(&data, "audio_url")).ok_or_else(|| Error::Unavailable("no audio".into()))?;
        let (url, lifetime) = self.signed(storage)?;
        let kind = storage.rsplit('.').next().unwrap_or_default().to_lowercase();
        let mime_type = if kind == "mp3" { "audio/mpeg".into() } else { format!("audio/{kind}") };
        let headers = vec![("User-Agent".into(), USER_AGENT.into())];
        Ok(StreamInfo { url, headers, mime_type, bitrate_kbps: None, expires_at: Some(SystemTime::now() + lifetime) })
    }

    pub fn import(&self, url: &str) -> Result<ImportedPlaylist, ImportError> {
        let origin = |url: String| PlaylistOrigin { source: Some(SourceKind::Untitled), service: "untitled".into(), url };
        match Link::parse(url).ok_or(ImportError::NotFound)? {
            Link::Invite(code) => {
                let response = self.http.get(format!("{}/invite/{code}", self.base)).header("User-Agent", USER_AGENT).send()?;
                match Link::parse(response.url().as_str()).ok_or(ImportError::NotFound)? {
                    Link::Invite(_) => Err(ImportError::NotFound),
                    _ => self.import(response.url().as_str()),
                }
            }
            Link::Project(slug) => {
                let page = self.project(&slug)?;
                let about = object(&page, &["project"]).ok_or(ImportError::NotFound)?;
                let title = string(about, "title").unwrap_or_default();
                let songs = list(&page, "tracks").iter().filter_map(|data| track(data, Some(&slug), Some(title), string(about, "artwork_signed_url")));
                Ok(ImportedPlaylist {
                    name: title.into(),
                    description: string(about, "username").map(str::to_owned),
                    origin: origin(format!("{BASE}/library/project/{slug}")),
                    tracks: songs.map(ImportedTrack::from).collect(),
                })
            }
            Link::Track { slug, project } => {
                let id = project.as_ref().map_or_else(|| slug.clone(), |project| format!("{project}/{slug}"));
                let track = self.track(&id)?.ok_or(ImportError::NotFound)?;
                let address = project.map_or_else(|| format!("{BASE}/library/track/{slug}"), |project| format!("{BASE}/library/project/{project}/track/{slug}"));
                Ok(ImportedPlaylist { name: track.title.clone(), description: None, origin: origin(address), tracks: vec![track.into()] })
            }
        }
    }

    /// The data of a song. One inside a project is called `<project>/<song>` and is found in the project.
    fn data<'a>(&self, id: &'a str) -> Result<(Option<&'a str>, Value), Trouble> {
        let Some((project, slug)) = id.split_once('/') else {
            let page = self.page(&format!("/library/track/{id}"), "routes/library.track.$trackSlug")?;
            return Ok((None, object(&page, &["track"]).ok_or(Trouble::Gone)?.clone()));
        };
        let page = self.project(project)?;
        let found = list(&page, "tracks").iter().find(|track| string(track, "slug") == Some(slug));
        Ok((Some(project), found.ok_or(Trouble::Gone)?.clone()))
    }

    fn project(&self, slug: &str) -> Result<Arc<Value>, Trouble> {
        if let Some((at, data)) = self.projects.lock().unwrap().get(slug)
            && at.elapsed() < REMEMBERED
        {
            return Ok(data.clone());
        }
        let page = self.page(&format!("/library/project/{slug}"), "routes/library.project.$projectSlug")?;
        let data = Arc::new(object(&page, &["project"]).ok_or(Trouble::Gone)?.clone());
        let mut projects = self.projects.lock().unwrap();
        projects.retain(|_, (at, _)| at.elapsed() < REMEMBERED);
        projects.insert(slug.into(), (Instant::now(), data.clone()));
        Ok(data)
    }

    fn page(&self, path: &str, route: &str) -> Result<Value, Trouble> {
        self.get(Url::parse_with_params(&format!("{}{path}", self.base), [("_data", route)]).map_err(|e| Trouble::Failed(e.to_string()))?)
    }

    /// An address that works for a while for `https://…/storage/v1/object/<bucket>/<path>`, and for how long.
    fn signed(&self, storage: &str) -> Result<(String, Duration), Trouble> {
        let bad = || Trouble::Failed("not a storage address".into());
        let rest = storage.split_once("/storage/v1/object/").ok_or_else(bad)?.1;
        let (bucket, path) = rest.split('?').next().unwrap_or(rest).split_once('/').filter(|(bucket, path)| !bucket.is_empty() && !path.is_empty()).ok_or_else(bad)?;
        let mut url = Url::parse(&format!("{}/api/storage/buckets", self.base)).map_err(|_| bad())?;
        // The path is one segment, its slashes escaped, as untitled's own player sends it.
        url.path_segments_mut().map_err(|()| bad())?.extend([bucket, "objects", path, "signedUrl"]);
        url.query_pairs_mut().append_pair("durationInSeconds", "3600").append_pair("cacheBufferInSeconds", "300");
        let answer = self.get(url)?;
        let signed = string(&answer, "url").ok_or_else(|| Trouble::Failed("no signed address".into()))?;
        Ok((signed.into(), Duration::from_millis(whole(&answer, "expiresInMs").unwrap_or(3_600_000).max(0) as u64)))
    }

    fn get(&self, url: Url) -> Result<Value, Trouble> {
        let mut request = self.http.get(url.clone()).header("User-Agent", USER_AGENT);
        if url.path().starts_with("/api/") {
            request = request.header("Content-Type", "application/json");
        }
        let response = request.send()?;
        match response.status().as_u16() {
            // Page data needs no account, so 401 and 403 mean a private or revoked link.
            204 | 401 | 403 | 404 => return Err(Trouble::Gone),
            200..=299 => {}
            code => return Err(Trouble::Failed(format!("untitled HTTP {code}"))),
        }
        if response.url().path().starts_with("/login") {
            return Err(Trouble::Gone);
        }
        let body = response.bytes()?;
        if body.trim_ascii().is_empty() {
            return Err(Trouble::Gone);
        }
        serde_json::from_slice(&body).map_err(|e| Trouble::Failed(format!("untitled: {e}")))
    }
}

/// `untitled:<song>` on its own, `untitled:<project>/<song>` inside a project; who uploaded it as the artist, the
/// project as the album. Names stay exactly as they are.
fn track(data: &Value, project_slug: Option<&str>, project: Option<&str>, project_artwork: Option<&str>) -> Option<Track> {
    let slug = string(data, "slug").filter(|slug| !slug.is_empty())?;
    let id = project_slug.map_or_else(|| slug.to_owned(), |project| format!("{project}/{slug}"));
    Some(Track {
        id: TrackId::new(SourceKind::Untitled, &id),
        title: string(data, "title")?.into(),
        artists: string(data, "username").map(ArtistRef::named).into_iter().collect(),
        album: project.map(|title| AlbumRef { id: None, title: title.into() }),
        duration_ms: (number(data, "duration").unwrap_or_default() * 1000.0) as i64,
        artwork_url: string(data, "artwork_signed_url").or(project_artwork).map(str::to_owned),
        explicit: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Server, client, ok, serve, status};

    const PROJECT: &str = include_str!("../../../../source/untitled/src/commonTest/resources/fixtures/project_data.json");
    const TRACK: &str = include_str!("../../../../source/untitled/src/commonTest/resources/fixtures/track_data.json");
    const SIGNED: &str = include_str!("../../../../source/untitled/src/commonTest/resources/fixtures/signed_url.json");

    fn untitled() -> (Untitled, Server) {
        let server = serve(|request, _| {
            let path = request.url.path();
            let data = request.query("_data");
            match path {
                "/library/project/WKbtDE6kGZpDiPCFdcERF" if data.as_deref() == Some("routes/library.project.$projectSlug") => ok(PROJECT),
                "/library/track/WJw8irtvzDf939v5mbbbb" if data.as_deref() == Some("routes/library.track.$trackSlug") => ok(TRACK),
                "/library/track/LockedLockedLocked1234" => status(403),
                "/library/track/BrokenBrokenBroken1234" => status(503),
                path if path.starts_with("/library/") => status(204),
                path if path.starts_with("/api/storage/buckets/private-transcoded-audio/objects/") && path.ends_with("/signedUrl") => ok(SIGNED),
                _ => status(404),
            }
        });
        (Untitled::at(&server.base, client()), server)
    }

    #[test]
    fn every_kind_of_link() {
        let track = |slug: &str, project: Option<&str>| Some(Link::Track { slug: slug.into(), project: project.map(str::to_owned) });
        let project = || Some(Link::Project("AbCdEfGhIjKlMnOpQrStU".into()));
        for (url, link) in [
            ("https://untitled.stream/library/project/AbCdEfGhIjKlMnOpQrStU?ref=x", project()),
            ("https://www.untitled.stream/library/project/AbCdEfGhIjKlMnOpQrStU/track/WxYzWxYzWxYzWxYz12345", track("WxYzWxYzWxYzWxYz12345", Some("AbCdEfGhIjKlMnOpQrStU"))),
            ("https://untitled.stream/library/track/QrStUvWxYzAbCdEfGhIjK", track("QrStUvWxYzAbCdEfGhIjK", None)),
            ("https://untitled.stream/library/track/QrStUvWxYzAbCdEfGhIjK/embed", track("QrStUvWxYzAbCdEfGhIjK", None)),
            ("https://untitled.stream/library/project/AbCdEfGhIjKlMnOpQrStU/embed", project()),
            ("https://untitled.stream/embed/QrStUvWxYzAbCdEfGhIjK", track("QrStUvWxYzAbCdEfGhIjK", None)),
            ("https://untitled.stream/invite/abc123", Some(Link::Invite("abc123".into()))),
            ("https://example.com/library/track/QrStUvWxYzAbCdEfGhIjK", None),
        ] {
            assert_eq!(Link::parse(url), link, "{url}");
        }
    }

    #[test]
    fn a_project_keeps_its_names() {
        let (untitled, server) = untitled();
        let found = untitled.import("https://untitled.stream/library/project/WKbtDE6kGZpDiPCFdcERF").unwrap();
        assert_eq!((found.name.as_str(), found.tracks.len()), ("Fake Project (Yedits) ✦", 5));
        let first = &found.tracks[0];
        let native = first.native.as_ref().unwrap();
        assert_eq!((first.title.as_str(), native.title.as_str()), ("Kanye West – Never Abandon Your Family (Yedit)", "Kanye West – Never Abandon Your Family (Yedit)"));
        assert_eq!(native.id.as_str(), "untitled:WKbtDE6kGZpDiPCFdcERF/m8JUcKkHnVm6vMGpnsNZG");
        assert_eq!(first.artists, ["fake_uploader"]);
        let one = untitled.import("https://untitled.stream/library/project/WKbtDE6kGZpDiPCFdcERF/track/m8JUcKkHnVm6vMGpnsNZG").unwrap();
        assert_eq!(one.tracks[0].native.as_ref().unwrap().id, native.id);
        let requests = server.requests.lock().unwrap();
        assert_eq!(requests.len(), 1, "the project is remembered");
        assert!(requests[0].header("user-agent").unwrap().starts_with("Mozilla/5.0 ("));
    }

    #[test]
    fn streams_are_signed() {
        let (untitled, _server) = untitled();
        let stream = untitled.stream("WJw8irtvzDf939v5mbbbb").unwrap();
        assert!(stream.url.contains("token=") && stream.expires_at.is_some());
        assert_eq!(stream.mime_type, "audio/mpeg");
        let id = "WKbtDE6kGZpDiPCFdcERF/m8JUcKkHnVm6vMGpnsNZG";
        assert!(untitled.stream(id).unwrap().url.contains("token="));
        assert_eq!(untitled.track(id).unwrap().unwrap().title, "Kanye West – Never Abandon Your Family (Yedit)");
    }

    #[test]
    fn what_is_gone_is_not_an_outage() {
        let (untitled, _server) = untitled();
        assert!(matches!(untitled.stream("GoneGoneGoneGoneGone1"), Err(Error::Unavailable(_))));
        assert_eq!(untitled.track("GoneGoneGoneGoneGone1").unwrap(), None);
        assert_eq!(untitled.track("LockedLockedLocked1234").unwrap(), None);
        assert!(matches!(untitled.track("BrokenBrokenBroken1234"), Err(Error::Failed(_))));
    }
}
