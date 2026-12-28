// SPDX-License-Identifier: AGPL-3.0-or-later
//! Last.fm and ListenBrainz: what plays now, and every song that was listened to for long enough.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use blossom_sources::Track;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Last.fm's rule, used for both: longer than 30 s, played for half its length or 4 minutes, whichever is first.
pub fn should_scrobble(duration_ms: i64, played_ms: i64) -> bool {
    duration_ms > 30_000 && played_ms >= (duration_ms / 2).min(240_000)
}

/// `ScrobbleTrack`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_ms: i64,
}

impl From<&Track> for Song {
    fn from(track: &Track) -> Self {
        Self { artist: track.artist_names(), title: track.title.clone(), album: track.album.as_ref().map(|album| album.title.clone()), duration_ms: track.duration_ms }
    }
}

/// A listen that is over, with when it began.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scrobble {
    pub track: Song,
    /// Milliseconds since 1970; written as the Kotlin app does, "2027-01-15T08:00:00Z".
    #[serde(with = "instant")]
    pub started_at: i64,
}

mod instant {
    use jiff::Timestamp;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(ms: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&Timestamp::from_millisecond(*ms).map_err(serde::ser::Error::custom)?)
    }

    pub fn deserialize<'a, D: Deserializer<'a>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse::<Timestamp>().map(Timestamp::as_millisecond).map_err(D::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    LastFm,
    ListenBrainz,
}

/// A listen that some services still have to hear about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub scrobble: Scrobble,
    pub pending: BTreeSet<Service>,
    #[serde(default, skip_serializing_if = "is_zero")]
    tries: usize,
}

fn is_zero(tries: &usize) -> bool {
    *tries == 0
}

/// A listen that can't be sent is tried again after each of these, and then given up.
const PAUSES: [Duration; 5] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600), Duration::from_secs(1_800), Duration::from_secs(3_600)];
const MAX_ITEMS: usize = 5_000;

/// Listens waiting to be sent. They survive restarts and days without a network.
#[derive(Debug, Default)]
pub struct Queue {
    items: Vec<Item>,
}

impl Queue {
    pub fn decode(json: &str) -> Self {
        Self { items: serde_json::from_str(json).unwrap_or_default() }
    }

    /// None if nothing waits.
    pub fn encode(&self) -> Option<String> {
        (!self.items.is_empty()).then(|| json!(self.items).to_string())
    }

    pub fn add(&mut self, scrobble: Scrobble, services: BTreeSet<Service>) {
        if !services.is_empty() {
            self.items.push(Item { scrobble, pending: services, tries: 0 });
            let over = self.items.len().saturating_sub(MAX_ITEMS);
            self.items.drain(..over);
        }
    }

    /// The oldest listen is sent first.
    pub fn next(&self) -> Option<Item> {
        self.items.iter().min_by_key(|item| item.scrobble.started_at).cloned()
    }

    /// Takes note of who heard about `item`. Returns how long to wait before the next one is sent.
    pub fn sent(&mut self, item: &Item, to: &BTreeSet<Service>) -> Duration {
        let Some(at) = self.items.iter().position(|other| other == item) else { return Duration::ZERO };
        let mut item = self.items.remove(at);
        item.pending.retain(|service| !to.contains(service));
        item.tries += 1;
        if item.pending.is_empty() || item.tries >= PAUSES.len() {
            return Duration::ZERO;
        }
        let pause = PAUSES[item.tries - 1];
        self.items.push(item);
        pause
    }
}

#[derive(Debug)]
pub struct Failed(pub String);

impl From<reqwest::Error> for Failed {
    fn from(e: reqwest::Error) -> Self {
        // Without the address: it can hold a key.
        Self(e.without_url().to_string())
    }
}

/// Last.fm's API 2.0: signed requests. Signing in goes through the browser: [`LastFm::token`], then the user approves it
/// at [`LastFm::address`], then [`LastFm::session`].
pub struct LastFm {
    http: Client,
    endpoint: String,
    key: String,
    secret: String,
}

impl LastFm {
    pub fn new(http: Client) -> Self {
        let (key, secret) = (crate::keys::LASTFM_API_KEY.into(), crate::keys::LASTFM_API_SECRET.into());
        Self { http, endpoint: "https://ws.audioscrobbler.com/2.0/".into(), key, secret }
    }

    fn sign(&self, parameters: &BTreeMap<String, String>) -> String {
        let text: String = parameters.iter().flat_map(|(name, value)| [name.as_str(), value]).chain([self.secret.as_str()]).collect();
        format!("{:x}", md5::compute(text))
    }

