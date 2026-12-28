// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) at 21356206,
// sharedUi/src/jvmSharedMain/kotlin/com/music/bitchord/ui/player/PlayerLyrics.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust, and rows at rest are drawn from a picture.
//! The rows of the lyrics: a line with its answering vocal, a break counted out in dots, or a heading.

use std::cell::RefCell;

use blossom_lyrics::{LyricAlignment, LyricLine};
use blossom_ui::color::Rgba;
use blossom_ui::glass::still_there;
use blossom_ui::lettering::Lettering;
use blossom_ui::motion::{Animated, Easing, Spec};
use blossom_ui::text::{Fonts, HEADLINE_LARGE, HEADLINE_MEDIUM, LABEL_MEDIUM, Type};
use blossom_ui::tree::Ripple;
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{Canvas, Image, Paint, Point, RRect, Rect, TileMode, image_filters};

use super::voice::{Look, UNSUNG, Voice, white};
use super::{GLOW_ROOM, LYRIC_EASING, SETTLE_MS, px};

const LINE: Type = Type { weight: 800, size: 34.0, line: 41.0, ..HEADLINE_LARGE };
const UNSYNCED: Type = Type { weight: 800, size: 30.0, line: 38.0, ..HEADLINE_MEDIUM };
/// The answering vocal, smaller than the lead and a shade behind it.
const BACKING_SIZE: f32 = 23.0;
const BACKING_LINE: f32 = 29.0;
const BACKING_ALPHA: f32 = 0.72;
/// It opens this long before its first word.
const BACKING_LEAD: i64 = 250;
const BACKING_OPEN: Spec = Spec::Tween { ms: 400, easing: LYRIC_EASING };
const BACKING_CLOSE_MS: u32 = 450;
const BACKING_RISE: f32 = 6.0;
const BACKING_REST_SCALE: f32 = 0.94;
const BACKING_FADE_LEAD: f32 = 1.6;
const HEADING: Type = Type { weight: 700, size: 11.5, tracking: 1.3 / 11.5, ..LABEL_MEDIUM };

/// How bright and how blurred a line is by its distance from the one being sung.
const FALLOFF_ALPHA: [f32; 6] = [1.0, 0.74, 0.6, 0.48, 0.4, 0.34];
const FALLOFF_BLUR: [f32; 5] = [0.0, 1.0, 1.0, 1.7, 2.4];
const UNSYNCED_ALPHA: f32 = 0.95;
const INACTIVE_SCALE: f32 = 0.98;
const PRESSED_SCALE: f32 = 0.96;
const GLOW: f32 = 0.62;
/// The lane kept clear on the far side of a duet's line, in dp.
const DUET_LANE: f32 = 44.0;
const ROW_RADIUS: f32 = 10.0;

const GAP_HEIGHT: f32 = 56.0;
const GAP_DOTS: usize = 3;
const GAP_DOT: f32 = 13.0;
const GAP_BETWEEN: f32 = 5.0;
const GAP_REST: f32 = 0.25;
const GAP_REST_SCALE: f32 = 0.76;
/// An empty line of lyrics without times, in dp.
const BLANK: f32 = 14.0;

const SETTLE: Spec = Spec::Tween { ms: SETTLE_MS, easing: LYRIC_EASING };
/// Compose's `spring()`.
const DEFAULT_SPRING: Spec = Spec::Spring { damping: 1.0, stiffness: 1_500.0 };

/// What a row has to know to look as it should.
pub struct Moment {
    pub at: i64,
    /// The line being sung, and the one the panel is on or heading for.
    pub singing: Option<usize>,
    pub focus: Option<usize>,
    /// This row is being sung.
    pub active: bool,
    pub pointed: bool,
    /// It has the keyboard.
    pub chosen: bool,
    pub pressed: bool,
    pub now: i64,
    /// Of its ripple.
    pub ink: Rgba,
    pub blurs: bool,
    pub glows: bool,
    /// Reduce motion.
    pub still: bool,
    pub run_ms: u32,
}

enum Kind {
    Sung,
    /// A break, until the next line.
    Gap { until: i64 },
    Heading,
    Blank,
}

pub struct Row {
    kind: Kind,
    synced: bool,
    duet: bool,
    /// The first of the song.
    first: bool,
    lead: Voice,
    backing: Option<Voice>,
    laid: Option<Laid>,
}

