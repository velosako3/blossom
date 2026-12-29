// SPDX-License-Identifier: AGPL-3.0-or-later
//! `BlossomTypography` and single-style paragraphs, set up the way Compose sets up Skia's paragraph module.

use skia_safe::font::Edging;
use skia_safe::font_style::{Slant, Weight, Width};
use skia_bindings::{C_SkFontMgr_makeFromData, SkData, SkFontMgr, SkTypeface};
use skia_safe::textlayout::{FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, RectHeightStyle, RectWidthStyle, TextAlign, TextHeightBehavior, TextStyle, TypefaceFontProvider};
use skia_safe::{Canvas, Data, Font, FontHinting, FontMgr, FontStyle, Rect, SurfaceProps, Typeface};

use crate::color::Rgba;

const INTER: &str = "Inter";
/// What Compose takes for `FontFamily.Monospace`: the first of them the system has.
const MONO: &[&str] = if cfg!(windows) { &["Consolas"] } else { &["Noto Sans Mono", "DejaVu Sans Mono", "Consolas"] };

/// What Compose takes for `FontFamily.Default`, which text gets whose style names no font.
const SYSTEM: &[&str] = if cfg!(windows) { &["Segoe UI", "Arial"] } else { &["Noto Sans", "DejaVu Sans", "Arial"] };

/// One style of the type scale: size and line height in sp, tracking in em. A line height of 0 leaves it to the font.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub weight: i32,
    pub size: f32,
    pub line: f32,
    pub tracking: f32,
    /// Whether the first and last line are as high as the others, with the letters in their middle.
    pub whole: bool,
    pub face: Face,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Face {
    #[default]
    Inter,
    /// A font of the system whose letters are all equally wide.
    Mono,
    /// The system's own.
    System,
}

const fn style(weight: i32, size: f32, line: f32, tracking: f32) -> Type {
    Type { weight, size, line, tracking, whole: false, face: Face::Inter }
}

pub const DISPLAY_LARGE: Type = style(700, 48.0, 54.0, -0.02);
pub const DISPLAY_MEDIUM: Type = style(700, 36.0, 42.0, -0.02);
pub const DISPLAY_SMALL: Type = style(700, 30.0, 38.0, -0.015);
pub const HEADLINE_LARGE: Type = style(700, 28.0, 34.0, -0.01);
pub const HEADLINE_MEDIUM: Type = style(600, 24.0, 30.0, -0.01);
pub const HEADLINE_SMALL: Type = style(600, 20.0, 26.0, 0.0);
pub const TITLE_LARGE: Type = style(600, 20.0, 26.0, -0.005);
pub const TITLE_MEDIUM: Type = style(600, 16.0, 22.0, 0.0);
pub const TITLE_SMALL: Type = style(600, 14.0, 20.0, 0.0);
pub const BODY_LARGE: Type = style(400, 16.0, 24.0, 0.0);
/// What Material gives text without a style of its own.
pub const PLAIN: Type = Type { whole: true, ..BODY_LARGE };
pub const BODY_MEDIUM: Type = style(400, 14.0, 20.0, 0.0);
pub const BODY_SMALL: Type = style(400, 12.0, 16.0, 0.0);
pub const LABEL_LARGE: Type = style(500, 14.0, 18.0, 0.005);
pub const LABEL_MEDIUM: Type = style(500, 12.0, 16.0, 0.01);
pub const LABEL_SMALL: Type = style(500, 11.0, 14.0, 0.02);

/// Properties for every surface text is drawn on. The Skia inside Compose is built to smooth text on Windows with the
/// system's gamma and contrast; the one here isn't, so a surface has to carry them.
#[cfg(windows)]
pub fn surface_props() -> SurfaceProps {
    use skia_safe::{PixelGeometry, SurfacePropsFlags};
    use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory};

    // SAFETY: plain COM calls on interfaces that live until the end of the closure.
    let system = || unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let params = factory.CreateRenderingParams()?;
        windows::core::Result::Ok((params.GetEnhancedContrast(), params.GetGamma()))
    };
    match system() {
        // Skia takes a contrast up to 1 and a gamma below 4.
        Ok((contrast, gamma)) => {
            SurfaceProps::new_with_text_properties(SurfacePropsFlags::empty(), PixelGeometry::Unknown, contrast.clamp(0.0, 1.0), gamma.clamp(0.0, 3.99))
        }
        Err(_) => SurfaceProps::default(),
    }
}

/// Properties for every surface text is drawn on.
#[cfg(not(windows))]
pub fn surface_props() -> SurfaceProps {
    SurfaceProps::default()
}

