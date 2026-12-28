// SPDX-License-Identifier: AGPL-3.0-or-later
//! `DownloadManagerTest.kt` and `OfflineStoreTest.kt`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use blossom_library::Library;
use blossom_sources::{ArtistRef, SourceKind, StreamInfo, Track, TrackId};
use blossom_store::Secrets;

use crate::cipher::{HEADER, SEALED};
use crate::{Offline, Reason, Settings, Setup, State};

/// `AudioServer`, and how it misbehaves.
#[derive(Default)]
struct Server {
    songs: Mutex<HashMap<String, Vec<u8>>>,
    asked: Mutex<Vec<String>>,
    /// Hangs up after this part of the first answer.
    drop_first_at: Mutex<Option<f64>>,
    /// Answers the next range that isn't from the start with one that begins a byte earlier.
    wrong_offset: Mutex<bool>,
    /// Answers 416 once and has other bytes then.
    changes_to: Mutex<Option<Vec<u8>>>,
    /// Addresses older than this have expired.
    oldest: AtomicU32,
    slow: Mutex<Duration>,
}

impl Server {
    fn answer(&self, stream: &mut TcpStream) -> Option<()> {
        let mut lines = BufReader::new(stream.try_clone().ok()?).lines();
        let first = lines.next()?.ok()?;
        let headers: Vec<String> = lines.map_while(|line| line.ok().filter(|line| !line.is_empty())).collect();
        let (id, token) = first.split(' ').nth(1)?.strip_prefix('/')?.split_once("?token=")?;
        let header = |name: &str| headers.iter().find_map(|line| line.to_lowercase().strip_prefix(name).map(str::to_owned));
        assert_eq!(header("x-test: ").as_deref(), Some("1"));
        let range = header("range: bytes=")?;
        self.asked.lock().unwrap().push(range.clone());
        if token.parse::<u32>().ok()? < self.oldest.load(Relaxed) {
            return stream.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").ok();
        }
        if let Some(new) = self.changes_to.lock().unwrap().take() {
            self.songs.lock().unwrap().insert(id.into(), new);
            return stream.write_all(b"HTTP/1.1 416 No\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").ok();
        }
        let song = self.songs.lock().unwrap()[id].clone();
        let (from, to) = range.split_once('-')?;
        let (mut from, to) = (from.parse::<usize>().ok()?, to.parse::<usize>().ok()?.min(song.len() - 1));
        if from > 0 && std::mem::take(&mut *self.wrong_offset.lock().unwrap()) {
            from -= 1;
        }
        let body = &song[from..=to];
        write!(stream, "HTTP/1.1 206 Partial\r\ncontent-range: bytes {from}-{to}/{}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", song.len(), body.len()).ok()?;
        if let Some(part) = self.drop_first_at.lock().unwrap().take() {
            return stream.write_all(&body[..(body.len() as f64 * part) as usize]).ok();
        }
        let slow = *self.slow.lock().unwrap();
        for part in body.chunks(32 * 1024) {
            stream.write_all(part).ok()?;
            std::thread::sleep(slow);
        }
        Some(())
    }
}

fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as u8
    };
    (0..length).map(next).collect()
}

fn track(id: &str) -> Track {
    Track {
        id: TrackId::new(SourceKind::YoutubeMusic, id),
        title: format!("Song {id}"),
        artists: vec![ArtistRef::named("Artist")],
        album: None,
        duration_ms: 200_000,
        artwork_url: None,
        explicit: false,
    }
}

struct Harness {
    server: Arc<Server>,
    store: Offline,
    root: PathBuf,
    port: u16,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.store.clear();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Harness {
    fn new(name: &str, songs: &[(&str, usize)]) -> Self {
        let root = std::env::temp_dir().join(format!("blossom-offline-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        drop(Library::open(&root.join("blossom.db"), "dev").unwrap());
        let server = Arc::new(Server::default());
        *server.songs.lock().unwrap() = songs.iter().enumerate().map(|(i, (id, size))| (id.to_string(), noise(i as u64 + 1, *size))).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let serving = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (server, mut stream) = (serving.clone(), stream.unwrap());
                std::thread::spawn(move || server.answer(&mut stream));
            }
        });
        let store = open(&root, port, "secrets.properties");
        Self { server, store, root, port }
    }

    fn song(&self, id: &str) -> Vec<u8> {
        self.server.songs.lock().unwrap()[id].clone()
    }

    fn save(&self, id: &str) {
        self.store.save(&[track(id)], &Reason::Single(track(id).id)).unwrap();
    }

    fn state(&self, id: &str) -> Option<State> {
        self.store.0.state(track(id).id.as_str()).unwrap()
    }

