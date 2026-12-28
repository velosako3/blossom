// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) at 21356206,
// sharedUi/src/jvmSharedMain/kotlin/com/music/bitchord/ui/player/{PlayerLyrics,LyricFocus,PlayerQueue}.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust, for a window with a mouse only.
//! The lyrics of what plays: big type, the line being sung crisp and the rest falling out of focus, following the song.

pub mod clock;
mod rows;
mod scroll;
mod voice;

use blossom_lyrics::LyricLine;
use blossom_ui::background::premul_gradient;
use blossom_ui::motion::{Animated, Easing, Spec};
use blossom_ui::text::{Fonts, TITLE_MEDIUM};
use blossom_ui::view::{Part, Stage, Widget};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::gradient::shaders;
use skia_safe::{BlendMode, Canvas, Color4f, Contains, Paint, Point, RRect, Rect};

use crate::model::Message;
use crate::strings::lyrics as strings;
use clock::{LyricClock, Reading};
use rows::{Moment, Row};
use scroll::Scroll;
use voice::white;

/// The space between the words and the edge of the panel, in dp.
const GUTTER: f32 = 30.0;
/// Room inside a row for the glow, taken off the panel's own padding, in dp.
const GLOW_ROOM: f32 = 10.0;
const TOP: f32 = 40.0;
/// The empty space after the last line, as a share of the panel.
const BOTTOM: f32 = 0.8;
/// How far the list fades out at its top and bottom, in dp.
const FADE: f32 = 28.0;
/// The curve every handover runs on.
const LYRIC_EASING: Easing = Easing::Cubic(0.41, 0.0, 0.12, 0.99);
const SETTLE_MS: u32 = 400;
/// How long before a line the panel sets off to it, and how long that takes.
const LEAD_MIN: i64 = 350;
const LEAD_MAX: i64 = 500;
/// The rows after the one scrolled to set off later, each by this share of the way, up to so many steps.
const STAGGER_STEPS: usize = 3;
const STAGGER: f32 = 0.06;

/// The page the lyrics are going to fill: the rows of each line, as shares of the column. Lengths are dp.
const SKELETON: [&[f32]; 5] = [&[0.97, 0.54], &[0.92, 0.99, 0.41], &[0.68], &[0.95, 0.73], &[0.89, 0.96, 0.37]];
const SKELETON_BAR: f32 = 26.0;
const SKELETON_LEADING: f32 = 15.0;
const SKELETON_GAP: f32 = 35.0;
const SKELETON_PERIOD: i64 = 1_400_000_000;

/// What there is to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Lyrics {
    #[default]
    Looking,
    None,
    Found(Vec<LyricLine>),
}

/// One handover: how far the panel goes, and how long it takes.
#[derive(Clone, Copy)]
struct Run {
    delta: f32,
    ms: u32,
}

pub struct LyricsPanel {
    lyrics: State,
    clock: LyricClock,
    /// The player's newest reading.
    pub reading: Reading,
    now: i64,
    skeleton_since: Option<i64>,
    pointer: Option<Point>,
    pressed: Option<usize>,
    /// The row that has the keyboard.
    chosen: Option<usize>,
    /// Pixels per dp, and the panel's size in pixels.
    scale: f32,
    size: (f32, f32),
    message: Option<blossom_ui::lettering::Lettering>,
}

enum State {
    Looking,
    None,
    Found(Box<List>),
}

/// The lines, and where the view is on them.
/// The rows that the pointer is over, that have the keyboard, and that are pressed.
#[derive(Clone, Copy)]
struct Touched {
    pointed: Option<usize>,
    chosen: Option<usize>,
    pressed: Option<usize>,
}

struct List {
    rows: Vec<Row>,
    synced: bool,
    /// The row at the top and how far it is scrolled past the padding there, in pixels.
    first: usize,
    offset: i32,
    /// Scrolled but not yet a whole pixel.
    rest: f32,
    /// The rows in view with their tops.
    shown: Vec<(usize, f32)>,
    scroll: Option<Scroll>,
    run: Run,
    since: Animated<f32>,
    /// The run has begun and its clock starts with the next frame.
    fans_out: bool,
    placed: bool,
    focus: Option<usize>,
}

impl LyricsPanel {
    pub fn new(lyrics: Lyrics, reading: Reading) -> Self {
        Self {
            lyrics: State::new(lyrics),
            clock: LyricClock::new(reading.position),
            reading,
            now: 0,
            skeleton_since: None,
            pointer: None,
            pressed: None,
            chosen: None,
            scale: 0.0,
            size: (0.0, 0.0),
            message: None,
        }
    }

