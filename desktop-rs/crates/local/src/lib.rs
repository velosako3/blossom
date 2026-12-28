// SPDX-License-Identifier: AGPL-3.0-or-later
//! `feature/library/local`: finds the music in the folders you chose, reads its tags, and looks again when a file
//! changes. Its one thread is only there while there are folders.

mod tags;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use blossom_sources::{Track, TrackId};
use notify::{RecursiveMode, Watcher};

pub use tags::lyrics;

const MUSIC: [&str; 7] = ["mp3", "flac", "m4a", "aac", "ogg", "opus", "wav"];
/// Copying an album touches many files: it is read once that is over.
const SETTLE: Duration = Duration::from_millis(400);

/// What a file was when its tags were read.
type Stamp = (SystemTime, u64);

#[derive(Default)]
struct Found {
    files: HashMap<PathBuf, (Stamp, TrackId)>,
    tracks: Arc<[Track]>,
}

enum Tell {
    /// A file changed.
    Look,
    /// Other folders have a thread of their own now.
    Stop,
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Local(Arc<Inner>);

struct Inner {
    found: Mutex<Found>,
    thread: Mutex<Option<Sender<Tell>>>,
    artwork: PathBuf,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Local {
    /// Covers are written to `artwork`. `changed` is called from another thread when [`Local::tracks`] is new.
    pub fn new(artwork: PathBuf, changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(Inner { found: Mutex::default(), thread: Mutex::new(None), artwork, changed: Box::new(changed) }))
    }

    /// Looks through these folders from now on, and at once.
    pub fn set_folders(&self, folders: Vec<PathBuf>) {
        let mut thread = self.0.thread.lock().unwrap();
        if let Some(old) = thread.take() {
            let _ = old.send(Tell::Stop);
        }
        if folders.is_empty() {
            *self.0.found.lock().unwrap() = Found::default();
            return (self.0.changed)();
        }
        let (tell, told) = channel();
        *thread = Some(tell.clone());
        let inner = self.0.clone();
        let _ = std::thread::Builder::new().name("local".into()).spawn(move || inner.watch(&folders, tell, &told));
    }

    /// Sorted by title.
    pub fn tracks(&self) -> Arc<[Track]> {
        self.0.found.lock().unwrap().tracks.clone()
    }

