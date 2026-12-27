// SPDX-License-Identifier: AGPL-3.0-or-later
//! `BlossomTypography` and single-style paragraphs, set up the way Compose sets up Skia's paragraph module.

use skia_safe::font::Edging;
use skia_safe::font_style::{Slant, Weight, Width};
use skia_safe::textlayout::{FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, TextHeightBehavior, TextStyle, TypefaceFontProvider};
use skia_safe::{Canvas, FontHinting, FontMgr, FontStyle, Typeface};

use crate::color::Rgba;

const INTER: &str = "Inter";

/// One style of the type scale: size and line height in sp, tracking in em.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub weight: i32,
    pub size: f32,
    pub line: f32,
    pub tracking: f32,
}

const fn style(weight: i32, size: f32, line: f32, tracking: f32) -> Type {
    Type { weight, size, line, tracking }
}

pub const HEADLINE_MEDIUM: Type = style(600, 24.0, 30.0, -0.01);
pub const TITLE_SMALL: Type = style(600, 14.0, 20.0, 0.0);
pub const BODY_MEDIUM: Type = style(400, 14.0, 20.0, 0.0);
pub const BODY_SMALL: Type = style(400, 12.0, 16.0, 0.0);
pub const LABEL_LARGE: Type = style(500, 14.0, 18.0, 0.005);
pub const LABEL_MEDIUM: Type = style(500, 12.0, 16.0, 0.01);

pub struct Fonts {
    collection: FontCollection,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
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
            let face: Typeface = system.new_from_data(bytes, None).expect("bundled Inter");
            inter.register_typeface(face, INTER);
        }
        let mut collection = FontCollection::new();
        collection.set_asset_font_manager(Some(inter.into()));
        collection.set_default_font_manager(system, None);
        Self { collection }
    }

    /// Lays `text` out in at most `max_width` pixels and `max_lines` lines, ellipsized when it doesn't fit.
    pub fn lay_out(&self, text: &str, kind: Type, color: Rgba, scale: f32, max_width: f32, max_lines: usize) -> Label {
        let size = kind.size * scale;
        let mut style = TextStyle::new();
        style
            .set_color(color.skia())
            .set_font_style(FontStyle::new(Weight::from(kind.weight), Width::NORMAL, Slant::Upright))
            .set_font_families(&[INTER])
            .set_font_size(size)
            .set_letter_spacing(kind.tracking * size)
            .set_height(kind.line / kind.size)
            .set_height_override(true)
            .set_font_edging(Edging::AntiAlias)
            .set_font_hinting(if cfg!(windows) { FontHinting::Normal } else { FontHinting::Slight })
            .set_subpixel(true);
        let mut paragraph_style = ParagraphStyle::new();
        paragraph_style
            .set_text_style(&style)
            .set_max_lines(max_lines)
            .set_ellipsis("\u{2026}")
            .set_text_height_behavior(TextHeightBehavior::DisableAll)
            .set_replace_tab_characters(true)
            .set_apply_rounding_hack(false);
        let mut builder = ParagraphBuilder::new(&paragraph_style, &self.collection);
        builder.push_style(&style).add_text(text);
        let mut paragraph = builder.build();
        paragraph.layout(f32::INFINITY);
        let width = paragraph.max_intrinsic_width().ceil().min(max_width);
        paragraph.layout(width);
        Label { width, height: paragraph.height().ceil(), shift: -kind.tracking * size / 2.0, paragraph }
    }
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
    pub fn draw(&self, canvas: &Canvas, x: f32, y: f32) {
        self.paragraph.paint(canvas, (x + self.shift, y));
    }
}
