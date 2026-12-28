// SPDX-License-Identifier: AGPL-3.0-or-later
//! `WrappedRoute`: the story of a period, in the colours of its top song, which plays softly. What played before comes
//! back afterwards.

use blossom_library::op::now_ms;
use blossom_library::stats::Period;
use blossom_library::wrapped::{deck, offered};
use blossom_player::Command;
use blossom_shell::model::Destination;
use blossom_shell::shell::page_size;
use blossom_shell::wrapped::{self, Step, Story, screen};
use blossom_sources::Track;
use blossom_ui::theme::{Colors, DEFAULT_PALETTE, Palette};
use blossom_ui::view::View;
use jiff::tz::TimeZone;
use winit::keyboard::NamedKey;

use super::{App, Event, Message, State};
use crate::log;

const VOLUME: f32 = 0.6;
/// How far into the top song it starts.
const FROM: f64 = 0.3;

pub(super) struct Told {
    story: Story,
    top: Option<Track>,
    /// What was playing, once the top song has taken its place.
    before: Option<State>,
    muted: bool,
}

/// The day's Wrapped, if it is one of those that end a period.
pub(super) fn offered_today() -> Option<Period> {
    offered(now_ms(), &TimeZone::system())
}

impl App {
    fn frames_now(&self) -> i64 {
        self.started.elapsed().as_nanos() as i64
    }

    /// Starts or ends the story with its page.
    pub(super) fn story_on_page(&mut self) {
        let Destination::Wrapped { kind, start } = *self.navigator.current() else {
            if let Some(told) = self.told.take() {
                self.bring_back(told);
            }
            return;
        };
        if self.told.is_some() {
            return;
        }
        let period = Period::containing(kind, start, TimeZone::system());
        let stats = self.with_library(|library| library.stats(&period)).flatten();
        let top = stats.as_ref().and_then(|stats| Some(stats.tracks.first()?.item.clone()));
        let story = Story::new(deck(&period, stats.as_ref()).into(), self.frames_now());
        if let (Some(services), Some(url)) = (&self.services, top.as_ref().and_then(|top| top.artwork_url.clone())) {
            let send = self.send.clone();
            services.covers.palette(url, move |url, palette| send(Event::Palette(url, palette)));
        }
        self.told = Some(Told { story, top, before: None, muted: false });
        self.play_softly();
    }

    /// Whether the top song can be heard here and now.
    fn audible(&self) -> bool {
        self.told.as_ref().and_then(|told| told.top.as_ref()).is_some_and(|top| self.shelves.shown.here.is_available(top))
    }

    /// Also called when the network comes back.
    pub(super) fn play_softly(&mut self) {
        if !self.audible() || self.told.as_ref().is_some_and(|told| told.before.is_some()) {
            return;
        }
        let before = self.state.clone();
        let Some(told) = &mut self.told else { return };
        let Some(top) = told.top.clone() else { return };
        told.before = Some(before);
        // It isn't listened to like a song someone chose.
        self.finish_play();
        self.unheard = Some(top.id.clone());
        let at_ms = (top.duration_ms as f64 * FROM) as i64;
        self.command(Command::SetVolume(VOLUME));
        self.command(Command::Resume { tracks: vec![top], index: 0, at_ms, playing: true });
    }

    fn bring_back(&mut self, told: Told) {
        let Some(before) = told.before else { return };
        self.command(Command::SetVolume(self.volume));
        match before.index {
            Some(index) => self.command(Command::Resume { tracks: before.queue.to_vec(), index, at_ms: before.position.ms, playing: before.playing }),
            None => self.command(Command::Pause),
        }
    }

    /// Whether what plays is only the music of a story, or what is left of it on the way out.
    pub(super) fn is_unheard(&mut self) -> bool {
        let still = self.state.queue.len() == 1 && self.state.current().map(|track| &track.id) == self.unheard.as_ref();
        if self.told.is_none() && (!still || !self.state.playing) {
            self.unheard = None;
        }
        self.unheard.is_some()
    }

    pub(super) fn story_palette(&mut self, url: &str, palette: Option<Palette>) {
        let shown = self.told.as_ref().filter(|told| told.top.as_ref().is_some_and(|top| top.artwork_url.as_deref() == Some(url)));
        if let Some(told) = shown {
            told.story.palette.set(palette.unwrap_or(DEFAULT_PALETTE));
        }
    }

    pub(super) fn story_page(&self, colors: &Colors) -> Option<View<Message>> {
        let told = self.told.as_ref()?;
        let title_bar = !self.system_title_bar;
        Some(screen(&told.story, page_size(self.size, title_bar, self.panel.is_some()), self.audible().then_some(told.muted), colors))
    }

    pub(super) fn story_step(&mut self, step: Step) {
        let now = self.frames_now();
        let Some(told) = &mut self.told else { return };
        let story = &mut told.story;
        match step {
            Step::Previous => story.go(story.index.saturating_sub(1), now),
            Step::Next => story.go(story.index + 1, now),
            Step::Mute => {
                told.muted ^= true;
                let volume = if told.muted { 0.0 } else { VOLUME };
                self.command(Command::SetVolume(volume));
            }
            Step::Share => {
                let (card, palette) = (story.cards[story.index].clone(), story.palette.get());
                let Some(services) = &self.services else { return };
                services.covers.with_pictures(wrapped::covers(&card), move |find| {
                    match wrapped::export(&card, palette, find) {
                        Some(png) => save(&png),
                        None => log::line("could not draw the card"),
                    }
                });
            }
        }
    }

    /// The arrows go through the cards, and Space stops the story and lets it go on. True if there is one.
    pub fn story_key(&mut self, key: Option<NamedKey>, again: bool) -> bool {
        match key.filter(|_| self.told.is_some()) {
            Some(NamedKey::ArrowLeft) => self.story_step(Step::Previous),
            Some(NamedKey::ArrowRight) => self.story_step(Step::Next),
            Some(NamedKey::Space) => if !again { self.pause_story() },
            _ => return false,
        }
        true
    }

    fn pause_story(&mut self) {
        let now = self.frames_now();
        if let Some(told) = &self.told {
            let mut clock = told.story.clock.borrow_mut();
            let paused = clock.paused();
            clock.pause(!paused, now);
        }
    }

    /// Nanoseconds of the clock of the frames.
    pub(super) fn next_card_at(&self) -> Option<i64> {
        self.told.as_ref()?.story.next_at()
    }

    /// Goes on to the next card when it is due.
    pub(super) fn tell_on(&mut self) -> bool {
        let due = self.next_card_at().is_some_and(|at| self.frames_now() >= at);
        if due {
            self.story_step(Step::Next);
        }
        due
    }
}

/// Asks where to, and writes the picture there.
fn save(png: &[u8]) {
    use blossom_shell::strings::stats as s;
    let dialog = rfd::FileDialog::new().set_title(s::WR_SAVE_TITLE).set_file_name("blossom-wrapped.png").add_filter(s::WR_PNG_IMAGE, &["png"]);
    let Some(mut path) = dialog.save_file() else { return };
    if path.extension().is_none_or(|end| end != "png") {
        path.as_mut_os_string().push(".png");
    }
    if let Err(e) = std::fs::write(&path, png) {
        log::line(&format!("could not save the card: {e}"));
    }
}
