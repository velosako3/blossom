// SPDX-License-Identifier: AGPL-3.0-or-later
//! `InnerTubeYouTubeSource.kt`: plain YouTube uploads (not YouTube Music), where re-uploads of leaks end up.

use reqwest::blocking::Client;
use serde_json::{Value, json};

use crate::json::{list, number, string};
use crate::{ArtistRef, Error, SourceKind, Track, TrackId};

const WEB_VERSION: &str = "2.20251120.01.00";
/// The "Videos" filter chip.
const VIDEOS_ONLY: &str = "EgIQAQ%3D%3D";

pub struct YouTube {
    http: Client,
}

impl YouTube {
    pub fn new(http: Client) -> Self {
        Self { http }
    }

    pub fn search(&self, query: &str) -> Result<Vec<Track>, Error> {
        let body = json!({
            "context": { "client": { "clientName": "WEB", "clientVersion": WEB_VERSION, "hl": "en", "gl": "US" } },
            "query": query,
            "params": VIDEOS_ONLY,
        });
        let request = self.http.post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false").header("Content-Type", "application/json");
        let request = request.header("X-Youtube-Client-Name", "1").header("X-Youtube-Client-Version", WEB_VERSION);
        let answer = request.body(body.to_string()).send()?.error_for_status()?.bytes()?;
        Ok(parse(&serde_json::from_slice(&answer).map_err(|e| Error::Failed(format!("YouTube: {e}")))?))
    }
}

/// Every `videoRenderer`, wherever YouTube nests them this month.
fn parse(root: &Value) -> Vec<Track> {
    let mut seen = std::collections::HashSet::new();
    crate::ytm::json::collect(root, "videoRenderer").into_iter().filter_map(video).filter(|track| seen.insert(track.id.clone())).collect()
}

fn text(value: Option<&Value>) -> Option<String> {
    let value = value?;
    string(value, "simpleText").map(str::to_owned).or_else(|| {
        value.get("runs")?;
        Some(list(value, "runs").iter().filter_map(|run| string(run, "text")).collect())
    })
}

fn video(video: &Value) -> Option<Track> {
    let length = text(video.get("lengthText")).unwrap_or_default();
    let seconds = length.split(':').filter_map(|part| part.trim().parse::<i64>().ok()).fold(0, |all, part| all * 60 + part);
    let thumbnails = video.get("thumbnail").map_or(&[][..], |thumbnail| list(thumbnail, "thumbnails"));
    let widest = thumbnails.iter().max_by_key(|picture| number(picture, "width").unwrap_or_default() as i64);
    Some(Track {
        id: TrackId::new(SourceKind::Youtube, string(video, "videoId").filter(|id| !id.is_empty())?),
        title: text(video.get("title"))?,
        artists: vec![ArtistRef::named(text(video.get("ownerText").or_else(|| video.get("longBylineText"))).unwrap_or_else(|| "Unknown artist".into()))],
        album: None,
        duration_ms: seconds * 1000,
        artwork_url: widest.and_then(|picture| string(picture, "url")).map(|url| url.split('?').next().unwrap_or(url).to_owned()),
        explicit: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_are_found_wherever_they_are() {
        let video = json!({ "videoRenderer": {
            "videoId": "abc", "title": { "runs": [{ "text": "Some " }, { "text": "leak" }] }, "ownerText": { "runs": [{ "text": "Up" }] },
            "lengthText": { "simpleText": "1:02:03" },
            "thumbnail": { "thumbnails": [{ "url": "https://i/s.jpg?x=1", "width": 100 }, { "url": "https://i/b.jpg?x=1", "width": 700 }] },
        } });
        let found = parse(&json!({ "contents": [{ "deep": [video, video] }, { "videoRenderer": { "title": {} } }] }));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id.as_str(), found[0].title.as_str(), found[0].duration_ms), ("yt:abc", "Some leak", 3_723_000));
        assert_eq!((found[0].artist_names().as_str(), found[0].artwork_url.as_deref()), ("Up", Some("https://i/b.jpg")));
    }
}
