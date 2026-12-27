// SPDX-License-Identifier: AGPL-3.0-or-later
//! Icons, artwork and the slider: small pieces several screens share.

use std::cell::RefCell;
use std::collections::HashMap;

use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{BlendMode, Canvas, ColorType, FilterMode, Image, ImageInfo, MipmapMode, Paint, Path, Point, RRect, Rect, SamplingOptions, color_filters, surfaces};

use skia_safe::gradient::shaders;

use crate::background::premul_gradient;
use crate::color::Rgba;
use crate::theme::{Colors, Palette};

/// Icon masks by path data and pixel size. An icon is a few hundred bytes, and there are only a few dozen.
#[derive(Default)]
pub struct Icons {
    masks: RefCell<HashMap<(*const &'static str, u32), Image>>,
}

impl Icons {
    /// Draws a 24x24 Material icon into a square of `size` pixels, as Compose does: rasterised once to an alpha mask
    /// of that size, then tinted.
    pub fn draw(&self, canvas: &Canvas, icon: &'static [&'static str], x: f32, y: f32, size: f32, tint: Rgba) {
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
        canvas.draw_path(&Path::from_svg(d).expect("icon path"), &paint);
    }
    surface.image_snapshot()
}

/// Album art in a rounded square, over the gradient that stands in until it has loaded.
pub fn draw_artwork(canvas: &Canvas, icons: &Icons, image: Option<&Image>, rect: Rect, radius: f32, icon_size: f32, palette: &Palette) {
    canvas.save();
    canvas.clip_rrect(RRect::new_rect_xy(rect, radius, radius), None, true);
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
    canvas.restore();
}

/// `GlassSlider` at rest: a frosted track, the fill up to `fraction`, and the thumb.
pub fn draw_slider(canvas: &Canvas, rect: Rect, fraction: f32, scale: f32, colors: &Colors) {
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
    let thumb = 12.0 * scale / 2.0;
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
