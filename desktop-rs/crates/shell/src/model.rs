// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything the window shows, and everything a control in it can ask for.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use blossom_library::shelf::{Organization, Sort};
use blossom_library::stats::{PeriodKind, PeriodStats};
use blossom_library::{Playlist, Summary};
use blossom_offline as offline;
use blossom_player::EqSettings;
use blossom_sources as sources;
use blossom_sources::trackers::TrackerSong;

use crate::sync;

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
    /// One of blossom's own.
    Own(Rc<str>),
    LocalFiles,
    /// The artists with unreleased catalogues, and one of them.
    Unreleased,
    UnreleasedArtist(Rc<str>),
    Import,
    Equalizer,
    Storage,
    Licenses,
    SignIn(Account),
    Sync,
    Pair,
    NowPlaying,
    /// The story of a period, which starts at this time.
    Wrapped { kind: PeriodKind, start: i64 },
}

/// What someone can sign in to. Everything public works without.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Account {
    YoutubeMusic,
    Spotify,
    LastFm,
    ListenBrainz,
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

/// What can be played here and now.
#[derive(Clone, Default)]
pub struct Here {
    pub online: bool,
    pub saved: Rc<offline::Saved>,
    /// Music files in your folders, and the folders.
    pub local: Arc<[sources::Track]>,
    pub local_ids: Rc<HashSet<sources::TrackId>>,
    pub folders: Rc<[Rc<str>]>,
}

impl Here {
    pub fn is_available(&self, track: &sources::Track) -> bool {
        match track.id.kind() {
            sources::SourceKind::Local => self.local_ids.contains(&track.id),
            _ => self.online || self.saved.has(&track.id),
        }
    }
}

/// What Home has to offer without a network.
#[derive(Clone)]
pub struct OfflineHome {
    pub playlists: Rc<[Summary]>,
    pub recent: Arc<[sources::Track]>,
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
    /// Without a network, what was found is what is here.
    pub offline: bool,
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

/// `LibrarySegment`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Segment {
    #[default]
    Playlists,
    Liked,
    Local,
    Saved,
}

/// The page of the library.
#[derive(Clone, Default)]
pub struct Library {
    pub segment: Segment,
    /// None until they have been read.
    pub playlists: Option<Rc<[Summary]>>,
    pub organization: Rc<Organization>,
    pub liked: Arc<[sources::Track]>,
    pub here: Here,
    pub query: Rc<str>,
    /// The folder that is open.
    pub folder: Option<Rc<str>>,
}

impl Library {
    pub fn playlist(&self, id: &str) -> Option<&Summary> {
        self.playlists.as_ref()?.iter().find(|playlist| playlist.id == id)
    }
}

/// The page of one of blossom's own playlists. Its entries are in the order they are seen in, also while one is dragged.
#[derive(Clone)]
pub struct OwnPlaylist {
    pub list: Rc<Playlist>,
    /// What the fields hold.
    pub name: Rc<str>,
    pub description: Rc<str>,
    /// Entries by their IDs.
    pub selected: Rc<[Rc<str>]>,
}

/// What lies over the window: a sheet or a dialog.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {
    /// The "+" of the library.
    Add,
    Sort,
    Playlist(Rc<str>),
    MoveToFolder(Rc<str>),
    Folder(Rc<str>),
    /// The menu of a playlist's own page.
    Own(Rc<str>),
    Delete(Rc<str>),
    /// Asks which playlist these go into.
    AddTo(Arc<[sources::Track]>),
    Name(Naming, Rc<str>),
    Queue,
    /// The menu of the player.
    Player,
    SleepTimer,
    /// Asks whether to delete all saved music.
    RemoveSaved,
    /// Asks which playlist an import goes into.
    ImportInto,
    Replace(Replacement),
    /// The menu of a song on a tracker.
    Song(Rc<TrackerSong>),
    /// Waits for the approval on Last.fm's page.
    LastFm,
    /// Asks for the token of ListenBrainz; what is typed so far.
    Token(Rc<str>),
    /// Asks for the address of a server to sync through.
    Server(sync::Server),
    /// Asks whether to no longer trust this device, by ID and name.
    ForgetDevice(Rc<str>, Rc<str>),
}

