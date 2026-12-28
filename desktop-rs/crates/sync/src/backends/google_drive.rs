// SPDX-License-Identifier: AGPL-3.0-or-later
//! `GoogleDriveBackend`: Drive's hidden folder for the data of an app. blossom sees nothing else there. It has no
//! folders, so every file has its whole path as its name.

use std::collections::HashMap;
use std::sync::Mutex;

use aws_lc_rs::rand;
use reqwest::{StatusCode, Url};
use serde::Deserialize;

use super::Backend;
use super::oauth::OAuth;
use crate::{Error, Result, other};

pub struct GoogleDrive {
    oauth: OAuth,
    api: String,
    /// The IDs of the files by name, from the last list.
    ids: Mutex<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct File {
    id: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    #[serde(default)]
    files: Vec<File>,
    next_page_token: Option<String>,
}

impl GoogleDrive {
    pub fn new(oauth: OAuth) -> Self {
        Self::at(oauth, "https://www.googleapis.com")
    }

    fn at(oauth: OAuth, api: &str) -> Self {
        Self { oauth, api: api.into(), ids: Mutex::default() }
    }

    fn address(&self, path: &str, ask: &[(&str, &str)]) -> Result<Url> {
        Url::parse_with_params(&format!("{}{path}", self.api), ask).map_err(other)
    }

    fn id(&self, path: &str) -> Result<Option<String>> {
        let known = || self.ids.lock().unwrap().get(path).cloned();
        if let Some(id) = known() {
            return Ok(Some(id));
        }
        self.list(path)?;
        Ok(known())
    }
}

impl Backend for GoogleDrive {
    fn list(&self, prefix: &str) -> Result<Vec<String>> {
        let (mut files, mut next) = (Vec::new(), None::<String>);
        loop {
            let mut ask = vec![("spaces", "appDataFolder"), ("q", "trashed = false"), ("pageSize", "1000"), ("fields", "nextPageToken,files(id,name,size,md5Checksum,modifiedTime)")];
            ask.extend(next.as_deref().map(|token| ("pageToken", token)));
            let url = self.address("/drive/v3/files", &ask)?;
            let (status, body) = self.oauth.send(|| self.oauth.http().get(url.clone()))?;
            if !status.is_success() {
                return Err(Error::Other(format!("Drive list HTTP {}", status.as_u16())));
            }
            let page: Page = serde_json::from_slice(&body).map_err(other)?;
            for file in page.files {
                let (Some(id), Some(name)) = (file.id, file.name) else { continue };
                if name.starts_with(prefix) {
                    files.push(name.clone());
                }
                self.ids.lock().unwrap().insert(name, id);
            }
            next = page.next_page_token;
            if next.is_none() {
                return Ok(files);
            }
        }
    }

