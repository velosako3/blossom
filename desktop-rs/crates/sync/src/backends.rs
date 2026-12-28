// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SyncBackend`: a place that every device reads and writes sync files in.

mod dropbox;
mod folder;
mod google_drive;
mod oauth;
mod webdav;

use std::sync::Arc;
use std::time::Duration;

use blossom_store::Secrets;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::Result;
use dropbox::Dropbox;
use folder::Folder;
use google_drive::GoogleDrive;
use oauth::OAuth;
use webdav::WebDav;

/// Every path is relative to that place and has `/` between its parts.
pub trait Backend: Send + Sync {
    /// The files below `prefix`, however deep.
    fn list(&self, prefix: &str) -> Result<Vec<String>>;
    fn read(&self, path: &str) -> Result<Vec<u8>>;
    fn write(&self, path: &str, bytes: &[u8]) -> Result<()>;
}

/// In the order of the Kotlin app, whose names are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BackendKind {
    Folder,
    #[serde(rename = "WEBDAV")]
    WebDav,
    GoogleDrive,
    Dropbox,
}

/// The place that was chosen. `location` is a folder or the address of a WebDAV server, and only that has a user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendConfig {
    pub kind: BackendKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub location: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
}

/// blossom's own clients, empty in builds without them.
#[derive(Clone, Copy, Default)]
pub struct Keys {
    pub google_id: &'static str,
    pub google_secret: &'static str,
    pub dropbox: &'static str,
}

impl Keys {
    pub fn kinds(&self) -> Vec<BackendKind> {
        let mut kinds = vec![BackendKind::Folder, BackendKind::WebDav];
        kinds.extend((!self.google_id.is_empty()).then_some(BackendKind::GoogleDrive));
        kinds.extend((!self.dropbox.is_empty()).then_some(BackendKind::Dropbox));
        kinds
    }
}

pub const WEBDAV_PASSWORD: &str = "sync.webdav.password";

/// Files can be some megabytes, so there is more time than for a page.
const TIME: Duration = Duration::from_secs(60);

/// The backend for `config`. Only if `browse` is given may it send someone to a page to sign in. Without that, being
/// signed out is an error.
pub fn connect(config: &BackendConfig, secrets: &Arc<Secrets>, http: &Client, keys: Keys, browse: Option<&dyn Fn(String)>) -> Result<Box<dyn Backend>> {
    let signed_in = |oauth: OAuth, port, path| {
        if oauth.tokens().is_none() {
            oauth.sign_in(browse.ok_or(crate::Error::SignIn)?, port, path)?;
        }
        Ok::<_, crate::Error>(oauth)
    };
    Ok(match config.kind {
        BackendKind::Folder => Box::new(Folder::new(&config.location)),
        BackendKind::WebDav => {
            let secrets = secrets.clone();
            Box::new(WebDav::new(&config.location, &config.username, http.clone(), move || secrets.get(WEBDAV_PASSWORD))?)
        }
        BackendKind::GoogleDrive => {
            let client = oauth::Client::google_drive(keys.google_id, keys.google_secret);
            // Google takes any port of a desktop app.
            Box::new(GoogleDrive::new(signed_in(OAuth::new(client, secrets.clone(), "gdrive", http.clone()), 0, "/")?))
        }
        BackendKind::Dropbox => {
            let client = oauth::Client::dropbox(keys.dropbox);
            Box::new(Dropbox::new(signed_in(OAuth::new(client, secrets.clone(), "dropbox", http.clone()), oauth::DROPBOX_PORT, oauth::DROPBOX_PATH)?))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_stored_as_in_the_kotlin_app() {
        // Kotlin leaves out what is empty.
        for (json, kind, location) in [
            (r#"{"kind":"FOLDER","location":"/s"}"#, BackendKind::Folder, "/s"),
            (r#"{"kind":"GOOGLE_DRIVE"}"#, BackendKind::GoogleDrive, ""),
            (r#"{"kind":"DROPBOX"}"#, BackendKind::Dropbox, ""),
        ] {
            let config: BackendConfig = serde_json::from_str(json).unwrap();
            assert_eq!((config.kind, config.location.as_str()), (kind, location));
            assert_eq!(serde_json::to_string(&config).unwrap(), json);
        }
        let dav = r#"{"kind":"WEBDAV","location":"https://x/dav/","username":"me"}"#;
        assert_eq!(serde_json::to_string(&serde_json::from_str::<BackendConfig>(dav).unwrap()).unwrap(), dav);
        assert_eq!(Keys::default().kinds(), [BackendKind::Folder, BackendKind::WebDav]);
    }
}
