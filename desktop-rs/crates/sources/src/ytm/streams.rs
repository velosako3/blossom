// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/innertube/{StreamResolver,PlayerClient}.kt, and from
// InnerTubeX (https://github.com/MetrolistGroup/innertubex) v0.12.0, src/commonMain/kotlin/com/metrolist/innertubex/
// {models/YouTubeClient,extraction/FormatSelectors,extraction/InnerTubeExtractor}.kt (both GPL-3.0).
// Modified for blossom, 2026: only the client InnerTubeX is left with when no PoToken can be minted; in Rust. The second
// way sends what NewPipeExtractor (https://github.com/TeamNewPipe/NewPipeExtractor) v0.27.1 (GPL-3.0) sends.
//! From a video ID to a stream address. Nothing is returned before a ranged request has fetched real audio from it.
//!
//! InnerTubeX, asked the way blossom's desktop app asks it (no PoToken, no SABR, no HLS), sends exactly one kind of
//! player request: visionOS 0.1 with a visitor ID. Its addresses are ready to use, without running YouTube's script.
//!
//! NewPipe is the failsafe, as in the Kotlin app. It asks as a newer visionOS with a visitor ID made for that client, and
//! has been answered where the first request was taken for a bot's. What it sends was recorded from the Kotlin app.

use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use base64::Engine;
use reqwest::Url;
use reqwest::blocking::Client as Http;
use serde_json::{Value, json};

use super::client::{Client, WEB_USER_AGENT, with_retry};
use super::json::Json;
use crate::model::{AudioQuality, Error, StreamInfo};

const PLAYER: &str = "https://music.youtube.com/youtubei/v1/player?prettyPrint=false";
const CLIENT_NAME: &str = "VISIONOS";
const CLIENT_ID: &str = "101";
const CLIENT_VERSION: &str = "0.1";
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15";
/// NewPipe's visionOS, whose language and country are always these.
const NEWPIPE_VISITOR: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const NEWPIPE_PLAYER: &str = "https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false";
const NEWPIPE_USER_AGENT: &str = "com.google.visionos.youtube/1.04(RealityDevice17,1; U; CPU visionOS 26_6_0 like Mac OS X; GB)";
const FIELDS: &str = "playabilityStatus(status,reason,desktopLegacyAgeGateReason),streamingData(formats(itag,url,mimeType,bitrate,averageBitrate,width,height,contentLength,quality,audioQuality,approxDurationMs,audioSampleRate,audioChannels,loudnessDb,lastModified,xtags,audioTrack,isDrc,signatureCipher,drmFamilies,drmTrackType),adaptiveFormats(itag,url,mimeType,bitrate,averageBitrate,width,height,contentLength,quality,audioQuality,approxDurationMs,audioSampleRate,audioChannels,loudnessDb,lastModified,xtags,audioTrack,isDrc,signatureCipher,drmFamilies,drmTrackType),expiresInSeconds,hlsManifestUrl,dashManifestUrl,serverAbrStreamingUrl,drmParams,licenseInfos),videoDetails(videoId,title,author,channelId,lengthSeconds,musicVideoType,viewCount,thumbnail,isLiveContent),playbackTracking(videostatsPlaybackUrl,videostatsWatchtimeUrl,atrUrl,videostatsScheduledFlushWalltimeSeconds,videostatsDefaultFlushIntervalSeconds),playerConfig(audioConfig(loudnessDb,perceptualLoudnessDb),mediaCommonConfig(mediaUstreamerRequestConfig(videoPlaybackUstreamerConfig)))";
const PROBE_BYTES: u64 = 16 * 1024;
const FALLBACK_LIFETIME: Duration = Duration::from_secs(5 * 3600);

pub struct Streams {
    http: Http,
    client: Arc<Client>,
}

impl Streams {
    pub fn new(http: Http, client: Arc<Client>) -> Self {
        Self { http, client }
    }