    fn read(&self, path: &str) -> Result<Vec<u8>> {
        let missing = || Error::Missing(path.into());
        let url = self.address(&format!("/drive/v3/files/{}", self.id(path)?.ok_or_else(missing)?), &[("alt", "media")])?;
        match self.oauth.send(|| self.oauth.http().get(url.clone()))? {
            (StatusCode::NOT_FOUND, _) => {
                self.ids.lock().unwrap().remove(path);
                Err(missing())
            }
            (status, body) if status.is_success() => Ok(body),
            (status, _) => Err(Error::Other(format!("Drive download HTTP {}", status.as_u16()))),
        }
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        let (status, body) = if let Some(id) = self.id(path)? {
            let url = self.address(&format!("/upload/drive/v3/files/{id}"), &[("uploadType", "media")])?;
            self.oauth.send(|| self.oauth.http().patch(url.clone()).header("Content-Type", "application/octet-stream").body(bytes.to_vec()))?
        } else {
            // What the file is called, then what is in it.
            let mut random = [0; 12];
            rand::fill(&mut random).expect("the system's random numbers");
            let boundary: String = "blossom".chars().chain(random.iter().flat_map(|byte| format!("{byte:02x}").chars().collect::<Vec<_>>())).collect();
            let about = serde_json::json!({ "name": path, "parents": ["appDataFolder"] });
            let mut body = format!("--{boundary}\r\nContent-Type: application/json; charset=utf-8\r\n\r\n{about}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
            body.extend_from_slice(bytes);
            body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
            let url = self.address("/upload/drive/v3/files", &[("uploadType", "multipart"), ("fields", "id")])?;
            self.oauth.send(|| self.oauth.http().post(url.clone()).header("Content-Type", format!("multipart/related; boundary={boundary}")).body(body.clone()))?
        };
        if !status.is_success() {
            return Err(Error::Other(format!("Drive upload HTTP {}", status.as_u16())));
        }
        if let Some(id) = serde_json::from_slice::<File>(&body).ok().and_then(|file| file.id) {
            self.ids.lock().unwrap().insert(path.into(), id);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blossom_store::Secrets;

    use super::super::oauth::{Client, Tokens};
    use super::*;
    use crate::testing::{Folder, Reply, Request, client, serve};

    fn drive(access: &str) -> (GoogleDrive, Arc<Mutex<Vec<Request>>>, Folder) {
        let (asked, folder) = (Arc::new(Mutex::new(Vec::<Request>::new())), Folder::new());
        let seen = asked.clone();
        let base = serve(move |request| {
            seen.lock().unwrap().push(request.clone());
            match (request.method.as_str(), request.path.as_str()) {
                (_, "/token") => Reply::json(r#"{"access_token":"fresh","expires_in":3600,"token_type":"Bearer"}"#),
                _ if request.header("authorization") != "Bearer fresh" => Reply::status(401),
                ("GET", "/drive/v3/files") => Reply::json(r#"{"files":[{"id":"f1","name":"blossom/v1/devices/A/manifest.json","size":"2","md5Checksum":"x"},{"id":"f2","name":"other/thing","size":"1"}]}"#),
                ("GET", "/drive/v3/files/f1") => Reply::json("{}"),
                ("POST", "/upload/drive/v3/files") => Reply::json(r#"{"id":"f9"}"#),
                ("PATCH", "/upload/drive/v3/files/f1" | "/upload/drive/v3/files/f9") => Reply::json(r#"{"id":"f1"}"#),
                _ => Reply::status(404),
            }
        });
        let provider = Client { token: format!("{base}/token"), ..Client::google_drive("client-1", "secret-1") };
        let oauth = OAuth::new(provider, Secrets::in_file(folder.0.join("secrets")).into(), "gdrive", client());
        oauth.keep(&Tokens { access: access.into(), refresh: Some("refresh-1".into()), expires_at_ms: i64::MAX }).unwrap();
        (GoogleDrive::at(oauth, &base), asked, folder)
    }

    #[test]
    fn the_apps_folder_is_listed_and_files_are_updated_or_made() {
        let (drive, asked, _folder) = drive("fresh");
        let last = || asked.lock().unwrap().last().unwrap().clone();
        assert_eq!(drive.list("blossom/v1").unwrap(), ["blossom/v1/devices/A/manifest.json"]);
        assert!(last().query.starts_with("spaces=appDataFolder&q=trashed+%3D+false&pageSize=1000&fields=nextPageToken%2Cfiles%28id%2Cname%2Csize"));
        drive.write("blossom/v1/devices/A/manifest.json", b"{\"x\":1}").unwrap();
        assert_eq!((last().method.as_str(), last().path.as_str(), last().query.as_str(), last().body.as_slice()), ("PATCH", "/upload/drive/v3/files/f1", "uploadType=media", &b"{\"x\":1}"[..]));
        drive.write("blossom/v1/devices/A/ops-0.jsonl", b"x\n").unwrap();
        let (made, body) = (last(), String::from_utf8(last().body).unwrap());
        let boundary = made.header("content-type").strip_prefix("multipart/related; boundary=").unwrap().to_owned();
        assert_eq!((made.method.as_str(), made.query.as_str()), ("POST", "uploadType=multipart&fields=id"));
        assert!(body.contains(r#"{"name":"blossom/v1/devices/A/ops-0.jsonl","parents":["appDataFolder"]}"#) && body.ends_with(&format!("\r\n\r\nx\n\r\n--{boundary}--\r\n")), "{body}");
        // The next time it is known.
        drive.write("blossom/v1/devices/A/ops-0.jsonl", b"x\ny\n").unwrap();
        assert_eq!(last().path, "/upload/drive/v3/files/f9");
        assert_eq!(drive.read("blossom/v1/devices/B/manifest.json"), Err(Error::Missing("blossom/v1/devices/B/manifest.json".into())));
    }

    #[test]
    fn a_stale_token_is_renewed_once() {
        let (drive, asked, _folder) = drive("stale");
        assert_eq!(drive.read("blossom/v1/devices/A/manifest.json").unwrap(), b"{}");
        let asked = asked.lock().unwrap();
        let renewed: Vec<&Request> = asked.iter().filter(|request| request.path == "/token").collect();
        assert_eq!(renewed.len(), 1);
        assert_eq!(renewed[0].body, b"grant_type=refresh_token&refresh_token=refresh-1&client_id=client-1&client_secret=secret-1");
        assert_eq!(asked.last().unwrap().query, "alt=media");
        assert_eq!(drive.oauth.tokens().unwrap().refresh.as_deref(), Some("refresh-1"), "kept, as the answer had none");
    }
}
