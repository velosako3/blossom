// SPDX-License-Identifier: AGPL-3.0-or-later
//! Compose's `Color` arithmetic. Compose stores sRGB colours as four bytes and mixes them in Oklab; doing the same
//! here keeps every derived colour identical to the Kotlin app's.

use skia_safe::Color4f;

/// An sRGB colour, not premultiplied, 8 bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

fn quantize(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::argb(0xFF00_0000);
    pub const WHITE: Rgba = Rgba::argb(0xFFFF_FFFF);
    pub const TRANSPARENT: Rgba = Rgba::argb(0);

    pub const fn argb(v: u32) -> Rgba {
        Rgba { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8, a: (v >> 24) as u8 }
    }

    pub fn new(r: f32, g: f32, b: f32, a: f32) -> Rgba {
        Rgba { r: quantize(r), g: quantize(g), b: quantize(b), a: quantize(a) }
    }

    pub fn red(self) -> f32 {
        self.r as f32 / 255.0
    }
    pub fn green(self) -> f32 {
        self.g as f32 / 255.0
    }
    pub fn blue(self) -> f32 {
        self.b as f32 / 255.0
    }
    pub fn alpha(self) -> f32 {
        self.a as f32 / 255.0
    }

    pub fn with_alpha(self, alpha: f32) -> Rgba {
        Rgba { a: quantize(alpha), ..self }
    }

    pub fn skia(self) -> skia_safe::Color {
        skia_safe::Color::from_argb(self.a, self.r, self.g, self.b)
    }

    pub fn skia4f(self) -> Color4f {
        Color4f::new(self.red(), self.green(), self.blue(), self.alpha())
    }

    /// `Color.compositeOver`.
    pub fn over(self, background: Rgba) -> Rgba {
        let (fa, ba) = (self.alpha(), background.alpha());
        let a = fa + ba * (1.0 - fa);
        let mix = |f: f32, b: f32| if a == 0.0 { 0.0 } else { (f * fa + b * ba * (1.0 - fa)) / a };
        Rgba::new(mix(self.red(), background.red()), mix(self.green(), background.green()), mix(self.blue(), background.blue()), a)
    }
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Lightness, a, b.
pub(crate) fn oklab(c: Rgba) -> [f32; 3] {
    let (r, g, b) = (to_linear(c.red()), to_linear(c.green()), to_linear(c.blue()));
    let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub(crate) fn from_oklab(lab: [f32; 3], alpha: f32) -> Rgba {
    let [l, a, b] = lab;
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Rgba::new(
        from_linear(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        from_linear(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_),
        from_linear(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
        alpha,
    )
}

/// Compose's `lerp(Color, Color, Float)`: a straight line in Oklab, fraction clamped to 0..1.
pub fn lerp(start: Rgba, stop: Rgba, fraction: f32) -> Rgba {
    let t = fraction.clamp(0.0, 1.0);
    let (a, b) = (oklab(start), oklab(stop));
    let mix = |x: f32, y: f32| (1.0 - t) * x + t * y;
    from_oklab([mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])], mix(start.alpha(), stop.alpha()))
}

/// WCAG 2.x relative luminance of an opaque colour.
pub fn relative_luminance(c: Rgba) -> f64 {
    let lin = |v: f32| if v <= 0.03928 { v as f64 / 12.92 } else { ((v as f64 + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c.red()) + 0.7152 * lin(c.green()) + 0.0722 * lin(c.blue())
}

pub fn contrast_ratio(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The smallest alpha for `scrim` over `background` that gives `text` at least `min_ratio`; 1 when none does.
pub fn required_scrim_alpha(text: Rgba, background: Rgba, scrim: Rgba, min_ratio: f64) -> f32 {
    let ok = |alpha: f32| contrast_ratio(text, scrim.with_alpha(alpha).over(background)) >= min_ratio;
    if ok(0.0) {
        return 0.0;
    }
    if !ok(1.0) {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if ok(mid) { hi = mid } else { lo = mid }
    }
    hi
}

#[cfg(test)]
mod tests {
    use super::*;

    // The cases of ContrastTest.kt.
    #[test]
    fn contrast() {
        assert!((contrast_ratio(Rgba::WHITE, Rgba::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast_ratio(Rgba::WHITE, Rgba::WHITE) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn scrim_reaches_the_ratio() {
        for background in [Rgba::WHITE, Rgba::argb(0xFFFFEB3B), Rgba::argb(0xFF7F7F7F)] {
            let alpha = required_scrim_alpha(Rgba::WHITE, background, Rgba::BLACK, 4.5);
            assert!(contrast_ratio(Rgba::WHITE, Rgba::BLACK.with_alpha(alpha).over(background)) >= 4.5);
        }
        assert_eq!(required_scrim_alpha(Rgba::WHITE, Rgba::BLACK, Rgba::BLACK, 4.5), 0.0);
    }

    #[test]
    fn lerp_keeps_the_ends() {
        let (a, b) = (Rgba::argb(0xFF2A1B3D), Rgba::argb(0xFFE86A9A));
        assert_eq!(lerp(a, b, 0.0), a);
        assert_eq!(lerp(a, b, 1.0), b);
    }
}