    fn wait(&self, id: &str, state: Option<State>) {
        let end = Instant::now() + Duration::from_secs(20);
        while self.state(id) != state {
            assert!(Instant::now() < end, "still {:?} instead of {state:?}", self.state(id));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn save_and_wait(&self, id: &str) {
        self.save(id);
        self.wait(id, Some(State::Saved));
    }

    fn read(&self, id: &str) -> Vec<u8> {
        let mut all = Vec::new();
        self.store.open_song(&track(id).id).unwrap().read_to_end(&mut all).unwrap();
        all
    }

    fn file(&self, id: &str) -> PathBuf {
        self.store.0.file_of(track(id).id.as_str())
    }

    fn files(&self) -> usize {
        std::fs::read_dir(self.root.join("offline")).map_or(0, |files| files.count())
    }

    /// As if the app had ended before the song was marked as saved.
    fn queue_again(&self, id: &str) {
        self.store.0.set_state(track(id).id.as_str(), State::Queued).unwrap();
        self.server.asked.lock().unwrap().clear();
        self.store.kick(false);
    }
}

fn open(root: &std::path::Path, port: u16, secrets: &str) -> Offline {
    let fresher = AtomicU32::new(0);
    let find = move |track: &Track, _, fresh| {
        let token = if fresh { fresher.fetch_add(1, Relaxed) + 1 } else { fresher.load(Relaxed) };
        Ok(StreamInfo {
            url: format!("http://127.0.0.1:{port}/{}?token={token}", track.id.source_id()),
            headers: vec![("X-Test".into(), "1".into())],
            mime_type: "audio/webm".into(),
            bitrate_kbps: None,
            expires_at: None,
        })
    };
    let setup = Setup {
        database: root.join("blossom.db"),
        folder: root.join("offline"),
        secrets: Arc::new(Secrets::in_file(root.join(secrets))),
        http: reqwest::blocking::Client::builder().no_proxy().build().unwrap(),
        settings: Settings::default(),
        find: Box::new(find),
        changed: Box::new(|_| {}),
    };
    Offline::with_backoff(setup, [Duration::from_millis(50); 3]).unwrap()
}

#[test]
fn a_song_is_saved_encrypted_and_read_back() {
    let h = Harness::new("save", &[("a", 5_000_000)]);
    h.save_and_wait("a");
    assert!(h.read("a") == h.song("a"));
    let saved = h.store.saved().unwrap();
    assert_eq!((saved.bytes, saved.tracks.len(), saved.has(&track("a").id)), (5_000_000, 1, true));
    let asked = h.server.asked.lock().unwrap().clone();
    assert_eq!(asked, ["0-2097151", "2097152-4194303", "4194304-6291455"], "bounded ranges");
    let (file, song) = (std::fs::read(h.file("a")).unwrap(), h.song("a"));
    assert!(!file.windows(32).any(|part| part == &song[123_456..123_488]));
    // Local files are never saved.
    let local = Track { id: TrackId::new(SourceKind::Local, "x"), ..track("x") };
    h.store.save(&[local], &Reason::Untitled).unwrap();
    assert_eq!(h.store.saved().unwrap().states.len(), 1);
}

#[test]
fn without_a_network_songs_wait() {
    let h = Harness::new("network", &[("b", 300_000)]);
    h.store.set_online(false);
    h.save("b");
    h.wait("b", Some(State::PausedNetwork));
    h.store.set_online(true);
    h.wait("b", Some(State::Saved));
    assert!(h.read("b") == h.song("b"));
}

#[test]
fn over_the_limit_songs_wait_until_it_is_raised() {
    let h = Harness::new("limit", &[("a", 2_000_000)]);
    h.store.set(Settings { limit_bytes: Some(1_000_000), ..Settings::default() });
    h.save("a");
    h.wait("a", Some(State::PausedStorage));
    assert!(h.store.saved().unwrap().is_out_of_space());
    h.store.set(Settings::default());
    h.wait("a", Some(State::Saved));
}

#[test]
fn a_broken_download_goes_on_where_it_was() {
    let h = Harness::new("drop", &[("a", 2_000_000)]);
    *h.server.drop_first_at.lock().unwrap() = Some(0.4);
    h.save_and_wait("a");
    let asked = h.server.asked.lock().unwrap().clone();
    assert!(asked.len() == 2 && !asked[1].starts_with("0-"), "{asked:?}");
    assert!(h.read("a") == h.song("a"));
}

#[test]
fn a_finished_file_is_never_encrypted_again() {
    let h = Harness::new("finished", &[("a", 2_000_000)]);
    h.save_and_wait("a");
    let before = std::fs::read(h.file("a")).unwrap();
    h.queue_again("a");
    h.wait("a", Some(State::Saved));
    assert!(h.server.asked.lock().unwrap().is_empty() && std::fs::read(h.file("a")).unwrap() == before);
}

#[test]
fn part_of_a_chunk_at_the_end_means_starting_over() {
    let h = Harness::new("partial", &[("a", 2_000_000)]);
    h.save_and_wait("a");
    let before = std::fs::read(h.file("a")).unwrap();
    std::fs::OpenOptions::new().write(true).open(h.file("a")).unwrap().set_len((HEADER + 3 * SEALED + 100) as u64).unwrap();
    h.queue_again("a");
    h.wait("a", Some(State::Saved));
    assert!(h.server.asked.lock().unwrap()[0].starts_with("0-"));
    assert_ne!(std::fs::read(h.file("a")).unwrap()[..HEADER], before[..HEADER]);
    assert!(h.read("a") == h.song("a"));
}

#[test]
fn an_address_that_expires_on_the_way_is_replaced() {
    let h = Harness::new("expired", &[("big", 5_000_000)]);
    *h.server.slow.lock().unwrap() = Duration::from_millis(1);
    h.save("big");
    while h.server.asked.lock().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(2));
    }
    h.server.oldest.store(1, Relaxed);
    h.wait("big", Some(State::Saved));
    assert!(h.read("big") == h.song("big"));
}

