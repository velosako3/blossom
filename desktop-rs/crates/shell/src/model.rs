// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything the window shows, and everything a control in it can ask for.

use std::rc::Rc;
use std::sync::Arc;

use blossom_sources as sources;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Home,
    Search,
    Library,
    Stats,
    Settings,
}

/// What the middle of the window shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Destination {
    Top(Page),
    Album(Rc<str>),
    Artist(Rc<str>),
    /// A playlist of YouTube Music, not one of blossom's own.
    Playlist(Rc<str>),
    NowPlaying,
}

/// `Navigator`: a stack of screens on top of a page of the sidebar.
#[derive(Debug)]
pub struct Navigator(Vec<Destination>);

impl Default for Navigator {
    fn default() -> Self {
        Self(vec![Destination::Top(Page::Home)])
    }
}

impl Navigator {
    pub fn current(&self) -> &Destination {
        self.0.last().expect("never empty")
    }

    pub fn top(&self) -> Page {
        match self.0[0] {
            Destination::Top(page) => page,
            _ => unreachable!("a page of the sidebar is always first"),
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.0.len() > 1
    }

    /// How deep the current screen is in the stack.
    pub fn depth(&self) -> usize {
        self.0.len()
    }

    pub fn contains(&self, screen: &Destination) -> bool {
        self.0.contains(screen)
    }

    /// False if it is there already.
    pub fn go(&mut self, to: Destination) -> bool {
        if *self.current() == to {
            return false;
        }
        if let Destination::Top(_) = to {
            self.0.clear();
        }
        self.0.push(to);
        true
    }

    pub fn back(&mut self) -> bool {
        self.can_go_back() && self.0.pop().is_some()
    }
}

/// Something that comes from the network.
#[derive(Clone, Debug)]
pub enum Load<T> {
    Loading,
    Ready(T),
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchTab {
    #[default]
    Songs,
    Albums,
    Artists,
    Playlists,
}

/// `SearchUiState`. The results stay while the next ones are on their way.
#[derive(Clone, Debug, Default)]
pub struct Search {
    pub query: Rc<str>,
    pub tab: SearchTab,
    pub recents: Rc<[Rc<str>]>,
    pub results: Option<Rc<Results>>,
    pub failed: bool,
}

#[derive(Clone, Debug)]
pub struct Results {
    pub songs: Arc<[sources::Track]>,
    pub albums: Vec<sources::AlbumSummary>,
    pub artists: Vec<sources::ArtistSummary>,
    pub playlists: Vec<sources::PlaylistSummary>,
}

/// What the page of an album or a playlist shows.
#[derive(Clone, Debug)]
pub struct Collection {
    pub title: Rc<str>,
    pub subtitle: Option<Rc<str>>,
    pub cover: Option<Rc<str>>,
    pub tracks: Arc<[sources::Track]>,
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
    /// None while there is no library to keep it in.
    pub liked: Option<bool>,
}

impl Default for Playback {
    fn default() -> Self {
        Self { track: None, playing: false, shuffle: false, repeat: Repeat::Off, position_ms: 0, duration_ms: 0, seeking: None, volume: 1.0, liked: None }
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
    /// A song of the queue, by its place.
    SkipTo(usize),
    RemoveFromQueue(usize),
    PlayAll { tracks: Arc<[sources::Track]>, index: usize, shuffle: bool },
    Open(Destination),
    Back,
    /// Load the screen again after it failed.
    Retry,
    Query(String),
    /// Enter in the search field: worth remembering.
    CommitQuery,
    Tab(SearchTab),
    RemoveRecent(Rc<str>),
    Minimize,
    ToggleMaximize,
    Close,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_of_the_sidebar_start_over_and_others_stack_up() {
        let mut navigator = Navigator::default();
        assert!(!navigator.back());
        assert!(navigator.go(Destination::Album("a".into())));
        assert!(!navigator.go(Destination::Album("a".into())), "already there");
        navigator.go(Destination::Artist("b".into()));
        assert_eq!((navigator.top(), navigator.depth()), (Page::Home, 3));
        assert!(navigator.back());
        assert_eq!(*navigator.current(), Destination::Album("a".into()));
        navigator.go(Destination::Top(Page::Search));
        assert_eq!((navigator.top(), navigator.can_go_back()), (Page::Search, false));
    }
}
