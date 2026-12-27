// SPDX-License-Identifier: AGPL-3.0-or-later
//! Perceptual image comparison: CIEDE2000 per pixel, judged on the whole picture and on small blocks.

use skia_safe::{AlphaType, ColorType, Data, Image, ImageInfo};

/// The largest difference two people looking closely may miss.
pub const NOTICEABLE: f32 = 2.3;
/// Share of pixels allowed past [`NOTICEABLE`].
pub const MAX_NOTICEABLE_SHARE: f32 = 0.001;
pub const MAX_MEAN: f32 = 0.3;
/// Limit on the mean of any one block, so a small wrong element can't hide in a large picture.
pub const MAX_BLOCK_MEAN: f32 = 2.3;
const BLOCK: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Difference {
    pub mean: f32,
    pub max: f32,
    pub noticeable_share: f32,
    pub worst_block: f32,
    /// Top left pixel of the worst block.
    pub worst_at: (usize, usize),
}

impl Difference {
    pub fn passes(&self) -> bool {
        self.noticeable_share <= MAX_NOTICEABLE_SHARE && self.mean <= MAX_MEAN && self.worst_block <= MAX_BLOCK_MEAN
    }
}

pub struct Pixels {
    pub width: usize,
    pub height: usize,
    /// RGBA, opaque.
    pub data: Vec<u8>,
}

impl Pixels {
    pub fn from_image(image: &Image) -> Self {
        let (width, height) = (image.width() as usize, image.height() as usize);
        let mut data = vec![0; width * height * 4];
        let info = ImageInfo::new((image.width(), image.height()), ColorType::RGBA8888, AlphaType::Premul, None);
        assert!(image.read_pixels(&info, &mut data, width * 4, (0, 0), skia_safe::image::CachingHint::Disallow), "read pixels");
        Self { width, height, data }
    }

    pub fn load(path: &std::path::Path) -> std::io::Result<Self> {
        let image = Image::from_encoded(Data::new_copy(&std::fs::read(path)?)).ok_or_else(|| std::io::Error::other(format!("{} is not an image", path.display())))?;
        Ok(Self::from_image(&image))
    }

    pub fn to_image(&self) -> Image {
        let info = ImageInfo::new((self.width as i32, self.height as i32), ColorType::RGBA8888, AlphaType::Premul, None);
        skia_safe::images::raster_from_data(&info, Data::new_copy(&self.data), self.width * 4).expect("image")
    }
}

/// Compares two pictures of the same size; also returns a map of the difference (black: none, white: 5 and more).
pub fn compare(a: &Pixels, b: &Pixels) -> Result<(Difference, Pixels), String> {
    if (a.width, a.height) != (b.width, b.height) {
        return Err(format!("sizes differ: {}x{} and {}x{}", a.width, a.height, b.width, b.height));
    }
    let deltas: Vec<f32> = a.data.as_chunks::<4>().0.iter().zip(b.data.as_chunks::<4>().0).map(|(p, q)| if p == q { 0.0 } else { ciede2000(lab(p), lab(q)) }).collect();
    let n = deltas.len() as f32;
    let mut worst = (0.0, (0, 0));
    for y in (0..a.height).step_by(BLOCK) {
        for x in (0..a.width).step_by(BLOCK) {
            let (w, h) = (BLOCK.min(a.width - x), BLOCK.min(a.height - y));
            let sum: f32 = (y..y + h).map(|row| deltas[row * a.width + x..][..w].iter().sum::<f32>()).sum();
            let mean = sum / (w * h) as f32;
            if mean > worst.0 {
                worst = (mean, (x, y));
            }
        }
    }
    let difference = Difference {
        mean: deltas.iter().sum::<f32>() / n,
        max: deltas.iter().copied().fold(0.0, f32::max),
        noticeable_share: deltas.iter().filter(|d| **d > NOTICEABLE).count() as f32 / n,
        worst_block: worst.0,
        worst_at: worst.1,
    };
    let map = deltas.iter().flat_map(|d| { let v = (d * 51.0).min(255.0) as u8; [v, v, v, 255] }).collect();
    Ok((difference, Pixels { width: a.width, height: a.height, data: map }))
}