pub struct Fonts {
    collection: FontCollection,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

/// The font in `bytes`, which stay where they are. `FontMgr::new_from_data` would copy them.
fn face(system: &FontMgr, bytes: &'static [u8]) -> Option<Typeface> {
    // SAFETY: the bytes are there for good. A `FontMgr`, a `Data` and an `Option<Typeface>` are each no more than the
    // pointer to Skia's object (`repr(transparent)`), and `makeFromData` takes over the `Data` it is given.
    unsafe {
        let data = std::mem::transmute::<Data, *mut SkData>(Data::new_bytes(bytes));
        let system = std::mem::transmute::<&FontMgr, &*const SkFontMgr>(system);
        std::mem::transmute::<*mut SkTypeface, Option<Typeface>>(C_SkFontMgr_makeFromData(*system, data, 0))
    }
}

impl Fonts {
    /// Lets go of texts that were laid out before and might be wanted again.
    pub fn forget(&self) {
        self.collection.clone().paragraph_cache_mut().reset();
    }

    /// Inter from the app itself; the system's fonts only for characters Inter lacks.
    pub fn new() -> Self {
        let system = FontMgr::new();
        let mut inter = TypefaceFontProvider::new();
        for bytes in [
            include_bytes!("../../../../core/designsystem/src/commonMain/composeResources/font/inter_regular.ttf").as_slice(),
            include_bytes!("../../../../core/designsystem/src/commonMain/composeResources/font/inter_medium.ttf"),
            include_bytes!("../../../../core/designsystem/src/commonMain/composeResources/font/inter_semibold.ttf"),
            include_bytes!("../../../../core/designsystem/src/commonMain/composeResources/font/inter_bold.ttf"),
        ] {
            let face = face(&system, bytes).expect("bundled Inter");
            inter.register_typeface(face, INTER);
        }
        let mut collection = FontCollection::new();
        collection.set_asset_font_manager(Some(inter.into()));
        collection.set_default_font_manager(system, None);
        Self { collection }
    }

    /// Lays `text` out in at most `max_width` pixels and `max_lines` lines, ellipsized when it doesn't fit.
    #[allow(clippy::too_many_arguments)]
    pub fn lay_out(&self, text: &str, kind: Type, color: Rgba, scale: f32, max_width: f32, max_lines: usize, center: bool) -> Label {
        let mut style = self.paragraph_style(kind, color, scale, max_lines);
        if center {
            style.set_text_align(TextAlign::Center);
        }
        let (mut paragraph, width) = self.paragraph(text, &style, max_width);
        if center && max_width.is_finite() {
            // In the middle of all the room there is.
            paragraph.layout(max_width);
        }
        // Compose puts all of a letter's spacing behind it, and Skia here one half in front. In the middle that evens out.
        Label { width, height: paragraph.height().ceil(), shift: if center { 0.0 } else { -kind.tracking * kind.size * scale / 2.0 }, paragraph }
    }

    pub(crate) fn paragraph_style(&self, kind: Type, color: Rgba, scale: f32, max_lines: usize) -> ParagraphStyle {
        let size = kind.size * scale;
        let mut style = TextStyle::new();
        let families = match kind.face {
            Face::Inter => &[INTER],
            Face::Mono => MONO,
            Face::System => SYSTEM,
        };
        // Lines lower than their letters are as high as those at the top and at the bottom of the text.
        let whole = kind.whole && kind.line > kind.size;
        style
            .set_color(color.skia())
            .set_font_style(font_style(kind))
            .set_font_families(families)
            .set_font_size(size)
            .set_letter_spacing(kind.tracking * size)
            .set_height(self.line_height(kind, size))
            .set_height_override(kind.line > 0.0)
            .set_half_leading(kind.whole)
            .set_font_edging(Edging::AntiAlias)
            .set_font_hinting(if cfg!(windows) { FontHinting::Normal } else { FontHinting::Slight })
            .set_subpixel(true);
        let mut paragraph_style = ParagraphStyle::new();
        paragraph_style
            .set_text_style(&style)
            .set_max_lines(max_lines)
            .set_ellipsis("\u{2026}")
            .set_text_height_behavior(if whole { TextHeightBehavior::All } else { TextHeightBehavior::DisableAll })
            .set_replace_tab_characters(true)
            .set_apply_rounding_hack(false);
        paragraph_style
    }

    /// The text laid out as wide as it needs or may be, and that width.
    pub(crate) fn paragraph(&self, text: &str, style: &ParagraphStyle, max_width: f32) -> (Paragraph, f32) {
        let mut builder = ParagraphBuilder::new(style, &self.collection);
        builder.push_style(style.text_style()).add_text(text);
        let mut paragraph = builder.build();
        paragraph.layout(f32::INFINITY);
        let width = paragraph.max_intrinsic_width().ceil().min(max_width);
        paragraph.layout(width);
        (paragraph, width)
    }

