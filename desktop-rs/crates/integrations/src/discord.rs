// SPDX-License-Identifier: AGPL-3.0-or-later
//! "Listening to …" in Discord, through the socket or pipe its app opens on this computer. Without Discord nothing happens.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use blossom_sources::Track;
use serde_json::{Value, json};

/// Discord takes a change this often at most.
const EVERY: Duration = Duration::from_secs(5);
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const MAX_FRAME: u32 = 1 << 20;

/// What Discord shows: a song and where in it the player is.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub track: Track,
    pub playing: bool,
    pub position_ms: i64,
    /// When it was there, in milliseconds since 1970.
    pub at_ms: i64,
}

impl Shown {
    fn started_ms(&self) -> i64 {
        self.at_ms - self.position_ms
    }

    /// Whether Discord would show the same.
    pub fn is_like(&self, other: &Self) -> bool {
        self.track.id == other.track.id && self.playing == other.playing && (!self.playing || (self.started_ms() - other.started_ms()).abs() < 2_500)
    }
}

/// `PresenceBuilder.activity`.
pub fn activity(shown: &Shown) -> Value {
    let short = |text: &str| text.chars().take(128).collect::<String>();
    let track = &shown.track;
    let mut activity = json!({
        "type": 2, // Listening
        "details": short(&track.title),
        "state": short(&format!("by {}{}", track.artist_names(), if shown.playing { "" } else { " · paused" })),
        "assets": { "large_text": short(track.album.as_ref().map_or(&track.title, |album| &album.title)) },
    });
    if shown.playing {
        let start = shown.started_ms();
        activity["timestamps"] = json!({ "start": start });
        if track.duration_ms > 0 {
            activity["timestamps"]["end"] = (start + track.duration_ms).into();
        }
    }
    if let Some(cover) = track.artwork_url.as_ref().filter(|url| url.starts_with("https://")) {
        activity["assets"]["large_image"] = cover.as_str().into();
    }
    activity
}

trait Pipe: Read + Write + Send {}
impl<T: Read + Write + Send> Pipe for T {}

struct Discord {
    application: String,
    pipe: Option<Box<dyn Pipe>>,
    nonce: u64,
    /// Where to look for its socket.
    folders: Vec<PathBuf>,
}

impl Discord {
    fn connect(&mut self) -> bool {
        if self.pipe.is_some() {
            return true;
        }
        let folders = std::mem::take(&mut self.folders);
        let found = (0..10).any(|n| open(&folders, n).any(|pipe| self.greet(pipe)));
        self.folders = folders;
        found
    }

    /// Says hello, and keeps the connection if the answer is right.
    fn greet(&mut self, pipe: Box<dyn Pipe>) -> bool {
        self.pipe = Some(pipe);
        let hello = json!({ "v": 1, "client_id": self.application });
        let welcome = matches!(self.exchange(HANDSHAKE, &hello), Ok(FRAME));
        if !welcome {
            self.pipe = None;
        }
        welcome
    }

    /// Sends a frame and takes the answer, whose kind it returns.
    fn exchange(&mut self, kind: u32, body: &Value) -> io::Result<u32> {
        let pipe = self.pipe.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        write_frame(pipe, kind, &body.to_string())?;
        read_frame(pipe).map(|(kind, _)| kind)
    }

    /// Shows this, or nothing any more.
    fn show(&mut self, shown: Option<&Shown>) {
        if shown.is_none() && self.pipe.is_none() || !self.connect() {
            return;
        }
        let mut arguments = json!({ "pid": std::process::id() });
        if let Some(shown) = shown {
            arguments["activity"] = activity(shown);
        }
        self.nonce += 1;
        let command = json!({ "cmd": "SET_ACTIVITY", "args": arguments, "nonce": self.nonce.to_string() });
        if self.exchange(FRAME, &command).is_err() {
            self.pipe = None;
        }
    }

    fn run(mut self, changes: &Receiver<Option<Shown>>) {
        let mut next: Option<Option<Shown>> = None;
        let mut free_at = Instant::now();
        loop {
            // The latest change counts, once Discord takes one again. That nothing plays is said at once.
            let wait = free_at.saturating_duration_since(Instant::now());
            match &next {
                None => match changes.recv() {
                    Ok(change) => next = Some(change),
                    Err(_) => return self.show(None),
                },
                Some(shown) if shown.is_none() || wait.is_zero() => {
                    self.show(shown.as_ref());
                    free_at = Instant::now() + EVERY;
                    next = None;
                }
                Some(_) => match changes.recv_timeout(wait) {
                    Ok(change) => next = Some(change),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return self.show(None),
                },
            }
        }
    }
}

#[cfg(unix)]
fn open(folders: &[PathBuf], n: u32) -> impl Iterator<Item = Box<dyn Pipe>> {
    use std::os::unix::net::UnixStream;
    // Also where Flatpak and Snap put it.
    let names = ["", "app/com.discordapp.Discord/", "snap.discord/"];
    folders.iter().flat_map(move |folder| names.map(|inside| folder.join(format!("{inside}discord-ipc-{n}")))).filter_map(|path| {
        let socket = UnixStream::connect(path).ok()?;
        socket.set_read_timeout(Some(EVERY)).ok()?;
        socket.set_write_timeout(Some(EVERY)).ok()?;
        Some(Box::new(socket) as Box<dyn Pipe>)
    })
}

#[cfg(windows)]
fn open(_: &[PathBuf], n: u32) -> impl Iterator<Item = Box<dyn Pipe>> + use<> {
    let pipe = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{n}"));
    pipe.ok().map(|pipe| Box::new(pipe) as Box<dyn Pipe>).into_iter()
}

