// SPDX-License-Identifier: AGPL-3.0-or-later
//! Liquid glass: `GlassSurface.kt` on top of Kyant0's `backdrop` 2.0.1, call for call. The shaders in `shaders/` are
//! that library's (Apache-2.0, see NOTICE); layer bounds, clips and filter order follow skiko's `RenderNode`.

use std::cell::{OnceCell, RefCell};

use skia_safe::canvas::SaveLayerRec;
use skia_safe::runtime_effect::{RuntimeEffect, RuntimeShaderBuilder};
use skia_safe::{BlendMode, BlurStyle, Canvas, ClipOp, Data, Image, ImageFilter, ImageInfo, MaskFilter, Matrix, Paint, PaintStyle, RRect, Rect, Shader, TileMode, color_filters, image_filters};

use crate::color::{Rgba, required_scrim_alpha};
use crate::text::surface_props;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    Off,
    Reduced,
    Full,
}

const BLUR: f32 = 14.0;
const BLUR_LENSED: f32 = 6.0;
const LENS_HEIGHT: f32 = 24.0;
const LENS_AMOUNT: f32 = 56.0;
const SHADOW_RADIUS: f32 = 24.0;
const SHADOW: Rgba = Rgba::BLACK;
const HIGHLIGHT_WIDTH: f32 = 0.5;
const HAIRLINE_ALPHA: f32 = 0.12;

const SDF: &str = include_str!("shaders/rounded_rect_sdf.sksl");
const REFRACTION: &str = include_str!("shaders/refraction_dispersion.sksl");
const REFRACTION_SMOOTH: &str = include_str!("shaders/refraction_smooth.sksl");
const HIGHLIGHT: &str = include_str!("shaders/highlight.sksl");

/// The values of a shader that looks at another one, which Skia's own builder can't be given here.
pub(crate) struct Uniforms<'a> {
    effect: &'a RuntimeEffect,
    bytes: Vec<u8>,
}

impl<'a> Uniforms<'a> {
    pub(crate) fn new(effect: &'a RuntimeEffect) -> Self {
        Self { effect, bytes: vec![0; effect.uniform_size()] }
    }

    pub(crate) fn set(&mut self, name: &str, values: &[f32]) {
        let uniform = self.effect.find_uniform(name).unwrap_or_else(|| panic!("no uniform {name}"));
        assert_eq!(uniform.size_in_bytes(), size_of_val(values), "{name}");
        for (bytes, value) in self.bytes[uniform.offset()..].as_chunks_mut().0.iter_mut().zip(values) {
            *bytes = value.to_ne_bytes();
        }
    }

    pub(crate) fn shader(&self, seen: Shader) -> Shader {
        self.effect.make_shader(Data::new_copy(&self.bytes), &[seen.into()], None).expect("shader")
    }
}

fn effect(body: &str) -> RuntimeEffect {
    RuntimeEffect::make_for_shader(body.replace("$RoundedRectSDF", SDF), None).unwrap_or_else(|e| panic!("glass shader: {e}"))
}

thread_local! {
    static REFRACTION_EFFECT: OnceCell<RuntimeEffect> = const { OnceCell::new() };
    static REFRACTION_SMOOTH_EFFECT: OnceCell<RuntimeEffect> = const { OnceCell::new() };
    static HIGHLIGHT_EFFECT: OnceCell<RuntimeEffect> = const { OnceCell::new() };
}

/// Compose's `BlurEffect` radius to a Skia sigma.
pub(crate) fn sigma(radius: f32) -> f32 {
    if radius > 0.0 { 0.57735 * radius + 0.5 } else { 0.0 }
}

/// `glassTintAlpha`: enough tint to keep `text` readable over the artwork's dominant colour, capped per quality.
pub fn tint_alpha(quality: Quality, dark: bool, tint: Rgba, text: Rgba, dominant: Rgba) -> f32 {
    let (spec, cap): (f32, f32) = match quality {
        Quality::Full => (if dark { 0.28 } else { 0.42 }, 0.5),
        Quality::Reduced => (if dark { 0.45 } else { 0.55 }, 0.65),
        Quality::Off => (0.88, 1.0),
    };
    spec.max(required_scrim_alpha(text, dominant, tint.with_alpha(1.0), 4.5)).min(spec.max(cap))
}