    /// The height of a line in parts of the font's size. Compose measures it against the letters' own height in whole
    /// pixels where that is less, so that a line of 16 px letters, 19.36 px high, is taller by 0.36/19.
    fn line_height(&self, kind: Type, size: f32) -> f32 {
        /// From the top to the bottom of Inter's letters, in parts of its size.
        const INTER_HEIGHT: f32 = (1984.0 + 494.0) / 2048.0;
        let own = match kind.face {
            _ if kind.line == 0.0 => return 1.0,
            Face::Inter => size * INTER_HEIGHT,
            Face::Mono => return kind.line / kind.size,
            Face::System => {
                let face = self.collection.clone().find_typefaces(SYSTEM, font_style(kind)).into_iter().next();
                let Some(face) = face else { return kind.line / kind.size };
                let (_, metrics) = Font::from_typeface(face, size).metrics();
                metrics.descent - metrics.ascent
            }
        };
        kind.line / kind.size * (own / own.round()).max(1.0)
    }

    /// How far Inter reaches above and below its baseline.
    pub(crate) fn metrics(&self, kind: Type, scale: f32) -> (f32, f32) {
        let face = self.collection.clone().find_typefaces(&[INTER], font_style(kind)).into_iter().next();
        let (_, metrics) = Font::from_typeface(face.expect("bundled Inter"), kind.size * scale).metrics();
        (-metrics.ascent, metrics.descent)
    }
}

fn font_style(kind: Type) -> FontStyle {
    FontStyle::new(Weight::from(kind.weight), Width::NORMAL, Slant::Upright)
}

/// Text ready to draw.
pub struct Label {
    paragraph: Paragraph,
    /// This Skia puts half the letter spacing in front of the first letter; the one in Compose puts none there.
    shift: f32,
    pub width: f32,
    pub height: f32,
}

impl Label {
    /// A line of no width before the letter at `at` (in UTF-16 units), or at the end of the text.
    pub fn caret(&self, at: usize) -> Rect {
        let next = self.paragraph.get_rects_for_range(at..at + 1, RectHeightStyle::Max, RectWidthStyle::Tight);
        let before = || self.paragraph.get_rects_for_range(0..at, RectHeightStyle::Max, RectWidthStyle::Tight);
        let line = |x: f32, rect: Rect| Rect::new(x, rect.top, x, rect.bottom);
        let next = next.first().map(|b| line(b.rect.left, b.rect));
        next.or_else(|| before().last().map(|b| line(b.rect.right, b.rect))).unwrap_or(Rect::new(0.0, 0.0, 0.0, self.height))
    }

    /// Between which letters a point is, in UTF-16 units.
    pub fn at(&self, x: f32, y: f32) -> usize {
        self.paragraph.get_glyph_position_at_coordinate((x, y.clamp(0.0, (self.height - 1.0).max(0.0)))).position.max(0) as usize
    }

    /// What a selection of these UTF-16 units covers.
    pub fn covers(&self, range: std::ops::Range<usize>) -> Vec<Rect> {
        self.paragraph.get_rects_for_range(range, RectHeightStyle::Max, RectWidthStyle::Tight).into_iter().map(|b| b.rect).collect()
    }

    pub fn draw(&self, canvas: &Canvas, x: f32, y: f32) {
        self.paragraph.paint(canvas, (x + self.shift, y));
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers are what Compose's `TextLayoutResult` says for the same text and width.
    #[test]
    fn lines_are_where_compose_has_them() {
        let fonts = Fonts::new();
        let words = "Your music from YouTube Music, SoundCloud, untitled and your own files, in one glassy player. No account needed, no ads, nothing tracked.";
        for (kind, baselines, height) in [
            (BODY_LARGE, [15.125, 39.125, 63.140625], 67.0),
            (TITLE_MEDIUM, [15.53125, 37.53125, 60.140625], 64.0),
            (BODY_MEDIUM, [14.012914, 34.012913, 53.623047], 57.0),
        ] {
            let label = fonts.lay_out(words, kind, Rgba::WHITE, 1.0, 464.0, 100, false);
            let found: Vec<f64> = label.paragraph.get_line_metrics().iter().map(|line| line.baseline).collect();
            assert!(found.len() == 3 && found.iter().zip(baselines).all(|(a, b)| (a - b).abs() < 0.001), "{kind:?}: {found:?}");
            assert_eq!(label.height, height, "{kind:?}");
        }
    }
}
