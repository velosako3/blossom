// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the app knows and does, apart from the window it is in: clicks and answers go in, a view comes out.

mod here;
mod import;
mod library;
mod lyrics;
mod outside;
mod stats;
mod sync;
mod unreleased;
mod wrapped;

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use blossom_media::{MediaControls, Request, Song};
use blossom_offline::Change;
use blossom_player::{Command, EqSettings, Player, State};
use blossom_shell::model::{
    self, Collection, Destination, GlassPreference, Load, Message, Navigator, OwnPlaylist, Page, Panel, Playback, Results, Search, SearchTab, Setting, Settings, Sheet, ThemeMode,
};
use blossom_shell::strings::app as strings;
use blossom_shell::shell::{PANEL_SPRING, RIGHT_PANEL, Side, Sidebar, full_screen_lyrics, shell, side_lyrics};
use blossom_shell::{import as importing, library as pages, player, screens, settings, sheets, stats as listening, sync as devices, unreleased as trackers};
use blossom_sources::trackers::{ArtistCatalog, TrackerArtist};
use blossom_sources::ytm::{ArtistPage, HomeSection};
use blossom_sources::{Error, SearchResults, Track, TrackId, names};
use blossom_store::{Properties, Secrets};
use blossom_ui::glass::Quality;
use blossom_ui::budget::FrameBudget;
use blossom_ui::motion::{Animated, Easing, FAST_MS, STANDARD_MS, Spec};
use blossom_ui::theme::{Colors, DARK, LIGHT, Palette};
use blossom_ui::view::{View, column};

use crate::accounts::Accounts;
use crate::covers::{Covers, Loaded};
use crate::log;
use crate::online::{self, Address, Online, ask};

/// How long typing has to pause before it is searched for.
const PAUSE: Duration = Duration::from_millis(300);
const ERROR_SHOWN: Duration = Duration::from_secs(4);
const SEEK_STEP_MS: i64 = 5_000;

const THEME: &str = "ui.theme";
const GLASS: &str = "ui.glass";
const REDUCE_MOTION: &str = "ui.reduceMotion";
const AUTOPLAY: &str = "player.autoplay";
const CROSSFADE: &str = "player.crossfade";
const EQUALIZER: &str = "player.eq";

/// What other threads have to say.
pub enum Event {
    Home(Result<Vec<HomeSection>, Error>),
    Page(Address, Result<online::Page, Error>),
    Results(u64, Result<SearchResults, Error>),
    Cover(Loaded),
    Palette(String, Option<Palette>),
    /// The player has something new.
    Player,
    Lyrics(TrackId, Option<blossom_lyrics::Lyrics>),
    /// Whether there is a network, now and then.
    Network(bool),
    /// The music files in your folders.
    Local,
    Folder(PathBuf),
    Saved(Change),
    /// Something of the import with this ID is done.
    Import(String, import::Progress),
    /// Songs that could take the place of the entry with this ID.
    Replacements(String, Vec<Track>),
    Links(import::Checked),
    Unreleased(Vec<TrackerArtist>),
    Catalog(String, Option<ArtistCatalog>),
    Outside(outside::News),
    Sync(sync::News),
    /// A media key or the system's player controls.
    Media(Request),
    /// A screen reader. The window deals with it.
    Access(accesskit_winit::WindowEvent),
}

impl From<accesskit_winit::Event> for Event {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event.window_event)
    }
}

/// Something only the window can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Minimize,
    ToggleMaximize,
    Close,
    FocusSearch,
    /// Put this on the clipboard.
    Copy(String),
    /// Tell [`App::clipboard`] what is on it.
    ReadClipboard,
    /// Show a page in the browser.
    OpenUrl(Rc<str>),
    /// Whether the next window gets the system's title bar.
    SystemTitleBar(bool),
}

type ReadyArtist = (Rc<ArtistPage>, Arc<[Track]>);

enum Content {
    Collection(Load<Collection>),
    Artist(Load<ReadyArtist>),
    Own(OwnPlaylist),
    Artists(trackers::Artists),
    Catalog(trackers::Catalog),
    SignIn(model::SignIn),
}

struct Services {
    online: Arc<Online>,
    covers: Covers,
    player: Player,
    media: MediaControls,
}

