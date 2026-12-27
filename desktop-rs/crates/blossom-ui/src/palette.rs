// SPDX-License-Identifier: AGPL-3.0-or-later
//! `extractPalette`: the colours of an album cover.

use skia_safe::{AlphaType, ColorType, FilterMode, Image, ImageInfo, MipmapMode, Paint, Rect, SamplingOptions, surfaces};

use crate::color::{Rgba, contrast_ratio, lerp};
use crate::theme::{DEFAULT_PALETTE, Palette};

const SIZE: usize = 64;
/// What the Kotlin app has its image loader shrink the cover to first.
const LOADED: i32 = 128;

fn shrink(image: &Image, size: (i32, i32), filter: FilterMode) -> Option<Image> {
    let mut surface = surfaces::raster(&ImageInfo::new_n32_premul(size, None), None, None)?;
    let sampling = SamplingOptions::new(filter, MipmapMode::None);
    surface.canvas().draw_image_rect_with_sampling_options(image, None, Rect::from_iwh(size.0, size.1), sampling, &Paint::default());
    Some(surface.image_snapshot())
}

/// The palette of a cover, or blossom's own if nothing in it can be seen.
pub fn extract(cover: &Image) -> Palette {
    let factor = (LOADED as f32 / cover.width().max(cover.height()) as f32).min(1.0);
    let loaded = ((cover.width() as f32 * factor).round().max(1.0) as i32, (cover.height() as f32 * factor).round().max(1.0) as i32);
    let small = shrink(cover, loaded, FilterMode::Nearest).and_then(|image| shrink(&image, (SIZE as i32, SIZE as i32), FilterMode::Linear));
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    let info = ImageInfo::new((SIZE as i32, SIZE as i32), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let read = small.is_some_and(|image| image.read_pixels(&info, &mut pixels, SIZE * 4, (0, 0), skia_safe::image::CachingHint::Disallow));
    if read { of_pixels(&pixels) } else { DEFAULT_PALETTE }
}

struct Bucket {
    color: Rgba,
    count: u32,
    sat: f32,
    value: f32,
}

/// Counts the visible pixels by the upper four bits of each channel: the most common colour, the most vivid one of those
/// that are common enough, and a calm one of middling brightness.
fn of_pixels(rgba: &[u8]) -> Palette {
    let mut sums = vec![[0u32; 4]; 4096];
    let mut opaque = 0;
    for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
        if a < 128 {
            continue;
        }
        let sum = &mut sums[(r as usize >> 4) << 8 | (g as usize >> 4) << 4 | b as usize >> 4];
        for (sum, value) in sum.iter_mut().zip([1, r as u32, g as u32, b as u32]) {
            *sum += value;
        }
        opaque += 1;
    }
    let bucket = |[count, r, g, b]: &[u32; 4]| {
        let color = Rgba { r: (r / count) as u8, g: (g / count) as u8, b: (b / count) as u8, a: 255 };
        let max = color.red().max(color.green()).max(color.blue());
        let min = color.red().min(color.green()).min(color.blue());
        Bucket { color, count: *count, sat: if max == 0.0 { 0.0 } else { (max - min) / max }, value: max }
    };
    let buckets: Vec<Bucket> = sums.iter().filter(|sum| sum[0] > 0).map(bucket).collect();
    // Kotlin's maxBy takes the first of equals, Rust's the last.
    let Some(dominant) = buckets.iter().rev().max_by_key(|b| b.count).map(|b| b.color) else { return DEFAULT_PALETTE };
    let least = opaque as f64 * 0.005;
    let mut populated: Vec<&Bucket> = buckets.iter().filter(|b| b.count as f64 >= least).collect();
    if populated.is_empty() {
        populated = buckets.iter().collect();
    }
    let vividness = |b: &Bucket| b.sat * b.value * (0.5 + 0.5 * b.count as f32 / opaque as f32);
    let unrest = |b: &Bucket| (b.sat - 0.25).abs() + (b.value - 0.45).abs();
    let vibrant = populated.iter().rev().max_by(|a, b| vividness(a).total_cmp(&vividness(b))).map_or(dominant, |b| b.color);
    let muted = populated.iter().min_by(|a, b| unrest(a).total_cmp(&unrest(b))).map_or(dominant, |b| b.color);
    Palette {
        dominant,
        vibrant: if vibrant == dominant { lerp(dominant, Rgba::WHITE, 0.25) } else { vibrant },
        muted: if muted == dominant { lerp(dominant, Rgba::BLACK, 0.35) } else { muted },
        on_background: if contrast_ratio(Rgba::WHITE, dominant) >= contrast_ratio(Rgba::BLACK, dominant) { Rgba::WHITE } else { Rgba::BLACK },
    }
}

/// The cases of `ArtworkPaletteTest.kt`.
#[cfg(test)]
mod tests {
    use super::*;

    fn picture(size: i32, parts: &[(Rect, u32)]) -> Image {
        let mut surface = surfaces::raster_n32_premul((size, size)).unwrap();
        for (rect, color) in parts {
            surface.canvas().draw_rect(*rect, &Paint::new(Rgba::argb(*color).skia4f(), None));
        }
        surface.image_snapshot()
    }

    fn solid(color: u32, size: i32) -> Image {
        picture(size, &[(Rect::from_iwh(size, size), color)])
    }

    fn two_tone() -> Image {
        picture(64, &[(Rect::from_wh(64.0, 40.0), 0xFF1E88E5), (Rect::new(0.0, 40.0, 64.0, 64.0), 0xFFFFC107)])
    }

    #[test]
    fn solid_red_is_dominant_red() {
        assert_eq!(extract(&solid(0xFFE01010, 64)).dominant, Rgba::argb(0xFFE01010));
    }

    #[test]
    fn text_on_the_background_can_always_be_read() {
        for image in [solid(0xFFE01010, 64), solid(0xFFF7F7F5, 64), solid(0xFF080808, 64), two_tone(), solid(0xFF777777, 300)] {
            let palette = extract(&image);
            assert!(contrast_ratio(palette.on_background, palette.dominant) >= 4.5, "{palette:?}");
        }
    }

    #[test]
    fn the_larger_area_is_dominant() {
        let palette = extract(&two_tone());
        assert!(palette.dominant.b > palette.dominant.r, "{palette:?}");
    }

    #[test]
    fn a_transparent_picture_gives_blossoms_own_colours() {
        assert_eq!(extract(&picture(64, &[])), DEFAULT_PALETTE);
    }
}