fn write_frame(to: &mut dyn Write, kind: u32, json: &str) -> io::Result<()> {
    let frame = [&kind.to_le_bytes()[..], &(json.len() as u32).to_le_bytes(), json.as_bytes()].concat();
    to.write_all(&frame)?;
    to.flush()
}

fn read_frame(from: &mut dyn Read) -> io::Result<(u32, String)> {
    let mut number = || {
        let mut bytes = [0; 4];
        from.read_exact(&mut bytes).map(|()| u32::from_le_bytes(bytes))
    };
    let (kind, length) = (number()?, number()?);
    if length > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; length as usize];
    from.read_exact(&mut body)?;
    String::from_utf8(body).map(|body| (kind, body)).map_err(|_| io::ErrorKind::InvalidData.into())
}

/// Tells Discord what plays until it is dropped. It has a thread of its own, since Discord can take its time.
pub struct Presence {
    changes: Sender<Option<Shown>>,
    last: Option<Shown>,
}

impl Presence {
    /// None if this build has no ID to speak to Discord with.
    pub fn new() -> Option<Self> {
        let folders = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().filter_map(std::env::var_os).map(PathBuf::from).chain([PathBuf::from("/tmp")]);
        let mut folders: Vec<PathBuf> = folders.collect();
        folders.dedup();
        (!crate::keys::DISCORD_APPLICATION_ID.is_empty()).then(|| Self::with(crate::keys::DISCORD_APPLICATION_ID, folders))
    }

    fn with(application: &str, folders: Vec<PathBuf>) -> Self {
        let discord = Discord { application: application.into(), pipe: None, nonce: 0, folders };
        let (changes, seen) = channel();
        std::thread::Builder::new().name("discord".into()).stack_size(256 * 1024).spawn(move || discord.run(&seen)).expect("a thread");
        Self { changes, last: None }
    }

    pub fn show(&mut self, shown: Option<Shown>) {
        let same = match (&self.last, &shown) {
            (Some(old), Some(new)) => new.is_like(old),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.last.clone_from(&shown);
            // The thread is there as long as this is.
            let _ = self.changes.send(shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use blossom_sources::{AlbumRef, ArtistRef, SourceKind, TrackId};

    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn shown(playing: bool) -> Shown {
        let track = Track {
            id: TrackId::new(SourceKind::YoutubeMusic, "x"),
            title: "Around the World".into(),
            artists: vec![ArtistRef::named("Daft Punk"), ArtistRef::named("Someone")],
            album: Some(AlbumRef { id: Some("a".into()), title: "Homework".into() }),
            duration_ms: 430_000,
            artwork_url: Some("https://example.com/art.jpg".into()),
            explicit: false,
        };
        Shown { track, playing, position_ms: 60_000, at_ms: NOW }
    }

    #[test]
    fn what_plays() {
        let activity = activity(&shown(true));
        assert_eq!((&activity["details"], &activity["state"], &activity["type"]), (&json!("Around the World"), &json!("by Daft Punk, Someone"), &json!(2)));
        assert_eq!(activity["timestamps"], json!({ "start": NOW - 60_000, "end": NOW - 60_000 + 430_000 }));
        assert_eq!(activity["assets"], json!({ "large_image": "https://example.com/art.jpg", "large_text": "Homework" }));
    }

    #[test]
    fn what_is_paused_has_no_times() {
        let activity = activity(&shown(false));
        assert_eq!((activity.get("timestamps"), &activity["state"]), (None, &json!("by Daft Punk, Someone · paused")));
    }

    #[test]
    fn only_a_jump_or_another_song_is_a_change() {
        let now = shown(true);
        assert!(Shown { position_ms: 70_000, at_ms: NOW + 10_100, ..now.clone() }.is_like(&now));
        assert!(!Shown { position_ms: 90_000, ..now.clone() }.is_like(&now));
        assert!(!shown(false).is_like(&now));
        assert!(Shown { at_ms: NOW + 60_000, ..shown(false) }.is_like(&shown(false)));
    }

    #[test]
    fn frames() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, 1, r#"{"a":1}"#).unwrap();
        assert_eq!(bytes[..8], [1, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(read_frame(&mut &bytes[..]).unwrap(), (1, r#"{"a":1}"#.into()));
        assert!(read_frame(&mut &[1, 0, 0, 0, 0, 0, 0, 1, 0][..]).is_err(), "too long");
    }

    #[cfg(unix)]
    #[test]
    fn discord_hears_what_plays_and_when_it_ends() {
        let folder = std::env::temp_dir().join(format!("blossom-discord-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let _ = std::fs::remove_file(folder.join("discord-ipc-0"));
        let server = std::os::unix::net::UnixListener::bind(folder.join("discord-ipc-0")).unwrap();
        let mut presence = Presence::with("123", vec![folder.clone()]);
        presence.show(Some(shown(true)));
        let (mut socket, _) = server.accept().unwrap();
        let mut hear = |answer: &str| {
            let (kind, body) = read_frame(&mut socket).unwrap();
            write_frame(&mut socket, 1, answer).unwrap();
            (kind, serde_json::from_str::<Value>(&body).unwrap())
        };
        assert_eq!(hear(r#"{"evt":"READY"}"#), (0, json!({ "v": 1, "client_id": "123" })));
        let (kind, command) = hear(r#"{"cmd":"SET_ACTIVITY"}"#);
        assert_eq!((kind, &command["cmd"], &command["args"]["activity"]["details"]), (1, &json!("SET_ACTIVITY"), &json!("Around the World")));
        drop(presence);
        let (_, command) = hear("{}");
        assert_eq!(command["args"].get("activity"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn without_discord_there_is_no_connection() {
        let mut discord = Discord { application: "123".into(), pipe: None, nonce: 0, folders: vec!["/nowhere".into()] };
        assert!(!discord.connect());
    }
}
