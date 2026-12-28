// SPDX-License-Identifier: AGPL-3.0-or-later
//! `WrappedCardView`, `WrappedScreen` and `WrappedBanner`: a period's listening, told as a story of cards.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use blossom_library::stats::{Period, Ranked};
use blossom_library::wrapped::Card;
use blossom_sources::Track;
use blossom_ui::background::{Backdrop, STILL_PHASE, phase_at, premul_gradient};
use blossom_ui::color::Rgba;
use blossom_ui::components::IconButton;
use blossom_ui::icons;
use blossom_ui::icons::Icon;
use blossom_ui::motion::{Animated, Easing, NANOS_PER_MS, Spec};
use blossom_ui::text::{Face, Label, PLAIN, TITLE_MEDIUM, Type, surface_props};
use blossom_ui::theme::{Colors, DARK, DEFAULT_PALETTE, Palette, RADIUS_FULL, RADIUS_LARGE};
use blossom_ui::tree::{FindImage, Theme, Tree};
use blossom_ui::view::{Align, Fill, How, Overlay, Role, SharedWidget, Stage, View, Widget, artwork, column, icon, lines, row, text, widget};
use blossom_ui::glass::Quality;
use skia_safe::gradient::shaders;
use skia_safe::{Canvas, EncodedImageFormat, ImageInfo, Paint, Point, RRect, Rect, surfaces};

use crate::model::{Destination, Message};
use crate::screens::fill;
use crate::stats::{bars, grouped};
use crate::strings::{app, stats as s};

/// How long each card is shown.
const CARD_MS: f64 = 6_000.0;
/// A longer press only pauses.
const TAP_MS: i64 = 500;
/// The widest card, in dp.
const WIDEST: f32 = 600.0;
/// Cards are designed this wide, and everything on them grows with them.
const DESIGN: f32 = 360.0;
/// Pixels of a saved card for each of the design's.
const EXPORT_SCALE: f32 = 3.0;

const EVERYWHERE: Overlay = Overlay { left: Some(0.0), top: Some(0.0), right: Some(0.0), bottom: Some(0.0) };

/// The colour of the artwork, lifted so that it stands out on the dark card.
fn lifted(palette: &Palette) -> Rgba {
    let lift = |part: f32| part + (1.0 - part) * 0.35;
    let color = palette.vibrant;
    Rgba::new(lift(color.red()), lift(color.green()), lift(color.blue()), 1.0)
}

/// What of a card changes from frame to frame.
#[derive(Clone)]
pub struct Moving {
    behind: Rc<RefCell<Behind>>,
    count: Rc<RefCell<CountUp>>,
}

impl Moving {
    pub fn new(palette: Rc<Cell<Palette>>) -> Self {
        let behind = Behind { backdrop: Backdrop::new(&palette.get()), palette, began: None, phase: STILL_PHASE, size: (0.0, 0.0), dark: true };
        Self { behind: Rc::new(RefCell::new(behind)), count: Rc::new(RefCell::new(CountUp { to: 0, kind: PLAIN, color: Rgba::WHITE, value: None, shown: None })) }
    }
}

/// `BlossomBackground` in the colours of the period's top song, darker towards the bottom.
struct Behind {
    backdrop: Backdrop,
    palette: Rc<Cell<Palette>>,
    began: Option<i64>,
    phase: f32,
    size: (f32, f32),
    dark: bool,
}

/// For what only draws.
macro_rules! no_pointer {
    () => {
        fn hover(&mut self, _: Option<Point>) {}
        fn press(&mut self) {}
        fn release(&mut self) -> Option<Message> {
            None
        }
        fn can_scroll(&self, _: bool) -> bool {
            false
        }
        fn scroll(&mut self, _: f32) {}
    };
}

impl Widget<Message> for Behind {
    fn frame(&mut self, stage: &Stage) -> bool {
        let still = stage.theme.reduce_motion;
        let began = *self.began.get_or_insert(stage.now);
        (self.size, self.dark) = (stage.size, stage.theme.colors.is_dark);
        self.phase = if still { STILL_PHASE } else { phase_at((stage.now - began) as f64 / NANOS_PER_MS as f64) };
        self.backdrop.frame(&self.palette.get(), still, stage.now) || !still
    }

