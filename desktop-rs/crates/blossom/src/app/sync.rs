// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SyncViewModel` and `SyncScheduler`: when this device syncs, and what the pages about it show.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use blossom_integrations::keys;
use blossom_library::op::now_ms;
use blossom_library::{SYNCED_SETTINGS, shelf::Organization};
use blossom_player::Command;
use blossom_shell::model::{Destination, Sheet};
use blossom_shell::sync::{Change, Code, Pair, Server, Status, Syncing};
use blossom_store::Secrets;
use blossom_sync::codec::Manifest;
use blossom_sync::{BackendConfig, BackendKind, Controller, Heard, Keys, Pairing, Report, Row, default_name};
use reqwest::blocking::Client;

use super::{App, Event, library};
use crate::log;

const BACKEND: &str = "sync.backend";
const NAME: &str = "sync.deviceName";
/// How long nothing has to change here before others hear of it, and how often to ask what they changed.
const QUIET: Duration = Duration::from_secs(10);
const OFTEN: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(super) struct Sync {
    controller: Option<Arc<Controller>>,
    pub page: Syncing,
    pub pair: Pair,
    pairing: bool,
    /// A sync is under way, and whether another should follow it.
    running: bool,
    again: bool,
    /// The devices with files in the shared place.
    far: Vec<Manifest>,
    /// When to sync next because something changed here, and because it has been a while.
    soon: Option<Instant>,
    later: Option<Instant>,
    /// What the library held for each setting that follows you.
    settings: HashMap<&'static str, String>,
}

/// What the threads of this module report.
pub enum News {
    Folder(PathBuf),
    /// Where signing in happens.
    Browse(String),
    Chosen(BackendConfig, Result<(), String>),
    Synced(Report, Vec<Row>),
    Devices(Vec<Row>),
    Pairing(Result<Pairing, String>),
    /// The name of the device this one paired with because of what was typed.
    Paired(Result<String, String>, Vec<Row>),
    Heard(Heard),
}

impl App {
    /// Once there is a library.
    pub(super) fn use_sync(&mut self, secrets: Arc<Secrets>, http: Client) {
        let Some(Some(library)) = self.with_library(|library| Ok(library.opener())) else { return };
        let keys = Keys { google_id: keys::GOOGLE_CLIENT_ID, google_secret: keys::GOOGLE_CLIENT_SECRET, dropbox: keys::DROPBOX_APP_KEY };
        let id = self.preferences.get(super::library::DEVICE).unwrap_or_default().to_owned();
        let name = self.preferences.get(NAME).map_or_else(default_name, str::to_owned);
        let (browse, heard) = (self.send.clone(), self.send.clone());
        let browse = move |page| browse(Event::Sync(News::Browse(page)));
        let heard = move |what| heard(Event::Sync(News::Heard(what)));
        self.sync.page = Syncing {
            kinds: keys.kinds().into(),
            backend: self.preferences.get(BACKEND).and_then(|json| serde_json::from_str(json).ok()),
            name: name.as_str().into(),
            typed: name.as_str().into(),
            ..Syncing::default()
        };
        self.sync.controller = Some(Arc::new(Controller::new(library, secrets, http, keys, &id, &name, browse, heard)));
        self.sync.settings = self.synced_settings().into_iter().collect();
        self.ask_sync(|controller| {
            if let Err(e) = controller.listen_if_paired() {
                log::line(&format!("other devices can't reach this one: {e}"));
            }
            News::Devices(controller.devices(&[]))
        });
        self.sync_now();
    }

    /// Does something with other devices, on a thread.
    fn ask_sync(&self, question: impl FnOnce(&Controller) -> News + Send + 'static) {
        let Some(controller) = self.sync.controller.clone() else { return };
        let send = self.send.clone();
        let _ = std::thread::Builder::new().name("sync".into()).spawn(move || send(Event::Sync(question(&controller))));
    }

    fn ask_for_devices(&self) {
        let far = self.sync.far.clone();
        self.ask_sync(move |controller| News::Devices(controller.devices(&far)));
    }

    /// Something was written that others don't have.
    pub(super) fn sync_soon(&mut self) {
        self.sync.soon = Some(Instant::now() + QUIET);
    }

    pub(super) fn sync_at(&self) -> Option<Instant> {
        self.sync.controller.as_ref()?;
        self.sync.soon.into_iter().chain(self.sync.later).min()
    }

    pub(super) fn sync_if_due(&mut self, now: Instant) -> bool {
        let due = self.sync_at().is_some_and(|at| now >= at);
        if due {
            self.sync_now();
        }
        due
    }

