// SPDX-License-Identifier: GPL-3.0-only
// Ported from BitChord (https://github.com/kushagrasinghx/BitChord) at 21356206,
// sharedUi/src/jvmSharedMain/kotlin/com/music/bitchord/ui/player/PlayerLyrics.kt (GPL-3.0).
// Modified for blossom, 2026: in Rust.
//! One line being sung: the sung part lit, the rest dimmed, the words lifting as they are sung, and a held word growing
//! and glowing letter by letter.

use std::ops::Range;

use blossom_lyrics::{GrowingWord, LyricLine};
use blossom_ui::background::premul_gradient;
use blossom_ui::color::Rgba;
use blossom_ui::lettering::Lettering;
use skia_safe::canvas::SaveLayerRec;
use skia_safe::gradient::shaders;
use skia_safe::{Canvas, Color4f, FilterMode, Matrix, MipmapMode, Paint, Point, Rect, SamplingOptions, Shader, TileMode, image_filters};

/// How bright the words are that are still to be sung.
pub const UNSUNG: f32 = 0.45;
/// How far the glow spreads, in dp.
const GLOW_RADIUS: f32 = 6.0;
/// How far ahead of the singing the light fades in, in dp.
const FEATHER: f32 = 30.0;
/// How far the word being sung lifts off the line, in dp.
const RISE: f32 = 2.0;
/// How many times that a growing letter gets above the line.
const GROW_HEADROOM: f32 = 3.0;

/// A line with what its animation needs, worked out once.
pub struct Voice {
    pub line: LyricLine,
    words: Vec<Range<usize>>,
    pieces: Vec<Range<usize>>,
    growing: Vec<GrowingWord>,
    from: i64,
    until: i64,
}

/// How a line is drawn at one moment. Lengths are pixels.
pub struct Look {
    pub at: i64,
    /// The words still to be sung.
    pub dim: f32,
    pub glow: f32,
    /// The highlight fades out ahead of the singing rather than ending on a cut.
    pub feather: bool,
    /// Words lift; only the lead's do.
    pub rise: bool,
    /// Kept free around the words for the glow.
    pub room: f32,
    /// Pixels per dp.
    pub scale: f32,
}

pub fn white(alpha: f32) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(Rgba::WHITE.with_alpha(alpha).skia());
    paint
}

impl Voice {
    pub fn new(line: LyricLine) -> Self {
        let words = line.word_spans();
        let growing = line.growing_words();
        let (from, until) = (line.animates_from(), line.animates_until(&growing));
        Self { pieces: line.sweep_spans(&words), words, growing, from, until, line }
    }

    /// Whether something in it moves at `at`. Outside of that it looks the same at any time before, and at any after.
    pub fn moves(&self, at: i64) -> bool {
        self.line.is_word_synced() && (self.from..=self.until).contains(&at)
    }

    /// Draws it with the corner of its box, the room included, at the origin.
    pub fn draw(&self, canvas: &Canvas, letters: &Lettering, look: &Look) {
        let look = &Look { at: look.at.clamp(self.from - 1, self.until + 1), ..*look };
        let dim = white(look.dim);
        self.risen(canvas, letters, look, &|canvas| {
            canvas.translate((look.room, look.room));
            letters.draw(canvas, &dim);
        });
        if look.glow > 0.01 && self.is_growing(look.at) {
            self.glow(canvas, letters, look);
        }
        if look.at >= self.line.end() {
            let lit = white(1.0);
            self.risen(canvas, letters, look, &|canvas| {
                canvas.translate((look.room, look.room));
                letters.draw(canvas, &lit);
            });
        } else if look.at > self.line.time {
            let light = self.light(letters, look);
            self.risen(canvas, letters, look, &|canvas| {
                canvas.translate((look.room, look.room));
                for (band, fade) in &light {
                    canvas.save();
                    canvas.clip_rect(band, None, true);
                    if let Some(fade) = fade {
                        canvas.clip_shader(fade.clone(), None);
                    }
                    letters.draw(canvas, &white(1.0));
                    canvas.restore();
                }
            });
        }
    }

    fn is_growing(&self, at: i64) -> bool {
        self.growing.iter().any(|word| word.is_growing(at))
    }