    /// What there is now, for the same song.
    pub fn show(&mut self, lyrics: Lyrics) {
        self.lyrics = State::new(lyrics);
        (self.pressed, self.chosen) = (None, None);
    }

    fn px(&self, dp: f32) -> f32 {
        px(dp, self.scale)
    }

    fn padding(&self) -> (f32, f32) {
        (self.px(TOP - GLOW_ROOM), (self.size.1 * BOTTOM).round())
    }

    /// The row under the pointer.
    fn over(&self) -> Option<usize> {
        let (State::Found(list), Some(point)) = (&self.lyrics, self.pointer) else { return None };
        if !list.synced {
            return None;
        }
        let left = self.px(GUTTER - GLOW_ROOM);
        let inside = |(i, top): &&(usize, f32)| list.rows[*i].area().with_offset((left, *top)).contains(point);
        list.shown.iter().find(inside).map(|(i, _)| *i)
    }
}

fn px(dp: f32, scale: f32) -> f32 {
    (dp * scale + 0.5).floor()
}

impl State {
    fn new(lyrics: Lyrics) -> Self {
        match lyrics {
            Lyrics::Looking => State::Looking,
            Lyrics::Found(lines) if !lines.is_empty() => State::Found(Box::new(List::new(lines))),
            Lyrics::None | Lyrics::Found(_) => State::None,
        }
    }
}

/// The lines being sung at `at`: the newest, and any before it that hasn't ended.
fn active_rows(rows: &[Row], at: i64) -> impl Iterator<Item = usize> {
    let latest = rows.iter().rposition(|row| row.line().time <= at);
    let sung = move |i: &usize| {
        let line = rows[*i].line();
        let known = line.has_known_end() || line.background.as_ref().is_some_and(|b| b.has_known_end());
        Some(*i) == latest || (!line.is_gap() && known && line.time <= at && at < line.end())
    };
    (0..latest.map_or(0, |latest| latest + 1)).filter(sung)
}

/// The run-up to the next line: the silence before it, within bounds.
fn scroll_lead(rows: &[Row], at: i64) -> i64 {
    let current = rows.iter().rposition(|row| row.line().time <= at);
    let Some((current, next)) = current.and_then(|i| Some((&rows[i], rows.get(i + 1)?))) else { return LEAD_MIN };
    (next.line().time - current.line().end()).clamp(LEAD_MIN, LEAD_MAX)
}

impl List {
    fn new(lines: Vec<LyricLine>) -> Self {
        let synced = lines.iter().any(|line| line.time > 0);
        let duet = lines.iter().any(|line| line.alignment == blossom_lyrics::LyricAlignment::End);
        let ends: Vec<i64> = lines.iter().skip(1).map(|line| line.time).chain([i64::MAX]).collect();
        let rows = lines.into_iter().zip(ends).enumerate().map(|(i, (line, end))| Row::new(line, end, synced, duet, i == 0)).collect();
        Self {
            rows,
            synced,
            first: 0,
            offset: 0,
            rest: 0.0,
            shown: Vec::new(),
            scroll: None,
            run: Run { delta: 0.0, ms: SETTLE_MS },
            since: Animated::new(0.0),
            fans_out: false,
            placed: false,
            focus: None,
        }
    }

