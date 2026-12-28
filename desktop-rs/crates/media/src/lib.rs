// SPDX-License-Identifier: AGPL-3.0-or-later
//! `SystemMediaControls`: media keys and the player controls of the system, MPRIS on Linux and the System Media
//! Transport Controls on Windows. Everything happens on a thread of its own, so the window never waits for the system.

#[cfg(target_os = "linux")]
#[path = "mpris.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub cover: Option<String>,
    pub length_ms: i64,
}

/// What somebody asked for outside the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    SeekBy(i64),
    SeekTo(i64),
    Volume(f32),
}

enum Update {
    Song(Option<Song>),
    Playback { playing: bool, position_ms: i64, volume: f32 },
}

/// The song and where it is, as last heard.
struct Now {
    song: Option<Song>,
    playing: bool,
    position_ms: i64,
    volume: f32,
    at: Instant,
}

/// What changed for those who follow along.
#[derive(Debug, Default, PartialEq)]
struct Changes {
    song: bool,
    playing: bool,
    volume: bool,
    /// It isn't where it would be if it had simply gone on.
    jumped: bool,
}

/// The player says where it is a little early or late.
const LEEWAY_MS: i64 = 1_000;

impl Now {
    fn new(now: Instant) -> Self {
        Self { song: None, playing: false, position_ms: 0, volume: 1.0, at: now }
    }

    fn position_ms(&self, now: Instant) -> i64 {
        if !self.playing {
            return self.position_ms;
        }
        let gone = self.position_ms + now.saturating_duration_since(self.at).as_millis() as i64;
        self.song.as_ref().filter(|song| song.length_ms > 0).map_or(gone, |song| gone.min(song.length_ms))
    }

    fn update(&mut self, update: Update, now: Instant) -> Changes {
        match update {
            Update::Song(song) => {
                let changed = self.song != song;
                if changed {
                    (self.song, self.position_ms, self.at) = (song, 0, now);
                }
                Changes { song: changed, ..Changes::default() }
            }
            Update::Playback { playing, position_ms, volume } => {
                let changes = Changes {
                    song: false,
                    playing: self.playing != playing,
                    volume: self.volume != volume,
                    jumped: (self.position_ms(now) - position_ms).abs() > LEEWAY_MS,
                };
                (self.playing, self.position_ms, self.volume, self.at) = (playing, position_ms, volume, now);
                changes
            }
        }
    }
}

pub struct MediaControls(system::Sender);

impl MediaControls {
    /// `window` is the handle of the window on Windows. `failed` hears why there are no controls, if there are none.
    pub fn new(window: isize, asked: impl Fn(Request) + Send + Sync + 'static, failed: impl FnOnce(String) + Send + 'static) -> Self {
        let (send, receive) = system::channel();
        let run = move || {
            if let Err(e) = system::run(window, receive, asked) {
                failed(e.to_string());
            }
        };
        // Without a thread there are no controls, and the updates go nowhere.
        _ = std::thread::Builder::new().name("media controls".into()).stack_size(256 * 1024).spawn(run);
        Self(send)
    }

    pub fn song(&self, song: Option<Song>) {
        _ = self.0.send(Update::Song(song));
    }

    /// Cheap enough for every time the player says where it is.
    pub fn playback(&self, playing: bool, position_ms: i64, volume: f32) {
        _ = self.0.send(Update::Playback { playing, position_ms, volume });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    pub(crate) fn song() -> Song {
        let (artists, cover) = (vec!["SZA".into(), "Travis Scott".into()], Some("https://img/x.jpg".into()));
        Song { id: "ytm:abc-123_x".into(), title: "Love Galore".into(), artists, album: Some("Ctrl".into()), cover, length_ms: 275_000 }
    }

    #[test]
    fn a_song_that_goes_on_is_no_jump_and_a_seek_is() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let at = |playing, position_ms| Update::Playback { playing, position_ms, volume: 1.0 };
        let mut now = Now::new(start);
        assert_eq!(now.update(Update::Song(Some(song())), start), Changes { song: true, ..Changes::default() });
        assert_eq!(now.update(at(true, 0), start), Changes { playing: true, ..Changes::default() });
        assert_eq!(now.position_ms(after(2_500)), 2_500);
        assert_eq!(now.update(at(true, 5_300), after(5_000)), Changes::default());
        assert_eq!(now.update(at(true, 60_000), after(6_000)), Changes { jumped: true, ..Changes::default() });
        assert_eq!(now.update(at(false, 61_000), after(7_000)), Changes { playing: true, ..Changes::default() });
        assert_eq!(now.position_ms(after(90_000)), 61_000, "it stands still while paused");
        assert_eq!(now.update(at(true, 274_000), after(90_000)), Changes { playing: true, jumped: true, ..Changes::default() });
        assert_eq!(now.position_ms(after(99_000)), 275_000, "never past the end");
    }
}