/// A row in view.
struct Laid {
    scale: f32,
    width: f32,
    /// Where the row's own box begins across the list, and how wide it is.
    left: f32,
    inner: f32,
    lead: Option<Text>,
    backing: Option<Text>,
    at: i64,
    active: bool,
    values: Values,
    ripple: Option<Ripple>,
    ink: Rgba,
    picture: RefCell<Option<(Rest, Image)>>,
}

struct Text {
    letters: Lettering,
    /// The left edge of its box.
    left: f32,
    /// Laid out with the places of its letters.
    placed: bool,
}

struct Values {
    blur: Animated<f32>,
    alpha: Animated<f32>,
    size: Animated<f32>,
    glow: Animated<f32>,
    /// How bright the words are that aren't sung yet.
    tail: Animated<f32>,
    /// How far the answering vocal or the break is open.
    open: Animated<f32>,
}

/// All that a picture of a row at rest depends on.
#[derive(Clone, Copy, PartialEq)]
struct Rest {
    values: [f32; 6],
    /// Whether the lead and the answering vocal have been sung.
    sung: [bool; 2],
}

impl Values {
    fn all(&mut self) -> [&mut Animated<f32>; 6] {
        [&mut self.blur, &mut self.alpha, &mut self.size, &mut self.glow, &mut self.tail, &mut self.open]
    }

    fn running(&self) -> bool {
        [&self.blur, &self.alpha, &self.size, &self.glow, &self.tail, &self.open].iter().any(|value| value.running())
    }

    fn now(&self) -> [f32; 6] {
        [&self.blur, &self.alpha, &self.size, &self.glow, &self.tail, &self.open].map(|value| value.value())
    }
}

impl Laid {
    fn draw_ripple(&self, canvas: &Canvas, bounds: Rect) {
        if let Some(ripple) = &self.ripple {
            ripple.draw(canvas, bounds, self.ink, self.scale);
        }
    }
}

impl Row {
    pub fn new(mut line: LyricLine, until: i64, synced: bool, duet: bool, first: bool) -> Self {
        let kind = match (synced, line.is_gap()) {
            (true, true) => Kind::Gap { until: if until == i64::MAX { line.end() } else { until } },
            (false, true) => Kind::Blank,
            (false, false) if blossom_lyrics::is_section_header(&line.text) => Kind::Heading,
            _ => Kind::Sung,
        };
        if let Kind::Heading = kind {
            line.text = line.text.trim_start_matches('[').trim_end_matches(']').trim().to_uppercase();
        }
        let backing = line.background.as_ref().map(|backing| Voice::new(backing.without_brackets()));
        Self { kind, synced, duet, first, lead: Voice::new(line), backing, laid: None }
    }

    pub fn line(&self) -> &LyricLine {
        &self.lead.line
    }

    pub fn forget(&mut self) {
        self.laid = None;
    }

    /// A press began on it, at this point of its area.
    pub fn press(&mut self, from: Option<Point>) {
        if let Some(laid) = &mut self.laid {
            laid.ripple.get_or_insert_default().press(from);
        }
    }

    pub fn scale(&self) -> f32 {
        self.laid.as_ref().map_or(1.0, |laid| laid.scale)
    }

    fn at_end(&self) -> bool {
        self.duet && self.line().alignment == LyricAlignment::End
    }

    /// Moves its animations on. True while they run.
    pub fn step(&mut self, now: i64) -> bool {
        let Some(laid) = &mut self.laid else { return false };
        for value in laid.values.all() {
            value.frame(now);
        }
        laid.values.running()
    }

    /// Whether anything in it moves with the song at `at`.
    pub fn moves(&self, at: i64) -> bool {
        self.laid.as_ref().is_some_and(|laid| laid.values.running() || laid.ripple.as_ref().is_some_and(Ripple::running))
            || match self.kind {
                Kind::Gap { until } => (self.line().time..until).contains(&at),
                _ => self.lead.moves(at) || self.backing.as_ref().is_some_and(|backing| backing.moves(at)),
            }
    }

