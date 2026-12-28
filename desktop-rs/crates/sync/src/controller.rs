// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SyncController`: the place this device syncs through and the devices it is paired with. Everything here waits for
//! the disk, the keyring or the network, so none of it runs on the thread that draws.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::AtomicU16;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use blossom_library::Opener;
use blossom_store::Secrets;
use reqwest::blocking::Client;

use crate::backends::{Backend, BackendConfig, Keys, WEBDAV_PASSWORD, connect};
use crate::codec::Manifest;
use crate::crypto::random;
use crate::engine::{Engine, Report};
use crate::lan::{Peers, Server, addresses};
use crate::pairing::{PORT, Payload, words};
use crate::{Error, Result, discovery};

/// What happens because of another device, and not because someone asked here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A device with this name paired.
    Paired(String),
    /// It brought changes.
    News,
}

/// What another device needs to pair with this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    /// For the QR code.
    pub link: String,
    /// Eight of them, if this device has an address and a port they can stand for.
    pub words: Option<String>,
}

/// A device in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub last_seen: Option<i64>,
    pub paired: bool,
    pub this: bool,
}

/// How long a stranger has to prove who it is.
const PATIENCE: Duration = Duration::from_secs(20);

pub struct Controller {
    peers: Arc<Peers>,
    http: Client,
    keys: Keys,
    /// Shows a page in the browser.
    browse: Box<dyn Fn(String) + Send + Sync>,
    /// Kept from one sync to the next. Whoever has the lock is the only one that syncs.
    engine: Mutex<Option<Engine>>,
    server: Mutex<Option<Arc<Server>>>,
}

/// What this device is called if nobody gave it a name.
pub fn default_name() -> String {
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    if host.trim().is_empty() || host == "localhost" { if cfg!(windows) { "Windows" } else { "Linux" }.into() } else { host }
}