    fn draw(&self, canvas: &Canvas) {
        self.backdrop.at(self.size, self.dark, self.phase).draw(canvas);
        let shade = [0.15, 0.45].map(|alpha| Rgba::BLACK.with_alpha(alpha).skia4f());
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_shader(shaders::linear_gradient(((0.0, 0.0), (0.0, self.size.1)), &premul_gradient(&shade, None), None));
        canvas.draw_rect(Rect::from_size(self.size), &paint);
    }

    no_pointer!();
}

/// A number that counts up from nothing.
struct CountUp {
    to: i64,
    kind: Type,
    color: Rgba,
    value: Option<Animated<f32>>,
    shown: Option<(i64, Rgba, Label)>,
}

impl Widget<Message> for CountUp {
    fn frame(&mut self, stage: &Stage) -> bool {
        let still = stage.theme.reduce_motion;
        let value = self.value.get_or_insert_with(|| Animated::new(if still { self.to as f32 } else { 0.0 }));
        value.frame(stage.now);
        value.animate_to(self.to as f32, Spec::Tween { ms: 1_200, easing: Easing::FAST_OUT_SLOW_IN }.or_snap(still));
        let (running, number) = (value.running(), if value.running() { value.value() as i64 } else { self.to });
        if self.shown.as_ref().is_none_or(|(shown, color, _)| (*shown, *color) != (number, self.color)) {
            let label = stage.fonts.lay_out(&grouped(number), self.kind, self.color, stage.theme.scale, stage.size.0, 1, false);
            self.shown = Some((number, self.color, label));
            return true;
        }
        running
    }

    fn draw(&self, canvas: &Canvas) {
        if let Some((.., label)) = &self.shown {
            label.draw(canvas, 0.0, 0.0);
        }
    }

    no_pointer!();
}

/// A card `width` dp wide and 16/9 as high.
struct Design<'a> {
    /// One of the design's units in dp.
    u: f32,
    palette: Palette,
    moving: &'a Moving,
    colors: &'a Colors,
}

type V = View<Message>;