    fn call(&self, method: &str, mut parameters: BTreeMap<String, String>) -> Result<Value, Failed> {
        parameters.insert("method".into(), method.into());
        parameters.insert("api_key".into(), self.key.clone());
        parameters.insert("api_sig".into(), self.sign(&parameters));
        parameters.insert("format".into(), "json".into());
        let request = self.http.post(&self.endpoint).header("User-Agent", "blossom (https://github.com/velosako3/blossom)");
        let body = request.form(&parameters).send()?.text()?;
        let answer: Value = serde_json::from_str(&body).map_err(|_| Failed("Last.fm: unreadable answer".into()))?;
        match answer.get("error") {
            Some(code) => Err(Failed(format!("Last.fm {code}: {}", answer["message"].as_str().unwrap_or_default()))),
            None => Ok(answer),
        }
    }

    pub fn token(&self) -> Result<String, Failed> {
        let answer = self.call("auth.getToken", BTreeMap::new())?;
        answer["token"].as_str().map(str::to_owned).ok_or_else(|| Failed("Last.fm: no token".into()))
    }

    pub fn address(&self, token: &str) -> String {
        format!("https://www.last.fm/api/auth/?api_key={}&token={token}", self.key)
    }

    /// The session's key and the user's name, once the token was approved.
    pub fn session(&self, token: &str) -> Result<(String, String), Failed> {
        let answer = self.call("auth.getSession", BTreeMap::from([("token".into(), token.into())]))?;
        let session = |name: &str| answer["session"][name].as_str().map(str::to_owned);
        session("key").zip(session("name")).ok_or_else(|| Failed("Last.fm: no session".into()))
    }

    pub fn now_playing(&self, song: &Song, session: &str) -> Result<(), Failed> {
        let mut parameters = about(song, "");
        parameters.insert("sk".into(), session.into());
        self.call("track.updateNowPlaying", parameters).map(drop)
    }

    pub fn scrobble(&self, item: &Scrobble, session: &str) -> Result<(), Failed> {
        let mut parameters = about(&item.track, "[0]");
        parameters.insert("timestamp[0]".into(), (item.started_at / 1000).to_string());
        parameters.insert("sk".into(), session.into());
        self.call("track.scrobble", parameters).map(drop)
    }
}

fn about(song: &Song, suffix: &str) -> BTreeMap<String, String> {
    let mut parameters = BTreeMap::from([(format!("artist{suffix}"), song.artist.clone()), (format!("track{suffix}"), song.title.clone())]);
    if let Some(album) = &song.album {
        parameters.insert(format!("album{suffix}"), album.clone());
    }
    if song.duration_ms > 0 {
        parameters.insert(format!("duration{suffix}"), (song.duration_ms / 1000).to_string());
    }
    parameters
}

/// ListenBrainz's `submit-listens`, with the token the user pasted.
pub struct ListenBrainz {
    http: Client,
    endpoint: String,
}

impl ListenBrainz {
    pub fn new(http: Client) -> Self {
        Self { http, endpoint: "https://api.listenbrainz.org/1/".into() }
    }

    fn submit(&self, kind: &str, listen: Value, token: &str) -> Result<(), Failed> {
        let request = self.http.post(format!("{}submit-listens", self.endpoint)).header("Authorization", format!("Token {token}"));
        let body = json!({ "listen_type": kind, "payload": [listen] }).to_string();
        request.header("Content-Type", "application/json").body(body).send()?.error_for_status()?;
        Ok(())
    }

    pub fn now_playing(&self, song: &Song, token: &str) -> Result<(), Failed> {
        self.submit("playing_now", json!({ "track_metadata": metadata(song) }), token)
    }

    pub fn scrobble(&self, item: &Scrobble, token: &str) -> Result<(), Failed> {
        self.submit("single", json!({ "listened_at": item.started_at / 1000, "track_metadata": metadata(&item.track) }), token)
    }
}