impl Controller {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        library: Opener,
        secrets: Arc<Secrets>,
        http: Client,
        keys: Keys,
        id: &str,
        name: &str,
        browse: impl Fn(String) + Send + Sync + 'static,
        heard: impl Fn(Heard) + Send + Sync + 'static,
    ) -> Self {
        let peers = Peers { library, secrets, id: id.into(), name: Mutex::new(name.into()), addresses: Mutex::default(), port: AtomicU16::new(0), heard: Box::new(heard) };
        Self { peers: peers.into(), http, keys, browse: Box::new(browse), engine: Mutex::default(), server: Mutex::default() }
    }

    pub fn rename(&self, name: &str) {
        *self.peers.name.lock().unwrap() = name.into();
        if let Some(engine) = &mut *self.engine.lock().unwrap() {
            engine.name = name.into();
        }
    }

    fn engine(&self, backend: Box<dyn Backend>) -> Engine {
        Engine::new(backend, self.peers.library.clone(), &self.peers.id, &self.peers.name.lock().unwrap())
    }

    /// Goes over to another place, once signing in there has worked. An empty password leaves the one that is stored.
    pub fn choose(&self, config: &BackendConfig, password: &str) -> Result<()> {
        if !password.is_empty() {
            self.peers.secrets.put(WEBDAV_PASSWORD, password)?;
        }
        // Without the lock: someone may look at that page for minutes.
        let backend = connect(config, &self.peers.secrets, &self.http, self.keys, Some(&*self.browse))?;
        *self.engine.lock().unwrap() = Some(self.engine(backend));
        Ok(())
    }

    pub fn clear(&self) {
        *self.engine.lock().unwrap() = None;
    }

    /// Syncs with the paired devices and then through the place in `config`.
    pub fn sync(&self, config: Option<&BackendConfig>) -> Report {
        let near = self.sync_near();
        let mut engine = self.engine.lock().unwrap();
        if engine.is_none() && let Some(config) = config {
            match connect(config, &self.peers.secrets, &self.http, self.keys, None) {
                Ok(backend) => *engine = Some(self.engine(backend)),
                Err(Error::SignIn) => return Report { pulled: near, errors: vec!["signed out: choose the service again to sign in".into()], ..Report::default() },
                Err(e) => return Report { pulled: near, errors: vec![e.to_string()], ..Report::default() },
            }
        }
        let mut report = engine.as_ref().map(Engine::sync).unwrap_or_default();
        report.pulled += near;
        report
    }

    /// With every paired device that was heard of. Those that don't answer may be off.
    fn sync_near(&self) -> usize {
        let addresses = self.peers.addresses.lock().unwrap().clone();
        addresses.iter().map(|(id, (host, port))| self.peers.sync(host, *port, id).unwrap_or(0)).sum()
    }

    /// Can be reached by the others from now on, on the port the words stand for if that is free.
    fn listen(&self) -> Result<Arc<Server>> {
        let mut server = self.server.lock().unwrap();
        if let Some(server) = &*server {
            return Ok(server.clone());
        }
        let started = Server::start(self.peers.clone(), PORT, PATIENCE).or_else(|_| Server::start(self.peers.clone(), 0, PATIENCE))?;
        // Devices can still pair without it.
        _ = discovery::start(self.peers.clone(), started.port);
        Ok(server.insert(started).clone())
    }

    /// At the start. Who has never paired isn't listened for.
    pub fn listen_if_paired(&self) -> Result<()> {
        if !self.peers.library.open()?.paired()?.is_empty() {
            self.listen()?;
        }
        Ok(())
    }

    /// Lets another device pair until [`Self::stop_pairing`].
    pub fn start_pairing(&self) -> Result<Pairing> {
        let server = self.listen()?;
        let (for_link, for_words) = (random::<32>(), random::<8>());
        let hosts = addresses();
        let first = hosts.iter().find_map(|host| if let IpAddr::V4(host) = host { Some(*host) } else { None }).filter(|_| server.port == PORT);
        let mut secrets = vec![for_link.to_vec()];
        secrets.extend(first.map(|_| for_words.to_vec()));
        server.open_window(secrets);
        let mut hosts: Vec<String> = hosts.iter().map(IpAddr::to_string).collect();
        if hosts.is_empty() {
            hosts.push("127.0.0.1".into());
        }
        let name = self.peers.name.lock().unwrap().clone();
        Ok(Pairing { link: Payload::new(&self.peers.id, &name, hosts, server.port, &for_link).link(), words: first.map(|host| words(host, for_words)) })
    }

    pub fn stop_pairing(&self) {
        if let Some(server) = &*self.server.lock().unwrap() {
            server.close_window();
        }
    }

    /// Pairs with the device that shows this link or these words, and syncs with it. Returns its name.
    pub fn pair(&self, code: &str) -> Result<String> {
        let code = Payload::read(code).ok_or_else(|| Error::Other("that isn't a blossom pairing code".into()))?;
        // So that the other one can start the next sync.
        self.listen()?;
        let paired = self.peers.pair(&code)?;
        _ = self.peers.sync(&paired.host, paired.port, &paired.id);
        Ok(paired.name)
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        self.peers.forget(id)
    }

    /// This device, those with files in the shared place, and those that are paired.
    pub fn devices(&self, far: &[Manifest]) -> Vec<Row> {
        let mut rows = vec![Row { id: self.peers.id.clone(), name: self.peers.name.lock().unwrap().clone(), last_seen: None, paired: false, this: true }];
        let far = far.iter().filter(|device| device.device_id != self.peers.id);
        rows.extend(far.map(|device| Row { id: device.device_id.clone(), name: device.device_name.clone(), last_seen: Some(device.updated_at), paired: false, this: false }));
        let places: HashMap<String, usize> = rows.iter().enumerate().map(|(at, row)| (row.id.clone(), at)).collect();
        for peer in self.peers.library.open().and_then(|library| library.paired()).unwrap_or_default() {
            match places.get(&peer.id) {
                Some(at) => (rows[*at].paired, rows[*at].last_seen) = (true, rows[*at].last_seen.max(peer.last_seen)),
                None => rows.push(Row { id: peer.id, name: peer.name, last_seen: peer.last_seen, paired: true, this: false }),
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::BackendKind;
    use crate::testing::{Device, Folder, client, track};

    fn controller(device: &Device) -> Controller {
        let secrets = Secrets::in_file(device.folder.0.join("secrets")).into();
        let library = device.library.opener().unwrap();
        Controller::new(library, secrets, client(), Keys::default(), &device.id, &format!("Device {}", device.id), |page| panic!("opened {page}"), |_| {})
    }

    #[test]
    fn two_devices_sync_through_a_folder_and_pair() {
        let shared = Folder::new();
        let config = BackendConfig { kind: BackendKind::Folder, location: shared.0.to_string_lossy().into(), username: String::new() };
        let (mut a, b) = (Device::new("A"), Device::new("B"));
        let (ca, cb) = (controller(&a), controller(&b));
        assert_eq!(ca.sync(None), Report::default(), "nowhere to sync through");
        a.library.like(track(1)).unwrap();
        ca.choose(&config, "").unwrap();
        assert_eq!(ca.sync(Some(&config)).pushed, 1);
        let report = cb.sync(Some(&config));
        assert_eq!((report.pulled, report.errors.as_slice()), (1, &[][..]));
        assert_eq!(b.liked(), a.liked());

        ca.rename("Desk");
        ca.sync(Some(&config));
        // The second one finds the port of the words taken, as both run on one computer.
        let (first, second) = (ca.start_pairing().unwrap(), cb.start_pairing().unwrap());
        assert!(first.words.is_none() || second.words.is_none());
        assert_eq!(cb.pair("hello"), Err(Error::Other("that isn't a blossom pairing code".into())));
        assert_eq!(cb.pair(&first.link).unwrap(), "Desk");
        a.library.like(track(2)).unwrap();
        cb.clear();
        assert_eq!(cb.sync(None).pulled, 1, "straight from the other one");
        let rows = cb.devices(&report.devices);
        assert_eq!(rows.iter().map(|row| (row.id.as_str(), row.name.as_str(), row.paired, row.this)).collect::<Vec<_>>(), [("B", "Device B", false, true), ("A", "Device A", true, false)]);
        assert!(rows[1].last_seen.unwrap() > report.devices[0].updated_at);
        cb.forget("A").unwrap();
        assert_eq!(cb.devices(&[]).len(), 1);
        ca.stop_pairing();
        assert!(cb.pair(&first.link).is_err());
    }

    #[test]
    fn being_signed_out_never_opens_a_page_by_itself() {
        let device = Device::new("A");
        let drive = BackendConfig { kind: BackendKind::GoogleDrive, location: String::new(), username: String::new() };
        assert_eq!(controller(&device).sync(Some(&drive)).errors, ["signed out: choose the service again to sign in"]);
        assert!(!default_name().is_empty());
    }
}
