// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the tests share.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use blossom_library::Library;
use blossom_library::op::PlayEvent;
use blossom_sources::{ArtistRef, SourceKind, Track, TrackId};

use crate::backends::Backend;
use crate::{Error, Result};

/// A shared folder in memory, and all paths that were written.
#[derive(Default)]
pub struct Memory {
    pub files: Mutex<BTreeMap<String, Vec<u8>>>,
    pub writes: Mutex<Vec<String>>,
}

impl Memory {
    pub fn text(&self, path: &str) -> String {
        String::from_utf8(self.read(path).unwrap()).unwrap()
    }
}

impl Backend for Arc<Memory> {
    fn list(&self, prefix: &str) -> Result<Vec<String>> {
        (**self).list(prefix)
    }
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        (**self).read(path)
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        (**self).write(path, bytes)
    }
}

impl Backend for Memory {
    fn list(&self, prefix: &str) -> Result<Vec<String>> {
        Ok(self.files.lock().unwrap().keys().filter(|path| path.starts_with(prefix)).cloned().collect())
    }
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        self.files.lock().unwrap().get(path).cloned().ok_or_else(|| Error::Missing(path.into()))
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        self.writes.lock().unwrap().push(path.into());
        self.files.lock().unwrap().insert(path.into(), bytes.into());
        Ok(())
    }
}

/// Chance that comes out the same in every run.
pub struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, n: usize) -> usize {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }
}

/// A folder that is gone when the test is over.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("blossom-sync-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A device with a library of its own.
pub struct Device {
    pub id: String,
    pub library: Library,
    pub clock: Arc<AtomicI64>,
    pub folder: Folder,
}

impl Device {
    pub fn new(id: &str) -> Self {
        let (folder, clock) = (Folder::new(), Arc::new(AtomicI64::new(1_800_000_000_000)));
        let library = Library::open_with(&folder.0.join("library.db"), id, { let clock = clock.clone(); move || clock.load(Relaxed) }).unwrap();
        Self { id: id.into(), library, clock, folder }
    }

    pub fn liked(&self) -> Vec<String> {
        let mut liked: Vec<String> = self.library.liked().unwrap().iter().map(|track| track.id.as_str().into()).collect();
        liked.sort();
        liked
    }
}

pub fn track(n: usize) -> Track {
    Track {
        id: TrackId::new(SourceKind::YoutubeMusic, &format!("v{n}")),
        title: format!("Song {n}"),
        artists: vec![ArtistRef::named(format!("Artist {n}"))],
        album: None,
        duration_ms: 180_000,
        artwork_url: None,
        explicit: false,
    }
}

pub fn random_edits(device: &mut Device, dice: &mut Dice, count: usize) {
    for n in 0..count {
        let now = device.clock.fetch_add(1 + dice.below(5_000) as i64, Relaxed);
        let lists = device.library.playlists().unwrap();
        let list = (!lists.is_empty()).then(|| lists[dice.below(lists.len())].id.clone());
        match (dice.below(7), list) {
            (0, _) => _ = device.library.create_playlist(&format!("L{n}"), None, None).unwrap(),
            (1, Some(id)) => device.library.rename_playlist(&id, &format!("R{n}")).unwrap(),
            (2 | 3, Some(id)) => _ = device.library.add_entries(&id, vec![track(dice.below(50)).into()], None).unwrap(),
            (4, Some(id)) => {
                let entries = device.library.playlist(&id).unwrap().unwrap().entries;
                if !entries.is_empty() {
                    device.library.move_entry(&id, &entries[dice.below(entries.len())].id, 0).unwrap();
                }
            }
            (5, _) => _ = device.library.toggle_like(&track(dice.below(20))).unwrap(),
            (6, _) => {
                let event = PlayEvent { id: format!("pe-{}-{n}-{now}", device.id), track: track(dice.below(20)), started_at: now, played_ms: 40_000, counted: true, device_id: device.id.clone() };
                device.library.record_play(event).unwrap();
            }
            _ => {}
        }
    }
}

type Lists = Vec<(String, String, Option<String>, Vec<String>)>;

/// Everything that has to be the same on all devices.
pub fn snapshot(device: &Device) -> (Lists, Vec<String>, Vec<String>) {
    let library = &device.library;
    let read = |id: String| {
        let list = library.playlist(&id).unwrap().unwrap();
        (id, list.name, list.description, list.entries.into_iter().map(|entry| entry.id).collect())
    };
    let mut lists: Lists = library.playlists().unwrap().into_iter().map(|list| read(list.id)).collect();
    lists.sort();
    let mut plays: Vec<String> = library.plays(0, i64::MAX).unwrap().into_iter().map(|play| play.id).collect();
    plays.sort();
    (lists, device.liked(), plays)
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(n, _)| n == name).map_or("", |(_, value)| value)
    }
}

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn status(status: u16) -> Self {
        Self { status, body: Vec::new() }
    }

    pub fn json(text: &str) -> Self {
        Self { status: 200, body: text.into() }
    }
}

/// A web server on this computer. Returns its address.
pub fn serve(answer: impl Fn(Request) -> Reply + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = || {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                line.trim_end().to_owned()
            };
            let first = line();
            let mut first = first.split(' ');
            let (method, address) = (first.next().unwrap().to_owned(), first.next().unwrap());
            let (path, query) = address.split_once('?').unwrap_or((address, ""));
            let headers = std::iter::from_fn(|| line().split_once(": ").map(|(name, value)| (name.to_lowercase(), value.to_owned()))).collect();
            let mut request = Request { method, path: path.into(), query: query.into(), headers, body: Vec::new() };
            let length = request.header("content-length").parse().unwrap_or(0);
            reader.take(length).read_to_end(&mut request.body).unwrap();
            let Reply { status, body } = answer(request);
            write!(&stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            (&stream).write_all(&body).unwrap();
        }
    });
    base
}

/// Doesn't go through a proxy.
pub fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().no_proxy().build().unwrap()
}
