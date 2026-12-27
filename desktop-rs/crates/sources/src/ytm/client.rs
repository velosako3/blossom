// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) v1.9.1,
// shared/src/jvmSharedMain/kotlin/com/music/bitchord/data/innertube/Innertube.kt (GPL-3.0).
// Modified for blossom, 2026: only search, browse and next (radio) are kept; as a guest; in Rust.
//! YouTube Music's internal web API (WEB_REMIX), as its own web player calls it.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use regex_lite::Regex;
use reqwest::blocking::Client as Http;
use serde_json::{Value, json};

use crate::model::Error;

pub const WEB_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const MUSIC_BASE: &str = "https://music.youtube.com/youtubei/v1";
const MUSIC_ORIGIN: &str = "https://music.youtube.com";
const WEB_REMIX_VERSION: &str = "1.20250101.01.00";
const WEB_REMIX_CLIENT_ID: &str = "67";
const ATTEMPTS: u32 = 3;

pub struct Client {
    http: Http,
    language: String,
    region: String,
    visitor: Mutex<Option<String>>,
}

impl Client {
    pub fn new(http: Http) -> Self {
        let locale = sys_locale::get_locale().unwrap_or_default();
        let (language, region) = language_and_region(&locale);
        Self { http, language, region, visitor: Mutex::new(None) }
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn region(&self) -> &str {
        &self.region
    }

    pub fn search(&self, query: &str, params: Option<&str>) -> Result<Value, Error> {
        let mut body = json!({ "query": query });
        if let Some(params) = params {
            body["params"] = params.into();
        }
        self.post("search", &[], body)
    }

    pub fn browse(&self, id: &str) -> Result<Value, Error> {
        self.post("browse", &[], json!({ "browseId": id }))
    }

    pub fn browse_continuation(&self, token: &str) -> Result<Value, Error> {
        self.post("browse", &[("ctoken", token), ("continuation", token), ("type", "next")], json!({ "continuation": token }))
    }

    /// The "RDAMVM" radio mix YouTube Music would play after `video`.
    pub fn next(&self, video: &str) -> Result<Value, Error> {
        self.post("next", &[], json!({ "videoId": video, "playlistId": format!("RDAMVM{video}"), "isAudioOnly": true }))
    }

    /// A guest visitor ID, minted once from `sw.js_data` like YouTube's own service worker does.
    pub fn ensure_visitor_data(&self) -> Option<String> {
        if let Some(visitor) = self.visitor() {
            return Some(visitor);
        }
        let fetch = || self.http.get("https://www.youtube.com/sw.js_data").header("User-Agent", WEB_USER_AGENT).send()?.error_for_status()?.text();
        let found = visitor_data(&fetch().ok()?)?;
        *self.visitor.lock().unwrap() = Some(found.clone());
        Some(found)
    }

    fn visitor(&self) -> Option<String> {
        self.visitor.lock().unwrap().clone()
    }

    fn post(&self, endpoint: &str, query: &[(&str, &str)], body: Value) -> Result<Value, Error> {
        let visitor = self.visitor();
        let mut client = json!({ "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": self.language, "gl": self.region });
        if let Some(visitor) = &visitor {
            client["visitorData"] = visitor.as_str().into();
        }
        let mut full = json!({ "context": { "client": client, "user": { "lockedSafetyMode": false }, "request": { "useSsl": true } } });
        for (key, value) in body.as_object().into_iter().flatten() {
            full[key] = value.clone();
        }
        let full = full.to_string();
        let send = || {
            let mut request = self
                .http
                .post(format!("{MUSIC_BASE}/{endpoint}"))
                .query(&[("prettyPrint", "false"), ("hl", self.language.as_str())])
                .query(query)
                .header("Content-Type", "application/json")
                .header("User-Agent", WEB_USER_AGENT)
                .header("Accept-Language", &self.language)
                .header("X-Origin", MUSIC_ORIGIN)
                .header("Origin", MUSIC_ORIGIN)
                .header("Referer", format!("{MUSIC_ORIGIN}/"))
                .header("X-YouTube-Client-Name", WEB_REMIX_CLIENT_ID)
                .header("X-YouTube-Client-Version", WEB_REMIX_VERSION);
            if let Some(visitor) = &visitor {
                request = request.header("X-Goog-Visitor-Id", visitor);
            }
            request.body(full.clone()).send()?.error_for_status()?.bytes()
        };
        let answer = with_retry(send)?;
        let answer: Value = serde_json::from_slice(&answer).map_err(|e| Error::Failed(format!("YouTube Music: {e}")))?;
        if let (None, Some(given)) = (visitor, answer.pointer("/responseContext/visitorData").and_then(Value::as_str)) {
            self.visitor.lock().unwrap().get_or_insert_with(|| given.to_owned());
        }
        Ok(answer)
    }
}

/// Connections that break are tried again; HTTP errors and timeouts are answers and are not.
pub fn with_retry<T>(send: impl Fn() -> reqwest::Result<T>) -> reqwest::Result<T> {
    let mut wait = Duration::from_millis(500);
    for _ in 1..ATTEMPTS {
        match send() {
            Err(e) if !e.is_status() && !e.is_timeout() => {}
            answer => return answer,
        }
        std::thread::sleep(wait);
        wait *= 2;
    }
    send()
}

fn visitor_data(body: &str) -> Option<String> {
    static VISITOR_DATA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Cg[A-Za-z0-9_%-]{40,}$").unwrap());
    fn find(value: &Value) -> Option<String> {
        match value {
            Value::Array(list) => list.iter().find_map(find),
            Value::String(text) => VISITOR_DATA.is_match(text).then(|| text.clone()),
            _ => None,
        }
    }
    // The answer starts with a line that keeps scripts from running it.
    let data = body.split_once('\n').map(|(_, rest)| rest).or_else(|| body.get(5..))?;
    find(&serde_json::from_str(data).ok()?)
}

/// `pt-BR` or `zh-Hant-TW` to a language and a region, English and the US where one is missing.
fn language_and_region(locale: &str) -> (String, String) {
    let mut parts = locale.split(['-', '_', '.', '@']);
    let language = parts.next().filter(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphabetic()));
    let region = parts.find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()));
    (language.map_or("en".into(), str::to_ascii_lowercase), region.map_or("US".into(), str::to_ascii_uppercase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales() {
        let of = |l| language_and_region(l);
        assert_eq!(of("pt-BR"), ("pt".into(), "BR".into()));
        assert_eq!(of("zh-Hant-TW"), ("zh".into(), "TW".into()));
        assert_eq!(of("de"), ("de".into(), "US".into()));
        assert_eq!(of("C"), ("en".into(), "US".into()));
        assert_eq!(of(""), ("en".into(), "US".into()));
    }

    #[test]
    fn visitor_data_is_found_anywhere_in_the_worker_data() {
        let id = format!("Cgt{}%3D%3D", "a".repeat(40));
        assert_eq!(visitor_data(&format!(")]}}'\n[[\"short\",[null,3,\"{id}\"]]]")), Some(id));
        assert_eq!(visitor_data(")]}'\n[[\"Cgshort\"]]"), None);
        assert_eq!(visitor_data("<html>"), None);
    }
}