    /// Where the song is, if its file is still there.
    pub fn path(&self, id: &TrackId) -> Option<PathBuf> {
        let found = self.0.found.lock().unwrap();
        found.files.iter().filter(|(_, (_, song))| song == id).map(|(path, _)| path).find(|path| path.is_file()).cloned()
    }
}

impl Inner {
    fn watch(&self, folders: &[PathBuf], tell: Sender<Tell>, told: &Receiver<Tell>) {
        // Watching starts first, so that nothing is missed in between. Without it, folders are read once.
        let on_event = move |event: notify::Result<notify::Event>| {
            // Reading a file is an event too, and this reads them all.
            if event.is_ok_and(|event| !event.kind.is_access()) {
                let _ = tell.send(Tell::Look);
            }
        };
        let mut watcher = notify::recommended_watcher(on_event).ok();
        for folder in folders {
            if let Some(watcher) = &mut watcher {
                let _ = watcher.watch(folder, RecursiveMode::Recursive);
            }
        }
        loop {
            if !self.look(folders, told) {
                return;
            }
            // Until something changes, and then until nothing has for a moment.
            let Ok(Tell::Look) = told.recv() else { return };
            loop {
                match told.recv_timeout(SETTLE) {
                    Ok(Tell::Look) => {}
                    Err(RecvTimeoutError::Timeout) => break,
                    Ok(Tell::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    }

    /// Reads the files that are new or have changed. False if it was told to stop.
    fn look(&self, folders: &[PathBuf], told: &Receiver<Tell>) -> bool {
        let mut paths = Vec::new();
        folders.iter().for_each(|folder| collect(folder, &mut paths, 0));
        paths.sort();
        paths.dedup();
        let (mut known, before) = {
            let found = self.found.lock().unwrap();
            let songs: HashMap<TrackId, Track> = found.tracks.iter().map(|track| (track.id.clone(), track.clone())).collect();
            (songs, found.files.clone())
        };
        let (mut files, mut again) = (HashMap::new(), false);
        for path in paths {
            while let Ok(message) = told.try_recv() {
                match message {
                    Tell::Look => again = true,
                    Tell::Stop => return false,
                }
            }
            let Ok(about) = path.metadata() else { continue };
            let stamp = (about.modified().unwrap_or(SystemTime::UNIX_EPOCH), about.len());
            let id = match before.get(&path) {
                Some((old, id)) if *old == stamp => id.clone(),
                _ => {
                    let track = tags::read(&path, &self.artwork);
                    let id = track.id.clone();
                    known.insert(id.clone(), track);
                    id
                }
            };
            files.insert(path, (stamp, id));
        }
        let here: HashSet<&TrackId> = files.values().map(|(_, id)| id).collect();
        known.retain(|id, _| here.contains(id));
        let mut tracks: Vec<Track> = known.into_values().collect();
        tracks.sort_by_cached_key(|track| (track.title.to_lowercase(), track.id.as_str().to_owned()));
        let mut found = self.found.lock().unwrap();
        let new = *found.tracks != *tracks;
        found.files = files;
        if new {
            found.tracks = tracks.into();
        }
        drop(found);
        if new {
            (self.changed)();
        }
        !again || self.look(folders, told)
    }
}

/// Every music file in and below a folder.
fn collect(folder: &Path, into: &mut Vec<PathBuf>, depth: usize) {
    // A link can lead back up.
    if depth > 32 {
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, into, depth + 1);
        } else if path.extension().and_then(|end| end.to_str()).is_some_and(|end| MUSIC.contains(&end.to_lowercase().as_str())) {
            into.push(path);
        }
    }
}

/// `FolderScannerTest.kt`.
#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../feature/library/src/commonTest/resources/fixtures/audio");

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("blossom-local-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(folder.join("music/deeper")).unwrap();
            Self(folder)
        }

        fn add(&self, fixture: &str, to: &str) -> PathBuf {
            let path = self.0.join("music").join(to);
            std::fs::copy(Path::new(FIXTURES).join(fixture), &path).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn titles(local: &Local) -> Vec<String> {
        local.tracks().iter().map(|track| track.title.clone()).collect()
    }

    #[test]
    fn tags_are_read_and_files_without_any_go_by_their_name() {
        let folder = Folder::new("read");
        for (fixture, to) in [("tagged.mp3", "a.mp3"), ("tagged.flac", "deeper/B.FLAC"), ("tagged.opus", "c.opus"), ("untagged_take_3.opus", "untagged_take_3.opus"), ("notes.txt", "notes.txt")] {
            folder.add(fixture, to);
        }
        let (send, changes) = channel();
        let local = Local::new(folder.0.join("artwork"), move || send.send(()).unwrap());
        local.set_folders(vec![folder.0.join("music"), folder.0.join("music/deeper")]);
        changes.recv_timeout(Duration::from_secs(10)).unwrap();
        let tracks = local.tracks();
        assert_eq!(tracks.len(), 4);
        let by = |title: &str| tracks.iter().find(|track| track.title == title).unwrap();
        let song = by("Silent Song");
        assert_eq!((song.artist_names(), song.album.as_ref().unwrap().title.as_str()), ("Quiet Artist".into(), "Hush"));
        assert_eq!(song.id, tags::id("silent  song", "QUIET ARTIST", " hush"));
        assert_eq!(by("Lossless Silence").artist_names(), "Flac Band");
        let bare = by("untagged_take_3");
        assert_eq!((bare.artist_names(), &bare.album), ("Unknown artist".into(), &None));
        assert!(tracks.iter().all(|track| track.duration_ms > 0));
        let path = local.path(&song.id).unwrap();
        assert_eq!(path, folder.0.join("music/a.mp3"));
        std::fs::remove_file(path).unwrap();
        assert_eq!(local.path(&song.id), None);
    }

    #[test]
    fn changes_are_noticed() {
        let folder = Folder::new("watch");
        folder.add("tagged.mp3", "a.mp3");
        let (send, changes) = channel();
        let local = Local::new(folder.0.join("artwork"), move || send.send(()).unwrap());
        let wait = || changes.recv_timeout(Duration::from_secs(10)).unwrap();
        local.set_folders(vec![folder.0.join("music")]);
        wait();
        let new = folder.add("tagged.flac", "deeper/b.flac");
        wait();
        assert_eq!(titles(&local), ["Lossless Silence", "Silent Song"]);
        std::fs::remove_file(new).unwrap();
        wait();
        assert_eq!(titles(&local), ["Silent Song"]);
        // Reading the files didn't look like a change to them.
        assert!(changes.recv_timeout(Duration::from_secs(1)).is_err());
        local.set_folders(Vec::new());
        wait();
        assert!(local.tracks().is_empty());
    }
}