    pub fn resolve(&self, video: &str, quality: AudioQuality) -> Result<StreamInfo, Error> {
        let first = self.player(video).and_then(|player| self.playable(&player, quality, None));
        first.or_else(|_| self.playable(&self.newpipe_player(video)?, quality, Some(WEB_USER_AGENT)))
    }

    /// The stream to play, once its audio could be fetched as `agent`.
    fn playable(&self, player: &Value, quality: AudioQuality, agent: Option<&str>) -> Result<StreamInfo, Error> {
        let mut found = pick(player, quality)?;
        found.headers = agent.map(|agent| ("User-Agent".into(), agent.into())).into_iter().collect();
        self.probe(&found).map_err(|why| Error::Failed(format!("YouTube's audio server refused the stream: {why}")))?;
        Ok(found)
    }

    fn newpipe_player(&self, video: &str) -> Result<Value, Error> {
        let mut body = json!({
            "context": {
                "client": {
                    "clientName": CLIENT_NAME, "clientVersion": "1.04", "clientScreen": "WATCH", "platform": "MOBILE",
                    "deviceMake": "Apple", "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.6.0.23O770",
                    "hl": "en-GB", "gl": "GB", "utcOffsetMinutes": 0,
                },
                "request": { "internalExperimentFlags": [], "useSsl": true },
                "user": { "lockedSafetyMode": false },
            },
        });
        let ask = |url: &str, body: &Value| -> Result<Value, Error> {
            let send = || {
                let request = self.http.post(url).header("User-Agent", NEWPIPE_USER_AGENT).header("X-Goog-Api-Format-Version", "2");
                let request = request.header("Content-Type", "application/json").header("Accept-Language", "en-GB, en;q=0.9");
                request.body(body.to_string()).send()?.error_for_status()?.bytes()
            };
            serde_json::from_slice(&with_retry(send)?).map_err(|e| Error::Failed(format!("YouTube's player: {e}")))
        };
        let answer = ask(NEWPIPE_VISITOR, &body)?;
        let visitor = Some(&answer).o("responseContext").s("visitorData").ok_or_else(|| Error::Failed("YouTube gave no visitor ID".into()))?;
        body["context"]["client"]["visitorData"] = visitor.into();
        body["videoId"] = video.into();
        body["cpn"] = nonce(16).into();
        body["contentCheckOk"] = true.into();
        body["racyCheckOk"] = true.into();
        ask(&format!("{NEWPIPE_PLAYER}&t={}&id={video}", nonce(12)), &body)
    }

