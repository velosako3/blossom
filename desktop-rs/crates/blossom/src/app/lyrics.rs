// SPDX-License-Identifier: AGPL-3.0-or-later
//! The lyrics of what plays: asked for while something shows them, as `LyricsViewModel` does.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use blossom_library::LyricsCache;
use blossom_library::op::now_ms;
use blossom_lyrics::{Cache, Lyrics, read_stored, resolve, write_stored};
use blossom_shell::lyrics::clock::Reading;
use blossom_shell::lyrics::{Lyrics as Shown, LyricsPanel};
use blossom_shell::model::{Destination, Message, Panel};
use blossom_shell::shell::{BESIDE_PAGE, RIGHT_PANEL};
use blossom_sources::TrackId;
use blossom_ui::view::{View, widget};

use super::{App, Event};
use crate::log;

/// From this width of the page on, the full player has the lyrics beside the cover.
const WIDE: f32 = 840.0;

type Shared = Rc<RefCell<LyricsPanel>>;

#[derive(Default)]
pub(super) struct Sung {
    /// Whose lyrics these are.
    of: Option<TrackId>,
    lyrics: Shown,
    side: Option<Shared>,
    main: Option<Shared>,
    pub(super) full_screen: bool,
    /// Whether a narrow full player shows the lyrics in place of the cover.
    pub(super) instead_of_cover: bool,
}

/// `lyrics_cache` in the library's database, for the thread that looks something up.
struct Kept(Option<PathBuf>);

/// Drops what other versions of the app saved.
pub(super) fn forget_old(library: &Path) {
    with_cache(library, |cache| cache.prune());
}

fn with_cache<T>(library: &Path, work: impl FnOnce(&LyricsCache) -> blossom_library::Result<T>) -> Option<T> {
    let cache = LyricsCache::open(library, concat!("rs-", env!("CARGO_PKG_VERSION")));
    cache.and_then(|cache| work(&cache)).inspect_err(|e| log::line(&format!("lyrics cache: {e}"))).ok()
}

impl Cache for Kept {
    fn get(&self, id: &TrackId) -> Option<(Option<Lyrics>, i64)> {
        match with_cache(self.0.as_deref()?, |cache| cache.get(id))?? {
            (None, at) => Some((None, at)),
            (Some(json), at) => Some((Some(read_stored(&json)?), at)),
        }
    }

    fn put(&self, id: &TrackId, lyrics: Option<&Lyrics>, at: i64) {
        if let Some(library) = &self.0 {
            with_cache(library, |cache| cache.put(id, lyrics.map(write_stored).as_deref(), at));
        }
    }
}

impl App {
    /// How wide the page in the middle of the window is, in dp.
    fn page_width(&self) -> f32 {
        self.size.0 - BESIDE_PAGE - if self.panel.is_some() { RIGHT_PANEL } else { 0.0 }
    }

    pub(super) fn lyrics_beside_cover(&self) -> bool {
        self.page_width() >= WIDE
    }

    fn reading(&self) -> Reading {
        let position = self.state.position;
        let at = self.state.read_at.unwrap_or_else(Instant::now).saturating_duration_since(self.started);
        Reading { position: position.ms, taken_at: at.as_secs_f64() * 1000.0, jumps: self.state.jumps, playing: self.state.playing && !position.buffering }
    }

    /// Makes the panels that are seen, lets go of the others, and asks for the lyrics if nobody has yet.
    pub(super) fn refresh_lyrics(&mut self) {
        let on_page = *self.navigator.current() == Destination::NowPlaying && (self.sung.instead_of_cover || self.lyrics_beside_cover());
        let main = self.sung.full_screen || on_page;
        let side = self.panel == Some(Panel::Lyrics) && !self.sung.full_screen;
        if main || side {
            self.look_for_lyrics();
        }
        let reading = self.reading();
        let Sung { lyrics, side: at_side, main: in_middle, .. } = &mut self.sung;
        for (wanted, panel) in [(side, at_side), (main, in_middle)] {
            match panel {
                Some(panel) if wanted => panel.borrow_mut().reading = reading,
                _ => *panel = wanted.then(|| Rc::new(RefCell::new(LyricsPanel::new(lyrics.clone(), reading)))),
            }
        }
    }

    fn look_for_lyrics(&mut self) {
        let current = self.state.current().map(|track| &track.id);
        if self.sung.of.as_ref() == current && (current.is_some() || self.sung.lyrics == Shown::None) {
            return;
        }
        self.sung.of = current.cloned();
        // Without the panels of the song before, which had a clock of their own.
        (self.sung.side, self.sung.main) = (None, None);
        let Some(track) = self.state.current().cloned() else {
            self.sung.lyrics = Shown::None;
            return;
        };
        self.sung.lyrics = Shown::Looking;
        let kept = Kept(self.library_path.clone());
        self.ask(
            move |online| {
                let found = resolve(&track, || online.lyrics_of_file(&track), &kept, |query| online.lyrics(query), now_ms());
                (track.id, found)
            },
            |(id, found)| Event::Lyrics(id, found),
        );
    }

    /// Lyrics are looked up anew from the next song on.
    pub(super) fn forget_lyrics(&mut self) {
        if let Some(library) = &self.library_path {
            with_cache(library, |cache| cache.clear());
        }
    }

    pub(super) fn lyrics_found(&mut self, id: &TrackId, found: Option<Lyrics>) {
        if self.sung.of.as_ref() != Some(id) {
            return;
        }
        self.sung.lyrics = found.map_or(Shown::None, |found| Shown::Found(found.lines));
        for panel in [&self.sung.side, &self.sung.main].into_iter().flatten() {
            panel.borrow_mut().show(self.sung.lyrics.clone());
        }
    }

    pub(super) fn side_lyrics(&self) -> Option<View<Message>> {
        self.sung.side.clone().map(|panel| widget(panel).fill())
    }

    pub(super) fn main_lyrics(&self) -> Option<View<Message>> {
        self.sung.main.clone().map(|panel| widget(panel).fill())
    }
}