impl Design<'_> {
    fn big(&self, words: impl Into<Rc<str>>, size: f32, max_lines: usize, line: f32) -> V {
        let size = size * self.u;
        lines(words, Type { weight: 900, size, line: line * self.u, tracking: -0.5 / size, whole: false, face: Face::System }, Rgba::WHITE, max_lines)
    }

    /// Text in Material's plain style, whose lines stay 24 sp high however large the letters are.
    fn plain(&self, words: impl Into<Rc<str>>, size: f32, weight: i32, alpha: f32, max_lines: usize) -> V {
        lines(words, Type { weight, size: size * self.u, ..PLAIN }, Rgba::WHITE.with_alpha(alpha), max_lines)
    }

    fn small(&self, words: impl Into<Rc<str>>, size: f32) -> V {
        self.plain(words, size, 600, 0.82, 2)
    }

    fn below(&self, space: f32, view: V) -> V {
        column(vec![view]).edges(0.0, space * self.u, 0.0, 0.0)
    }

    fn space(&self, height: f32) -> V {
        row(vec![]).height(height * self.u)
    }

    fn count(&self, number: i64, size: f32) -> V {
        let kind = Type { weight: 900, size: size * self.u, ..PLAIN };
        let mut count = self.moving.count.borrow_mut();
        (count.to, count.kind, count.color) = (number, kind, lifted(&self.palette));
        // The number itself says how much room it takes.
        let room = text(grouped(number), kind, Rgba::WHITE).alpha(0.0);
        row(vec![room, widget(self.moving.count.clone()).overlay(EVERYWHERE)]).fill_width()
    }

    fn pop_in(&self, view: V) -> V {
        let spring = Spec::Spring { damping: 0.8 * 0.7, stiffness: 380.0 * 0.6 };
        row(vec![row(vec![view]).appear(How::Pop, spring, Spec::Snap)])
    }

    fn art(&self, cover: &Option<String>, size: f32, round: bool) -> V {
        let size = size * self.u;
        artwork(cover.as_deref().map(Into::into), if round { RADIUS_FULL } else { size / 14.0 }, size / 4.0).size(size, size)
    }

    fn glowing(&self, cover: &Option<String>, size: f32, round: bool) -> V {
        self.pop_in(self.art(cover, size, round).elevation(size * self.u / 9.0, self.palette.vibrant))
    }

    fn glyph(&self, glyph: Icon, size: f32) -> V {
        self.pop_in(icon(glyph, size * self.u, self.palette.vibrant))
    }

    fn middle(children: Vec<V>) -> V {
        column(children).fill().main(Align::Center)
    }

    fn ranking<'t>(&self, title: &'static str, rows: impl Iterator<Item = (&'t str, String, Option<&'t Option<String>>)>) -> V {
        let place = |(i, (name, about, cover)): (usize, (&str, String, Option<&Option<String>>))| {
            let number = Type { weight: 900, size: 34.0 * self.u, ..PLAIN };
            let number = text((i + 1).to_string(), number, if i == 0 { lifted(&self.palette) } else { Rgba::WHITE.with_alpha(0.6) });
            let mut parts = vec![row(vec![number]).width(44.0 * self.u)];
            if let Some(cover) = cover {
                parts.extend([self.art(cover, 52.0, false), row(vec![]).width(14.0 * self.u)]);
            }
            parts.push(column(vec![self.plain(name, 20.0, 700, 1.0, 1), self.plain(about, 14.0, 400, 0.7, 1)]).weight(1.0));
            row(parts).fill_width().padding(0.0, 9.0 * self.u).cross(Align::Center)
        };
        Self::middle([self.big(title, 38.0, 3, 0.0), self.space(28.0)].into_iter().chain(rows.enumerate().map(place)).collect())
    }

    fn stat(&self, name: &str, value: &str) -> V {
        let size = 13.0 * self.u;
        let name = text(name.to_uppercase(), Type { weight: 700, size, line: 0.0, tracking: 1.5 / size, whole: false, face: Face::System }, Rgba::WHITE.with_alpha(0.65));
        column(vec![name, self.plain(value, 24.0, 900, 1.0, 1)])
    }

    fn content(&self, card: &Card) -> V {
        let plays = |count: usize| fill(s::WR_PLAYS, &[&count]);
        match card {
            Card::Intro { period, cover } => Self::middle(vec![
                self.glowing(cover, 220.0, false),
                self.space(36.0),
                self.big(title(period), 44.0, 3, 46.0),
                self.below(10.0, self.plain(period.label(), 18.0, 400, 0.8, 1)),
            ]),
            Card::TotalMinutes { minutes, plays } => Self::middle(vec![
                self.small(s::WR_LISTENED_FOR, 22.0),
                self.count(*minutes, 96.0),
                self.big(s::WR_MINUTES, 40.0, 3, 0.0),
                self.below(18.0, self.small(fill(s::WR_ACROSS_PLAYS, &[&grouped(*plays as i64)]), 18.0)),
            ]),
            Card::TopSong(song) => Self::middle(vec![
                self.small(s::WR_TOP_SONG, 22.0),
                self.space(20.0),
                self.glowing(&song.item.artwork_url, 260.0, false),
                self.space(24.0),
                self.big(song.item.title.as_str(), 34.0, 2, 0.0),
                self.small(song.item.artist_names(), 20.0),
                self.below(10.0, self.small(plays(song.plays), 16.0)),
            ]),
            Card::TopSongs(songs) => self.ranking(s::WR_TOP_SONGS, songs.iter().map(|Ranked { item, .. }: &Ranked<Track>| (item.title.as_str(), item.artist_names(), Some(&item.artwork_url)))),
            Card::TopArtist { artist, cover } => Self::middle(vec![
                self.small(s::WR_TOP_ARTIST, 22.0),
                self.space(24.0),
                self.glowing(cover, 240.0, true),
                self.space(24.0),
                self.big(artist.item.name.as_str(), 44.0, 2, 46.0),
                self.below(8.0, self.small(plays(artist.plays), 18.0)),
            ]),
            Card::TopArtists(artists) => self.ranking(s::WR_TOP_ARTISTS, artists.iter().map(|artist| (artist.item.name.as_str(), plays(artist.plays), None))),
            Card::TopAlbum { album, cover } => Self::middle(vec![
                self.small(s::WR_TOP_ALBUM, 22.0),
                self.space(20.0),
                self.glowing(cover, 260.0, false),
                self.space(24.0),
                self.big(album.item.title.as_str(), 36.0, 2, 0.0),
                self.below(8.0, self.small(plays(album.plays), 18.0)),
            ]),
            Card::ListeningClock { by_hour, peak } => {
                let words = match peak {
                    5..=10 => s::WR_CLOCK_MORNING,
                    11..=16 => s::WR_CLOCK_AFTERNOON,
                    17..=21 => s::WR_CLOCK_EVENING,
                    _ => s::WR_CLOCK_NIGHT,
                };
                let chart = bars(by_hour, |hour| if hour % 6 == 0 { hour.to_string() } else { String::new() }, self.colors);
                let peak = self.small(fill(s::WR_PEAK, &[&format!("{peak:02}:00")]), 18.0);
                Self::middle(vec![self.big(words, 40.0, 3, 42.0), self.space(32.0), chart.fill_width(), self.below(20.0, peak)])
            }
            Card::NewArtists(artists) => {
                let chip = |name: &str| {
                    let words = self.plain(name, 15.0, 600, 1.0, 1);
                    row(vec![words]).padding(14.0 * self.u, 8.0 * self.u).clip(RADIUS_FULL).background(Fill::solid(Rgba::WHITE.with_alpha(0.16)))
                };
                let chips = artists.iter().take(8).map(|artist| chip(&artist.name)).collect();
                Self::middle(vec![
                    self.count(artists.len() as i64, 120.0),
                    self.big(s::WR_NEW_ARTISTS, 34.0, 3, 38.0),
                    self.space(24.0),
                    row(chips).fill_width().gap(8.0 * self.u).wrapped(),
                ])
            }
            Card::Streak(days) => Self::middle(vec![
                self.glyph(icons::LOCAL_FIRE_DEPARTMENT, 96.0),
                self.count(*days as i64, 120.0),
                self.big(s::WR_STREAK, 36.0, 3, 0.0),
                self.below(12.0, self.small(s::WR_STREAK_SUB, 18.0)),
            ]),
            Card::Comparison(percent) => {
                let more = *percent >= 0.0;
                let (sign, glyph, words) = if more { ("+", icons::TRENDING_UP, s::WR_MORE) } else { ("−", icons::TRENDING_DOWN, s::WR_LESS) };
                let number = format!("{sign}{}%", (percent.abs() + 0.5).floor());
                Self::middle(vec![self.glyph(glyph, 80.0), self.big(number, 104.0, 3, 0.0), self.big(words, 28.0, 3, 32.0)])
            }
            Card::Summary { period, minutes, song, artist, cover } => {
                let name = period.name().unwrap_or_else(|| s::WR_WORD_WEEK.into());
                let mut parts = vec![
                    self.glowing(cover, 180.0, false),
                    self.big(fill(s::WR_SUMMARY, &[&name]), 32.0, 3, 0.0),
                    self.stat(s::WR_SUMMARY_MINUTES, &grouped(*minutes)),
                ];
                parts.extend(song.as_ref().map(|song| self.stat(s::WR_SUMMARY_SONG, song)));
                parts.extend(artist.as_ref().map(|artist| self.stat(s::WR_SUMMARY_ARTIST, artist)));
                Self::middle(parts).gap(18.0 * self.u)
            }
            Card::NotEnoughData => Self::middle(vec![self.big(s::WR_NOT_ENOUGH, 40.0, 3, 44.0), self.below(16.0, self.small(s::WR_NOT_ENOUGH_SUB, 18.0))]),
        }
    }
}