    /// The part of each row that has been sung, and how it fades out. The fade isn't the paint's: Skia draws letters
    /// that a gradient colours thinner than white ones.
    fn light(&self, letters: &Lettering, look: &Look) -> Vec<(Rect, Option<Shader>)> {
        let revealed = self.line.revealed_chars(&self.words, look.at);
        let length = letters.len();
        let mut bands = Vec::new();
        if revealed <= 0.0 {
            return bands;
        }
        if revealed >= length as f32 {
            // Nothing is cut: the letters reach beyond their rows.
            let far = 4.0 * letters.em;
            bands.push((Rect::from_wh(letters.width, letters.height).with_outset((far, far)), None));
            return bands;
        }
        for (i, row) in letters.lines.iter().enumerate() {
            if revealed <= row.start as f32 {
                break;
            }
            let cut = revealed < row.end as f32;
            let edge = match (cut, letters.rtl) {
                (true, _) => across(letters, revealed, i, &self.pieces).clamp(row.left, row.right.max(row.left)),
                (false, true) => row.left,
                (false, false) => row.right,
            };
            // The fade runs ahead of the edge, and opens over the beginning of the row.
            let done = if letters.rtl { row.right - edge } else { edge - row.left };
            let feather = if look.feather && cut { (FEATHER * look.scale).min(done) } else { 0.0 };
            let (left, right) = if letters.rtl { ((edge - feather).max(row.left), row.right) } else { (row.left, (edge + feather).min(row.right)) };
            if left >= right {
                continue;
            }
            let fade = (feather >= 0.5).then(|| {
                let ends = (Point::new(edge, 0.0), Point::new(if letters.rtl { edge - feather } else { edge + feather }, 0.0));
                let colors = [Color4f::new(1.0, 1.0, 1.0, 1.0), Color4f::new(0.0, 0.0, 0.0, 0.0)];
                shaders::linear_gradient(ends, &premul_gradient(&colors, None), None)
            });
            bands.push((Rect::new(left, row.top, right, row.bottom), fade.flatten()));
        }
        bands
    }

    /// Draws the line with the word being sung lifted off it and the ones before settling: cut between the words, each
    /// piece drawn at its own height, and all that lies still in as few pieces as possible.
    fn risen(&self, canvas: &Canvas, letters: &Lettering, look: &Look, draw: &dyn Fn(&Canvas)) {
        let whole = |canvas: &Canvas| {
            canvas.save();
            draw(canvas);
            canvas.restore();
        };
        if !look.rise || !self.line.is_lifted(&self.growing, look.at) {
            return whole(canvas);
        }
        let peak = RISE * look.scale;
        for (i, row) in letters.lines.iter().enumerate() {
            let (top, bottom) = (row.top + look.room, row.bottom + look.room);
            let mut at = row.start;
            let mut edge = row.left + look.room;
            for (index, (word, span)) in self.line.words.iter().zip(&self.words).enumerate() {
                let (start, end) = (span.start.max(row.start), span.end.min(row.visible_end));
                let held = self.growing.iter().find(|held| held.index == index && held.is_growing(look.at));
                let lift = word.lift(look.at);
                if start >= end || (held.is_none() && lift <= 0.01) {
                    continue;
                }
                let (from, to) = (letters.across(start, i) + look.room, letters.across(end, i) + look.room);
                if to <= from {
                    continue;
                }
                if start > at {
                    shifted(canvas, Rect::new(edge, top, from, bottom), 0.0, &whole);
                }
                if let Some(held) = held {
                    let fall = word.fall(look.at);
                    for letter in start..end {
                        self.grown(letters, held, letter, i, fall, look, |clip, dx, dy, scale, middle| {
                            shifted(canvas, clip, dy, &|canvas| {
                                canvas.save();
                                canvas.translate((dx, 0.0));
                                scale_about(canvas, scale, middle);
                                draw(canvas);
                                canvas.restore();
                            });
                        });
                    }
                } else {
                    shifted(canvas, Rect::new(from, top - peak, to, bottom), -lift * peak, &whole);
                }
                (at, edge) = (end, to);
            }
            if at < row.visible_end {
                shifted(canvas, Rect::new(edge, top, row.right + look.room, bottom), 0.0, &whole);
            }
        }
    }