fn lab(rgb: &[u8]) -> [f32; 3] {
    let linear = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (linear(rgb[0]), linear(rgb[1]), linear(rgb[2]));
    let f = |t: f32| if t > 216.0 / 24_389.0 { t.cbrt() } else { (24_389.0 / 27.0 * t + 16.0) / 116.0 };
    let x = f((0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47);
    let y = f(0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b);
    let z = f((0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// Sharma, Wu and Dalal, "The CIEDE2000 color-difference formula", 2005.
fn ciede2000(p: [f32; 3], q: [f32; 3]) -> f32 {
    let [l1, a1, b1] = p.map(f64::from);
    let [l2, a2, b2] = q.map(f64::from);
    let pow7 = |v: f64| v.powi(7);
    let c_mean = (a1.hypot(b1) + a2.hypot(b2)) / 2.0;
    let g = 0.5 * (1.0 - (pow7(c_mean) / (pow7(c_mean) + pow7(25.0))).sqrt());
    let (a1, a2) = (a1 * (1.0 + g), a2 * (1.0 + g));
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let hue = |a: f64, b: f64| if a == 0.0 && b == 0.0 { 0.0 } else { b.atan2(a).to_degrees().rem_euclid(360.0) };
    let (h1, h2) = (hue(a1, b1), hue(a2, b2));
    let gray = c1 * c2 == 0.0;
    let turn = h2 - h1;
    let dh = if gray { 0.0 } else if turn > 180.0 { turn - 360.0 } else if turn < -180.0 { turn + 360.0 } else { turn };
    let (dl, dc) = (l2 - l1, c2 - c1);
    let dh = 2.0 * (c1 * c2).sqrt() * (dh / 2.0).to_radians().sin();
    let (l, c) = ((l1 + l2) / 2.0, (c1 + c2) / 2.0);
    let h = if gray { h1 + h2 } else if turn.abs() <= 180.0 { (h1 + h2) / 2.0 } else if h1 + h2 < 360.0 { (h1 + h2 + 360.0) / 2.0 } else { (h1 + h2 - 360.0) / 2.0 };
    let cos = |d: f64| d.to_radians().cos();
    let t = 1.0 - 0.17 * cos(h - 30.0) + 0.24 * cos(2.0 * h) + 0.32 * cos(3.0 * h + 6.0) - 0.20 * cos(4.0 * h - 63.0);
    let sl = 1.0 + 0.015 * (l - 50.0).powi(2) / (20.0 + (l - 50.0).powi(2)).sqrt();
    let (sc, sh) = (1.0 + 0.045 * c, 1.0 + 0.015 * c * t);
    let rt = -2.0 * (pow7(c) / (pow7(c) + pow7(25.0))).sqrt() * (60.0 * (-((h - 275.0) / 25.0).powi(2)).exp()).to_radians().sin();
    ((dl / sl).powi(2) + (dc / sc).powi(2) + (dh / sh).powi(2) + rt * (dc / sc) * (dh / sh)).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pairs from the paper's test data (table 1).
    #[test]
    fn matches_the_published_pairs() {
        for (p, q, expected) in [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            ([50.0, 2.49, -0.001], [50.0, -2.49, 0.0011], 7.2195),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            ([60.2574, -34.0099, 36.2677], [60.4626, -34.1751, 39.4387], 1.2644),
            ([22.7233, 20.0904, -46.694], [23.0331, 14.973, -42.5619], 2.0373),
            ([2.0776, 0.0795, -1.135], [0.9033, -0.0636, -0.5514], 0.9082),
        ] {
            let d = ciede2000(p, q);
            assert!((d - expected).abs() < 2e-3, "{p:?} {q:?}: {d}, expected {expected}");
        }
    }

    fn plain(value: u8) -> Pixels {
        Pixels { width: 64, height: 64, data: [value, value, value, 255].repeat(64 * 64) }
    }

    #[test]
    fn a_small_wrong_patch_fails_a_large_picture() {
        let a = plain(100);
        let mut b = plain(100);
        assert!(compare(&a, &b).unwrap().0.passes());
        for y in 8..12 {
            for x in 16..20 {
                b.data[(y * 64 + x) * 4] = 255;
            }
        }
        let (d, _) = compare(&a, &b).unwrap();
        assert!(!d.passes());
        assert_eq!(d.worst_at, (16, 8));
    }
}