#[test]
fn a_wrong_range_is_refused_and_a_changed_song_starts_over() {
    let h = Harness::new("wrong", &[("big", 5_000_000), ("a", 2_000_000)]);
    *h.server.wrong_offset.lock().unwrap() = true;
    h.save_and_wait("big");
    assert!(h.read("big") == h.song("big"));
    *h.server.drop_first_at.lock().unwrap() = Some(0.4);
    h.save("a");
    while h.server.drop_first_at.lock().unwrap().is_some() {
        std::thread::sleep(Duration::from_millis(1));
    }
    *h.server.changes_to.lock().unwrap() = Some(noise(7, 1_500_000));
    h.wait("a", Some(State::Saved));
    assert!(h.read("a") == h.song("a") && h.song("a").len() == 1_500_000);
}

#[test]
fn letting_go_during_a_download_leaves_no_file() {
    let h = Harness::new("unsave", &[("a", 2_000_000)]);
    *h.server.slow.lock().unwrap() = Duration::from_millis(20);
    h.save("a");
    h.wait("a", Some(State::Downloading));
    std::thread::sleep(Duration::from_millis(200));
    h.store.unsave(&Reason::Single(track("a").id)).unwrap();
    assert_eq!(h.state("a"), None);
    // The download deletes it when it notices, which takes a busy computer a while.
    let end = Instant::now() + Duration::from_secs(20);
    while h.files() > 0 {
        assert!(Instant::now() < end, "the file is still there");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(h.files(), 0);
}

#[test]
fn a_song_that_cannot_be_decrypted_is_downloaded_again() {
    let h = Harness::new("heal", &[("b", 300_000)]);
    h.save_and_wait("b");
    let other = open(&h.root, h.port, "other.properties");
    assert!(other.open_song(&track("b").id).is_none());
    h.wait("b", Some(State::Saved));
    assert!(other.open_song(&track("b").id).is_some());
}

#[test]
fn a_song_stays_while_any_playlist_has_it() {
    let h = Harness::new("references", &[("a", 200_000), ("c", 120_000)]);
    h.store.save_playlist("one", &[track("a")]).unwrap();
    h.store.save_playlist("two", &[track("a")]).unwrap();
    h.wait("a", Some(State::Saved));
    h.store.unsave_playlist("one").unwrap();
    assert_eq!((h.state("a"), h.files()), (Some(State::Saved), 1));
    h.store.playlist_changed("two", &[track("c")]).unwrap();
    assert_eq!(h.state("a"), None);
    h.wait("c", Some(State::Saved));
    assert_eq!((h.files(), h.store.saved().unwrap().playlists.len()), (1, 1));
    h.store.clear().unwrap();
    let saved = h.store.saved().unwrap();
    assert_eq!((saved.states.len(), saved.bytes, saved.playlists.len(), h.files()), (0, 0, 0, 0));
}

#[test]
fn at_the_start_strays_go_and_the_other_apps_songs_come() {
    let h = Harness::new("start", &[("a", 200_000)]);
    h.save_and_wait("a");
    let old = h.root.join("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::rename(h.file("a"), old.join(h.file("a").file_name().unwrap())).unwrap();
    std::fs::write(h.root.join("offline/leftover.blsm"), "x").unwrap();
    h.store.begin(Some(old));
    let end = Instant::now() + Duration::from_secs(5);
    while h.root.join("offline/leftover.blsm").exists() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.read("a") == h.song("a"));
}
