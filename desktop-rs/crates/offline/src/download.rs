// SPDX-License-Identifier: AGPL-3.0-or-later
//! `DownloadManager.kt`: up to three songs at once, encrypted as their bytes arrive. A broken download is tried again
//! after 2, 8 and 30 seconds and goes on where it was. Without a network, or when the limit would be passed, songs wait;
//! nothing is thrown out for them.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

use blossom_sources::{Track, hls};
use reqwest::header::CONTENT_RANGE;
use rusqlite::{OptionalExtension, params};

use crate::cipher::{CHUNK, Encryptor, HEADER, Reader, SEALED, read_header};
use crate::store::{Inner, Offline, Result, usage};
use crate::{Change, Settings, State};

const PARALLEL: usize = 3;
/// YouTube slows open-ended downloads down to the speed of playing, but not ranges up to some 10 MB.
const REQUEST: u64 = 2 * 1024 * 1024;
/// How often progress is written down.
const STEP: u64 = 1024 * 1024;
const MOST_RESTARTS: u32 = 3;

#[derive(Clone, Copy, Default)]
struct Tries {
    failures: usize,
    restarts: u32,
}

pub(crate) struct Jobs {
    pub settings: Settings,
    online: bool,
    /// By the ID of the song, with what tells its thread to stop.
    running: HashMap<String, Arc<AtomicBool>>,
    /// Songs that failed, and when to try again.
    resting: HashMap<String, (Instant, Tries)>,
    threads: usize,
    /// Whether a thread already waits for the next of them.
    waiting: bool,
}

impl Jobs {
    pub fn new(settings: Settings) -> Self {
        Self { settings, online: true, running: HashMap::new(), resting: HashMap::new(), threads: 0, waiting: false }
    }

    /// Whether it was under way; then its thread deletes the file.
    pub fn stop(&mut self, id: &str) -> bool {
        self.resting.remove(id);
        self.running.get(id).inspect(|stop| stop.store(true, Relaxed)).is_some()
    }

    pub fn stop_all(&mut self) {
        self.resting.clear();
        self.running.values().for_each(|stop| stop.store(true, Relaxed));
    }

    pub fn is_writing(&self, file: &Path, store: &Inner) -> bool {
        self.running.keys().any(|id| store.file_of(id) == file)
    }
}

/// Why a download ended early.
enum Stop {
    /// It was told to.
    Asked,
    /// What is here doesn't go with what the server has now.
    Restart,
    OutOfSpace,
    /// And whether anything had arrived.
    Failed(bool),
}

struct Transfer<'a> {
    store: &'a Inner,
    id: &'a str,
    stop: &'a AtomicBool,
    limit: Option<i64>,
    progressed: bool,
}

impl Offline {
    /// Whether there is a network. Without one nothing is downloaded.
    pub fn set_online(&self, online: bool) {
        let before = std::mem::replace(&mut self.0.jobs.lock().unwrap().online, online);
        if before != online {
            self.kick(true);
        }
    }

    /// Looks at what is to be downloaded. `all` also tries songs that wait for space again.
    pub(crate) fn kick(&self, all: bool) {
        let mut jobs = self.0.jobs.lock().unwrap();
        let change = if !jobs.online {
            jobs.stop_all();
            "UPDATE offline_item SET state = 'PAUSED_NETWORK' WHERE state IN ('QUEUED', 'DOWNLOADING')"
        } else if all {
            "UPDATE offline_item SET state = 'QUEUED' WHERE state IN ('PAUSED_NETWORK', 'PAUSED_STORAGE')"
        } else {
            "UPDATE offline_item SET state = 'QUEUED' WHERE state = 'PAUSED_NETWORK'"
        };
        let Ok((changed, pending)) = self.0.pending_after(change) else { return };
        if jobs.online {
            let idle = pending.saturating_sub(jobs.running.len());
            for _ in 0..idle.min(PARALLEL - jobs.threads.min(PARALLEL)) {
                let store = self.0.clone();
                if std::thread::Builder::new().name("download".into()).spawn(move || store.work()).is_ok() {
                    jobs.threads += 1;
                }
            }
            // Something may have to be done sooner than what is waited for.
            self.0.wake.notify_all();
        }
        drop(jobs);
        if changed > 0 {
            (self.0.changed)(Change::Songs);
        }
    }
}

const PENDING: &str = "state IN ('QUEUED', 'DOWNLOADING')";

impl Inner {
    fn pending_after(&self, change: &str) -> Result<(usize, usize)> {
        let db = self.db.lock().unwrap();
        Ok((db.execute(change, [])?, db.query_row(&format!("SELECT count(*) FROM offline_item WHERE {PENDING}"), [], |row| row.get(0))?))
    }

    fn pending(&self) -> Result<Vec<(String, String)>> {
        let db = self.db.lock().unwrap();
        let mut rows = db.prepare_cached(&format!("SELECT track_id, track_json FROM offline_item WHERE {PENDING} ORDER BY rowid"))?;
        rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
    }