pub struct App {
    services: Option<Services>,
    send: Arc<dyn Fn(Event) + Send + Sync>,
    preferences: Properties,
    navigator: Navigator,
    home: Load<Rc<[HomeSection]>>,
    /// The pages in the navigator's stack.
    pages: HashMap<Destination, Content>,
    search: Search,
    /// The number of the last search asked for: answers to others come too late.
    asked: u64,
    /// What was searched for last, and when to search next.
    searched: String,
    search_at: Option<Instant>,
    shelves: library::Shelves,
    device: here::Device,
    importing: import::Importing,
    outside: outside::Outside,
    sync: sync::Sync,
    sheet: Option<Sheet>,
    stats: stats::Shown,
    /// The Wrapped on screen, and the song of one that isn't counted as listened to.
    told: Option<wrapped::Told>,
    unheard: Option<TrackId>,
    /// Songs whose length was written down.
    learnt: HashSet<TrackId>,
    panel: Option<Panel>,
    sung: lyrics::Sung,
    /// When the clock of the frames began.
    started: Instant,
    library_path: Option<PathBuf>,
    state: State,
    volume: f32,
    /// Where the seek bar is held, and whether it was let go but the player hasn't followed yet.
    seeking: Option<f32>,
    sought: bool,
    error_until: Option<Instant>,
    panel_width: Animated<f32>,
    frame_budget: FrameBudget,
    /// How good automatic glass may be on this computer.
    glass_cap: Quality,
    palette_of: Option<String>,
    /// The colours of what plays, once they are known.
    pub palette: Option<Palette>,
    pub maximized: bool,
    /// Of the window, in dp.
    pub size: (f32, f32),
    /// Whether the system says it is dark, for the theme that follows it.
    pub system_dark: bool,
    /// What this window has, and what the next one gets.
    system_title_bar: bool,
    next_title_bar: bool,
    /// Lists lay out their rows anew when this changes.
    version: u64,
    queue_version: u64,
    pub wishes: Vec<Wish>,
}

impl App {
    /// Shows something at once; nothing is loaded before [`App::start`].
    pub fn new(preferences: Properties, system_title_bar: bool, started: Instant, send: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let search = Search { recents: preferences.recent_searches(), ..Search::default() };
        Self {
            services: None,
            send: Arc::new(send),
            preferences,
            navigator: Navigator::default(),
            home: Load::Loading,
            pages: HashMap::new(),
            search,
            asked: 0,
            searched: String::new(),
            search_at: None,
            shelves: library::Shelves::default(),
            device: here::Device::default(),
            importing: import::Importing::default(),
            outside: outside::Outside::default(),
            sync: sync::Sync::default(),
            sheet: None,
            stats: stats::Shown::default(),
            told: None,
            unheard: None,
            learnt: HashSet::new(),
            panel: None,
            sung: lyrics::Sung::default(),
            started,
            library_path: None,
            state: State::default(),
            volume: 1.0,
            seeking: None,
            sought: false,
            error_until: None,
            panel_width: Animated::new(0.0),
            frame_budget: FrameBudget::default(),
            glass_cap: Quality::Full,
            palette_of: None,
            palette: None,
            maximized: false,
            size: (0.0, 0.0),
            system_dark: false,
            system_title_bar,
            next_title_bar: system_title_bar,
            version: 0,
            queue_version: 0,
            wishes: Vec::new(),
        }
    }

    /// `window` is its handle on Windows.
    pub fn start(&mut self, data: Option<PathBuf>, window: isize) -> reqwest::Result<()> {
        self.greet();
        if let Some(folder) = &data {
            self.open_library(folder);
        }
        let http = blossom_sources::http_client()?;
        let secrets = data.as_ref().map(|folder| Arc::new(Secrets::new(folder.join("secrets.properties"))));
        let accounts = Arc::new(Accounts::new(secrets.clone(), http.clone()));
        let online = Arc::new(Online::new(http.clone(), data.as_ref().map(|folder| folder.join("trackers")), accounts.clone()));
        online.autoplay.store(self.autoplay(), Ordering::Relaxed);
        self.shelves.shown.here.online = true;
        if let (Some(folder), Some(secrets)) = (&data, secrets) {
            self.use_device(folder, secrets.clone(), http.clone(), &online);
            self.use_sync(secrets, http.clone());
        }
        let send = self.send.clone();
        let (finder, files) = (online.clone(), data.clone());
        let other = move |url: &str| finder.other_cover(files.as_deref()?, url);
        let covers = Covers::new(http.clone(), data.map(|folder| folder.join("covers")), other, move |loaded| send(Event::Cover(loaded)));
        let send = self.send.clone();
        let player = Player::new(online.clone(), http, move || send(Event::Player));
        player.send(Command::SetCrossfade(self.crossfade()));
        player.send(Command::SetEqualizer(self.equalizer()));
        let send = self.send.clone();
        let media = MediaControls::new(window, move |request| send(Event::Media(request)), |e| log::line(&format!("no media controls: {e}")));
        self.services = Some(Services { online, covers, player, media });
        self.load_home();
        self.resume_imports();
        self.use_accounts(accounts);
        Ok(())
    }

    pub fn covers(&mut self) -> Option<&mut Covers> {
        self.services.as_mut().map(|services| &mut services.covers)
    }

    pub fn colors(&self) -> Colors {
        let light = match self.theme_mode() {
            ThemeMode::System => !self.system_dark,
            mode => mode == ThemeMode::Light,
        };
        if light { LIGHT } else { DARK }
    }

    fn theme_mode(&self) -> ThemeMode {
        match self.preferences.get(THEME) {
            Some("SYSTEM") => ThemeMode::System,
            Some("LIGHT") => ThemeMode::Light,
            _ => ThemeMode::Dark,
        }
    }

    fn glass(&self) -> GlassPreference {
        match self.preferences.get(GLASS) {
            Some("OFF") => GlassPreference::Off,
            Some("REDUCED") => GlassPreference::Reduced,
            Some("FULL") => GlassPreference::Full,
            _ => GlassPreference::Auto,
        }
    }