    fn player(&self, video: &str) -> Result<Value, Error> {
        let visitor = self.client.ensure_visitor_data().ok_or_else(|| Error::Failed("YouTube gave no visitor ID".into()))?;
        let (language, region) = (self.client.language(), self.client.region());
        let body = json!({
            "context": {
                "client": {
                    "clientName": CLIENT_NAME, "clientVersion": CLIENT_VERSION, "osName": "VISION_OS", "osVersion": "1.3",
                    "deviceMake": "Apple", "deviceModel": "RealityDevice14,1", "platform": "MOBILE",
                    "gl": region, "hl": language, "visitorData": visitor,
                },
                "request": { "internalExperimentFlags": [], "useSsl": true },
                "user": { "lockedSafetyMode": false },
            },
            "videoId": video, "contentCheckOk": true, "racyCheckOk": true,
        })
        .to_string();
        let send = || {
            let request = self
                .http
                .post(PLAYER)
                .header("X-Goog-Api-Format-Version", "1")
                .header("X-YouTube-Client-Name", CLIENT_ID)
                .header("X-YouTube-Client-Version", CLIENT_VERSION)
                .header("Origin", "https://music.youtube.com")
                .header("X-Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .header("Accept-Language", format!("{language}-{region},{language};q=0.9"))
                .header("X-Goog-Visitor-Id", &visitor)
                .header("User-Agent", USER_AGENT)
                .header("X-Goog-FieldMask", FIELDS)
                .header("Accept", "application/json")
                .header("Content-Type", "application/json");
            request.body(body.clone()).send()?.error_for_status()?.bytes()
        };
        serde_json::from_slice(&with_retry(send)?).map_err(|e| Error::Failed(format!("YouTube's player: {e}")))
    }

    /// Only audio bytes count as playable.
    fn probe(&self, stream: &StreamInfo) -> Result<(), String> {
        let mut request = self.http.get(&stream.url).header("Range", format!("bytes=0-{}", PROBE_BYTES - 1));
        for (name, value) in &stream.headers {
            request = request.header(name, value);
        }
        let response = request.send().map_err(|e| Error::from(e).to_string())?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        let kind = response.headers().get("Content-Type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        if !kind.starts_with("audio/") {
            return Err(format!("{kind} instead of audio"));
        }
        let mut start = [0; 1024];
        response.take(PROBE_BYTES).read_exact(&mut start).map_err(|e| e.to_string())
    }
}

/// Up to 22 letters, digits, `-` and `_`, new every time.
fn nonce(length: usize) -> String {
    let mut nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(uuid::Uuid::new_v4().as_bytes());
    nonce.truncate(length);
    nonce
}

/// The stream for `quality` from a player response.
fn pick(player: &Value, quality: AudioQuality) -> Result<StreamInfo, Error> {
    let status = Some(player).o("playabilityStatus");
    let state = status.s("status").unwrap_or("no status");
    if state != "OK" {
        return Err(Error::Unavailable(status.s("reason").map_or_else(|| format!("Not playable ({state})"), str::to_owned)));
    }
    let formats: Vec<Format> = Some(player).o("streamingData").a("adaptiveFormats").iter().filter_map(Format::read).collect();
    let chosen = select(original_audio(formats), quality).ok_or_else(|| Error::Unavailable("No audio stream".into()))?;
    Ok(StreamInfo {
        expires_at: Some(expiry(&chosen.url)),
        url: chosen.url,
        headers: Vec::new(),
        mime_type: chosen.mime,
        bitrate_kbps: (chosen.bitrate > 0).then_some((chosen.bitrate / 1000) as i32),
    })
}

fn expiry(url: &str) -> SystemTime {
    let stated = Url::parse(url).ok().and_then(|u| u.query_pairs().find(|(k, _)| k == "expire")?.1.parse().ok());
    stated.and_then(|s| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(s))).unwrap_or_else(|| SystemTime::now() + FALLBACK_LIFETIME)
}

/// The audio servers' own addresses, the only ones a player response may send the app to.
fn is_media_url(url: &str) -> bool {
    let trusted = |host: &str| ["googlevideo.com", "youtube.com"].iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|h| h.ends_with('.')));
    Url::parse(url).is_ok_and(|u| {
        let plain = u.username().is_empty() && u.password().is_none() && u.port_or_known_default() == Some(443);
        u.scheme() == "https" && plain && u.path() == "/videoplayback" && u.host_str().is_some_and(trusted)
    })
}

#[derive(Clone, Debug, PartialEq)]
struct Format {
    url: String,
    mime: String,
    bitrate: i64,
    sample_rate: i64,
    channels: Option<i64>,
    /// Multi-language uploads have one format per dubbed track.
    is_default: bool,
    is_original: bool,
}

impl Format {
    fn read(format: &Value) -> Option<Self> {
        let f = Some(format);
        let url = f.s("url").filter(|url| is_media_url(url))?;
        let mime = f.s("mimeType").filter(|m| m.to_ascii_lowercase().starts_with("audio/"))?;
        if format.get("width").is_some_and(|w| !w.is_null()) {
            return None;
        }
        // Numbers arrive as numbers or as strings.
        let number = |key: &str| format.get(key).and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()));
        Some(Self {
            url: url.into(),
            mime: mime.into(),
            bitrate: number("bitrate").unwrap_or(0),
            sample_rate: number("audioSampleRate").unwrap_or(0).clamp(0, 48_000),
            channels: number("audioChannels"),
            is_default: f.o("audioTrack").and_then(|t| t.get("audioIsDefault")).and_then(Value::as_bool) == Some(true),
            is_original: f.s("xtags").and_then(audio_content).as_deref() == Some("original"),
        })
    }

    fn is(&self, container: &str) -> bool {
        self.mime.to_ascii_lowercase().contains(container)
    }

    fn container_rank(&self) -> i64 {
        if self.is("audio/webm") { 2 } else { self.is("audio/mp4").into() }
    }

    fn score(&self) -> i64 {
        let channels = match self.channels {
            Some(2) => 50_000,
            Some(1) => 0,
            _ => 25_000,
        };
        self.container_rank() * 50 * 1_000_000 + channels + self.bitrate + self.sample_rate / 10
    }

    fn high_rank(&self) -> (i64, i64, i64, i64) {
        let channels = match self.channels {
            Some(2) => 2,
            None => 1,
            _ => 0,
        };
        (self.bitrate, channels, self.sample_rate, self.container_rank())
    }
}