fn title(period: &Period) -> String {
    use blossom_library::stats::PeriodKind::*;
    let words = match period.kind {
        Week => s::WR_WEEK,
        Month => s::WR_MONTH,
        Year => s::WR_YEAR,
    };
    fill(words, &[&period.name().unwrap_or_default()])
}

/// One card, `width` dp wide.
pub fn card(card: &Card, width: f32, palette: Palette, moving: &Moving, colors: &Colors) -> V {
    let u = width / DESIGN;
    let design = Design { u, palette, moving, colors };
    let sign = design.plain("blossom", 15.0, 700, 0.75, 1);
    row(vec![
        widget(moving.behind.clone()).overlay(EVERYWHERE),
        design.content(card).padding(28.0 * u, 36.0 * u),
        row(vec![sign]).overlay(Overlay { left: Some(28.0 * u), bottom: Some(22.0 * u), ..Default::default() }),
    ])
    .size(width, width * 16.0 / 9.0)
}

/// How far the card on screen is.
#[derive(Debug, Default)]
pub struct Clock {
    /// Before `since`, in milliseconds.
    gone: f64,
    since: Option<i64>,
}

impl Clock {
    pub fn start(now: i64) -> Self {
        Self { gone: 0.0, since: Some(now) }
    }

    /// 0 to 1. `now` in nanoseconds, like every time here.
    pub fn progress(&self, now: i64) -> f32 {
        let running = self.since.map_or(0, |since| (now - since).max(0));
        ((self.gone + running as f64 / NANOS_PER_MS as f64) / CARD_MS).min(1.0) as f32
    }