    pub fn quality(&self) -> Quality {
        match self.glass() {
            GlassPreference::Off => Quality::Off,
            GlassPreference::Reduced => Quality::Reduced,
            GlassPreference::Full => Quality::Full,
            GlassPreference::Auto => self.glass_cap,
        }
    }

    /// Tells how long a frame took. True if the glass has to get simpler for that.
    pub fn frame_took(&mut self, ms: f64, now_ms: i64) -> bool {
        if self.glass() != GlassPreference::Auto {
            return false;
        }
        let Some(quality) = self.frame_budget.frame(ms, now_ms) else { return false };
        log::line(&format!("glass goes down to {quality:?}: the last frame took {ms:.0} ms"));
        self.glass_cap = quality;
        true
    }

    pub fn reduce_motion(&self) -> bool {
        self.preferences.get(REDUCE_MOTION) == Some("true")
    }

    fn autoplay(&self) -> bool {
        self.preferences.get(AUTOPLAY) != Some("false")
    }

    /// Seconds.
    fn crossfade(&self) -> u32 {
        self.preferences.get(CROSSFADE).and_then(|seconds| seconds.parse::<i64>().ok()).unwrap_or(0).clamp(0, 12) as u32
    }

    fn equalizer(&self) -> EqSettings {
        EqSettings::decode(self.preferences.get(EQUALIZER).unwrap_or_default())
    }

    fn settings(&self) -> Settings {
        Settings {
            theme: self.theme_mode(),
            glass: self.glass(),
            reduce_motion: self.reduce_motion(),
            system_title_bar: self.next_title_bar,
            autoplay: self.autoplay(),
            all_unreleased: self.shows_all_unreleased(),
            save_untitled: self.saves_untitled(),
            crossfade: self.crossfade(),
            equalizer: self.equalizer(),
            offline: self.offline_settings(),
            accounts: self.signed_in(),
            version: env!("CARGO_PKG_VERSION"),
            discord: self.on_discord(),
            update_check: self.checks_for_updates(),
        }
    }

    fn set(&mut self, setting: Setting) {
        // These come with every movement of a slider.
        if matches!(setting, Setting::Crossfade(seconds) if seconds == self.crossfade()) || matches!(setting, Setting::Equalizer(sound) if sound == self.equalizer()) {
            return;
        }
        let written;
        // Those that follow you to other devices are also written to the library.
        let (key, value, synced) = match setting {
            Setting::Theme(mode) => (THEME, match mode {
                ThemeMode::System => "SYSTEM",
                ThemeMode::Light => "LIGHT",
                ThemeMode::Dark => "DARK",
            }, true),
            Setting::Glass(quality) => (GLASS, match quality {
                GlassPreference::Auto => "AUTO",
                GlassPreference::Full => "FULL",
                GlassPreference::Reduced => "REDUCED",
                GlassPreference::Off => "OFF",
            }, false),
            Setting::ReduceMotion(on) => (REDUCE_MOTION, if on { "true" } else { "false" }, true),
            Setting::Autoplay(on) => {
                if let Some(services) = &self.services {
                    services.online.autoplay.store(on, Ordering::Relaxed);
                }
                (AUTOPLAY, if on { "true" } else { "false" }, true)
            }
            Setting::AllUnreleased(on) => (unreleased::SHOW_ALL, if on { "true" } else { "false" }, false),
            Setting::SaveUntitled(on) => (import::SAVE_UNTITLED, if on { "true" } else { "false" }, true),
            Setting::Crossfade(seconds) => {
                self.command(Command::SetCrossfade(seconds));
                written = seconds.to_string();
                (CROSSFADE, written.as_str(), true)
            }
            Setting::Equalizer(sound) => {
                self.command(Command::SetEqualizer(sound));
                written = sound.encode();
                (EQUALIZER, written.as_str(), false)
            }
            Setting::Discord(on) => {
                self.preferences.set(outside::DISCORD, on);
                self.save_preferences();
                return self.show_on_discord();
            }
            Setting::UpdateCheck(on) => (outside::UPDATE_CHECK, if on { "true" } else { "false" }, false),
            Setting::Offline(settings) => return self.set_offline(settings),
            Setting::SystemTitleBar(on) => {
                self.next_title_bar = on;
                self.version += 1;
                return self.wishes.push(Wish::SystemTitleBar(on));
            }
        };
        self.preferences.set(key, value);
        self.save_preferences();
        if synced {
            self.publish(key, value);
        }
    }

    fn command(&self, command: Command) {
        if let Some(services) = &self.services {
            services.player.send(command);
        }
    }

    // Loading