    /// Moves on to the frame at `now`, where the song is at `at`. True while something moves.
    fn frame(&mut self, stage: &Stage, at: i64, padding: (f32, f32), touched: Touched) -> bool {
        let Stage { now, size, theme, fonts } = *stage;
        let mut moves = false;
        for (i, _) in &self.shown {
            moves |= self.rows[*i].step(now);
        }
        moves |= self.since.frame(now);
        self.step_scroll(now, theme.scale);
        if std::mem::take(&mut self.fans_out) {
            let span = (self.run.ms as f32 * (1.0 + STAGGER * STAGGER_STEPS as f32)) as u32;
            self.since = Animated::new(0.0);
            self.since.animate_to(self.run.ms as f32 * (1.0 + STAGGER * STAGGER_STEPS as f32), Spec::Tween { ms: span, easing: Easing::Linear });
            moves = true;
        }

        let active: Vec<usize> = if self.synced { active_rows(&self.rows, at).collect() } else { Vec::new() };
        let singing = active.first().copied();
        let lead = scroll_lead(&self.rows, at);
        let heading = if self.synced { active_rows(&self.rows, at + lead).next() } else { None };
        let focus = heading.or(singing);

        let glass = theme.quality != blossom_ui::glass::Quality::Off;
        let mut moment = Moment {
            at,
            singing,
            focus,
            active: false,
            pointed: false,
            chosen: false,
            pressed: false,
            now,
            ink: theme.colors.on_surface,
            blurs: glass,
            glows: glass && !theme.reduce_motion,
            still: theme.reduce_motion,
            run_ms: self.run.ms,
        };
        let width = size.0 - 2.0 * px(GUTTER - GLOW_ROOM, theme.scale);
        let mut heights = |rows: &mut Vec<Row>, i: usize| {
            moment.active = active.contains(&i);
            moment.pointed = touched.pointed == Some(i);
            moment.chosen = touched.chosen == Some(i);
            moment.pressed = touched.pressed == Some(i);
            rows[i].aim(i, &moment, width, theme.scale, fonts);
            rows[i].height()
        };
        self.lay_out(size.1, padding, &mut heights);
        if self.focus != focus {
            self.focus = focus;
            if let Some(focus) = focus {
                self.follow(focus, lead, size.1, padding, &mut heights);
            }
        }
        let shown = &self.shown;
        for (i, row) in self.rows.iter_mut().enumerate() {
            if !shown.iter().any(|(j, _)| i == *j) {
                row.forget();
            }
        }
        let rows = &self.rows;
        moves || self.scroll.is_some() || self.fans_out || shown.iter().any(|(i, _)| rows[*i].moves(at))
    }

    /// How far a row trails the list on the way to the next line, in pixels.
    fn trails(&self, i: usize) -> f32 {
        let Some(focus) = self.focus else { return 0.0 };
        let behind = if self.run.delta >= 0.0 { i.saturating_sub(focus) } else { focus.saturating_sub(i) };
        let ms = self.run.ms as f32;
        let delay = behind.min(STAGGER_STEPS) as f32 * STAGGER * ms;
        if delay <= 0.0 || !self.since.running() {
            return 0.0;
        }
        let gone = |after: f32| LYRIC_EASING.at(((self.since.value() - after) / ms).clamp(0.0, 1.0));
        self.run.delta * (gone(0.0) - gone(delay))
    }

    fn draw(&self, canvas: &Canvas, size: (f32, f32), left: f32, scale: f32) {
        let fade = FADE * scale;
        let deep = fade.ceil().min(size.1 / 2.0);
        // Only the edges need a layer to fade in.
        for (top, bottom, ends) in [(0.0, deep, Some((0.0, fade))), (deep, size.1 - deep, None), (size.1 - deep, size.1, Some((size.1, size.1 - fade)))] {
            let band = Rect::new(0.0, top, size.0, bottom);
            canvas.save();
            canvas.clip_rect(band, None, false);
            if ends.is_some() {
                canvas.save_layer(&SaveLayerRec::default().bounds(&band));
            }
            for (i, y) in &self.shown {
                let trails = self.trails(*i);
                let row = &self.rows[*i];
                // The glow and a lifted word stay within the row; only what trails can be elsewhere.
                if y + trails < bottom && y + trails + row.height() > top {
                    row.draw(canvas, left, *y, trails, scale);
                }
            }
            if let Some((clear, solid)) = ends {
                let colors = [Color4f::new(0.0, 0.0, 0.0, 0.0), Color4f::new(0.0, 0.0, 0.0, 1.0)];
                let mut mask = Paint::default();
                mask.set_shader(shaders::linear_gradient((Point::new(0.0, clear), Point::new(0.0, solid)), &premul_gradient(&colors, None), None)).set_blend_mode(BlendMode::DstIn);
                canvas.draw_rect(band, &mask);
                canvas.restore();
            }
            canvas.restore();
        }
    }
}

impl Widget<Message> for LyricsPanel {
    fn frame(&mut self, stage: &Stage) -> bool {
        self.now = stage.now;
        if (self.scale, self.size) != (stage.theme.scale, stage.size) {
            (self.scale, self.size) = (stage.theme.scale, stage.size);
            self.message = None;
            if let State::Found(list) = &mut self.lyrics {
                list.rows.iter_mut().for_each(Row::forget);
                // The line being sung stays at the top.
                list.placed = false;
                list.focus = None;
                list.scroll = None;
            }
        }
        let at = self.clock.frame(stage.now as f64 / 1e6, self.reading);
        let (padding, touched) = (self.padding(), Touched { pointed: self.over(), chosen: self.chosen, pressed: self.pressed });
        match &mut self.lyrics {
            State::Looking => {
                self.skeleton_since.get_or_insert(stage.now);
                true
            }
            State::None => {
                let quiet = |fonts: &Fonts| fonts.letter(strings::NO_LYRICS_FOR_TRACK, TITLE_MEDIUM, stage.theme.scale, stage.size.0, false, false, false);
                self.message.get_or_insert_with(|| quiet(stage.fonts));
                false
            }
            State::Found(list) => list.frame(stage, at, padding, touched) || (self.reading.playing && list.synced),
        }
    }

