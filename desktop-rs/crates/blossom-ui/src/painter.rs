// SPDX-License-Identifier: AGPL-3.0-or-later
//! Icons, artwork, the slider and the switch: small pieces several screens share.

use std::cell::RefCell;
use std::collections::HashMap;

use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{BlendMode, Canvas, ColorType, FilterMode, Image, ImageInfo, MipmapMode, Paint, Path, PathFillType, Point, RRect, Rect, SamplingOptions, color_filters, paint, surfaces};

use skia_safe::gradient::shaders;

use crate::background::premul_gradient;
use crate::color::Rgba;
use crate::icons::Icon;
use crate::theme::{Colors, Palette};
use crate::view::HANDLE;

/// Icon masks by path data and pixel size. An icon is a few hundred bytes, and there are only a few dozen.
#[derive(Default)]
pub struct Icons {
    masks: RefCell<HashMap<(*const &'static str, u32), Image>>,
}

impl Icons {
    /// Draws a 24x24 Material icon into a square of `size` pixels, as Compose does: rasterised once to an alpha mask
    /// of that size, then tinted.
    pub fn draw(&self, canvas: &Canvas, icon: Icon, x: f32, y: f32, size: f32, tint: Rgba) {
        // The four covers of a playlist show no icon while they load.
        if size <= 0.0 {
            return;
        }
        let mut masks = self.masks.borrow_mut();
        let mask = masks.entry((icon.as_ptr(), size.to_bits())).or_insert_with(|| rasterize(icon, size));
        let mut paint = Paint::default();
        paint.set_color_filter(color_filters::blend(tint.skia(), BlendMode::SrcIn));
        paint.set_anti_alias(true);
        let area = Rect::from_wh(mask.width() as f32, mask.height() as f32);
        let dst = area.with_offset((x, y));
        canvas.draw_image_rect_with_sampling_options(&*mask, Some((&area, SrcRectConstraint::Strict)), dst, linear(), &paint);
    }
}

fn linear() -> SamplingOptions {
    SamplingOptions::new(FilterMode::Linear, MipmapMode::None)
}

fn rasterize(icon: &[&str], size: f32) -> Image {
    let edge = size.ceil() as i32;
    let info = ImageInfo::new_a8((edge, edge));
    debug_assert_eq!(info.color_type(), ColorType::Alpha8);
    let mut surface = surfaces::raster(&info, None, None).expect("icon mask");
    let canvas = surface.canvas();
    canvas.scale((size / 24.0, size / 24.0));
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(skia_safe::Color::BLACK);
    for d in icon {
        let path = Path::from_svg(d.trim_start_matches('!')).expect("icon path");
        let rule = if d.starts_with('!') { PathFillType::EvenOdd } else { PathFillType::Winding };
        canvas.draw_path(&path.with_fill_type(rule), &paint);
    }
    surface.image_snapshot()
}

/// Album art over the gradient that stands in until it has loaded. The caller clips the corners.
pub fn draw_artwork(canvas: &Canvas, icons: &Icons, image: Option<&Image>, rect: Rect, icon_size: f32, palette: &Palette) {
    let colors = [palette.vibrant.with_alpha(0.55).skia4f(), palette.muted.with_alpha(0.75).skia4f()];
    let ends = (Point::new(rect.left, rect.top), Point::new(rect.right, rect.bottom));
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_shader(shaders::linear_gradient(ends, &premul_gradient(&colors, None), None));
    canvas.draw_rect(rect, &paint);
    match image {
        Some(image) => {
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            let src = Rect::from_wh(image.width() as f32, image.height() as f32);
            canvas.draw_image_rect_with_sampling_options(image, Some((&src, SrcRectConstraint::Strict)), rect, linear(), &paint);
        }
        None => {
            let x = rect.left + ((rect.width() - icon_size) / 2.0).round();
            let y = rect.top + ((rect.height() - icon_size) / 2.0).round();
            icons.draw(canvas, crate::icons::MUSIC_NOTE, x, y, icon_size, Rgba::WHITE.with_alpha(0.7));
        }
    }
}

/// `GlassSlider`: a frosted track, the fill up to `fraction`, and a thumb of `thumb` dp.
pub fn draw_slider(canvas: &Canvas, rect: Rect, fraction: f32, thumb: f32, scale: f32, colors: &Colors) {
    let (w, h) = (rect.width(), rect.height());
    let track_height = 6.0 * scale;
    let y = rect.top + (h - track_height) / 2.0;
    let r = track_height / 2.0;
    let bar = |color: Rgba, width: f32, height: f32| {
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(color.skia());
        canvas.draw_rrect(RRect::new_rect_xy(Rect::from_xywh(rect.left, y, width, height), r, r), &paint);
    };
    bar(if colors.is_dark { Rgba::WHITE.with_alpha(0.18) } else { Rgba::BLACK.with_alpha(0.12) }, w, track_height);
    bar(Rgba::WHITE.with_alpha(0.35), w, track_height / 2.0);
    bar(if colors.is_dark { Rgba::WHITE.with_alpha(0.92) } else { colors.accent }, w * fraction, track_height);
    let thumb = thumb * scale / 2.0;
    let cx = rect.left + (w * fraction).clamp(thumb, w - thumb);
    let cy = rect.top + h / 2.0;
    let disc = |color: Rgba, radius: f32, y: f32| {
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(color.skia());
        canvas.draw_circle((cx, y), radius, &paint);
    };
    disc(Rgba::BLACK.with_alpha(0.25), thumb + 2.0 * scale, cy + 1.5 * scale);
    disc(Rgba::WHITE, thumb, cy);
}

/// Material's, which blossom leaves as it is.
pub(crate) fn secondary_container(colors: &Colors) -> Rgba {
    Rgba::argb(if colors.is_dark { 0xFF4A4458 } else { 0xFFE8DEF8 })
}

/// Material's `Slider` in blossom's colours: a thick track that makes way for a narrow thumb, with a dot for every stop.
#[allow(clippy::too_many_arguments)]
pub fn draw_material_slider(canvas: &Canvas, rect: Rect, value: f32, steps: u32, held: bool, enabled: bool, scale: f32, colors: &Colors) {
    let faint = |alpha| colors.on_surface.with_alpha(alpha);
    let (active, inactive) = if enabled { (colors.accent, secondary_container(colors)) } else { (faint(0.38), faint(0.12)) };
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    let mut dot = |x: f32, color: Rgba| {
        paint.set_color(color.skia());
        canvas.draw_circle((x, rect.center_y()), 2.0 * scale, &paint);
    };
    let thumb = (HANDLE.0 * scale).round();
    let drawn = if held { (HANDLE.1 * scale).round() } else { thumb };
    let height = (16.0 * scale).round();
    let left = rect.left + (thumb / 2.0).floor();
    let top = rect.top + ((rect.height() - height) / 2.0).floor();
    let (width, corner, inside) = (rect.width() - thumb, height / 2.0, 2.0 * scale);
    let at_stop = steps > 0 && value > 0.0 && value < 1.0;
    let end = if at_stop { (width - corner * 2.0) * value + corner } else { width * value };
    let gap = drawn / 2.0 + 6.0 * scale;
    let track = |from: f32, to: f32, (left_corner, right_corner): (f32, f32), color: Rgba| {
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_color(color.skia());
        let [l, r] = [left_corner, right_corner].map(|r| Point::new(r, r));
        canvas.draw_rrect(RRect::new_rect_radii(Rect::new(left + from, top, left + to, top + height), &[l, r, r, l]), &paint);
    };
    if end < width - gap - corner {
        track(end + gap, width, (inside, corner), inactive);
        dot(left + width - corner, active);
    }
    if end - gap > corner {
        track(0.0, end - gap, (corner, inside), active);
    }
    for stop in 0..if steps > 0 { steps + 1 } else { 0 } {
        let x = corner + (width - 2.0 * corner) * stop as f32 / (steps + 1) as f32;
        if (x - end).abs() > gap {
            dot(left + x, if x <= end - gap { inactive } else { active });
        }
    }
    let handle = Rect::from_xywh(rect.left + end.round() + ((thumb - drawn) / 2.0).round(), rect.top + ((rect.height() - 44.0 * scale) / 2.0).round(), drawn, (44.0 * scale).round());
    paint.set_color(if enabled { colors.accent } else { faint(0.38).over(colors.surface) }.skia());
    canvas.draw_rrect(RRect::new_rect_xy(handle, drawn / 2.0, drawn / 2.0), &paint);
}

/// Material's `Switch`, width and height in dp.
pub const SWITCH: (f32, f32) = (52.0, 32.0);

/// Where the switch's thumb rests, and how large it is, in dp.
pub fn switch_thumb(on: bool) -> (f32, f32) {
    if on { (24.0, 24.0) } else { (8.0, 16.0) }
}

/// The switch with its thumb `at` dp from the left. Compose lays the thumb out in whole pixels, rounded down.
pub fn draw_switch(canvas: &Canvas, rect: Rect, on: bool, (at, size): (f32, f32), scale: f32, colors: &Colors) {
    let off = if colors.is_dark { Rgba::argb(0xFF36343B) } else { Rgba::argb(0xFFE6E0E9) };
    let (track, thumb) = if on { (colors.accent, colors.on_accent) } else { (off, colors.outline) };
    let mut paint = Paint::default();
    let half = rect.height() / 2.0;
    paint.set_anti_alias(true).set_color(track.skia());
    canvas.draw_rrect(RRect::new_rect_xy(rect, half, half), &paint);
    let size = (size * scale).floor();
    let place = Rect::from_xywh(rect.left + (at * scale).floor(), rect.top + ((rect.height() - size) / 2.0).round(), size, size);
    paint.set_color(thumb.skia());
    canvas.draw_rrect(RRect::new_rect_xy(place, size / 2.0, size / 2.0), &paint);
    if !on {
        let width = (2.0 * scale).ceil();
        let inset = width / 2.0;
        paint.set_color(colors.outline.skia()).set_style(paint::Style::Stroke).set_stroke_width(width);
        canvas.draw_rrect(RRect::new_rect_xy(rect.with_inset((inset, inset)), half - inset, half - inset), &paint);
    }
}

/// `Bars` of `Charts.kt`.
pub fn draw_bars(canvas: &Canvas, rect: Rect, values: &[i64], most: Rgba, rest: Rgba, scale: f32) {
    let max = values.iter().copied().max().filter(|&max| max > 0).unwrap_or(1);
    let top = values.iter().position(|&value| value == max);
    let gap = 3.0 * scale;
    let width = (rect.width() - gap * (values.len() as f32 - 1.0)) / values.len() as f32;
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    for (i, &value) in values.iter().enumerate() {
        let height = (rect.height() * value as f32 / max as f32).max(if value > 0 { 3.0 } else { 1.0 } * scale);
        let bar = Rect::from_xywh(rect.left + i as f32 * (width + gap), rect.bottom - height, width, height);
        paint.set_color(if Some(i) == top { most } else { rest }.skia());
        canvas.draw_rrect(RRect::new_rect_xy(bar, width / 3.0, width / 3.0), &paint);
    }
}

/// `QrCode`: each black square is half a pixel larger, so that no line shows between two of them.
pub fn draw_squares(canvas: &Canvas, rect: Rect, size: usize, dark: &[bool]) {
    let cell = rect.width() / size as f32;
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(Rgba::BLACK.skia());
    for (i, _) in dark.iter().enumerate().filter(|(_, dark)| **dark) {
        canvas.draw_rect(Rect::from_xywh(rect.left + (i % size) as f32 * cell, rect.top + (i / size) as f32 * cell, cell + 0.5, cell + 0.5), &paint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DEFAULT_PALETTE;

    /// The four covers of a playlist show no icon while they load, and one in a cell of a page being resized may have no
    /// room at all.
    #[test]
    fn a_cover_without_room_for_its_icon_is_drawn() {
        let mut surface = surfaces::raster_n32_premul((40, 40)).unwrap();
        for (edge, icon) in [(40.0, 0.0), (0.0, 0.0), (0.0, 24.0)] {
            draw_artwork(surface.canvas(), &Icons::default(), None, Rect::from_wh(edge, edge), icon, &DEFAULT_PALETTE);
        }
        assert_ne!(surface.image_snapshot().peek_pixels().unwrap().get_color((20, 20)), skia_safe::Color::TRANSPARENT);
    }
}