/// What a panel shows, in the window's coordinates.
#[derive(Clone, Copy)]
pub enum Behind<'a> {
    /// Without any detail that blurring would take away.
    Smooth(&'a Shader),
    Any(&'a dyn Fn(&Canvas)),
}

/// One glass panel. Filters and shaders are built once per size and reused every frame.
pub struct Glass {
    /// In pixels.
    size: (f32, f32),
    quality: Quality,
    tint: Rgba,
    scale: f32,
    shape: RRect,
    radius: f32,
    /// Round only at the top.
    top_only: bool,
    /// How far the sampled backdrop reaches past the panel.
    padding: f32,
    backdrop: Paint,
    highlight: Paint,
    shadow: Paint,
    /// The highlight as drawn: it stays the same from frame to frame. Only how much of its white shows is kept.
    drawn_highlight: RefCell<Option<Image>>,
}

impl Glass {
    /// `size` and `radius` in pixels; `scale` is pixels per dp; `tint` carries its final alpha (see [`tint_alpha`]).
    pub fn new(size: (f32, f32), radius: f32, top_only: bool, scale: f32, quality: Quality, tint: Rgba) -> Self {
        let (w, h) = size;
        let radius = radius.min(w.min(h) / 2.0);
        let shape = rounded(Rect::from_wh(w, h), radius, top_only);
        let mut glass = Self {
            size,
            quality,
            tint,
            scale,
            shape,
            radius,
            top_only,
            padding: 0.0,
            backdrop: Paint::default(),
            highlight: Paint::default(),
            shadow: Paint::default(),
            drawn_highlight: RefCell::default(),
        };
        glass.shadow = glass.shadow_paint();
        if quality != Quality::Off {
            glass.highlight = glass.highlight_paint();
            let (filter, padding) = glass.backdrop_filter();
            glass.padding = padding;
            glass.backdrop.set_image_filter(filter);
        }
        glass
    }

    /// Whether [`Glass::new`] with the same arguments would give the same panel.
    pub fn fits(&self, size: (f32, f32), radius: f32, top_only: bool, quality: Quality, tint: Rgba) -> bool {
        self.size == size && self.top_only == top_only && self.radius == radius.min(size.0.min(size.1) / 2.0) && self.quality == quality && self.tint == tint
    }

    /// `vibrancy(); blur(); lens()` and the padding those leave.
    fn backdrop_filter(&self) -> (ImageFilter, f32) {
        let lensed = self.quality == Quality::Full;
        let blur = if lensed { BLUR_LENSED } else { BLUR } * self.scale;
        let vibrancy = image_filters::color_filter(vibrancy(), None, None).expect("vibrancy");
        let blurred = image_filters::blur((sigma(blur), sigma(blur)), TileMode::Clamp, vibrancy, None).expect("blur");
        if !lensed {
            return (blurred, blur);
        }
        let padding = (blur - LENS_HEIGHT * self.scale).max(0.0);
        let mut shader = RuntimeShaderBuilder::new(REFRACTION_EFFECT.with(|e| e.get_or_init(|| effect(REFRACTION)).clone()));
        self.lens(padding, &mut |name, v| shader.set_uniform_float(name, v).unwrap_or_else(|e| panic!("{name}: {e:?}")));
        let lens = image_filters::runtime_shader(&shader, "content", None).expect("lens");
        (image_filters::compose(lens, blurred).expect("glass filter"), padding)
    }

    /// The values of the lens shader.
    fn lens(&self, padding: f32, set: &mut dyn FnMut(&str, &[f32])) {
        set("size", &[self.size.0, self.size.1]);
        set("offset", &[-padding, -padding]);
        let bottom = if self.top_only { 0.0 } else { self.radius };
        set("cornerRadii", &[self.radius, self.radius, bottom, bottom]);
        set("refractionHeight", &[LENS_HEIGHT * self.scale]);
        set("refractionAmount", &[-LENS_AMOUNT * self.scale]);
        set("depthEffect", &[1.0]);
        set("chromaticAberration", &[1.0]);
    }

    /// `Highlight.Default`: a half-dp rim lit from 45 degrees.
    fn highlight_paint(&self) -> Paint {
        let (w, h) = (self.size.0, self.size.1);
        let mut shader = RuntimeShaderBuilder::new(HIGHLIGHT_EFFECT.with(|e| e.get_or_init(|| effect(HIGHLIGHT)).clone()));
        let mut set = |name: &str, v: &[f32]| shader.set_uniform_float(name, v).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        set("size", &[w, h]);
        // Not the panel's radius: `HighlightNode` hands its shader a wrapped shape, which the library then takes for
        // one without corners and gives the largest radius that fits.
        set("cornerRadii", &[w.min(h) / 2.0; 4]);
        set("color", &[1.0, 1.0, 1.0, 1.0]);
        set("angle", &[45.0 * (std::f32::consts::PI / 180.0)]);
        set("falloff", &[1.0]);
        let shader: Option<Shader> = shader.make_shader(&skia_safe::Matrix::default());
        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_style(PaintStyle::Stroke)
            .set_color(Rgba::WHITE.with_alpha(0.5).skia())
            .set_stroke_width((HIGHLIGHT_WIDTH * self.scale).min(w.min(h) / 2.0).ceil() * 2.0)
            .set_mask_filter(MaskFilter::blur(BlurStyle::Normal, HIGHLIGHT_WIDTH / 2.0 * self.scale, None))
            .set_shader(shader);
        paint
    }

    fn shadow_paint(&self) -> Paint {
        let mut paint = Paint::default();
        let (alpha, sigma) = if self.quality == Quality::Off { (0.12, sigma(12.0 * self.scale)) } else { (0.2, SHADOW_RADIUS * self.scale) };
        paint.set_anti_alias(true).set_color(SHADOW.with_alpha(alpha).skia()).set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, None));
        paint
    }

    /// Lets go of the picture, which the next frame makes again.
    pub(crate) fn rest(&self) {
        self.drawn_highlight.take();
    }

    /// Draws the panel at the canvas's origin, which lies at `place` in the window. `content` draws what is on it.
    pub fn draw(&self, canvas: &Canvas, place: (f32, f32), behind: Behind, content: &dyn Fn(&Canvas)) {
        if self.quality == Quality::Off {
            self.draw_solid(canvas, content);
        } else {
            self.draw_shadow(canvas);
            if let Behind::Smooth(shader) = behind {
                self.draw_behind(canvas, place, shader);
            }
            canvas.save();
            canvas.clip_rrect(self.shape, None, true);
            if let Behind::Any(backdrop) = behind {
                self.draw_backdrop(canvas, place, backdrop);
            }
            self.draw_tint(canvas);
            content(canvas);
            canvas.restore();
            self.draw_highlight(canvas);
        }
    }

    /// The shadow, with the panel's own area left out so it never darkens the glass.
    fn draw_shadow(&self, canvas: &Canvas) {
        let radius = SHADOW_RADIUS * self.scale;
        let offset = radius / 6.0;
        canvas.save();
        // As far as Compose's layer for it reaches.
        let bounds = Rect::from_wh((self.size.0 + radius * 4.0).ceil(), (self.size.1 + radius * 4.0 + offset).ceil());
        canvas.clip_rect(bounds.with_offset((-radius * 2.0, -radius * 2.0)), None, false);
        canvas.clip_rrect(self.shape, ClipOp::Difference, true);
        canvas.translate((0.0, offset));
        canvas.draw_rrect(self.shape, &self.shadow);
        canvas.restore();
    }

    /// What blurring wouldn't change is seen through the lens as it is: in one pass, and without a texture for each step.
    fn draw_behind(&self, canvas: &Canvas, place: (f32, f32), behind: &Shader) {
        let behind = behind.with_local_matrix(&Matrix::translate((-place.0, -place.1))).with_color_filter(vibrancy());
        let mut paint = Paint::default();
        if self.quality == Quality::Full {
            let effect = REFRACTION_SMOOTH_EFFECT.with(|e| e.get_or_init(|| effect(REFRACTION_SMOOTH)).clone());
            let mut lens = Uniforms::new(&effect);
            self.lens(0.0, &mut |name, v| lens.set(name, v));
            paint.set_shader(lens.shader(behind));
        } else {
            paint.set_shader(behind);
        }
        paint.set_anti_alias(true);
        canvas.draw_rrect(self.shape, &paint);
    }

    fn draw_backdrop(&self, canvas: &Canvas, place: (f32, f32), backdrop: &dyn Fn(&Canvas)) {
        let (w, h) = (self.size.0, self.size.1);
        let pad = self.padding.trunc();
        hand_back(canvas);
        canvas.save();
        canvas.translate((-pad, -pad));
        canvas.save_layer(&SaveLayerRec::default().bounds(&Rect::from_wh(w.trunc() + pad * 2.0, h.trunc() + pad * 2.0)).paint(&self.backdrop));
        canvas.translate((self.padding - place.0, self.padding - place.1));
        backdrop(canvas);
        canvas.restore();
        canvas.restore();
    }

    fn draw_tint(&self, canvas: &Canvas) {
        let mut tint = Paint::default();
        tint.set_anti_alias(true).set_color(self.tint.skia());
        canvas.draw_rect(Rect::from_wh(self.size.0, self.size.1), &tint);
    }

    fn draw_highlight(&self, canvas: &Canvas) {
        let bounds = Rect::from_wh(self.size.0.ceil() + 2.0, self.size.1.ceil() + 2.0);
        let mut plus = Paint::default();
        plus.set_color(Rgba::WHITE.skia()).set_blend_mode(BlendMode::Plus);
        layer(canvas, &self.drawn_highlight, bounds, 1.0, &plus, &|canvas| {
            canvas.translate((1.0, 1.0));
            canvas.clip_rrect(self.shape, None, true);
            canvas.draw_rrect(self.shape, &self.highlight);
        });
    }

    /// OFF: a near-opaque tint with a hairline and a small shadow; nothing sampled.
    fn draw_solid(&self, canvas: &Canvas, content: &dyn Fn(&Canvas)) {
        canvas.save();
        canvas.translate((0.0, 4.0 * self.scale));
        canvas.draw_rrect(self.shape, &self.shadow);
        canvas.restore();

        canvas.save();
        canvas.clip_rrect(self.shape, None, true);
        self.draw_tint(canvas);
        content(canvas);
        let stroke = (0.5 * self.scale).ceil();
        let mut hairline = Paint::default();
        hairline
            .set_anti_alias(true)
            .set_style(PaintStyle::Stroke)
            .set_stroke_width(stroke)
            .set_color(Rgba::WHITE.with_alpha(HAIRLINE_ALPHA).skia());
        let inner = Rect::from_wh(self.size.0, self.size.1).with_inset((stroke / 2.0, stroke / 2.0));
        let r = (self.radius - stroke / 2.0).max(0.0);
        canvas.draw_rrect(rounded(inner, r, self.top_only), &hairline);
        canvas.restore();
    }
}

