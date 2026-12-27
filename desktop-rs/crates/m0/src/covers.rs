// SPDX-License-Identifier: AGPL-3.0-or-later
//! Test covers: made from their number, so the Compose and the Rust render decode the same files.

use std::f32::consts::TAU;

use skia_safe::gradient::{Colors, Gradient, Interpolation, shaders};
use skia_safe::{AlphaType, Color4f, ColorType, Data, EncodedImageFormat, FilterMode, Image, ImageInfo, MipmapMode, Paint, Point, Rect, SamplingOptions, TileMode, images, surfaces};

pub const COUNT: usize = 200;
/// The size YouTube Music serves album covers at.
const EDGE: i32 = 544;

fn hue(h: f32, s: f32, v: f32) -> Color4f {
    let channel = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Color4f::new(channel(5.0), channel(3.0), channel(1.0), 1.0)
}

/// Cover `index` as a JPEG: a gradient, rings, bars and a little noise so that it compresses like a photo.
pub fn encode(index: usize) -> Data {
    let mut seed = (index as u32 + 1).wrapping_mul(0x9E37_79B9);
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let edge = EDGE as f32;
    let info = ImageInfo::new((EDGE, EDGE), ColorType::RGBA8888, AlphaType::Premul, None);
    let mut surface = surfaces::raster(&info, None, None).expect("cover surface");
    let canvas = surface.canvas();
    let base = random();
    let angle = random() * TAU;
    let colors = [hue(base, 0.75, 0.9), hue((base + 0.15) % 1.0, 0.8, 0.45), hue((base + 0.5) % 1.0, 0.6, 0.2)];
    let gradient = Gradient::new(Colors::new(&colors, None, TileMode::Clamp, None), Interpolation::default());
    let reach = Point::new(angle.cos() * edge / 2.0, angle.sin() * edge / 2.0);
    let centre = Point::new(edge / 2.0, edge / 2.0);
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_shader(shaders::linear_gradient((centre - reach, centre + reach), &gradient, None));
    canvas.draw_rect(Rect::from_wh(edge, edge), &paint);
    paint.set_shader(None);
    for _ in 0..6 {
        let mut color = hue((base + random() * 0.4) % 1.0, 0.5 + random() * 0.5, 0.4 + random() * 0.6);
        color.a = 0.35 + random() * 0.5;
        paint.set_color4f(color, None);
        let (x, y, r) = (random() * edge, random() * edge, 30.0 + random() * 150.0);
        if random() < 0.5 {
            canvas.draw_circle((x, y), r, &paint);
        } else {
            canvas.draw_rect(Rect::from_xywh(x - r, y - 12.0, r * 2.0, 24.0 + r / 4.0), &paint);
        }
    }
    let grain: Vec<u8> = (0..EDGE * EDGE).flat_map(|_| { let v = (random() * 22.0) as u8; [v, v, v, 22] }).collect();
    let grain = images::raster_from_data(&info, Data::new_copy(&grain), EDGE as usize * 4).expect("grain");
    canvas.draw_image(&grain, (0, 0), None);
    surface.image_snapshot().encode(None, EncodedImageFormat::JPEG, 90).expect("JPEG")
}

/// Decodes a cover to `edge` pixels square, as Coil does on the desktop: the whole picture, then nearest-neighbour.
pub fn decode(encoded: Data, edge: i32) -> Option<Image> {
    let image = Image::from_encoded(encoded)?;
    let mut surface = surfaces::raster(&ImageInfo::new_n32_premul((edge, edge), None), None, None)?;
    let nearest = SamplingOptions::new(FilterMode::Nearest, MipmapMode::None);
    let paint = Paint::default();
    surface.canvas().draw_image_rect_with_sampling_options(&image, None, Rect::from_wh(edge as f32, edge as f32), nearest, &paint);
    Some(surface.image_snapshot())
}