    fn draw(&self, canvas: &Canvas) {
        match &self.lyrics {
            State::Looking => self.draw_skeleton(canvas),
            State::None => {
                let Some(message) = &self.message else { return };
                canvas.save();
                canvas.translate((((self.size.0 - message.width) / 2.0).round(), ((self.size.1 - message.height) / 2.0).round()));
                message.draw(canvas, &white(0.6));
                canvas.restore();
            }
            State::Found(list) => list.draw(canvas, self.size, self.px(GUTTER - GLOW_ROOM), self.scale),
        }
    }

    fn hover(&mut self, at: Option<Point>) {
        self.pointer = at;
    }

    fn press(&mut self) {
        self.pressed = self.over();
        let left = self.px(GUTTER - GLOW_ROOM);
        if let (Some(i), Some(point), State::Found(list)) = (self.pressed, self.pointer, &mut self.lyrics)
            && let Some((_, top)) = list.shown.iter().find(|(shown, _)| *shown == i)
        {
            let area = list.rows[i].area().with_offset((left, *top));
            list.rows[i].press(Some(point - Point::new(area.left, area.top)));
        }
    }

    fn release(&mut self) -> Option<Message> {
        let pressed = self.pressed.take()?;
        let State::Found(list) = &self.lyrics else { return None };
        (self.over() == Some(pressed)).then(|| Message::SeekTo(list.rows[pressed].line().time))
    }

    fn parts(&self) -> Vec<Part> {
        let list = match &self.lyrics {
            State::Found(list) => list,
            State::Looking => return Vec::new(),
            State::None => return vec![Part { index: 0, area: Rect::from_size(self.size), name: strings::NO_LYRICS_FOR_TRACK.into(), can_press: false }],
        };
        let left = self.px(GUTTER - GLOW_ROOM);
        let part = |(i, top): &(usize, f32)| {
            let row = &list.rows[*i];
            let area = if list.synced { row.area() } else { Rect::from_wh(self.size.0 - 2.0 * left, row.height()) };
            let name = if row.line().is_gap() { strings::INSTRUMENTAL } else { &row.line().text };
            (!area.is_empty()).then(|| Part { index: *i, area: area.with_offset((left, *top)), name: name.into(), can_press: list.synced })
        };
        list.shown.iter().filter_map(part).collect()
    }

    fn focus(&mut self, part: Option<usize>) {
        self.chosen = part;
        let (height, fade) = (self.size.1, (FADE * self.scale).ceil());
        let Some(part) = self.parts().into_iter().find(|other| Some(other.index) == part) else { return };
        // As much as needed to have all of it between the edges, which fade.
        let below = (part.area.bottom - (height - fade)).max(0.0).min((part.area.top - fade).max(0.0));
        let by = if part.area.top < fade { part.area.top - fade } else { below };
        if by != 0.0 && self.can_scroll(by < 0.0) {
            self.scroll(by);
        }
    }

    fn activate(&mut self, part: usize) -> Option<Message> {
        let State::Found(list) = &mut self.lyrics else { return None };
        list.rows.get_mut(part).filter(|_| list.synced)?.press(None);
        Some(Message::SeekTo(list.rows[part].line().time))
    }

    fn can_scroll(&self, up: bool) -> bool {
        match &self.lyrics {
            State::Found(list) if up => list.first > 0 || list.offset > 0,
            State::Found(list) => !list.at_end(self.size.1, self.padding()),
            _ => false,
        }
    }

    fn scroll(&mut self, by: f32) {
        let (height, padding) = (self.size.1, self.padding());
        if let State::Found(list) = &mut self.lyrics {
            // The reader has the list now, until the next line.
            list.scroll = None;
            list.scroll_known(by, height, padding);
        }
    }
}