    /// Lays the row out if it wasn't, and points its animations at what they should be.
    pub fn aim(&mut self, index: usize, moment: &Moment, width: f32, scale: f32, fonts: &Fonts) {
        let line = &self.lead.line;
        let offset = moment.singing.map_or(0, |singing| index as i64 - singing as i64);
        let distance = offset.unsigned_abs() as usize;
        let falls = self.synced && !moment.active;
        let blur = if falls && moment.blurs { FALLOFF_BLUR[distance.min(FALLOFF_BLUR.len() - 1)] } else { 0.0 };
        let alpha = match (self.synced, moment.active) {
            (false, _) => UNSYNCED_ALPHA,
            (true, true) => 1.0,
            (true, false) => FALLOFF_ALPHA[distance.min(FALLOFF_ALPHA.len() - 1)],
        };
        let size = if moment.pressed {
            PRESSED_SCALE
        } else if moment.active {
            1.0
        } else {
            INACTIVE_SCALE
        };
        let end = self.at_end();
        let lit = offset < 0 || (!line.is_word_synced() && (!self.synced || moment.active));
        let tail = if lit { 1.0 } else { UNSUNG };
        let opens = match (&self.kind, &self.backing) {
            (Kind::Gap { .. }, _) => moment.active,
            (_, Some(backing)) if !self.synced => !backing.line.text.is_empty(),
            (_, Some(backing)) if backing.line.is_word_synced() => (backing.line.time - BACKING_LEAD..backing.line.end()).contains(&moment.at),
            (_, Some(_)) => moment.active || moment.focus == Some(index),
            _ => false,
        };
        let open = if opens { 1.0 } else { 0.0 };
        let glow = if moment.active && moment.glows { GLOW } else { 0.0 };

        if self.laid.as_ref().is_none_or(|laid| (laid.width, laid.scale) != (width, scale)) {
            let values = Values {
                blur: Animated::new(blur),
                alpha: Animated::new(alpha),
                size: Animated::new(size),
                glow: Animated::new(glow),
                tail: Animated::new(tail),
                open: Animated::new(open),
            };
            self.laid = Some(self.lay_out(values, width, scale, fonts));
        }
        let (lead_type, kind_is_gap) = (self.lead_type(), matches!(self.kind, Kind::Gap { .. }));
        let Some(laid) = &mut self.laid else { return };
        let values = &mut laid.values;
        values.blur.animate_to(blur, SETTLE);
        values.alpha.animate_to(alpha, SETTLE);
        values.size.animate_to(size, Spec::Tween { ms: if moment.pressed { 120 } else { SETTLE_MS }, easing: LYRIC_EASING });
        values.glow.animate_to(glow, Spec::Tween { ms: 420, easing: Easing::FAST_OUT_SLOW_IN });
        values.tail.animate_to(tail, DEFAULT_SPRING);
        let motion = match (kind_is_gap, opens) {
            (true, _) => Spec::Tween { ms: if opens { 400 } else { 350 }, easing: LYRIC_EASING },
            (false, _) if moment.still => Spec::Snap,
            (false, true) => BACKING_OPEN,
            // A row the panel is leaving closes only once the panel has arrived: it may be what the list hangs from.
            (false, false) => Spec::Late { wait: if moment.focus.is_some_and(|focus| index < focus) { moment.run_ms } else { 0 }, ms: BACKING_CLOSE_MS, easing: Easing::FAST_OUT_SLOW_IN },
        };
        values.open.animate_to(open, motion);
        (laid.at, laid.active) = (moment.at, moment.active);
        if moment.pointed || moment.chosen || laid.ripple.is_some() {
            laid.ripple.get_or_insert_default().frame(moment.now, moment.pointed, moment.chosen, moment.pressed);
            laid.ink = moment.ink;
        }

        // The places of the letters are only needed once the words move.
        if self.lead.moves(moment.at)
            && let Some(text) = laid.lead.as_mut().filter(|text| !text.placed)
        {
            *text = Text::new(&self.lead, lead_type, laid.inner - 2.0 * px(GLOW_ROOM, scale), end, self.duet, scale, fonts, true);
        }
        if let Some(backing) = self.backing.as_ref().filter(|backing| backing.moves(moment.at))
            && let Some(text) = laid.backing.as_mut().filter(|text| !text.placed)
        {
            *text = Text::new(backing, backing_type(lead_type), laid.inner - 2.0 * px(GLOW_ROOM, scale), end, self.duet, scale, fonts, true);
        }
    }

