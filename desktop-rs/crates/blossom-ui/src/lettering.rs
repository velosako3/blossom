// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text that is laid out once and then drawn in any colour, with the place of every letter: what Compose's
//! `TextLayoutResult` tells about it.

use std::ops::Range;

use skia_safe::textlayout::{Paragraph, RectHeightStyle, RectWidthStyle, TextAlign, TextDirection};
use skia_safe::{Canvas, Paint, Point, TextBlob, TextBlobBuilder};

use crate::text::{Fonts, Type};

pub struct Lettering {
    glyphs: Vec<(TextBlob, Point)>,
    pub lines: Vec<Line>,
    /// Where a cursor before each letter, and one after the last, would stand. Letters are UTF-16 units.
    stops: Vec<f32>,
    pub rtl: bool,
    /// The size of the type in pixels.
    pub em: f32,
    pub width: f32,
    pub height: f32,
}

/// A line of it, in pixels and in UTF-16 units.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    /// The end without the spaces the line was broken at.
    pub visible_end: usize,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Fonts {
    /// Lays `text` out in at most `max_width` pixels and as many lines as it takes. `stops` for the places of its
    /// letters, which take longer than all the rest.
    #[allow(clippy::too_many_arguments)]
    pub fn letter(&self, text: &str, kind: Type, scale: f32, max_width: f32, right: bool, rtl: bool, stops: bool) -> Lettering {
        let mut style = self.paragraph_style(kind, crate::color::Rgba::WHITE, scale, crate::tree::MANY);
        style.set_text_align(if right { TextAlign::Right } else { TextAlign::Left });
        style.set_text_direction(if rtl { TextDirection::RTL } else { TextDirection::LTR });
        let (mut paragraph, width) = self.paragraph(text, &style, max_width);
        let em = kind.size * scale;
        let length = text.encode_utf16().count();
        let lines = lines(&paragraph, text, self.metrics(kind, scale));
        let stops = if stops { (0..=length).map(|at| stop(&paragraph, at, length, rtl)).collect() } else { Vec::new() };
        let height = paragraph.height().ceil();
        // Compose's Skia has the half of the spacing that this one puts in front behind the last letter, which moves a
        // text on the right as much to the left as it is off here.
        let shift = if right && !rtl { 0.0 } else { -kind.tracking * em / 2.0 };
        Lettering { glyphs: glyphs(&mut paragraph, shift), lines, stops, rtl, em, width, height }
    }
}

impl Lettering {
    pub fn draw(&self, canvas: &Canvas, paint: &Paint) {
        for (blob, at) in &self.glyphs {
            canvas.draw_text_blob(blob, *at, paint);
        }
    }

    /// How many letters there are.
    pub fn len(&self) -> usize {
        self.lines.last().map_or(0, |line| line.end)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Which line a letter is on; one past a line's last belongs to the next.
    pub fn line_of(&self, at: usize) -> usize {
        self.lines.iter().position(|line| at < line.end).unwrap_or(self.lines.len().saturating_sub(1))
    }

    /// Where a letter stands across the line it was cut out of. At the end of a wrapped line this is the line's own far
    /// edge, not the start of the next.
    pub fn across(&self, at: usize, line: usize) -> f32 {
        let Line { start, visible_end, left, right, .. } = self.lines[line];
        if at <= start {
            if self.rtl { right } else { left }
        } else if at >= visible_end {
            if self.rtl { left } else { right }
        } else {
            self.stops.get(at).copied().unwrap_or(right).clamp(left, right.max(left))
        }
    }
}

fn glyphs(paragraph: &mut Paragraph, shift: f32) -> Vec<(TextBlob, Point)> {
    let mut found = Vec::new();
    // This Skia rounds the lines one by one and drifts upwards off the baselines it reports. Compose's doesn't, which
    // shows in the references once the letters are drawn at another size (`lyrics_plain`).
    let baselines: Vec<f32> = paragraph.get_line_metrics().iter().map(|line| (line.baseline as f32).round()).collect();
    paragraph.visit(|line, info| {
        let Some(info) = info.filter(|info| info.count() > 0) else { return };
        let mut builder = TextBlobBuilder::new();
        let (glyphs, positions) = builder.alloc_run_pos(info.font(), info.count(), None);
        glyphs.copy_from_slice(info.glyphs());
        positions.copy_from_slice(&info.positions()[..info.count()]);
        found.extend(builder.make().map(|blob| (blob, Point::new(info.origin().x + shift, baselines.get(line).map_or(info.origin().y, |baseline| baseline.max(info.origin().y))))));
    });
    found
}

/// Compose cuts the first line's top and the last line's bottom to the font's own.
fn lines(paragraph: &Paragraph, text: &str, (ascent, descent): (f32, f32)) -> Vec<Line> {
    let metrics = paragraph.get_line_metrics();
    let last = metrics.len().saturating_sub(1);
    let newline = |at: usize| text.encode_utf16().nth(at) == Some(b'\n' as u16);
    let line = |(i, m): (usize, &skia_safe::textlayout::LineMetrics)| {
        let up = if i == 0 { ascent as f64 } else { m.ascent };
        let down = if i == last { descent as f64 } else { m.descent };
        let visible_end = if i > 0 && m.start_index < metrics[i - 1].end_index {
            m.end_index
        } else if newline(m.start_index) {
            m.start_index
        } else {
            m.end_excluding_whitespaces
        };
        let edge = |y: f64| (y as f32).floor();
        Line { start: m.start_index, end: m.end_index, visible_end, left: m.left as f32, right: (m.left + m.width) as f32, top: edge(m.baseline - up), bottom: edge(m.baseline + down) }
    };
    metrics.iter().enumerate().map(line).collect()
}

/// `SkiaParagraph.getHorizontalPosition` in the paragraph's own direction.
fn stop(paragraph: &Paragraph, at: usize, length: usize, rtl: bool) -> f32 {
    // Left, right, and whether it reads from the right.
    let first = |range: Range<usize>| {
        let boxes = paragraph.get_rects_for_range(range, RectHeightStyle::Strut, RectWidthStyle::Tight);
        boxes.first().map(|b| (b.rect.left, b.rect.right, b.direct == TextDirection::RTL))
    };
    let before = (0..at).rev().find_map(|from| first(from..at));
    let after = (at + 1..=length).find_map(|to| first(at..to));
    let end = |(left, right, rtl): (f32, f32, bool)| if rtl { left } else { right };
    let start = |(left, right, rtl): (f32, f32, bool)| if rtl { right } else { left };
    match (before, after) {
        (None, None) => 0.0,
        (_, Some(after)) if before.is_none_or(|before| before.2 == after.2 || before.2 == rtl) => start(after),
        (Some(before), _) => end(before),
        (None, Some(after)) => start(after),
    }
}

#[cfg(test)]
mod tests {
    use skia_safe::{Color, surfaces};