impl LyricsPanel {
    fn draw_skeleton(&self, canvas: &Canvas) {
        let left = self.px(GUTTER);
        let column = self.size.0 - 2.0 * left;
        let through = self.skeleton_since.map_or(0, |since| (self.now - since) % SKELETON_PERIOD) as f32 / SKELETON_PERIOD as f32;
        // One band of light crosses the whole page.
        let band = column * 0.45;
        let start = -band + through * (column + band * 2.0);
        let colors = [0.10, 0.26, 0.10].map(|alpha| blossom_ui::color::Rgba::WHITE.with_alpha(alpha).skia().into());
        let mut paint = Paint::default();
        paint.set_shader(shaders::linear_gradient((Point::new(start, 0.0), Point::new(start + band, 0.0)), &premul_gradient(&colors, None), None));
        canvas.save();
        canvas.translate((left, self.px(TOP)));
        let radius = 4.0 * self.scale;
        let mut top = 0.0;
        for rows in SKELETON {
            for share in rows {
                let bar = Rect::from_xywh(0.0, top, (column * share).round(), self.px(SKELETON_BAR));
                canvas.save();
                canvas.clip_rrect(RRect::new_rect_xy(bar, radius, radius), None, true);
                canvas.draw_rect(bar, &paint);
                canvas.restore();
                top += self.px(SKELETON_BAR) + self.px(SKELETON_LEADING);
            }
            top += self.px(SKELETON_GAP) - self.px(SKELETON_LEADING);
        }
        canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use blossom_ui::theme::{DARK, DEFAULT_PALETTE};
    use blossom_ui::tree::Theme;

    use super::*;

    const SIZE: (f32, f32) = (400.0, 600.0);

    fn panel(times: &[i64], at: i64) -> LyricsPanel {
        let lines = times.iter().enumerate().map(|(i, time)| LyricLine::new(*time, format!("line {i}"))).collect();
        LyricsPanel::new(Lyrics::Found(lines), Reading { position: at, taken_at: 0.0, jumps: 0, playing: false })
    }

    /// Shows `frames` frames and says whether the last wanted another.
    fn show(panel: &mut LyricsPanel, from: i64, frames: i64) -> bool {
        let theme = Theme { colors: DARK, palette: DEFAULT_PALETTE, quality: blossom_ui::glass::Quality::Full, reduce_motion: false, scale: 1.0 };
        let fonts = Fonts::new();
        (from..from + frames).map(|frame| panel.frame(&Stage { now: frame * 16_000_000, size: SIZE, theme: &theme, fonts: &fonts })).last().unwrap()
    }

    fn click(panel: &mut LyricsPanel, y: f32) -> Option<Message> {
        panel.hover(Some(Point::new(60.0, y)));
        panel.press();
        panel.release()
    }

    #[test]
    fn a_click_on_a_line_goes_to_its_time() {
        let mut lyrics = panel(&[1_000, 5_000, 9_000], 0);
        show(&mut lyrics, 0, 3);
        assert_eq!(click(&mut lyrics, 60.0), Some(Message::SeekTo(1_000)));
        assert_eq!(click(&mut lyrics, 121.0), Some(Message::SeekTo(5_000)));
        assert_eq!(click(&mut lyrics, 590.0), None, "below the last line");
        let mut plain = panel(&[0, 0, 0], 0);
        show(&mut plain, 0, 3);
        assert_eq!(click(&mut plain, 60.0), None, "it has no times");
    }

    #[test]
    fn lines_can_be_reached_without_the_pointer() {
        let times: Vec<i64> = (0..30).map(|i| i * 1_000 + 1_000).collect();
        let mut lyrics = panel(&times, 0);
        show(&mut lyrics, 0, 3);
        for (i, time) in times.into_iter().enumerate() {
            let part = lyrics.parts().into_iter().find(|part| part.index == i).unwrap_or_else(|| panic!("line {i} is out of reach"));
            assert_eq!((&*part.name, part.can_press), (&*format!("line {i}"), true));
            lyrics.focus(Some(i));
            show(&mut lyrics, 3 + i as i64, 1);
            let part = lyrics.parts().into_iter().find(|part| part.index == i).unwrap();
            assert!(part.area.top >= 0.0 && part.area.bottom <= SIZE.1, "{part:?}");
            assert_eq!(lyrics.activate(i), Some(Message::SeekTo(time)));
        }
        assert!(LyricsPanel::new(Lyrics::None, lyrics.reading).parts().iter().all(|part| !part.can_press));
    }

    #[test]
    fn it_rests_when_nothing_moves() {
        let mut lyrics = panel(&[1_000, 5_000, 9_000], 5_500);
        assert!(!show(&mut lyrics, 0, 150), "a paused song has nothing to draw anew");
        lyrics.reading = Reading { position: 9_500, taken_at: 0.0, jumps: 1, playing: false };
        assert!(show(&mut lyrics, 150, 3), "it moves on to the new line");
        assert!(!show(&mut lyrics, 153, 150));
    }
}