    fn lay_out(&self, values: Values, width: f32, scale: f32, fonts: &Fonts) -> Laid {
        let lane = if self.duet { px(DUET_LANE, scale) } else { 0.0 };
        let end = self.at_end();
        let inner = width - lane;
        let most = inner - 2.0 * px(GLOW_ROOM, scale);
        let lead = match self.kind {
            Kind::Sung => Some(Text::new(&self.lead, self.lead_type(), most, end, self.duet, scale, fonts, false)),
            Kind::Heading => Some(Text::new(&self.lead, HEADING, most - 2.0 * px(11.0, scale), false, false, scale, fonts, false)),
            Kind::Gap { .. } | Kind::Blank => None,
        };
        let backing = self.backing.as_ref().map(|backing| Text::new(backing, backing_type(self.lead_type()), most, end, self.duet, scale, fonts, false));
        let left = if end { lane } else { 0.0 };
        Laid { scale, width, left, inner, lead, backing, at: 0, active: false, values, ripple: None, ink: Rgba::WHITE, picture: RefCell::new(None) }
    }

    /// In whole pixels.
    pub fn height(&self) -> f32 {
        let Some(laid) = &self.laid else { return 0.0 };
        let px = |dp| px(dp, laid.scale);
        match self.kind {
            Kind::Sung => self.lead_height(laid) + self.backing_height(laid).0,
            Kind::Gap { .. } => px(GAP_HEIGHT * laid.values.open.value()),
            Kind::Heading => px(self.heading_top()) + px(8.0) + 2.0 * px(4.0) + laid.lead.as_ref().map_or(0.0, |text| text.letters.height),
            Kind::Blank => px(BLANK),
        }
    }

    fn heading_top(&self) -> f32 {
        if self.first { 6.0 } else { 24.0 }
    }

    fn lead_type(&self) -> Type {
        if self.synced { LINE } else { UNSYNCED }
    }

    fn lead_height(&self, laid: &Laid) -> f32 {
        laid.lead.as_ref().map_or(0.0, |text| text.letters.height + 2.0 * px(GLOW_ROOM, laid.scale))
    }

    /// The height the answering vocal takes now, and the one it has.
    fn backing_height(&self, laid: &Laid) -> (f32, f32) {
        let whole = laid.backing.as_ref().map_or(0.0, |text| text.letters.height + px(GLOW_ROOM, laid.scale));
        ((whole * laid.values.open.value()).round(), whole)
    }

    /// What of it can be clicked, from the row's corner.
    pub fn area(&self) -> Rect {
        let Some(laid) = &self.laid else { return Rect::default() };
        match self.kind {
            Kind::Sung => Rect::from_xywh(laid.left, 0.0, laid.inner, self.height()),
            Kind::Gap { .. } => gap_box(laid.scale, self.height()),
            Kind::Heading | Kind::Blank => Rect::default(),
        }
    }

    /// Draws it with its corner at `left` and `top`, `trails` pixels below its place.
    pub fn draw(&self, canvas: &Canvas, left: f32, top: f32, trails: f32, scale: f32) {
        let Some(laid) = &self.laid else { return };
        canvas.save();
        canvas.translate((left + laid.left, top));
        match self.kind {
            Kind::Blank => {}
            Kind::Heading => self.draw_heading(canvas, laid),
            Kind::Gap { until } => self.draw_gap(canvas, laid, until),
            Kind::Sung if trails != 0.0 || self.moves(laid.at) || laid.ripple.as_ref().is_some_and(Ripple::shows) => {
                canvas.translate((0.0, trails));
                self.draw_sung(canvas, laid, scale);
            }
            Kind::Sung => {
                let sung = [Some(&self.lead), self.backing.as_ref()].map(|voice| voice.is_some_and(|voice| laid.at >= voice.line.end()));
                let look = Rest { values: laid.values.now(), sung };
                let mut picture = laid.picture.borrow_mut();
                if !picture.as_ref().is_some_and(|(of, image)| *of == look && still_there(image, canvas)) {
                    *picture = self.take_picture(canvas, laid, scale).map(|image| (look, image));
                }
                match &*picture {
                    Some((_, image)) => _ = canvas.draw_image(image, (0.0, 0.0), None),
                    None => self.draw_sung(canvas, laid, scale),
                }
            }
        }
        canvas.restore();
    }