    /// Downloads until nothing is left to do.
    fn work(self: Arc<Self>) {
        while let Some((id, track, stop, tries)) = self.next() {
            let result = self.download(&id, &track, &stop);
            let mut jobs = self.jobs.lock().unwrap();
            jobs.running.remove(&id);
            if self.state(&id).is_ok_and(|state| state.is_none()) {
                // It was let go meanwhile.
                let _ = std::fs::remove_file(self.file_of(&id));
                continue;
            }
            let state = match result {
                Ok(()) => State::Saved,
                Err(Stop::Asked) => continue,
                Err(Stop::OutOfSpace) => State::PausedStorage,
                Err(Stop::Restart) if tries.restarts < MOST_RESTARTS => {
                    let _ = std::fs::remove_file(self.file_of(&id));
                    jobs.resting.insert(id, (Instant::now(), Tries { restarts: tries.restarts + 1, ..tries }));
                    continue;
                }
                Err(Stop::Failed(progressed)) => {
                    // Three failures in a row, not three in the whole song.
                    let failures = if progressed { 0 } else { tries.failures };
                    match self.backoff.get(failures) {
                        Some(rest) => {
                            jobs.resting.insert(id, (Instant::now() + *rest, Tries { failures: failures + 1, ..tries }));
                            continue;
                        }
                        None => State::Failed,
                    }
                }
                Err(Stop::Restart) => State::Failed,
            };
            drop(jobs);
            let _ = self.set_state(&id, state);
        }
    }

    /// The next song to download, once there is one, or nothing if this thread isn't needed any more.
    fn next(&self) -> Option<(String, Track, Arc<AtomicBool>, Tries)> {
        let mut jobs = self.jobs.lock().unwrap();
        loop {
            let pending = if jobs.online { self.pending().unwrap_or_default() } else { Vec::new() };
            let now = Instant::now();
            let mut idle = pending.into_iter().filter(|(id, _)| !jobs.running.contains_key(id));
            let due = |id: &String| jobs.resting.get(id).is_none_or(|(at, _)| *at <= now);
            if let Some((id, json)) = idle.find(|(id, _)| due(id)) {
                let tries = jobs.resting.remove(&id).map(|(_, tries)| tries).unwrap_or_default();
                let Ok(track) = serde_json::from_str(&json) else {
                    let _ = self.set_state(&id, State::Failed);
                    continue;
                };
                let stop = Arc::<AtomicBool>::default();
                jobs.running.insert(id.clone(), stop.clone());
                return Some((id, track, stop, tries));
            }
            let Some(at) = jobs.resting.values().map(|(at, _)| *at).min().filter(|_| !jobs.waiting && jobs.online) else {
                jobs.threads -= 1;
                return None;
            };
            jobs.waiting = true;
            jobs = self.wake.wait_timeout(jobs, at.saturating_duration_since(now)).unwrap().0;
            jobs.waiting = false;
        }
    }

    fn download(&self, id: &str, track: &Track, stop: &AtomicBool) -> std::result::Result<(), Stop> {
        let (settings, mut transfer) = {
            let settings = self.jobs.lock().unwrap().settings;
            (settings, Transfer { store: self, id, stop, limit: settings.limit_bytes, progressed: false })
        };
        self.set_state(id, State::Downloading).map_err(|_| Stop::Failed(false))?;
        transfer.run(track, settings).map_err(|stop| match stop {
            Stop::Failed(_) if transfer.stop.load(Relaxed) => Stop::Asked,
            Stop::Failed(_) => Stop::Failed(transfer.progressed),
            stop => stop,
        })
    }
}

impl From<io::Error> for Stop {
    fn from(_: io::Error) -> Self {
        Stop::Failed(false)
    }
}

impl From<rusqlite::Error> for Stop {
    fn from(_: rusqlite::Error) -> Self {
        Stop::Failed(false)
    }
}

impl From<reqwest::Error> for Stop {
    fn from(_: reqwest::Error) -> Self {
        Stop::Failed(false)
    }
}

