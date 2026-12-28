// SPDX-License-Identifier: AGPL-3.0-or-later
//! `DropboxBackend`: blossom's own folder below `Apps`, which is all it sees of someone's Dropbox.

use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use super::Backend;
use super::oauth::OAuth;
use crate::{Error, Result, other};

pub struct Dropbox {
    oauth: OAuth,
    api: String,
    content: String,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = ".tag")]
    tag: Option<String>,
    path_display: Option<String>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    entries: Vec<Entry>,
    cursor: Option<String>,
    #[serde(default)]
    has_more: bool,
}

impl Dropbox {
    pub fn new(oauth: OAuth) -> Self {
        Self { oauth, api: "https://api.dropboxapi.com".into(), content: "https://content.dropboxapi.com".into() }
    }

    /// None if what was asked for isn't there.
    fn ask(&self, what: &str, with: &Value) -> Result<Option<Page>> {
        let request = || self.oauth.http().post(format!("{}/2/{what}", self.api)).header("Content-Type", "application/json").body(with.to_string());
        match self.oauth.send(request)? {
            (StatusCode::CONFLICT, _) => Ok(None),
            (status, body) if status.is_success() => serde_json::from_slice(&body).map(Some).map_err(other),
            (status, _) => Err(Error::Other(format!("Dropbox {what} HTTP {}", status.as_u16()))),
        }
    }
}

impl Backend for Dropbox {
    fn list(&self, prefix: &str) -> Result<Vec<String>> {
        let mut files = Vec::new();
        let mut page = self.ask("files/list_folder", &json!({ "path": format!("/{prefix}"), "recursive": true }))?;
        while let Some(found) = page {
            let paths = found.entries.into_iter().filter(|entry| entry.tag.as_deref() == Some("file")).filter_map(|entry| entry.path_display);
            files.extend(paths.map(|path| path.trim_start_matches('/').to_owned()).filter(|path| path.starts_with(prefix)));
            page = match found.cursor.filter(|_| found.has_more) {
                Some(cursor) => self.ask("files/list_folder/continue", &json!({ "cursor": cursor }))?,
                None => None,
            };
        }
        Ok(files)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>> {
        let which = json!({ "path": format!("/{path}") }).to_string();
        match self.oauth.send(|| self.oauth.http().post(format!("{}/2/files/download", self.content)).header("Dropbox-API-Arg", &which))? {
            (StatusCode::CONFLICT, _) => Err(Error::Missing(path.into())),
            (status, body) if status.is_success() => Ok(body),
            (status, _) => Err(Error::Other(format!("Dropbox download HTTP {}", status.as_u16()))),
        }
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        let which = json!({ "path": format!("/{path}"), "mode": "overwrite", "mute": true }).to_string();
        let request = || {
            let request = self.oauth.http().post(format!("{}/2/files/upload", self.content)).header("Dropbox-API-Arg", &which);
            request.header("Content-Type", "application/octet-stream").body(bytes.to_vec())
        };
        let (status, _) = self.oauth.send(request)?;
        if status.is_success() { Ok(()) } else { Err(Error::Other(format!("Dropbox upload HTTP {}", status.as_u16()))) }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use blossom_store::Secrets;

    use super::super::oauth::{Client, Tokens};
    use super::*;
    use crate::testing::{Folder, Reply, Request, client, serve};

    fn dropbox(access: &str) -> (Dropbox, Arc<Mutex<Vec<Request>>>, Folder) {
        let (asked, folder) = (Arc::new(Mutex::new(Vec::<Request>::new())), Folder::new());
        let seen = asked.clone();
        let base = serve(move |request| {
            seen.lock().unwrap().push(request.clone());
            match request.path.as_str() {
                "/oauth2/token" => Reply::json(r#"{"access_token":"fresh","expires_in":14400}"#),
                _ if request.header("authorization") != "Bearer fresh" => Reply { status: 401, body: r#"{"error":{".tag":"expired_access_token"}}"#.into() },
                "/2/files/list_folder" => Reply::json(r#"{"entries":[{".tag":"file","path_display":"/blossom/v1/devices/A/manifest.json","size":2},{".tag":"folder","path_display":"/blossom/v1/devices/A"}],"cursor":"c1","has_more":true}"#),
                "/2/files/list_folder/continue" => Reply::json(r#"{"entries":[{".tag":"file","path_display":"/blossom/v1/devices/B/manifest.json","size":3}],"cursor":"c2","has_more":false}"#),
                "/2/files/download" if request.header("dropbox-api-arg").contains("/none") => Reply::status(409),
                "/2/files/download" => Reply::json("{}"),
                "/2/files/upload" => Reply::json(r#"{"rev":"r3"}"#),
                _ => Reply::status(404),
            }
        });
        let provider = Client { token: format!("{base}/oauth2/token"), ..Client::dropbox("app-key") };
        let oauth = OAuth::new(provider, Secrets::in_file(folder.0.join("secrets")).into(), "dropbox", client());
        oauth.keep(&Tokens { access: access.into(), refresh: Some("refresh-9".into()), expires_at_ms: i64::MAX }).unwrap();
        (Dropbox { oauth, api: base.clone(), content: base }, asked, folder)
    }

    #[test]
    fn files_are_listed_over_pages_and_overwritten() {
        let (dropbox, asked, _folder) = dropbox("fresh");
        assert_eq!(dropbox.list("blossom/v1").unwrap(), ["blossom/v1/devices/A/manifest.json", "blossom/v1/devices/B/manifest.json"]);
        dropbox.write("blossom/v1/devices/A/ops-0.jsonl", b"x\n").unwrap();
        assert_eq!(dropbox.read("none"), Err(Error::Missing("none".into())));
        let asked = asked.lock().unwrap();
        assert_eq!(asked[0].body, br#"{"path":"/blossom/v1","recursive":true}"#);
        assert_eq!(asked[1].body, br#"{"cursor":"c1"}"#);
        assert_eq!((asked[2].header("content-type"), asked[2].body.as_slice()), ("application/octet-stream", &b"x\n"[..]));
        let arg: Value = serde_json::from_str(asked[2].header("dropbox-api-arg")).unwrap();
        assert_eq!(arg, json!({ "path": "/blossom/v1/devices/A/ops-0.jsonl", "mode": "overwrite", "mute": true }));
    }

    #[test]
    fn a_stale_token_is_renewed_once() {
        let (dropbox, asked, _folder) = dropbox("stale");
        assert_eq!(dropbox.read("blossom/v1/devices/A/manifest.json").unwrap(), b"{}");
        let asked = asked.lock().unwrap();
        let renewed: Vec<&[u8]> = asked.iter().filter(|request| request.path == "/oauth2/token").map(|request| request.body.as_slice()).collect();
        assert_eq!(renewed, [b"grant_type=refresh_token&refresh_token=refresh-9&client_id=app-key"]);
    }
}