/// Whether a kept picture can be drawn here: not if it went with a graphics device that was lost.
pub fn still_there(image: &Image, canvas: &Canvas) -> bool {
    canvas.recording_context().is_none_or(|mut context| image.is_valid(Some(context.as_recorder())))
}

/// Whether a picture comes out on this canvas pixel by pixel as it is.
pub(crate) fn on_whole_pixels(canvas: &Canvas) -> bool {
    let at = canvas.local_to_device_as_3x3();
    at.is_translate() && at.translate_x().fract() == 0.0 && at.translate_y().fract() == 0.0
}

/// What `draw` leaves, all of it in white, on a layer that starts `outset` above and to the left of the origin. The layer is kept in `drawn`
/// for as long as it lies on whole pixels; under a button being pressed or a sheet sliding in it is drawn anew.
fn layer(canvas: &Canvas, drawn: &RefCell<Option<Image>>, bounds: Rect, outset: f32, paint: &Paint, draw: &dyn Fn(&Canvas)) {
    canvas.save();
    canvas.translate((-outset, -outset));
    let whole = on_whole_pixels(canvas);
    let mut drawn = drawn.borrow_mut();
    if whole && !drawn.as_ref().is_some_and(|image| still_there(image, canvas)) {
        let info = ImageInfo::new_a8((bounds.width() as i32, bounds.height() as i32));
        *drawn = canvas.new_surface(&info, Some(&surface_props())).map(|mut surface| {
            draw(surface.canvas());
            surface.image_snapshot()
        });
    }
    match drawn.as_ref().filter(|_| whole) {
        Some(image) => _ = canvas.draw_image(image, (0, 0), Some(paint)),
        None => {
            canvas.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(paint));
            draw(canvas);
            canvas.restore();
        }
    }
    canvas.restore();
}

