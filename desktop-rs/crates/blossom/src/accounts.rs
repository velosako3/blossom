// SPDX-License-Identifier: AGPL-3.0-or-later
//! The accounts someone signed in to, and the services that are told what plays. Everything here waits for the keyring
//! or the network, so none of it runs on the thread that draws.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use blossom_integrations::scrobble::{Failed, Item, LastFm, ListenBrainz, Service, Song};
use blossom_integrations::{keys, update};
use blossom_shell::model;
use blossom_sources::spotify::Spotify;
use blossom_sources::ytm;
use blossom_store::Secrets;
use reqwest::blocking::Client;

use crate::log;

pub const SPOTIFY: &str = "spotify.sp_dc";
pub const YOUTUBE_MUSIC: &str = "ytm.cookie";
const LAST_FM: &str = "lastfm.session";
const LAST_FM_USER: &str = "lastfm.user";
const LISTENBRAINZ: &str = "listenbrainz.token";

type Known = HashMap<&'static str, String>;

/// The names of the Kotlin app. They are read once: the keyring takes its time.
pub struct Accounts {
    secrets: Option<Arc<Secrets>>,
    known: Mutex<Option<Known>>,
    pub http: Client,
    last_fm: LastFm,
    listenbrainz: ListenBrainz,
}

impl Accounts {
    pub fn new(secrets: Option<Arc<Secrets>>, http: Client) -> Self {
        Self { secrets, known: Mutex::default(), last_fm: LastFm::new(http.clone()), listenbrainz: ListenBrainz::new(http.clone()), http }
    }

    fn with<T>(&self, use_them: impl FnOnce(&mut Known) -> T) -> T {
        let mut known = self.known.lock().unwrap();
        use_them(known.get_or_insert_with(|| {
            let read = |name| Some((name, self.secrets.as_ref()?.get(name)?));
            [SPOTIFY, YOUTUBE_MUSIC, LAST_FM, LAST_FM_USER, LISTENBRAINZ].into_iter().filter_map(read).collect()
        }))
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.with(|known| known.get(name).cloned())
    }

    fn put(&self, name: &'static str, value: Option<&str>) {
        self.with(|known| match value {
            Some(value) => _ = known.insert(name, value.into()),
            None => _ = known.remove(name),
        });
        let Some(secrets) = &self.secrets else { return };
        if let Err(e) = value.map_or_else(|| secrets.remove(name), |value| secrets.put(name, value)) {
            log::line(&format!("could not keep {name}: {e}"));
        }
    }

    pub fn signed_in(&self) -> model::Accounts {
        self.with(|known| model::Accounts {
            youtube_music: known.contains_key(YOUTUBE_MUSIC),
            spotify: known.contains_key(SPOTIFY),
            last_fm_works: !keys::LASTFM_API_KEY.is_empty(),
            last_fm: known.contains_key(LAST_FM).then(|| known.get(LAST_FM_USER).map_or("", String::as_str).into()),
            listenbrainz: known.contains_key(LISTENBRAINZ),
        })
    }

    /// Keeps what was pasted to sign in. False if it is no good.
    pub fn sign_in(&self, account: model::Account, pasted: &str) -> bool {
        let pasted = pasted.trim();
        let pasted = pasted.strip_prefix("Cookie:").unwrap_or(pasted).trim();
        match account {
            model::Account::YoutubeMusic if ytm::is_account(pasted) => self.put(YOUTUBE_MUSIC, Some(pasted)),
            model::Account::Spotify => {
                let cookie = sp_dc(pasted).to_owned();
                let asked = cookie.clone();
                // Spotify itself says whether it is good.
                if cookie.is_empty() || !Spotify::new(self.http.clone(), move || Some(asked.clone())).is_signed_in() {
                    return false;
                }
                self.put(SPOTIFY, Some(&cookie));
            }
            model::Account::ListenBrainz if !pasted.is_empty() => self.put(LISTENBRAINZ, Some(pasted)),
            _ => return false,
        }
        true
    }

    pub fn sign_out(&self, account: model::Account) {
        match account {
            model::Account::YoutubeMusic => self.put(YOUTUBE_MUSIC, None),
            model::Account::Spotify => self.put(SPOTIFY, None),
            model::Account::ListenBrainz => self.put(LISTENBRAINZ, None),
            model::Account::LastFm => {
                self.put(LAST_FM, None);
                self.put(LAST_FM_USER, None);
            }
        }
    }