impl Transfer<'_> {
    fn write_down(&self, size: Option<u64>, done: u64) -> Result<()> {
        let name = self.store.file_of(self.id);
        let name = name.file_name().and_then(|name| name.to_str());
        let query = "UPDATE offline_item SET file_name = ?, bytes = coalesce(?, bytes), downloaded = ? WHERE track_id = ?";
        self.store.db.lock().unwrap().prepare_cached(query)?.execute(params![name, size.map(|size| size as i64), done as i64, self.id])?;
        (self.store.changed)(Change::Bytes);
        Ok(())
    }

    /// Whether `size` bytes fit under the limit.
    fn fits(&self, others: i64, size: u64) -> std::result::Result<(), Stop> {
        if self.limit.is_some_and(|limit| others + size as i64 > limit) { Err(Stop::OutOfSpace) } else { Ok(()) }
    }

    /// Downloads what is missing.
    fn run(&mut self, track: &Track, settings: Settings) -> std::result::Result<(), Stop> {
        let key = self.store.key();
        let path = self.store.file_of(self.id);
        std::fs::create_dir_all(&self.store.folder)?;
        // A file whose last chunk says so is complete: the app ended before that was written down.
        if let Ok(mut whole) = File::open(&path).and_then(|file| Reader::new(key.clone(), file))
            && whole.is_whole()
        {
            return Ok(self.write_down(Some(whole.length()), whole.length())?);
        }
        // It goes on after the last whole chunk, but only if nothing came after that: encrypting a chunk again, perhaps
        // with other bytes, would use a nonce twice. Everything else starts over with new ones.
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
        let body = file.metadata()?.len().checked_sub(HEADER as u64);
        let whole = body.filter(|body| body % SEALED as u64 == 0).map(|body| body / SEALED as u64);
        let known = whole.zip(read_header(&mut file).ok());
        let mut out = match known {
            Some((chunks, prefix)) => {
                file.seek(SeekFrom::End(0))?;
                Encryptor::go_on(BufWriter::new(file), &key, prefix, chunks)
            }
            None => {
                file.set_len(0)?;
                file.rewind()?;
                Encryptor::new(BufWriter::new(file), &key)?
            }
        };
        let mut done = known.map_or(0, |(chunks, _)| chunks * CHUNK as u64);
        let others = {
            let db = self.store.db.lock().unwrap();
            let here = db.query_row("SELECT 1 FROM offline_item WHERE track_id = ?", [self.id], |_| Ok(())).optional()?;
            here.ok_or(Stop::Asked)?;
            usage(&db, self.id)?
        };
        let find = |fresh| (self.store.find)(track, settings.quality, fresh).map_err(|_| Stop::Failed(false));
        let mut stream = find(false)?;
        let mut refreshed = false;
        let mut total: Option<u64> = None;
        let mut reported = done;
        let mut buffer = vec![0; 64 * 1024];
        while total.is_none_or(|total| done < total) {
            if self.stop.load(Relaxed) {
                return Err(Stop::Asked);
            }
            let (mut answer, whole): (Box<dyn Read>, bool) = if hls::is_playlist(&stream.mime_type) {
                let mut song = hls::Reader::open(self.store.http.clone(), &stream)?;
                if total.replace(song.length()).is_some_and(|before| before != song.length()) || done > song.length() {
                    return Err(Stop::Restart);
                }
                song.seek(SeekFrom::Start(done))?;
                (Box::new(song), false)
            } else {
                let mut request = self.store.http.get(&stream.url).header("Range", format!("bytes={done}-{}", done + REQUEST - 1));
                for (name, value) in &stream.headers {
                    request = request.header(name, value);
                }
                let answer = request.send()?;
                let whole = match answer.status().as_u16() {
                    // The address expired: another one, once, and on from here.
                    403 | 410 if !refreshed => {
                        refreshed = true;
                        stream = find(true)?;
                        continue;
                    }
                    416 => return Err(Stop::Restart),
                    200 => true,
                    206 => false,
                    _ => return Err(Stop::Failed(false)),
                };
                if whole {
                    if done > 0 {
                        return Err(Stop::Restart);
                    }
                    total = answer.content_length();
                } else {
                    let range = answer.headers().get(CONTENT_RANGE).and_then(|range| range.to_str().ok()).and_then(content_range);
                    let (from, size) = range.filter(|(from, _)| *from == done).ok_or(Stop::Failed(false))?;
                    debug_assert_eq!(from, done);
                    if total.replace(size).is_some_and(|before| before != size) {
                        return Err(Stop::Restart);
                    }
                }
                (Box::new(answer), whole)
            };
            if let Some(total) = total {
                self.fits(others, total)?;
                self.write_down(Some(total), reported)?;
            }
            let before = done;
            loop {
                let count = answer.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                if self.stop.load(Relaxed) {
                    return Err(Stop::Asked);
                }
                out.write(&buffer[..count])?;
                done += count as u64;
                self.progressed = true;
                self.fits(others, done)?;
                if done - reported >= STEP {
                    self.write_down(None, done)?;
                    reported = done;
                }
            }
            if whole {
                total.get_or_insert(done);
            } else if done == before {
                return Err(Stop::Failed(false));
            }
            refreshed = false;
            if whole {
                break;
            }
        }
        if total != Some(done) {
            return Err(Stop::Failed(false));
        }
        out.finish()?;
        Ok(self.write_down(total, done)?)
    }
}

/// `bytes 0-1048575/3200000` to where it starts and how long everything is.
fn content_range(value: &str) -> Option<(u64, u64)> {
    let (range, size) = value.strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split_once('-')?.0.parse().ok()?, size.parse().ok()?))
}