    fn sync_now(&mut self) {
        (self.sync.soon, self.sync.later) = (None, Some(Instant::now() + OFTEN));
        if self.sync.running {
            self.sync.again = true;
            return;
        }
        (self.sync.running, self.sync.page.busy) = (true, true);
        self.version += 1;
        let (config, far) = (self.sync.page.backend.clone(), self.sync.far.clone());
        self.ask_sync(move |controller| {
            let report = controller.sync(config.as_ref());
            let rows = controller.devices(if report.devices.is_empty() { &far } else { &report.devices });
            News::Synced(report, rows)
        });
    }

    fn choose(&mut self, config: BackendConfig, password: String) {
        (self.sync.page.busy, self.sync.page.error) = (true, None);
        self.ask_sync(move |controller| {
            let chosen = controller.choose(&config, &password).map_err(|e| e.to_string());
            News::Chosen(config, chosen)
        });
    }

    fn remember_backend(&mut self, backend: Option<BackendConfig>) {
        let json = backend.as_ref().and_then(|config| serde_json::to_string(config).ok());
        match json {
            Some(json) => self.preferences.set(BACKEND, json),
            None => self.preferences.remove(BACKEND),
        }
        self.sync.page.backend = backend;
        self.save_preferences();
    }

    /// Other devices can pair with this one while the page for that is shown.
    pub(super) fn pair_on_page(&mut self) {
        let shown = *self.navigator.current() == Destination::Pair;
        if shown == self.sync.pairing {
            return;
        }
        self.sync.pairing = shown;
        if !shown {
            return self.stop_pairing();
        }
        self.sync.pair = Pair::default();
        self.ask_sync(|controller| News::Pairing(controller.start_pairing().map_err(|e| e.to_string())));
    }

    fn stop_pairing(&self) {
        let Some(controller) = self.sync.controller.clone() else { return };
        let _ = std::thread::Builder::new().name("sync".into()).spawn(move || controller.stop_pairing());
    }

    pub(super) fn sync_news(&mut self, news: News) {
        self.version += 1;
        match news {
            News::Folder(folder) => self.choose(BackendConfig { kind: BackendKind::Folder, location: folder.to_string_lossy().into(), username: String::new() }, String::new()),
            News::Browse(page) => self.wishes.push(super::Wish::OpenUrl(page.into())),
            News::Chosen(config, Ok(())) => {
                self.sync.far.clear();
                self.remember_backend(Some(config));
                self.sync_now();
            }
            News::Chosen(_, Err(why)) => (self.sync.page.busy, self.sync.page.error) = (self.sync.running, Some(why.into())),
            News::Synced(report, rows) => {
                (self.sync.running, self.sync.page.busy) = (false, false);
                report.errors.iter().for_each(|e| log::line(&format!("sync: {e}")));
                self.sync.page.error = report.errors.first().map(|e| e.as_str().into());
                if report.errors.is_empty() {
                    self.sync.page.last_sync = Some(now_ms());
                }
                if !report.devices.is_empty() {
                    self.sync.far = report.devices;
                }
                self.sync.page.devices = rows.into();
                if report.pulled > 0 {
                    self.brought_changes();
                }
                if std::mem::take(&mut self.sync.again) {
                    self.sync_now();
                }
            }
            News::Devices(rows) => self.sync.page.devices = rows.into(),
            // Left before it was ready.
            News::Pairing(Ok(_)) if !self.sync.pairing => self.stop_pairing(),
            News::Pairing(Ok(pairing)) => {
                self.sync.pair.code = Code::new(&pairing.link);
                self.sync.pair.words = pairing.words.map(Into::into);
            }
            News::Pairing(Err(why)) => self.sync.pair.status = Status::Failed(why.into()),
            News::Paired(result, rows) => {
                self.sync.page.devices = rows.into();
                self.sync.pair.status = match result {
                    Ok(name) => {
                        self.brought_changes();
                        Status::Done(name.into())
                    }
                    Err(why) => Status::Failed(why.into()),
                };
            }
            News::Heard(Heard::Paired(name)) => {
                self.sync.pair.status = Status::Done(name.into());
                self.ask_for_devices();
            }
            News::Heard(Heard::News) => self.brought_changes(),
        }
    }

