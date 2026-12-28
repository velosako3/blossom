// SPDX-License-Identifier: AGPL-3.0-or-later
//! `BlossomBackground`: four soft blobs in the artwork's colours drifting on a 20 s loop, a vignette and grain.

use skia_safe::gradient::{self, shaders, Colors, Gradient, Interpolation};
use skia_safe::{AlphaType, Canvas, ColorType, FilterMode, Image, ImageInfo, MipmapMode, Paint, Point, Rect, SamplingOptions, Shader, TileMode, images};

use crate::color::{Rgba, lerp};
use crate::motion::{Animated, Easing, Spec};
use crate::theme::{DEFAULT_PALETTE, Palette};

pub const LOOP_MS: f64 = 20_000.0;
/// The phase the background rests at with Reduce motion.
pub const STILL_PHASE: f32 = 0.18;

/// How the colours change with the artwork.
const PALETTE_FADE: Spec = Spec::Tween { ms: 600, easing: Easing::FAST_OUT_SLOW_IN };

/// Where the loop is after `elapsed_ms`.
pub fn phase_at(elapsed_ms: f64) -> f32 {
    (elapsed_ms.rem_euclid(LOOP_MS) / LOOP_MS) as f32
}

pub fn premul_gradient<'a>(colors: &'a [skia_safe::Color4f], stops: Option<&'a [f32]>) -> Gradient<'a> {
    let interpolation = Interpolation { in_premul: gradient::interpolation::InPremul::Yes, ..Interpolation::default() };
    Gradient::new(Colors::new(colors, stops, TileMode::Clamp, None), interpolation)
}

pub struct Background {
    grain: Shader,
}

impl Default for Background {
    fn default() -> Self {
        Self::new()
    }
}

impl Background {
    pub fn new() -> Self {
        let sampling = SamplingOptions::new(FilterMode::Nearest, MipmapMode::None);
        let grain = grain_tile().to_shader((TileMode::Repeat, TileMode::Repeat), sampling, None).expect("grain shader");
        Self { grain }
    }

    /// Fills `size` (from the canvas origin) for the loop at `phase` in 0..1.
    pub fn draw(&self, canvas: &Canvas, size: (f32, f32), palette: &Palette, dark: bool, phase: f32) {
        let (w, h) = size;
        let area = Rect::from_wh(w, h);
        let Palette { dominant, vibrant, muted, .. } = *palette;
        // Near-black artwork would leave a black void: lift the base towards the muted colour instead.
        let tone = if dominant.red() + dominant.green() + dominant.blue() < 0.12 { lerp(muted, vibrant, 0.3) } else { dominant };
        let base = if dark { lerp(tone, Rgba::BLACK, 0.45) } else { lerp(tone, Rgba::WHITE, 0.72) };
        canvas.draw_rect(area, &fill(base));

        let t = phase * 2.0 * std::f32::consts::PI;
        let strength = if dark { 1.0 } else { 0.7 };
        let blob = |color: Rgba, alpha: f32, fx: f32, fy: f32, radius: f32| {
            let colors = [color.with_alpha(alpha).skia4f(), color.with_alpha(alpha * 0.5).skia4f(), color.with_alpha(0.0).skia4f()];
            let gradient = premul_gradient(&colors, Some(&[0.0, 0.5, 1.0]));
            let shader = shaders::radial_gradient((Point::new(w * fx, h * fy), w.max(h) * radius), &gradient, None);
            canvas.draw_rect(area, &shaded(shader, 1.0));
        };
        blob(vibrant, strength, 0.22 + 0.14 * t.cos(), 0.20 + 0.12 * t.sin(), 0.55);
        blob(muted, strength, 0.82 + 0.10 * (t + 1.3).sin(), 0.28 + 0.16 * (t + 0.7).cos(), 0.50);
        blob(lerp(dominant, vibrant, 0.35), strength, 0.62 + 0.16 * (t + 2.6).cos(), 0.88 + 0.08 * (t + 2.1).sin(), 0.60);
        blob(lerp(vibrant, muted, 0.5), strength * 0.85, 0.12 + 0.10 * (t + 4.0).sin(), 0.82 + 0.10 * (t + 3.3).cos(), 0.45);

        let colors = [Rgba::TRANSPARENT.skia4f(), Rgba::BLACK.with_alpha(if dark { 0.28 } else { 0.06 }).skia4f()];
        let vignette = shaders::radial_gradient((Point::new(w / 2.0, h * 0.45), w.max(h) * 0.8), &premul_gradient(&colors, None), None);
        canvas.draw_rect(area, &shaded(vignette, 1.0));
        canvas.draw_rect(area, &shaded(Some(self.grain.clone()), 0.025));
    }
}