    pub fn paused(&self) -> bool {
        self.since.is_none()
    }

    pub fn pause(&mut self, paused: bool, now: i64) {
        if paused != self.paused() {
            self.gone = self.progress(now) as f64 * CARD_MS;
            self.since = (!paused).then_some(now);
        }
    }

    /// When the card has been shown for long enough, unless it is paused.
    pub fn ends_at(&self) -> Option<i64> {
        self.since.map(|since| since + ((CARD_MS - self.gone) * NANOS_PER_MS as f64) as i64)
    }
}

/// What can be done with the story besides leaving it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
    Mute,
    Share,
}

/// Lines along the top, one for each card, that fill up as the story goes on.
struct Progress {
    clock: Rc<RefCell<Clock>>,
    index: usize,
    count: usize,
    at: f32,
    size: (f32, f32),
    scale: f32,
}

impl Widget<Message> for Progress {
    fn frame(&mut self, stage: &Stage) -> bool {
        (self.size, self.scale) = (stage.size, stage.theme.scale);
        let clock = self.clock.borrow();
        let at = clock.progress(stage.now);
        let moved = std::mem::replace(&mut self.at, at) != at;
        moved || (at < 1.0 && !clock.paused())
    }

    fn draw(&self, canvas: &Canvas) {
        let gap = (4.0 * self.scale).round();
        let room = self.size.0 - gap * (self.count as f32 - 1.0);
        // As `Row` shares its width out: whole pixels, and what rounding leaves over goes to the first ones.
        let each = (room / self.count as f32).round();
        let mut over = room - each * self.count as f32;
        let mut x = 0.0;
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        for i in 0..self.count {
            let one = if over == 0.0 { 0.0 } else { over.signum() };
            over -= one;
            let line = Rect::from_xywh(x, 0.0, each + one, self.size.1);
            let radius = (2.0 * self.scale).min(self.size.1 / 2.0);
            canvas.save();
            canvas.clip_rrect(RRect::new_rect_xy(line, radius, radius), None, true);
            canvas.draw_rect(line, paint.set_color(Rgba::WHITE.with_alpha(0.3).skia()));
            let done = match i.cmp(&self.index) {
                std::cmp::Ordering::Less => 1.0,
                std::cmp::Ordering::Equal => self.at,
                std::cmp::Ordering::Greater => 0.0,
            };
            canvas.draw_rect(Rect::from_xywh(x, 0.0, (line.width() * done).round(), line.height()), paint.set_color(Rgba::WHITE.skia()));
            canvas.restore();
            x = line.right + gap;
        }
    }

    no_pointer!();
}

/// The whole screen: a press pauses, a tap goes back on the left third and on elsewhere.
struct Taps {
    clock: Rc<RefCell<Clock>>,
    at: Option<Point>,
    now: i64,
    width: f32,
    pressed_at: i64,
}

impl Widget<Message> for Taps {
    fn frame(&mut self, stage: &Stage) -> bool {
        (self.now, self.width) = (stage.now, stage.size.0);
        false
    }

    fn draw(&self, _: &Canvas) {}

    fn hover(&mut self, at: Option<Point>) {
        self.at = at.or(self.at);
    }

    fn press(&mut self) {
        self.pressed_at = self.now;
        self.clock.borrow_mut().pause(true, self.now);
    }