    /// The row as it is drawn at rest, so that the next frames only have to copy it.
    fn take_picture(&self, canvas: &Canvas, laid: &Laid, scale: f32) -> Option<Image> {
        let info = canvas.image_info().with_dimensions((laid.inner as i32, self.height() as i32));
        if info.is_empty() {
            return None;
        }
        let mut surface = canvas.new_surface(&info.with_alpha_type(skia_safe::AlphaType::Premul), None)?;
        surface.canvas().clear(skia_safe::Color::TRANSPARENT);
        self.draw_sung(surface.canvas(), laid, scale);
        Some(surface.image_snapshot())
    }

    fn draw_sung(&self, canvas: &Canvas, laid: &Laid, scale: f32) {
        let [blur, alpha, size, glow, tail, open] = laid.values.now();
        let bounds = Rect::from_wh(laid.inner, self.height());
        let end = self.at_end();
        canvas.save();
        let pivot = Point::new(if end { laid.inner } else { 0.0 }, bounds.bottom / 2.0);
        canvas.translate(pivot);
        canvas.scale((size, size));
        canvas.translate(-pivot);
        with_alpha(canvas, bounds, alpha, || {
            with_blur(canvas, bounds, blur * scale, || {
                let radius = ROW_RADIUS * scale;
                canvas.save();
                canvas.clip_rrect(RRect::new_rect_xy(bounds, radius, radius), None, true);
                let room = px(GLOW_ROOM, scale);
                if let Some(text) = &laid.lead {
                    canvas.save();
                    canvas.translate((text.left, 0.0));
                    let look = Look { at: laid.at, dim: tail, glow, feather: laid.active, rise: true, room, scale };
                    text.draw(canvas, &self.lead, &look);
                    canvas.restore();
                }
                if let (Some(text), Some(backing), true) = (&laid.backing, &self.backing, open > 0.0) {
                    canvas.save();
                    canvas.translate((0.0, self.lead_height(laid) + BACKING_RISE * scale * (1.0 - open)));
                    let grown = BACKING_REST_SCALE + (1.0 - BACKING_REST_SCALE) * open;
                    canvas.translate((pivot.x, 0.0));
                    canvas.scale((grown, grown));
                    canvas.translate((-pivot.x, 0.0));
                    let whole = Rect::from_wh(laid.inner, self.backing_height(laid).1);
                    with_alpha(canvas, whole, (open * BACKING_FADE_LEAD).min(1.0) * BACKING_ALPHA, || {
                        canvas.save();
                        canvas.translate((room + text.left, 0.0));
                        let look = Look { at: laid.at, dim: tail, glow: 0.0, feather: laid.active, rise: false, room: 0.0, scale };
                        text.draw(canvas, backing, &look);
                        canvas.restore();
                    });
                    canvas.restore();
                }
                laid.draw_ripple(canvas, bounds);
                canvas.restore();
            });
        });
        canvas.restore();
    }

    fn draw_gap(&self, canvas: &Canvas, laid: &Laid, until: i64) {
        let [blur, alpha, .., open] = laid.values.now();
        let height = self.height();
        if height <= 0.0 {
            return;
        }
        let scale = laid.scale;
        canvas.clip_rect(Rect::from_wh(laid.width, height), None, true);
        let bounds = gap_box(scale, height);
        canvas.translate((bounds.left, bounds.top));
        let bounds = Rect::from_wh(bounds.width(), bounds.height());
        with_blur(canvas, bounds, blur * scale, || {
            canvas.save();
            let radius = ROW_RADIUS * scale;
            canvas.clip_rrect(RRect::new_rect_xy(bounds, radius, radius), None, true);
            canvas.save();
            let room = px(GLOW_ROOM, scale);
            // While the row opens there isn't room for all of a dot, and what sticks out is cut off.
            let dot = px(GAP_DOT, scale).min(bounds.height() - 2.0 * room).max(0.0);
            let grown = GAP_REST_SCALE + (1.0 - GAP_REST_SCALE) * open;
            canvas.translate((room, room + dot / 2.0));
            canvas.scale((grown, grown));
            let dots = Rect::from_xywh(0.0, -dot / 2.0, bounds.width() - 2.0 * room, dot);
            with_alpha(canvas, dots, alpha * open, || {
                let through = ((laid.at - self.line().time) as f32 / (until - self.line().time).max(1) as f32).clamp(0.0, 1.0);
                let radius = GAP_DOT * scale / 2.0;
                for i in 0..GAP_DOTS {
                    let lit = (through * GAP_DOTS as f32 - i as f32).clamp(0.0, 1.0);
                    let center = Point::new(radius + i as f32 * (GAP_DOT + GAP_BETWEEN) * scale, 0.0);
                    canvas.draw_circle(center, radius, &white(GAP_REST + (1.0 - GAP_REST) * lit));
                }
            });
            canvas.restore();
            laid.draw_ripple(canvas, bounds);
            canvas.restore();
        });
    }