/// A song that is to take the place of a playlist's entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    pub playlist: Rc<str>,
    pub entry: Rc<str>,
    /// Of what is to be replaced.
    pub title: Rc<str>,
    /// Look for uploads and not for songs of YouTube Music.
    pub uploads: bool,
    /// None while they are looked for.
    pub found: Option<Arc<[sources::Track]>>,
}

/// What is to happen with a link on the import page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Into a new playlist with the name that was typed.
    New,
    Into(Rc<str>),
    /// Into the playlist that came from there before, or into another new one.
    Update,
    Copy,
    /// Start over. What runs goes on.
    Reset,
}

/// How the songs of a tracker are in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sorted {
    Tracker,
    Name,
    Longest,
}

/// Something chosen or typed on the pages of unreleased songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreleased {
    /// Words to look for, among the artists or an artist's songs.
    Artists(String),
    Songs(String),
    ByAlbum(bool),
    Sort(Sorted),
    HideEdits(bool),
    /// Shows the songs of an album, or no longer.
    Toggle(Rc<str>),
}

/// What a name is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Naming {
    /// Opened once it is there, unless it was made for songs.
    NewPlaylist(Arc<[sources::Track]>),
    /// Perhaps with a playlist to put into it.
    NewFolder(Option<Rc<str>>),
    RenameFolder(Rc<str>),
    Duplicate(Rc<str>),
}

/// A change of how the playlists are arranged.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrange {
    Pin(Rc<str>),
    Move { playlist: Rc<str>, folder: Option<Rc<str>> },
    Sort(Sort),
    ToggleGrid,
    DeleteFolder(Rc<str>),
}

/// The page of the stats.
#[derive(Clone)]
pub struct Stats {
    pub kind: PeriodKind,
    /// The period, in words.
    pub label: Rc<str>,
    /// False for the period today is in.
    pub has_next: bool,
    /// None if nothing was listened to.
    pub stats: Option<Rc<PeriodStats>>,
    /// Its story.
    pub wrapped: Destination,
}

/// `ThemeMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    #[default]
    Dark,
}

/// `GlassPreference`. Auto is FULL on a computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassPreference {
    #[default]
    Auto,
    Full,
    Reduced,
    Off,
}

/// What the page of the settings shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: ThemeMode,
    pub glass: GlassPreference,
    pub reduce_motion: bool,
    /// From the next start on.
    pub system_title_bar: bool,
    pub autoplay: bool,
    /// Snippets and partial songs too.
    pub all_unreleased: bool,
    /// Save imported untitled songs on this device.
    pub save_untitled: bool,
    /// Seconds.
    pub crossfade: u32,
    pub equalizer: EqSettings,
    pub offline: offline::Settings,
    pub accounts: Accounts,
    /// Of the app itself.
    pub version: &'static str,
    /// Tell Discord what plays.
    pub discord: bool,
    /// Ask GitHub for newer versions.
    pub update_check: bool,
}

/// Which accounts are signed in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Accounts {
    pub youtube_music: bool,
    pub spotify: bool,
    /// False in a build without a key for it.
    pub last_fm_works: bool,
    /// The name of the user.
    pub last_fm: Option<Arc<str>>,
    pub listenbrainz: bool,
}

/// The page to sign in on.
#[derive(Clone, Debug, PartialEq)]
pub struct SignIn {
    pub account: Account,
    /// What was pasted.
    pub cookie: Rc<str>,
    /// It isn't one.
    pub refused: bool,
}