/// A rectangle with round corners, or only those at the top.
pub(crate) fn rounded(rect: Rect, radius: f32, top_only: bool) -> RRect {
    let bottom = if top_only { 0.0 } else { radius };
    RRect::new_rect_radii(rect, &[(radius, radius).into(), (radius, radius).into(), (bottom, bottom).into(), (bottom, bottom).into()])
}

/// Until Skia is told to draw, every layer holds a texture of its own. After that the next ones take those over.
pub(crate) fn hand_back(canvas: &Canvas) {
    if let Some(mut skia) = canvas.direct_context() {
        // Without sending it off: that is a call into the graphics driver's kernel part, and once per frame will do.
        skia.flush(None);
    }
}

/// `vibrancy()`: saturation 1.5 as a colour matrix.
fn vibrancy() -> skia_safe::ColorFilter {
    let s = 1.5f32;
    let (r, g, b) = (0.213 * (1.0 - s), 0.715 * (1.0 - s), 0.072 * (1.0 - s));
    #[rustfmt::skip]
    let matrix = [
        r + s, g, b, 0.0, 0.0,
        r, g + s, b, 0.0, 0.0,
        r, g, b + s, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    ];
    color_filters::matrix_row_major(&matrix, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, DEFAULT_PALETTE, LIGHT};

    #[test]
    fn tint_stays_between_spec_and_cap() {
        for colors in [DARK, LIGHT] {
            for quality in [Quality::Full, Quality::Reduced, Quality::Off] {
                let a = tint_alpha(quality, colors.is_dark, colors.surface, colors.on_surface, DEFAULT_PALETTE.dominant);
                assert!((0.28..=1.0).contains(&a), "{quality:?}: {a}");
            }
        }
        assert_eq!(tint_alpha(Quality::Full, true, DARK.surface, DARK.on_surface, DEFAULT_PALETTE.dominant), 0.28);
    }
}