    fn ask<T: Send + 'static>(&self, question: impl FnOnce(&Online) -> T + Send + 'static, event: impl FnOnce(T) -> Event + Send + 'static) {
        let Some(services) = &self.services else { return };
        let send = self.send.clone();
        ask(&services.online, question, move |answer| send(event(answer)));
    }

    fn load_home(&mut self) {
        self.home = Load::Loading;
        self.version += 1;
        self.ask(Online::home, Event::Home);
    }

    fn load_page(&mut self, destination: Destination) {
        let (content, address) = match &destination {
            Destination::Album(id) => (Content::Collection(Load::Loading), Address::Album(id.to_string())),
            Destination::Playlist(id) => (Content::Collection(Load::Loading), Address::Playlist(id.to_string())),
            Destination::Artist(id) => (Content::Artist(Load::Loading), Address::Artist(id.to_string())),
            Destination::Own(id) => {
                self.load_own(id);
                return self.check_links(id);
            }
            Destination::Unreleased => return self.load_artists(),
            Destination::UnreleasedArtist(artist) => return self.load_catalog(artist, false),
            Destination::Import => return self.look_at_clipboard(),
            Destination::Top(_) | Destination::LocalFiles | Destination::Equalizer | Destination::Storage | Destination::Licenses | Destination::SignIn(_) | Destination::Sync | Destination::Pair | Destination::NowPlaying | Destination::Wrapped { .. } => return,
        };
        self.pages.insert(destination, content);
        self.version += 1;
        self.ask(
            move |online| {
                let page = online.page(&address);
                (address, page)
            },
            |(address, page)| Event::Page(address, page),
        );
    }

    /// Asks for what is in the search field, unless that was just done.
    fn run_search(&mut self, again: bool) {
        self.search_at = None;
        let query = self.search.query.trim().to_owned();
        if query == self.searched && !again {
            return;
        }
        self.searched.clone_from(&query);
        self.asked += 1;
        self.search.failed = false;
        self.version += 1;
        if query.is_empty() {
            self.search.results = None;
            return;
        }
        if self.search.offline {
            self.search.results = Some(Rc::new(self.found_here(&query)));
            return;
        }
        let (number, tab) = (self.asked, self.search.tab);
        self.ask(move |online| online.search(&query, tab), move |found| Event::Results(number, found));
    }

    pub fn event(&mut self, event: Event, upload: impl FnOnce(skia_safe::Image) -> skia_safe::Image) {
        match event {
            Event::Home(found) => {
                self.home = found.inspect_err(|e| log::line(&format!("no home page: {e:?}"))).map_or(Load::Failed, |sections| Load::Ready(sections.into()));
                self.version += 1;
            }
            Event::Page(address, found) => self.page_loaded(&address, found),
            Event::Results(number, found) if number == self.asked => {
                match found {
                    Ok(SearchResults { songs, albums, artists, playlists }) => {
                        self.search.results = Some(Rc::new(Results { songs: songs.into(), albums, artists, playlists }));
                    }
                    Err(e) => {
                        log::line(&format!("search failed: {e:?}"));
                        self.search.failed = true;
                    }
                }
                self.version += 1;
            }
            Event::Results(..) => {}
            Event::Cover(loaded) => {
                if let Some(covers) = self.covers() {
                    covers.finished(loaded, upload);
                }
            }
            Event::Palette(url, palette) => {
                self.story_palette(&url, palette);
                if self.palette_of.as_ref() == Some(&url) && palette.is_some() {
                    self.palette = palette;
                }
            }
            Event::Player => self.player_changed(),
            Event::Media(request) => self.asked_by_system(request),
            Event::Access(_) => {}
            Event::Lyrics(id, found) => self.lyrics_found(&id, found),
            Event::Network(online) => self.network_changed(online),
            Event::Local => self.local_changed(),
            Event::Folder(folder) => self.add_folder(&folder),
            Event::Saved(change) => self.saved_changed(change),
            Event::Import(id, progress) => self.imported(id, progress),
            Event::Replacements(entry, found) => self.replacements_found(&entry, found),
            Event::Links(checked) => self.links_checked(checked),
            Event::Unreleased(artists) => self.artists_loaded(artists),
            Event::Outside(news) => self.news(news),
            Event::Sync(news) => self.sync_news(news),
            Event::Catalog(artist, found) => self.catalog_loaded(&artist, found),
        }
    }

    fn page_loaded(&mut self, address: &Address, found: Result<online::Page, Error>) {
        let destination = match address {
            Address::Album(id) => Destination::Album(id.as_str().into()),
            Address::Artist(id) => Destination::Artist(id.as_str().into()),
            Address::Playlist(id) => Destination::Playlist(id.as_str().into()),
        };
        // Left meanwhile.
        let Some(content) = self.pages.get_mut(&destination) else { return };
        let line = |parts: Vec<String>| Some(parts.join(" · ")).filter(|text| !text.is_empty()).map(Rc::from);
        *content = match (found.inspect_err(|e| log::line(&format!("no page: {e:?}"))), address) {
            (Ok(online::Page::Album(album)), _) => Content::Collection(Load::Ready(Collection {
                title: album.title.into(),
                subtitle: line([Some(names(&album.artists)).filter(|names| !names.is_empty()), album.year.map(|year| year.to_string())].into_iter().flatten().collect()),
                cover: album.artwork_url.map(Into::into),
                tracks: album.tracks.into(),
            })),
            (Ok(online::Page::Playlist(list)), _) => {
                let (title, subtitle) = (list.title.into(), list.author.map(Into::into));
                Content::Collection(Load::Ready(Collection { title, subtitle, cover: list.artwork_url.map(Into::into), tracks: list.tracks.into() }))
            }
            (Ok(online::Page::Artist(mut page)), _) => {
                let songs = std::mem::take(&mut page.top_songs).into();
                Content::Artist(Load::Ready((Rc::new(page), songs)))
            }
            (Err(_), Address::Artist(_)) => Content::Artist(Load::Failed),
            (Err(_), _) => Content::Collection(Load::Failed),
        };
        self.version += 1;
    }

    fn player_changed(&mut self) {
        let Some(services) = &self.services else { return };
        let old = std::mem::replace(&mut self.state, services.player.state());
        self.follow(old);
        self.tell_system();
        self.listen();
        self.tell_others();
        self.learn_length();
    }

    fn tell_system(&self) {
        if let Some(services) = &self.services {
            services.media.playback(self.state.playing, self.state.position.ms, self.volume);
        }
    }

    fn asked_by_system(&mut self, request: Request) {
        match request {
            Request::Play => self.command(Command::Play),
            Request::Pause => self.command(Command::Pause),
            Request::PlayPause => self.message(Message::PlayPause),
            Request::Next => self.command(Command::Next),
            Request::Previous => self.command(Command::Previous),
            Request::SeekBy(ms) => self.command(Command::SeekTo((self.state.position.ms + ms).max(0))),
            Request::SeekTo(ms) => self.command(Command::SeekTo(ms.max(0))),
            Request::Volume(volume) => self.message(Message::Volume(volume)),
        }
    }

    fn follow(&mut self, old: State) {
        if !Arc::ptr_eq(&old.queue, &self.state.queue) || old.index != self.state.index {
            self.queue_version += 1;
        }
        let new_song = old.current().map(|t| &t.id) != self.state.current().map(|t| &t.id);
        if std::mem::take(&mut self.sought) || new_song {
            self.seeking = None;
        }
        if new_song {
            self.look_up_like();
            let song = self.state.current().map(|track| Song {
                id: track.id.as_str().to_owned(),
                title: track.title.clone(),
                artists: track.artists.iter().map(|artist| artist.name.clone()).collect(),
                album: track.album.as_ref().map(|album| album.title.clone()),
                cover: track.artwork_url.clone(),
                length_ms: track.duration_ms,
            });
            if let Some(services) = &self.services {
                services.media.song(song);
            }
        }
        if self.state.error != old.error {
            if let Some(error) = &self.state.error {
                log::line(&format!("could not play: {}", error.message));
            }
            self.error_until = self.state.error.is_some().then(|| Instant::now() + ERROR_SHOWN);
        }
        let cover = self.state.current().and_then(|track| track.artwork_url.clone());
        if self.palette_of != cover {
            self.palette_of.clone_from(&cover);
            match cover {
                Some(url) => {
                    let Some(services) = &self.services else { return };
                    let send = self.send.clone();
                    services.covers.palette(url, move |url, palette| send(Event::Palette(url, palette)));
                }
                None => self.palette = None,
            }
        }
    }

    // Doing

    fn go(&mut self, to: Destination) {
        self.sheet = None;
        self.save_typed();
        if self.navigator.go(to.clone()) {
            self.pages_changed();
            if !self.pages.contains_key(&to) {
                self.load_page(to);
            }
        }
    }

    /// Returns whether there was somewhere to go back to.
    fn back(&mut self) -> bool {
        self.save_typed();
        let went = self.navigator.back();
        if went {
            self.pages_changed();
        }
        went
    }

    fn pages_changed(&mut self) {
        let navigator = &self.navigator;
        self.sung.instead_of_cover &= *navigator.current() == Destination::NowPlaying;
        self.pages.retain(|page, _| navigator.contains(page));
        self.read_stats();
        self.pair_on_page();
        self.story_on_page();
        self.version += 1;
    }

    fn save_preferences(&mut self) {
        if let Err(e) = self.preferences.save() {
            log::line(&format!("could not save the preferences: {e}"));
        }
        self.search.recents = self.preferences.recent_searches();
        self.version += 1;
    }

    /// Opening something found makes the search one worth remembering.
    fn commit_query(&mut self) {
        let query = self.search.query.trim().to_owned();
        if !query.is_empty() {
            self.preferences.add_recent_search(&query);
            self.save_preferences();
        }
    }

    fn found_something(&mut self) {
        if *self.navigator.current() == Destination::Top(Page::Search) {
            self.commit_query();
        }
    }

    pub fn message(&mut self, message: Message) {
        match message {
            Message::Go(page) => self.go(Destination::Top(page)),
            Message::Open(destination) => {
                self.found_something();
                self.go(destination);
            }
            Message::OpenNowPlaying => self.go(Destination::NowPlaying),
            Message::Back => _ = self.back(),
            Message::TogglePanel(panel) => self.panel = if self.panel == Some(panel) { None } else { Some(panel) },
            Message::ShowPanel(panel) => self.panel = Some(panel),
            Message::FullScreenLyrics(on) => self.sung.full_screen = on,
            Message::ToggleLyrics => self.sung.instead_of_cover ^= true,
            Message::SeekTo(ms) => self.command(Command::SeekTo(ms)),
            Message::PlayPause => self.command(if self.state.playing { Command::Pause } else { Command::Play }),
            Message::Previous => self.command(Command::Previous),
            Message::Next => self.command(Command::Next),
            Message::ToggleShuffle => self.command(Command::SetShuffle(!self.state.shuffle)),
            Message::CycleRepeat => self.command(Command::SetRepeat(match self.state.repeat {
                blossom_player::Repeat::Off => blossom_player::Repeat::All,
                blossom_player::Repeat::All => blossom_player::Repeat::One,
                blossom_player::Repeat::One => blossom_player::Repeat::Off,
            })),
            Message::Seeking(to) => (self.seeking, self.sought) = (Some(to), false),
            Message::Seek => {
                if let Some(to) = self.seeking {
                    self.command(Command::SeekTo((to as f64 * self.duration_ms() as f64) as i64));
                    self.sought = true;
                }
            }
            Message::Volume(volume) => {
                self.volume = volume;
                self.command(Command::SetVolume(volume));
                self.tell_system();
            }
            Message::SkipTo(index) => self.command(Command::SkipTo(index)),
            Message::RemoveFromQueue(index) => self.command(Command::Remove(index)),
            Message::MoveInQueue { from, to } => self.move_in_queue(from, to),
            Message::QueueMoved => {}
            Message::PlayAll { tracks, index, shuffle } => {
                self.found_something();
                self.command(Command::SetQueue { tracks: tracks.to_vec(), index });
                self.command(Command::SetShuffle(shuffle));
            }
            Message::Retry => match self.navigator.current().clone() {
                Destination::Top(Page::Search) => self.run_search(true),
                Destination::Top(_) => self.load_home(),
                page => self.load_page(page),
            },
            Message::Query(query) => {
                self.search.query = query.into();
                self.search_at = Some(Instant::now() + PAUSE);
                self.version += 1;
                if self.search.query.trim().is_empty() {
                    self.run_search(false);
                }
            }
            Message::CommitQuery => self.commit_query(),
            Message::Tab(tab) => self.show_tab(tab),
            Message::RemoveRecent(query) => {
                self.preferences.remove_recent_search(&query);
                self.save_preferences();
            }
            message @ (Message::ImportText(_) | Message::ImportName(_) | Message::Import(_) | Message::FixImport(_) | Message::ReplaceWith(_) | Message::Refetch(_)) => self.import_message(message),
            message @ (Message::SignIn(_) | Message::SignOut(_) | Message::Cookie(_) | Message::Token(_) | Message::SaveCookie | Message::SaveToken | Message::LastFmApproved) => self.outside_message(message),
            message @ (Message::ImportLiked | Message::Update | Message::WelcomeNext | Message::Welcomed(_) | Message::ShowWelcome) => self.outside_message(message),
            Message::Sync(change) => self.sync_message(change),
            Message::Unreleased(change) => self.unreleased_changed(change),
            Message::Refresh => self.refresh_catalog(),
            Message::SaveAs { name, tracks } => self.save_as(&name, &tracks),
            Message::PlayNext(track) => {
                self.sheet = None;
                self.command(Command::AddNext(track));
            }
            Message::Enqueue(tracks) => {
                self.sheet = None;
                self.command(Command::AddToQueue(tracks.to_vec()));
            }
            Message::ForgetLyrics => self.forget_lyrics(),
            Message::StatsOf(kind) => self.stats_of(kind),
            Message::StatsStep(by) => self.step_stats(by),
            Message::Story(step) => self.story_step(step),
            Message::Nothing => {}
            Message::Set(setting) => self.set(setting),
            Message::Sleep(sleep) => {
                self.sheet = None;
                self.command(match sleep {
                    Some(model::Sleep::In(minutes)) => Command::SleepIn(Duration::from_secs(u64::from(minutes) * 60)),
                    Some(model::Sleep::EndOfSong) => Command::SleepAtTheEnd,
                    None => Command::StayAwake,
                });
            }
            Message::OpenUrl(url) => self.wishes.push(Wish::OpenUrl(url.into())),
            Message::Minimize => self.wishes.push(Wish::Minimize),
            Message::ToggleMaximize => self.wishes.push(Wish::ToggleMaximize),
            Message::Close => self.wishes.push(Wish::Close),
            message => self.library_message(message),
        }
    }

    /// Moves a song here at once; the player follows and then says the same.
    fn move_in_queue(&mut self, from: usize, to: usize) {
        let mut queue = self.state.queue.to_vec();
        if from >= queue.len() || to >= queue.len() {
            return;
        }
        let track = queue.remove(from);
        queue.insert(to, track);
        self.state.queue = queue.into();
        self.state.index = self.state.index.map(|at| match at {
            at if at == from => to,
            at if from < at && at <= to => at - 1,
            at if to <= at && at < from => at + 1,
            at => at,
        });
        self.queue_version += 1;
        self.command(Command::Move { from, to });
    }

    fn show_tab(&mut self, tab: SearchTab) {
        if self.search.tab != tab {
            self.search.tab = tab;
            self.search.results = None;
            self.run_search(true);
        }
    }

    fn duration_ms(&self) -> i64 {
        let known = self.state.position.duration_ms;
        if known > 0 { known } else { self.state.current().map_or(0, |track| track.duration_ms) }
    }

    /// Jumps five seconds on or back.
    pub fn step(&mut self, forward: bool) {
        if self.state.current().is_some() {
            let to = self.state.position.ms + if forward { SEEK_STEP_MS } else { -SEEK_STEP_MS };
            self.command(Command::SeekTo(to.clamp(0, self.duration_ms().max(0))));
        }
    }

    pub fn open_search(&mut self) {
        self.go(Destination::Top(Page::Search));
        self.wishes.push(Wish::FocusSearch);
    }

    /// Escape closes what lies on top: a sheet, the player, the panel, then the page.
    pub fn escape(&mut self) {
        if self.welcoming() {
            self.message(Message::Welcomed(None));
        } else if self.sung.full_screen {
            self.sung.full_screen = false;
        } else if self.sheet.is_some() {
            self.sheet = None;
        } else if self.told.is_some() || *self.navigator.current() == Destination::NowPlaying {
            self.back();
        } else if self.panel.is_some() {
            self.panel = None;
        } else {
            self.back();
        }
    }

    /// Does what is due. True if that changes the view.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.keep_checkpoint(now);
        self.look_ahead(now);
        let search = self.search_at.is_some_and(|at| now >= at);
        if search {
            self.run_search(false);
        }
        search | self.tell_on() | self.sync_if_due(now) | self.device.notice_until.take_if(|until| now >= *until).is_some() | self.error_until.take_if(|until| now >= *until).is_some()
    }

    /// When [`App::tick`] has something to do.
    pub fn wakes_at(&self) -> Option<Instant> {
        let card = self.next_card_at().map(|at| self.started + Duration::from_nanos(at.max(0) as u64));
        [card, self.sung.next_at, self.search_at, self.error_until, self.device.notice_until, self.checkpoint_at(), self.sync_at()].into_iter().flatten().min()
    }

    // Showing

    fn playback(&self) -> Playback {
        let track = |track: &Track| model::Track {
            id: track.id.as_str().into(),
            title: track.title.as_str().into(),
            artists: track.artist_names().into(),
            cover: track.artwork_url.as_deref().map(Into::into),
            duration_ms: track.duration_ms,
        };
        Playback {
            track: self.state.current().map(track),
            playing: self.state.playing,
            shuffle: self.state.shuffle,
            repeat: match self.state.repeat {
                blossom_player::Repeat::Off => model::Repeat::Off,
                blossom_player::Repeat::All => model::Repeat::All,
                blossom_player::Repeat::One => model::Repeat::One,
            },
            position_ms: self.state.position.ms,
            duration_ms: self.duration_ms(),
            seeking: self.seeking,
            volume: self.volume,
            liked: self.shelves.liked,
        }
    }

    fn sleep(&self) -> Option<model::Sleep> {
        self.state.sleep.map(|sleep| match sleep {
            blossom_player::Sleep::EndOfTrack => model::Sleep::EndOfSong,
            blossom_player::Sleep::Until(end) => model::Sleep::In((end.saturating_duration_since(Instant::now()).as_secs() / 60 + 1) as u32),
        })
    }

    /// Moves what changes the size of things. True if the view is another one.
    pub fn frame(&mut self, now: i64) -> bool {
        let was = self.panel_width.running();
        self.panel_width.frame(now);
        let target = if self.panel.is_some() { RIGHT_PANEL } else { 0.0 };
        self.panel_width.animate_to(target, PANEL_SPRING.or_snap(self.reduce_motion()));
        was || self.panel_width.running()
    }

    /// Of the panel on the right, if any of it is there.
    fn side_width(&self) -> Option<f32> {
        (self.panel.is_some() || self.panel_width.value() > 0.0).then(|| self.panel_width.value())
    }

    pub fn view(&mut self) -> View<Message> {
        self.refresh_lyrics();
        let colors = &self.colors();
        let offline_home = (*self.navigator.current() == Destination::Top(Page::Home) && !self.shelves.shown.here.online).then(|| self.offline_home());
        let (current, version) = (self.navigator.current(), self.version);
        let page = match (current, self.pages.get(current)) {
            (_, Some(Content::Collection(page))) => screens::collection(page, version, colors),
            (_, Some(Content::Artist(page))) => screens::artist(page, version, colors),
            (Destination::Top(Page::Home), _) if offline_home.is_some() => screens::offline_home(&offline_home.expect("just checked"), wrapped::offered_today(), version, colors),
            (Destination::Top(Page::Home), _) => screens::home(&self.home, wrapped::offered_today(), version, colors),
            (Destination::Top(Page::Search), _) => screens::search(&self.search, version, colors),
            (_, Some(Content::Own(page))) => pages::own_playlist(page, &self.shelves.shown.here, version, colors),
            (Destination::Top(Page::Library), _) => pages::library(&self.shelves.shown, version, colors),
            (Destination::Top(Page::Stats), _) => listening::stats(&self.stats_page(), version, colors),
            (Destination::Top(Page::Settings), _) => settings::settings(&self.settings(), version, colors),
            (Destination::NowPlaying, _) => {
                let artist = self.state.current().and_then(|track| track.artists.first()?.id.as_deref());
                let lyrics = self.main_lyrics();
                let lyrics = match lyrics {
                    Some(lyrics) if self.lyrics_beside_cover() => player::Sung::Beside(lyrics),
                    lyrics => player::Sung::Instead(lyrics.filter(|_| self.sung.instead_of_cover)),
                };
                player::full_player(&self.playback(), artist, lyrics, colors)
            }
            (Destination::LocalFiles, _) => {
                let files = pages::local_files(&self.shelves.shown.here, version, colors);
                column(vec![screens::top_bar(strings::DEST_LOCAL_FILES, true, colors), files.weight(1.0)])
            }
            (Destination::Storage, _) => settings::storage(self.shelves.shown.here.saved.bytes, &self.offline_settings(), version, colors),
            (Destination::Equalizer, _) => settings::equalizer(&self.equalizer(), version, colors),
            (Destination::Import, _) => importing::import(&self.import_page(), version, colors),
            (_, Some(Content::Artists(page))) => trackers::artists(page, version, colors),
            (_, Some(Content::Catalog(page))) => trackers::artist(page, version, colors),
            (_, Some(Content::SignIn(page))) => settings::sign_in(page, colors),
            (Destination::Licenses, _) => settings::licenses(version, colors),
            (Destination::Sync, _) => devices::sync(&self.sync.page, blossom_library::op::now_ms(), version, colors),
            (Destination::Pair, _) => devices::pair(&self.sync.pair, version, colors),
            (Destination::Wrapped { .. }, _) => self.story_page(colors).unwrap_or_else(|| column(vec![])),
            (_, None) => screens::placeholder(strings::DEST_PLAYLIST, true, colors),
        };
        // Each page has a place of its own, so that none starts where another was scrolled to.
        let page = page.key(BuildHasherDefault::<DefaultHasher>::default().hash_one((current, self.navigator.depth())));
        let change = |ms| Spec::Tween { ms, easing: Easing::FAST_OUT_SLOW_IN }.or_snap(self.reduce_motion());
        let page = page.replaces(change(STANDARD_MS), change(FAST_MS));
        let panel = self.side_width().map(|width| {
            let content = match self.panel {
                Some(Panel::Queue) => screens::queue(&self.state.queue, self.state.index, self.queue_version, colors),
                Some(Panel::Lyrics) => self.side_lyrics().map_or_else(|| column(vec![]), |lyrics| side_lyrics(lyrics, colors)),
                None => column(vec![]),
            };
            Side { panel: self.panel, content, width }
        });
        let side = Sidebar { page: self.navigator.top(), playlists: self.shelves.shown.playlists.as_ref(), version, current };
        let mut body = vec![shell(&side, page, panel, &self.playback(), colors)];
        if self.sung.full_screen
            && let Some(lyrics) = self.main_lyrics()
        {
            // What is behind keeps its place, unseen.
            body = body.into_iter().map(|shell| shell.alpha(0.0)).collect();
            body.push(full_screen_lyrics(lyrics, &self.playback(), colors));
        }
        if let Some(sheet) = &self.sheet {
            let player = sheets::Player { track: self.state.current(), queue: &self.state.queue, index: self.state.index, version: self.queue_version, sleep: self.sleep() };
            body.extend(sheets::show(sheet, &self.shelves.shown, player, colors));
        }
        if !self.sung.full_screen {
            body.extend(self.update_chip(colors));
            body.extend(screens::notices(self.device.notice_until.is_some(), self.shelves.shown.here.saved.is_out_of_space(), colors));
        }
        body.extend(self.welcome(colors));
        let mut children = Vec::new();
        if !self.system_title_bar {
            children.push(screens::title_bar(self.maximized, colors));
        }
        children.push(column(body).fill());
        if let (Some(_), Some(error)) = (self.error_until, &self.state.error) {
            children.push(screens::error_banner(&error.title, colors));
        }
        column(children).fill()
    }

    /// Which page is open and which song plays.
    pub fn at(&self) -> (&Destination, Option<&TrackId>) {
        (self.navigator.current(), self.state.current().map(|track| &track.id))
    }

    pub fn status(&self) -> String {
        let position = self.state.position;
        let covers = self.services.as_ref().map_or(0, |services| services.covers.bytes());
        format!(
            "page={:?} queue={} at={:?} playing={} position={}ms/{}ms buffering={} covers={}KB",
            self.navigator.current(),
            self.state.queue.len(),
            self.state.index,
            self.state.playing,
            position.ms,
            position.duration_ms,
            position.buffering,
            covers / 1024,
        )
    }
}