    fn release(&mut self) -> Option<Message> {
        self.cancel();
        let tapped = self.now - self.pressed_at < TAP_MS * NANOS_PER_MS;
        let left = self.at.is_some_and(|at| at.x < self.width / 3.0);
        tapped.then_some(Message::Story(if left { Step::Previous } else { Step::Next }))
    }

    fn cancel(&mut self) {
        self.clock.borrow_mut().pause(false, self.now);
    }

    fn can_scroll(&self, _: bool) -> bool {
        false
    }

    fn scroll(&mut self, _: f32) {}
}

/// The story as far as it has been told.
pub struct Story {
    pub cards: Rc<[Card]>,
    pub index: usize,
    pub clock: Rc<RefCell<Clock>>,
    pub palette: Rc<Cell<Palette>>,
    moving: Moving,
    progress: Rc<RefCell<Progress>>,
    taps: Rc<RefCell<Taps>>,
}

impl Story {
    pub fn new(cards: Rc<[Card]>, now: i64) -> Self {
        let clock = Rc::new(RefCell::new(Clock::start(now)));
        let palette = Rc::new(Cell::new(DEFAULT_PALETTE));
        let progress = Progress { clock: clock.clone(), index: 0, count: cards.len(), at: 0.0, size: (0.0, 0.0), scale: 1.0 };
        let taps = Taps { clock: clock.clone(), at: None, now, width: 0.0, pressed_at: 0 };
        Self { cards, index: 0, clock, moving: Moving::new(palette.clone()), palette, progress: Rc::new(RefCell::new(progress)), taps: Rc::new(RefCell::new(taps)) }
    }

    /// To another card, if there is one there.
    pub fn go(&mut self, to: usize, now: i64) {
        if to != self.index && to < self.cards.len() {
            self.index = to;
            let mut clock = self.clock.borrow_mut();
            *clock = Clock { since: (!clock.paused()).then_some(now), gone: 0.0 };
            drop(clock);
            self.moving = Moving::new(self.palette.clone());
            self.progress.borrow_mut().index = to;
        }
    }

    /// When the next card is due.
    pub fn next_at(&self) -> Option<i64> {
        self.clock.borrow().ends_at().filter(|_| self.index + 1 < self.cards.len())
    }
}

/// `WrappedScreen` on a page of `(width, height)` dp. `muted` is None when there is nothing to hear.
pub fn screen(story: &Story, (width, height): (f32, f32), muted: Option<bool>, colors: &Colors) -> V {
    let wide = (height * 9.0 / 16.0).round().min(WIDEST).min(width);
    let shown = card(&story.cards[story.index], wide, story.palette.get(), &story.moving, colors).clip(16.0);
    let fade = |ms| Spec::Tween { ms, easing: Easing::FAST_OUT_SLOW_IN };
    let shown = row(vec![shown]).main(Align::Center).cross(Align::Center).overlay(EVERYWHERE).key(story.index as u64).replaces(fade(260), fade(200));
    let button = |icon, name, message| IconButton::new(icon, name, colors.on_surface, message).bare().view();
    let mut buttons = Vec::new();
    buttons.extend(muted.map(|muted| {
        let (glyph, name) = if muted { (icons::VOLUME_OFF, s::WR_UNMUTE) } else { (icons::VOLUME_UP, s::WR_MUTE) };
        button(glyph, name, Message::Story(Step::Mute))
    }));
    buttons.push(button(icons::IOS_SHARE, s::WR_SHARE, Message::Story(Step::Share)));
    buttons.push(button(icons::CLOSE, s::WR_CLOSE, Message::Back));
    let progress: SharedWidget<Message> = story.progress.clone();
    let taps: SharedWidget<Message> = story.taps.clone();
    let top = column(vec![widget(progress).fill_width().height(3.0), row(buttons).fill_width().edges(0.0, 8.0, 0.0, 0.0).main(Align::End)]).padding(12.0, 12.0);
    row(vec![row(vec![shown]).overlay(EVERYWHERE), widget(taps).overlay(EVERYWHERE), top.overlay(Overlay { bottom: None, ..EVERYWHERE })]).fill().background(Fill::solid(Rgba::BLACK))
}