    use super::*;
    use crate::color::Rgba;
    use crate::text::HEADLINE_LARGE;

    const KIND: Type = Type { weight: 800, size: 34.0, line: 41.0, ..HEADLINE_LARGE };
    const TEXT: &str = "Every window burning gold, and déjà vu 🌸 again";

    fn pixels(draw: impl FnOnce(&Canvas)) -> Vec<u8> {
        let mut surface = surfaces::raster_n32_premul((420, 200)).unwrap();
        surface.canvas().clear(Color::from_rgb(40, 20, 60));
        draw(surface.canvas());
        let info = surface.image_info();
        let mut pixels = vec![0; 420 * 200 * 4];
        assert!(surface.read_pixels(&info, &mut pixels, 420 * 4, (0, 0)));
        pixels
    }

    #[test]
    fn it_draws_what_the_paragraph_draws() {
        let fonts = Fonts::new();
        let color = Rgba::WHITE.with_alpha(0.45);
        let label = fonts.lay_out(TEXT, KIND, color, 1.0, 380.0, crate::tree::MANY, false);
        let letters = fonts.letter(TEXT, KIND, 1.0, 380.0, false, false, true);
        assert_eq!((letters.width, letters.height), (label.width, label.height));
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(color.skia());
        let drawn = pixels(|c| { c.translate((10.0, 10.0)); letters.draw(c, &paint); });
        // Line by line: the baselines are put right by up to a pixel, see `glyphs`, and how much depends on the font.
        for line in &letters.lines {
            let (top, bottom) = (line.top as usize + 12, line.bottom as usize + 8);
            let off = |down: f32| {
                let whole = pixels(|c| label.draw(c, 10.0, 10.0 + down));
                let row = 420 * 4;
                let rows = (top..bottom).filter(|y| whole[y * row..][..row] != drawn[y * row..][..row]).collect::<Vec<_>>();
                let most = whole[top * row..bottom * row].iter().zip(&drawn[top * row..bottom * row]).map(|(a, b)| a.abs_diff(*b)).max();
                (rows, most)
            };
            let off = [0.0, 1.0].map(off);
            assert!(off.iter().any(|(rows, _)| rows.is_empty()), "{line:?} differs in these rows, by at most this: {off:?}");
        }
    }

    #[test]
    fn letters_have_places_on_their_lines() {
        let letters = Fonts::new().letter(TEXT, KIND, 1.0, 380.0, false, false, true);
        assert!(letters.lines.len() == 3 && letters.len() == TEXT.encode_utf16().count(), "{:?}", letters.lines);
        for (i, line) in letters.lines.iter().enumerate() {
            assert_eq!((letters.across(line.start, i), letters.across(line.visible_end, i)), (line.left, line.right));
            let places: Vec<f32> = (line.start..=line.visible_end).map(|at| letters.across(at, i)).collect();
            assert!(places.is_sorted(), "{places:?}");
            assert_eq!(letters.line_of(line.start), i);
        }
        assert!(letters.lines[0].bottom <= letters.lines[1].top + 1.0 && letters.lines[1].top >= 40.0);
        let hebrew = Fonts::new().letter("שלום עולם", KIND, 1.0, 380.0, true, true, true);
        assert!(hebrew.across(0, 0) > hebrew.across(3, 0) && hebrew.across(3, 0) > hebrew.across(9, 0));
    }
}