    /// Where a letter of a held word has got to: what to clip it to, how far it has moved, its size and its middle.
    #[allow(clippy::too_many_arguments)]
    fn grown(&self, letters: &Lettering, held: &GrowingWord, letter: usize, row: usize, fall: f32, look: &Look, seen: impl FnOnce(Rect, f32, f32, f32, Point)) {
        let growth = held.sample(letter - self.words[held.index].start, look.at);
        let (from, to) = (letters.across(letter, row) + look.room, letters.across(letter + 1, row) + look.room);
        if to <= from {
            return;
        }
        let peak = RISE * look.scale;
        let (top, bottom) = (letters.lines[row].top + look.room, letters.lines[row].bottom + look.room);
        let (dx, dy) = (growth.shift * letters.em, -growth.rise * peak * fall);
        let overhang = (to - from) * (growth.scale - 1.0) / 2.0;
        let clip = Rect::new(from - overhang + dx, top - peak * GROW_HEADROOM, to + overhang + dx, bottom);
        seen(clip, dx, dy, growth.scale, Point::new((from + to) / 2.0, (top + bottom) / 2.0));
    }

    /// The light a held word gives off, letter by letter.
    fn glow(&self, canvas: &Canvas, letters: &Lettering, look: &Look) {
        let bounds = Rect::from_wh(letters.width + 2.0 * look.room, letters.height + 2.0 * look.room);
        let sigma = 0.57735 * GLOW_RADIUS * look.scale + 0.5;
        let mut paint = Paint::default();
        paint.set_alpha_f(look.glow).set_image_filter(image_filters::blur((sigma, sigma), TileMode::Decal, None, None));
        canvas.save();
        canvas.clip_rect(bounds, None, true);
        canvas.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(&paint));
        canvas.translate((look.room, look.room));
        canvas.clip_rect(Rect::from_wh(letters.width, letters.height), None, true);
        let length = letters.len();
        for held in self.growing.iter().filter(|held| held.is_growing(look.at)) {
            let span = &self.words[held.index];
            let fall = self.line.words[held.index].fall(look.at);
            for letter in span.start..span.end.min(length) {
                let bloom = held.sample(letter - span.start, look.at).bloom;
                if bloom <= 0.01 {
                    continue;
                }
                self.grown(letters, held, letter, letters.line_of(letter), fall, look, |clip, dx, dy, scale, middle| {
                    canvas.save();
                    canvas.clip_rect(clip, None, true);
                    canvas.translate((dx, dy));
                    scale_about(canvas, scale, middle);
                    letters.draw(canvas, &white(bloom));
                    canvas.restore();
                });
            }
        }
        canvas.restore();
        canvas.restore();
    }
}

/// Where a fractional letter is across a row. Inside a timed piece that lies whole on the row it is a share of the
/// piece's width, so that the edge doesn't cross a "w" in the time of an "i".
fn across(letters: &Lettering, at: f32, row: usize, pieces: &[Range<usize>]) -> f32 {
    let line = &letters.lines[row];
    if let Some(piece) = pieces.iter().find(|p| at >= p.start as f32 && at < p.end as f32).filter(|p| p.start >= line.start && p.end <= line.visible_end) {
        let (from, to) = (letters.across(piece.start, row), letters.across(piece.end, row));
        return from + (to - from) * (at - piece.start as f32) / piece.len() as f32;
    }
    let index = (at as usize).clamp(line.start, line.end);
    let here = letters.across(index, row);
    // On the last letter of a wrapped row the next one is on the row below.
    let next = letters.across(index + 1, row);
    here + (next - here) * (at - index as f32)
}

fn scale_about(canvas: &Canvas, scale: f32, middle: Point) {
    canvas.translate(middle);
    canvas.scale((scale, scale));
    canvas.translate(-middle);
}

/// Draws clipped to a rectangle and moved down by `dy`. Skia puts letters on whole pixels down the line, so the part of
/// a pixel goes through a filtered layer: without it a lifted word would jump.
fn shifted(canvas: &Canvas, clip: Rect, dy: f32, draw: &dyn Fn(&Canvas)) {
    if clip.right <= clip.left {
        return;
    }
    let whole = dy.floor();
    let fraction = dy - whole;
    canvas.save();
    if !(0.02..=0.98).contains(&fraction) {
        canvas.clip_rect(clip, None, true);
        canvas.translate((0.0, dy.round_ties_even()));
        draw(canvas);
        canvas.restore();
        return;
    }
    let smooth = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
    let mut paint = Paint::default();
    paint.set_image_filter(image_filters::matrix_transform(&Matrix::translate((0.0, fraction)), smooth, None));
    // Room for the pixel the fraction reaches into below the clip.
    let bounds = Rect::new(clip.left, clip.top - 1.0, clip.right, clip.bottom + 1.0);
    canvas.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(&paint));
    canvas.clip_rect(clip.with_offset((0.0, -fraction)), None, true);
    canvas.translate((0.0, whole));
    draw(canvas);
    canvas.restore();
    canvas.restore();
}