/// Draws a card as a PNG of 1080x1920 pixels.
pub fn export(shown: &Card, palette: Palette, image: FindImage) -> Option<Vec<u8>> {
    let size = (1080, 1920);
    let theme = Theme { colors: DARK, palette, quality: Quality::Full, reduce_motion: true, scale: EXPORT_SCALE };
    let mut tree = Tree::new(theme, (size.0 as f32, size.1 as f32));
    tree.show(card(shown, DESIGN, palette, &Moving::new(Rc::new(Cell::new(palette))), &DARK));
    // What pops in is there with the second frame.
    (0..3).for_each(|frame| _ = tree.frame(frame * 1_000 * NANOS_PER_MS));
    let mut surface = surfaces::raster(&ImageInfo::new_n32_premul(size, None), None, Some(&surface_props()))?;
    tree.draw_over(surface.canvas(), &|_| {}, image);
    Some(surface.image_snapshot().encode(None, EncodedImageFormat::PNG, None)?.as_bytes().to_vec())
}

/// The pictures on a card, by their addresses, with the pixels they need when it is saved.
pub fn covers(card: &Card) -> Vec<(String, i32)> {
    let one = |cover: &Option<String>, size: f32| cover.iter().map(|cover| (cover.clone(), (size * EXPORT_SCALE) as i32)).collect();
    match card {
        Card::Intro { cover, .. } => one(cover, 220.0),
        Card::TopSong(song) => one(&song.item.artwork_url, 260.0),
        Card::TopSongs(songs) => songs.iter().flat_map(|song| one(&song.item.artwork_url, 52.0)).collect::<Vec<_>>(),
        Card::TopArtist { cover, .. } => one(cover, 240.0),
        Card::TopAlbum { cover, .. } => one(cover, 260.0),
        Card::Summary { cover, .. } => one(cover, 180.0),
        _ => Vec::new(),
    }
}

/// `WrappedBanner`: on some days Home offers what has just ended.
pub fn banner(period: &Period, colors: &Colors) -> V {
    let words = match period.name() {
        None => app::WRAPPED_BANNER_WEEK.into(),
        Some(name) => fill(app::WRAPPED_BANNER_MONTH, &[&name]),
    };
    let label = row(vec![text(words.as_str(), TITLE_MEDIUM, colors.on_surface).weight(1.0)]).weight(1.0).edges(12.0, 0.0, 0.0, 0.0);
    let line = row(vec![icon(icons::AUTO_AWESOME, 24.0, colors.accent), label]).cross(Align::Center).weight(1.0).padding(16.0, 16.0).glass(RADIUS_LARGE, false).ripple(colors.on_surface);
    let line = line.on_click(Message::Open(open(period))).role(Role::Button, words);
    row(vec![line]).fill_width().padding(16.0, 8.0)
}

pub fn open(period: &Period) -> Destination {
    Destination::Wrapped { kind: period.kind, start: period.start() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_goes_on_where_it_was_paused() {
        let ms = |ms: i64| ms * NANOS_PER_MS;
        let mut clock = Clock::start(ms(100));
        assert_eq!((clock.progress(ms(3_100)), clock.ends_at()), (0.5, Some(ms(6_100))));
        clock.pause(true, ms(3_100));
        clock.pause(true, ms(3_500));
        assert_eq!((clock.progress(ms(9_000)), clock.ends_at()), (0.5, None));
        clock.pause(false, ms(10_000));
        assert_eq!((clock.ends_at(), clock.progress(ms(20_000))), (Some(ms(13_000)), 1.0));
    }

    #[test]
    fn another_card_starts_from_the_beginning() {
        let mut story = Story::new([Card::NotEnoughData, Card::Streak(2)].into(), 0);
        story.go(1, 4_000 * NANOS_PER_MS);
        assert_eq!((story.index, story.clock.borrow().ends_at(), story.next_at()), (1, Some(10_000 * NANOS_PER_MS), None));
        story.go(2, 0);
        assert_eq!(story.index, 1, "there is no third");
    }

    #[test]
    fn a_saved_card_is_a_picture_of_1080_by_1920() {
        let png = export(&Card::Streak(6), DEFAULT_PALETTE, &|_, _| None).unwrap();
        let image = skia_safe::Image::from_encoded(skia_safe::Data::new_copy(&png)).unwrap();
        assert_eq!((image.width(), image.height()), (1080, 1920));
    }
}