    fn draw_heading(&self, canvas: &Canvas, laid: &Laid) {
        let Some(text) = &laid.lead else { return };
        let px = |dp| px(dp, laid.scale);
        canvas.translate((px(GLOW_ROOM), px(self.heading_top())));
        let chip = Rect::from_wh(text.letters.width + 2.0 * px(11.0), text.letters.height + 2.0 * px(4.0));
        let radius = 6.0 * laid.scale;
        canvas.clip_rrect(RRect::new_rect_xy(chip, radius, radius), None, true);
        canvas.draw_rect(chip, &white(0.14));
        canvas.translate((px(11.0), px(4.0)));
        text.letters.draw(canvas, &white(0.9));
    }
}

fn backing_type(lead: Type) -> Type {
    Type { size: BACKING_SIZE, line: BACKING_LINE, ..lead }
}

/// The dots of a break with the room around them, in the middle of the height the row has now.
fn gap_box(scale: f32, height: f32) -> Rect {
    let room = px(GLOW_ROOM, scale);
    let width = px(GAP_DOT * 3.0 + GAP_BETWEEN * 2.0, scale) + 2.0 * room;
    // Squeezed while the row is lower than its content.
    let tall = (px(GAP_DOT, scale) + 2.0 * room).min(height);
    Rect::from_xywh(0.0, ((height - tall) / 2.0).round(), width, tall)
}

fn with_alpha(canvas: &Canvas, bounds: Rect, alpha: f32, draw: impl FnOnce()) {
    if alpha < 1.0 {
        let mut paint = Paint::default();
        paint.set_alpha_f(alpha);
        canvas.save();
        canvas.clip_rect(bounds, None, true);
        canvas.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(&paint));
        draw();
        canvas.restore();
        canvas.restore();
    } else {
        draw();
    }
}

/// `Modifier.blur(radius, Unbounded)`: nothing at 0.
fn with_blur(canvas: &Canvas, bounds: Rect, radius: f32, draw: impl FnOnce()) {
    if radius > 0.0 {
        let sigma = 0.57735 * radius + 0.5;
        let mut paint = Paint::default();
        paint.set_image_filter(image_filters::blur((sigma, sigma), TileMode::Decal, None, None));
        canvas.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(&paint));
        draw();
        canvas.restore();
    } else {
        draw();
    }
}

impl Text {
    #[allow(clippy::too_many_arguments)]
    fn new(voice: &Voice, kind: Type, most: f32, end: bool, duet: bool, scale: f32, fonts: &Fonts, placed: bool) -> Self {
        let text = &voice.line.text;
        let rtl = is_rtl(text);
        let right = if duet { end } else { rtl };
        let letters = fonts.letter(text, kind, scale, most, right, rtl, placed);
        Self { left: if right { most - letters.width } else { 0.0 }, letters, placed }
    }

    fn draw(&self, canvas: &Canvas, voice: &Voice, look: &Look) {
        if voice.line.is_word_synced() {
            voice.draw(canvas, &self.letters, look);
        } else {
            canvas.save();
            canvas.translate((look.room, look.room));
            self.letters.draw(canvas, &white(look.dim));
            canvas.restore();
        }
    }
}

/// Whether most letters are Hebrew, Arabic, Syriac, Thaana or N'Ko.
fn is_rtl(text: &str) -> bool {
    let (mut rtl, mut ltr) = (0, 0);
    for c in text.chars() {
        match c {
            '\u{FB1D}'..='\u{FB4F}' => return true,
            '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}' => rtl += 1,
            c if c.is_alphabetic() => ltr += 1,
            _ => {}
        }
    }
    rtl > ltr
}