    /// The page to approve blossom on, and the token to finish with.
    pub fn start_last_fm(&self) -> Result<(String, String), Failed> {
        let token = self.last_fm.token()?;
        Ok((self.last_fm.address(&token), token))
    }

    pub fn finish_last_fm(&self, token: &str) -> Result<(), Failed> {
        let (session, user) = self.last_fm.session(token)?;
        self.put(LAST_FM, Some(&session));
        self.put(LAST_FM_USER, Some(&user));
        Ok(())
    }

    /// The services that are told about listens.
    pub fn services(&self) -> BTreeSet<Service> {
        let on = |(service, name)| self.get(name).map(|_| service);
        [(Service::LastFm, LAST_FM), (Service::ListenBrainz, LISTENBRAINZ)].into_iter().filter_map(on).collect()
    }

    fn tell(&self, service: Service, last_fm: impl Fn(&LastFm, &str) -> Result<(), Failed>, listenbrainz: impl Fn(&ListenBrainz, &str) -> Result<(), Failed>) -> bool {
        let told = match service {
            Service::LastFm => self.get(LAST_FM).filter(|_| !keys::LASTFM_API_KEY.is_empty()).map(|session| last_fm(&self.last_fm, &session)),
            Service::ListenBrainz => self.get(LISTENBRAINZ).map(|token| listenbrainz(&self.listenbrainz, &token)),
        };
        match told {
            // Signed out: there is nobody to tell any more.
            None | Some(Ok(())) => true,
            Some(Err(e)) => {
                log::line(&format!("{service:?} didn't take it: {}", e.0));
                false
            }
        }
    }

    pub fn now_playing(&self, song: &Song) {
        for service in self.services() {
            self.tell(service, |to, session| to.now_playing(song, session), |to, token| to.now_playing(song, token));
        }
    }

    /// Returns who heard about it.
    pub fn scrobble(&self, item: &Item) -> BTreeSet<Service> {
        let listen = &item.scrobble;
        item.pending.iter().copied().filter(|service| self.tell(*service, |to, session| to.scrobble(listen, session), |to, token| to.scrobble(listen, token))).collect()
    }

    pub fn newer_version(&self, build: &update::Build) -> Option<update::Update> {
        let found = update::check(&self.http, update::RELEASES, build, update::Installer::of_this_copy().as_ref());
        found.inspect_err(|e| log::line(&format!("could not look for updates: {e}"))).ok().flatten()
    }
}

/// The value of that cookie, from all of them or pasted alone.
fn sp_dc(pasted: &str) -> &str {
    let value = pasted.split(';').find_map(|pair| pair.trim_start().strip_prefix("sp_dc="));
    value.map_or(pasted, |value| value.split_whitespace().next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use blossom_shell::model::Account;

    use super::*;

    #[test]
    fn spotifys_cookie_is_found_in_what_was_pasted() {
        assert_eq!(["AQB", "sp_dc=AQB", "a=b; sp_dc=AQB; c=d", "sp_dc=AQB; x"].map(sp_dc), ["AQB"; 4]);
    }

    #[test]
    fn accounts_are_kept_for_the_next_start() {
        let folder = std::env::temp_dir().join(format!("blossom-accounts-{}", std::process::id()));
        let new = || Accounts::new(Some(Arc::new(Secrets::in_file(folder.join("secrets.properties")))), Client::new());
        let accounts = new();
        assert_eq!(accounts.signed_in(), model::Accounts { last_fm_works: !keys::LASTFM_API_KEY.is_empty(), ..model::Accounts::default() });
        assert!(!accounts.sign_in(Account::YoutubeMusic, "a=b"), "no account in it");
        assert!(accounts.sign_in(Account::YoutubeMusic, " Cookie: SAPISID=x; a=b "));
        assert!(accounts.sign_in(Account::ListenBrainz, " token "));
        let accounts = new();
        assert_eq!((accounts.get(YOUTUBE_MUSIC).as_deref(), accounts.get(LISTENBRAINZ).as_deref()), (Some("SAPISID=x; a=b"), Some("token")));
        assert_eq!(accounts.services(), [Service::ListenBrainz].into());
        accounts.sign_out(Account::YoutubeMusic);
        assert!(!new().signed_in().youtube_music && new().signed_in().listenbrainz);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
