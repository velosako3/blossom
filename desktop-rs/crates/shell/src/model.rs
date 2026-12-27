// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything the window shows, and everything a control in it can ask for.

use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Home,
    Search,
    Library,
    Stats,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Queue,
    Lyrics,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn next(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: Rc<str>,
    pub title: Rc<str>,
    pub artists: Rc<str>,
    pub cover: Option<Rc<str>>,
    pub duration_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playback {
    pub track: Option<Track>,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub position_ms: i64,
    pub duration_ms: i64,
    /// Where the seek bar is held, 0 to 1, while it is.
    pub seeking: Option<f32>,
    pub volume: f32,
    pub liked: bool,
}

impl Default for Playback {
    fn default() -> Self {
        Self { track: None, playing: false, shuffle: false, repeat: Repeat::Off, position_ms: 0, duration_ms: 0, seeking: None, volume: 1.0, liked: false }
    }
}

impl Playback {
    pub fn fraction(&self) -> f32 {
        self.seeking.unwrap_or_else(|| (self.position_ms as f32 / self.duration_ms.max(1) as f32).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Go(Page),
    TogglePanel(Panel),
    ShowPanel(Panel),
    /// Play if paused, pause if playing.
    PlayPause,
    Previous,
    Next,
    ToggleShuffle,
    CycleRepeat,
    ToggleLike,
    /// The seek bar moved to this part of the song; nothing jumps yet.
    Seeking(f32),
    /// The seek bar was let go.
    Seek,
    Volume(f32),
    OpenNowPlaying,
    /// A song of the list on screen, by its place.
    Play(usize),
}