/// A dub can outrank the original by bitrate.
fn original_audio(formats: Vec<Format>) -> Vec<Format> {
    for wanted in [|f: &Format| f.is_original, |f: &Format| f.is_default] {
        if formats.iter().any(wanted) {
            return formats.into_iter().filter(wanted).collect();
        }
    }
    formats
}

fn select(formats: Vec<Format>, quality: AudioQuality) -> Option<Format> {
    let of = |container: &str| {
        let some: Vec<Format> = formats.iter().filter(|f| f.is(container)).cloned().collect();
        if some.is_empty() { formats.clone() } else { some }
    };
    // Among equals the first one listed: `max_by_key` alone would take the last.
    match quality {
        AudioQuality::Low => of("audio/mp4").into_iter().min_by_key(|f| f.bitrate),
        AudioQuality::Normal => of("audio/webm").into_iter().rev().max_by_key(Format::score),
        AudioQuality::High => formats.into_iter().rev().max_by_key(Format::high_rank),
    }
}

/// `acont` from a format's `xtags`, a base64 protobuf map of repeated {1: key, 2: value} entries.
fn audio_content(xtags: &str) -> Option<String> {
    let config = base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent);
    let bytes = base64::engine::GeneralPurpose::new(&base64::alphabet::URL_SAFE, config).decode(xtags).ok()?;
    fields(&bytes)?.into_iter().filter(|(field, _)| *field == 1).find_map(|(_, entry)| {
        let entry = fields(entry)?;
        let text = |wanted| entry.iter().rev().find(|(field, _)| *field == wanted).and_then(|(_, v)| std::str::from_utf8(v).ok());
        (text(1)? == "acont").then(|| text(2).map(str::to_owned))?
    })
}