/// The background with its colours, which fade when the artwork changes.
pub struct Backdrop {
    painter: Background,
    colors: [Animated<Rgba>; 3],
}

impl Backdrop {
    pub fn new(palette: &Palette) -> Self {
        Self { painter: Background::new(), colors: [palette.dominant, palette.vibrant, palette.muted].map(Animated::new) }
    }

    /// True while the colours change.
    pub fn frame(&mut self, palette: &Palette, still: bool, now: i64) -> bool {
        let targets = [palette.dominant, palette.vibrant, palette.muted];
        for (color, target) in self.colors.iter_mut().zip(targets) {
            color.frame(now);
            color.animate_to(target, PALETTE_FADE.or_snap(still));
        }
        self.colors.iter().any(Animated::running)
    }

    pub fn draw(&self, canvas: &Canvas, size: (f32, f32), dark: bool, phase: f32) {
        let [dominant, vibrant, muted] = self.colors.map(|color| color.value());
        self.painter.draw(canvas, size, &Palette { dominant, vibrant, muted, ..DEFAULT_PALETTE }, dark, phase);
    }
}

fn fill(color: Rgba) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color.skia());
    paint
}

fn shaded(shader: Option<Shader>, alpha: f32) -> Paint {
    let mut paint = fill(Rgba::BLACK.with_alpha(alpha));
    paint.set_shader(shader);
    paint
}

/// The 128x128 noise tile of `GlassShaders.grainTile`: `kotlin.random.Random(0x5EED)`, one grey per pixel.
fn grain_tile() -> Image {
    const SIZE: usize = 128;
    let mut random = KotlinRandom::new(0x5EED);
    let mut pixels = Vec::with_capacity(SIZE * SIZE * 4);
    for _ in 0..SIZE * SIZE {
        let v = random.next_float();
        let c = Rgba::new(v, v, v, 1.0);
        pixels.extend_from_slice(&[c.r, c.g, c.b, 255]);
    }
    let info = ImageInfo::new((SIZE as i32, SIZE as i32), ColorType::RGBA8888, AlphaType::Premul, None);
    images::raster_from_data(&info, skia_safe::Data::new_copy(&pixels), SIZE * 4).expect("grain tile")
}

/// `kotlin.random.Random(seed: Int)`, a xorwow generator.
struct KotlinRandom {
    x: i32,
    y: i32,
    z: i32,
    w: i32,
    v: i32,
    addend: i32,
}

impl KotlinRandom {
    fn new(seed: i32) -> Self {
        let high = seed >> 31;
        let mut r = Self { x: seed, y: high, z: 0, w: 0, v: !seed, addend: (seed << 10) ^ ((high as u32) >> 4) as i32 };
        for _ in 0..64 {
            r.next_int();
        }
        r
    }

    fn next_int(&mut self) -> i32 {
        let mut t = self.x;
        t ^= ((t as u32) >> 2) as i32;
        self.x = self.y;
        self.y = self.z;
        self.z = self.w;
        let v0 = self.v;
        self.w = v0;
        t = (t ^ (t << 1)) ^ v0 ^ (v0 << 4);
        self.v = t;
        self.addend = self.addend.wrapping_add(362_437);
        t.wrapping_add(self.addend)
    }

    fn next_float(&mut self) -> f32 {
        ((self.next_int() as u32) >> 8) as f32 / (1u32 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_wraps() {
        assert_eq!(phase_at(0.0), 0.0);
        assert_eq!(phase_at(5_000.0), 0.25);
        assert_eq!(phase_at(25_000.0), 0.25);
    }
}