/// One of them, changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Theme(ThemeMode),
    Glass(GlassPreference),
    ReduceMotion(bool),
    SystemTitleBar(bool),
    Autoplay(bool),
    AllUnreleased(bool),
    SaveUntitled(bool),
    Crossfade(u32),
    Equalizer(EqSettings),
    Offline(offline::Settings),
    Discord(bool),
    UpdateCheck(bool),
}

/// When playing stops by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sleep {
    /// In so many minutes.
    In(u32),
    EndOfSong,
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
    /// Shows the lyrics over everything, or no longer.
    FullScreenLyrics(bool),
    /// In a narrow full player: the lyrics in place of the cover, or the cover again.
    ToggleLyrics,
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
    /// A line of the lyrics: its time, in milliseconds.
    SeekTo(i64),
    Volume(f32),
    OpenNowPlaying,
    /// A song of the queue, by its place.
    SkipTo(usize),
    RemoveFromQueue(usize),
    MoveInQueue { from: usize, to: usize },
    QueueMoved,
    Show(Sheet),
    Dismiss,
    /// Text for the dialog that asks for a name, and Enter or its button.
    Naming(String),
    Named,
    Segment(Segment),
    FilterPlaylists(String),
    OpenFolder(Option<Rc<str>>),
    Arrange(Arrange),
    PlayPlaylists { ids: Rc<[Rc<str>]>, shuffle: bool },
    DeletePlaylist(Rc<str>),
    /// The playlist chosen for [`Sheet::AddTo`].
    AddTo(Rc<str>),
    /// What is typed on the page of a playlist, and that it is done.
    PlaylistName(String),
    PlaylistDescription(String),
    PlaylistEdited,
    /// An entry was clicked, by its place.
    Entry(usize),
    SelectEntry(usize),
    ClearSelection,
    AddSelected,
    RemoveEntry(usize),
    MoveEntry { from: usize, to: usize },
    EntryMoved,
    /// What is typed on the import page: a link, and the name of a new playlist.
    ImportText(String),
    ImportName(String),
    Import(Step),
    /// Opens the page for the songs liked on Spotify.
    ImportLiked,
    /// Looks for another match for what was imported, by its place.
    FixImport(usize),
    /// The song chosen in [`Sheet::Replace`].
    ReplaceWith(sources::Track),
    /// Adds what is new at the source of an imported playlist.
    Refetch(Rc<str>),
    Unreleased(Unreleased),
    /// Asks the trackers again.
    Refresh,
    SaveAs { name: Rc<str>, tracks: Arc<[sources::Track]> },
    PlayNext(sources::Track),
    Enqueue(Arc<[sources::Track]>),
    Like(sources::Track),
    SignIn(Account),
    SignOut(Account),
    /// What is typed on the page to sign in, and in the dialog for ListenBrainz.
    Cookie(String),
    Token(String),
    SaveCookie,
    SaveToken,
    /// blossom was approved on Last.fm's page.
    LastFmApproved,
    /// Installs the new version, or shows its page.
    Update,
    /// The welcome: on to its next step, closed for the page that was chosen in it, or shown again.
    WelcomeNext,
    Welcomed(Option<Destination>),
    ShowWelcome,
    Sync(sync::Change),
    /// Looks all lyrics up anew.
    ForgetLyrics,
    /// Asks for a folder with music files.
    AddFolder,
    RemoveFolder(Rc<str>),
    /// Keep what plays on this device, or no longer.
    SaveSong(bool),
    SavePlaylist(Rc<str>, bool),
    RemoveSaved,
    /// Copy the link of what plays.
    Share,
    Set(Setting),
    Sleep(Option<Sleep>),
    /// The week, month or year of today.
    StatsOf(PeriodKind),
    /// This many periods on, or back.
    StatsStep(i32),
    Story(crate::wrapped::Step),
    /// From what can be clicked but does nothing.
    Nothing,
    /// Shows a page in the browser.
    OpenUrl(&'static str),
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