/// The length-delimited fields of a protobuf message; none if it is malformed.
fn fields(mut bytes: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    fn varint(bytes: &mut &[u8]) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = bytes.split_first()?;
            *bytes = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    let mut found = Vec::new();
    while !bytes.is_empty() {
        let tag = varint(&mut bytes)?;
        let length = match tag & 7 {
            0 => {
                varint(&mut bytes)?;
                continue;
            }
            1 => 8,
            2 => usize::try_from(varint(&mut bytes)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (value, rest) = bytes.split_at_checked(length)?;
        bytes = rest;
        if tag & 7 == 2 {
            found.push((tag >> 3, value));
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(mime: &str, bitrate: i64, name: &str) -> Value {
        json!({ "mimeType": mime, "bitrate": bitrate, "url": format!("https://rr1---sn-x.googlevideo.com/videoplayback?n={name}&expire=1798425300"), "audioSampleRate": "48000", "audioChannels": 2 })
    }

    fn player(formats: Vec<Value>) -> Value {
        json!({ "playabilityStatus": { "status": "OK" }, "streamingData": { "adaptiveFormats": formats } })
    }

    fn picked(formats: Vec<Value>, quality: AudioQuality) -> String {
        let url = Url::parse(&pick(&player(formats), quality).unwrap().url).unwrap();
        url.query_pairs().find(|(k, _)| k == "n").unwrap().1.into_owned()
    }

    fn usual() -> Vec<Value> {
        let mut video = format("video/mp4; codecs=\"avc1\"", 900_000, "video");
        video["width"] = 1920.into();
        vec![
            video,
            format("audio/mp4; codecs=\"mp4a.40.5\"", 50_000, "aac-low"),
            format("audio/mp4; codecs=\"mp4a.40.2\"", 130_000, "aac"),
            format("audio/webm; codecs=\"opus\"", 70_000, "opus-low"),
            format("audio/webm; codecs=\"opus\"", 144_000, "opus"),
        ]
    }

    #[test]
    #[ignore = "asks YouTube"]
    fn how_often_each_client_is_given_addresses() {
        let http = crate::http_client().unwrap();
        let streams = Streams::new(http.clone(), Arc::new(Client::new(http, Box::new(|| None))));
        for video in ["4NRXx6U8ABQ", "dQw4w9WgXcQ", "FGBhQbmPwH8"] {
            for (client, answer) in [("InnerTubeX", streams.player(video)), ("NewPipe", streams.newpipe_player(video))] {
                let found = answer.and_then(|player| pick(&player, AudioQuality::High));
                println!("{video} {client}: {:?}", found.map(|stream| (stream.mime_type, stream.bitrate_kbps)));
            }
        }
    }

    #[test]
    fn quality_picks_the_rendition() {
        assert_eq!(picked(usual(), AudioQuality::High), "opus");
        assert_eq!(picked(usual(), AudioQuality::Normal), "opus");
        assert_eq!(picked(usual(), AudioQuality::Low), "aac-low");
        let tie = vec![format("audio/mp4", 128_000, "aac"), format("audio/webm", 128_000, "opus")];
        assert_eq!(picked(tie, AudioQuality::High), "opus");
        let louder_aac = vec![format("audio/mp4", 256_000, "aac"), format("audio/webm", 128_000, "opus")];
        assert_eq!(picked(louder_aac.clone(), AudioQuality::High), "aac");
        assert_eq!(picked(louder_aac, AudioQuality::Normal), "opus");
        let equals = vec![format("audio/webm", 128_000, "first"), format("audio/webm", 128_000, "second")];
        assert_eq!(picked(equals.clone(), AudioQuality::High), "first");
        assert_eq!(picked(equals, AudioQuality::Normal), "first");
    }

    #[test]
    fn the_original_language_wins_over_a_louder_dub() {
        let mut original = format("audio/webm", 100_000, "original");
        // {1: {1: "acont", 2: "original"}}
        original["xtags"] = "ChEKBWFjb250EghvcmlnaW5hbA".into();
        assert_eq!(picked(vec![format("audio/webm", 140_000, "dub"), original], AudioQuality::High), "original");
        let mut default = format("audio/webm", 100_000, "default");
        default["audioTrack"] = json!({ "audioIsDefault": true });
        assert_eq!(picked(vec![format("audio/webm", 140_000, "dub"), default], AudioQuality::High), "default");
        assert_eq!(audio_content("ChEKBWFjb250EghvcmlnaW5h"), None, "cut short");
    }

    #[test]
    fn what_cannot_play_says_why() {
        let gone = json!({ "playabilityStatus": { "status": "UNPLAYABLE", "reason": "Private video" } });
        assert!(matches!(pick(&gone, AudioQuality::High), Err(Error::Unavailable(why)) if why == "Private video"));
        let mut elsewhere = format("audio/webm", 128_000, "x");
        elsewhere["url"] = "https://googlevideo.com.example/videoplayback".into();
        assert!(matches!(pick(&player(vec![elsewhere]), AudioQuality::High), Err(Error::Unavailable(_))));
    }

    #[test]
    fn expiry_comes_from_the_address() {
        let stream = pick(&player(usual()), AudioQuality::High).unwrap();
        assert_eq!(stream.expires_at, SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(1_798_425_300)));
        assert_eq!((stream.bitrate_kbps, stream.mime_type.as_str()), (Some(144), "audio/webm; codecs=\"opus\""));
    }
}