    pub(super) fn sync_message(&mut self, change: Change) {
        let page = &mut self.sync.page;
        match change {
            Change::Choose(BackendKind::Folder) => self.ask_for_folder(|folder| Event::Sync(News::Folder(folder))),
            Change::Choose(BackendKind::WebDav) => {
                let known = page.backend.as_ref().filter(|backend| backend.kind == BackendKind::WebDav);
                let (location, user) = known.map_or_else(Default::default, |known| (known.location.as_str().into(), known.username.as_str().into()));
                self.sheet = Some(Sheet::Server(Server { location, user, password: "".into() }));
            }
            Change::Choose(kind) => self.choose(BackendConfig { kind, location: String::new(), username: String::new() }, String::new()),
            Change::Disconnect => {
                page.error = None;
                self.sync.far.clear();
                self.remember_backend(None);
                self.ask_sync(|controller| {
                    controller.clear();
                    News::Devices(controller.devices(&[]))
                });
            }
            Change::Now => self.sync_now(),
            Change::Name(name) => page.typed = name.into(),
            Change::Rename => {
                let name = page.typed.trim().to_owned();
                let name = if name.is_empty() { default_name() } else { name };
                (page.name, page.typed) = (name.as_str().into(), name.as_str().into());
                self.preferences.set(NAME, &name);
                self.save_preferences();
                let far = self.sync.far.clone();
                self.ask_sync(move |controller| {
                    controller.rename(&name);
                    News::Devices(controller.devices(&far))
                });
            }
            Change::AskToForget(id) => {
                let name = page.devices.iter().find(|device| *device.id == *id).map(|device| device.name.as_str().into());
                self.sheet = name.map(|name| Sheet::ForgetDevice(id, name));
            }
            Change::Forget(id) => {
                self.sheet = None;
                let (id, far) = (id.to_string(), self.sync.far.clone());
                self.ask_sync(move |controller| {
                    if let Err(e) = controller.forget(&id) {
                        log::line(&format!("could not forget a device: {e}"));
                    }
                    News::Devices(controller.devices(&far))
                });
            }
            Change::Location(text) => self.typed_server(|server| &mut server.location, text),
            Change::User(text) => self.typed_server(|server| &mut server.user, text),
            Change::Password(text) => self.typed_server(|server| &mut server.password, text),
            Change::Connect => {
                let Some(Sheet::Server(server)) = self.sheet.take_if(|sheet| matches!(sheet, Sheet::Server(server) if !server.location.trim().is_empty())) else { return };
                let config = BackendConfig { kind: BackendKind::WebDav, location: server.location.trim().into(), username: server.user.trim().into() };
                self.choose(config, server.password.trim().into());
            }
            Change::Pair => self.go(Destination::Pair),
            Change::Code(text) => self.sync.pair.typed = text.into(),
            Change::PairWith => {
                let code = self.sync.pair.typed.trim().to_owned();
                if code.is_empty() || self.sync.pair.status == Status::Working {
                    return;
                }
                self.sync.pair.status = Status::Working;
                let far = self.sync.far.clone();
                self.ask_sync(move |controller| {
                    let paired = controller.pair(&code).map_err(|e| e.to_string());
                    News::Paired(paired, controller.devices(&far))
                });
            }
        }
        self.version += 1;
    }

    fn typed_server(&mut self, field: fn(&mut Server) -> &mut Rc<str>, text: String) {
        if let Some(Sheet::Server(server)) = &mut self.sheet {
            *field(server) = text.into();
        }
    }

    /// The library has something from another device.
    fn brought_changes(&mut self) {
        for (key, value) in self.synced_settings() {
            if self.sync.settings.insert(key, value.clone()).as_ref() != Some(&value) {
                self.take_setting(key, &value);
            }
        }
        self.library_changed();
        self.save_what_was_added();
    }

    fn synced_settings(&mut self) -> Vec<(&'static str, String)> {
        let read = |key: &&'static str| {
            let json = self.with_library(|library| library.setting(key)).flatten()?;
            // Everything is written as text; a bare number or truth is read as one too.
            Some((*key, match serde_json::from_str(&json).ok()? {
                serde_json::Value::String(text) => text,
                other => other.to_string(),
            }))
        };
        SYNCED_SETTINGS.iter().filter_map(read).collect()
    }

    /// What was written here isn't news when it comes back.
    pub(super) fn wrote_setting(&mut self, key: &str, value: &str) {
        if let Some(key) = SYNCED_SETTINGS.iter().find(|known| **known == key) {
            self.sync.settings.insert(key, value.into());
        }
    }

    fn take_setting(&mut self, key: &'static str, value: &str) {
        if self.preferences.get(key) == Some(value) {
            return;
        }
        if key == library::ORGANIZATION {
            let Some(organization) = Organization::parse(value) else { return };
            self.shelves.shown.organization = Rc::new(organization);
        }
        self.preferences.set(key, value);
        self.save_preferences();
        match (key, &self.services) {
            (super::AUTOPLAY, Some(services)) => services.online.autoplay.store(self.autoplay(), Ordering::Relaxed),
            (super::CROSSFADE, Some(_)) => self.command(Command::SetCrossfade(self.crossfade())),
            _ => {}
        }
    }
}