fn metadata(song: &Song) -> Value {
    let mut more = json!({ "media_player": "blossom", "submission_client": "blossom" });
    if song.duration_ms > 0 {
        more["duration_ms"] = song.duration_ms.into();
    }
    let mut about = json!({ "artist_name": song.artist, "track_name": song.title, "additional_info": more });
    if let Some(album) = &song.album {
        about["release_name"] = album.as_str().into();
    }
    about
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{client, serve};

    fn item(n: i64) -> Scrobble {
        Scrobble { track: Song { artist: format!("Artist {n}"), title: format!("Song {n}"), album: None, duration_ms: 200_000 }, started_at: n * 1_000_000 }
    }

    #[test]
    fn last_fms_rule() {
        assert!(should_scrobble(31_000, 16_000));
        assert!(!should_scrobble(30_000, 30_000));
        assert!(should_scrobble(600_000, 240_000));
        assert!(!should_scrobble(600_000, 239_000));
        assert!(!should_scrobble(200_000, 99_000));
    }

    #[test]
    fn listens_go_out_in_order_and_are_kept_until_then() {
        let one = BTreeSet::from([Service::LastFm]);
        let mut queue = Queue::default();
        for n in [2, 3, 1] {
            queue.add(item(n), one.clone());
        }
        queue.add(item(4), BTreeSet::new());
        let mut queue = Queue::decode(&queue.encode().unwrap());
        let first = queue.next().unwrap();
        assert_eq!(queue.sent(&first, &BTreeSet::new()), PAUSES[0], "the first try failed");
        let mut sent = Vec::new();
        while let Some(next) = queue.next() {
            assert_eq!(queue.sent(&next, &one), Duration::ZERO);
            sent.push(next.scrobble.track.title);
        }
        assert_eq!(sent, ["Song 1", "Song 2", "Song 3"]);
        assert_eq!(queue.encode(), None);
    }

    #[test]
    fn each_service_hears_of_a_listen_once() {
        let mut queue = Queue::default();
        queue.add(item(1), [Service::LastFm, Service::ListenBrainz].into());
        queue.sent(&queue.next().unwrap(), &[Service::ListenBrainz].into());
        assert_eq!(queue.next().unwrap().pending, [Service::LastFm].into());
    }

    #[test]
    fn a_listen_is_given_up_after_five_tries() {
        let mut queue = Queue::default();
        queue.add(item(1), [Service::LastFm].into());
        let pauses: Vec<Duration> = std::iter::from_fn(|| queue.next().map(|next| queue.sent(&next, &BTreeSet::new()))).collect();
        assert_eq!(pauses, [&PAUSES[..4], &[Duration::ZERO]].concat());
    }

    #[test]
    fn reads_the_queue_of_the_kotlin_app() {
        let json = r#"[{"scrobble":{"track":{"artist":"A","title":"S","album":null,"durationMs":200000},"startedAt":"2027-01-15T08:00:00Z"},"pending":["lastfm","listenbrainz"]},
            {"scrobble":{"track":{"artist":"A","title":"T","album":"B","durationMs":1},"startedAt":"2027-01-15T08:00:00.125Z"},"pending":["lastfm"],"tries":2}]"#;
        let queue = Queue::decode(json);
        assert_eq!((queue.items.len(), queue.items[0].scrobble.started_at, queue.items[1].tries), (2, 1_800_000_000_000, 2));
        assert_eq!(serde_json::from_str::<Value>(&queue.encode().unwrap()).unwrap(), serde_json::from_str::<Value>(json).unwrap());
    }

    #[test]
    fn last_fm_signs_and_posts_a_listen() {
        let (endpoint, requests) = serve(r#"{"scrobbles":{"@attr":{"accepted":1,"ignored":0}}}"#);
        let last_fm = LastFm { http: client(), endpoint, key: "KEY".into(), secret: "SECRET".into() };
        let song = Song { artist: "Artist A".into(), title: "Song A".into(), album: Some("Album".into()), duration_ms: 200_000 };
        last_fm.scrobble(&Scrobble { track: song, started_at: 1_800_000_000_000 }, "SESSION").unwrap();
        let request = requests.recv().unwrap();
        // The MD5 of the sorted parameters (without the format) and the secret, computed independently.
        for part in ["method=track.scrobble", "format=json", "api_sig=6cb18f7b6e822baf1d7635564df4545a", "sk=SESSION"] {
            assert!(request.body.split('&').any(|other| other == part), "{part} in {}", request.body);
        }
        assert!(request.header("user-agent").starts_with("blossom"));
    }

    #[test]
    fn last_fms_errors_are_errors() {
        let (endpoint, _requests) = serve(r#"{"error":9,"message":"Invalid session key"}"#);
        let last_fm = LastFm { http: client(), endpoint, key: "KEY".into(), secret: "SECRET".into() };
        assert_eq!(last_fm.now_playing(&item(1).track, "SESSION").unwrap_err().0, "Last.fm 9: Invalid session key");
    }

    #[test]
    fn listenbrainz_gets_a_single_listen() {
        let (base, requests) = serve(r#"{"status":"ok"}"#);
        let listenbrainz = ListenBrainz { http: client(), endpoint: format!("{base}/1/") };
        let song = Song { artist: "Artist \"A\"".into(), title: "Song".into(), album: Some("Album".into()), duration_ms: 200_000 };
        listenbrainz.scrobble(&Scrobble { track: song, started_at: 1_800_000_000_000 }, "TOKEN").unwrap();
        let request = requests.recv().unwrap();
        assert_eq!((request.path.as_str(), request.header("authorization")), ("/1/submit-listens", "Token TOKEN"));
        let body: Value = serde_json::from_str(&request.body).unwrap();
        let listen = &body["payload"][0];
        assert_eq!((&body["listen_type"], &listen["listened_at"]), (&json!("single"), &json!(1_800_000_000)));
        assert_eq!(listen["track_metadata"]["artist_name"], "Artist \"A\"");
    }
}
