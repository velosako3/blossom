// SPDX-License-Identifier: AGPL-3.0-or-later
//! `BlossomColors`, `ArtworkPalette` and `BlossomTokens`.

use crate::color::Rgba;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub is_dark: bool,
    pub background: Rgba,
    pub surface: Rgba,
    pub on_surface: Rgba,
    pub on_surface_variant: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub outline: Rgba,
    pub error: Rgba,
}

pub const DARK: Colors = Colors {
    is_dark: true,
    background: Rgba::argb(0xFF0B0A10),
    surface: Rgba::argb(0xFF1A1822),
    on_surface: Rgba::argb(0xFFF7F5FA),
    on_surface_variant: Rgba::argb(0xFFC9C4D3),
    accent: Rgba::argb(0xFFFF8AB5),
    on_accent: Rgba::argb(0xFF2B0A18),
    outline: Rgba::argb(0x33FFFFFF),
    error: Rgba::argb(0xFFFF8A80),
};

pub const LIGHT: Colors = Colors {
    is_dark: false,
    background: Rgba::argb(0xFFF3F0F6),
    surface: Rgba::argb(0xFFFBFAFD),
    on_surface: Rgba::argb(0xFF15131B),
    on_surface_variant: Rgba::argb(0xFF4A4556),
    accent: Rgba::argb(0xFFB3265E),
    on_accent: Rgba::WHITE,
    outline: Rgba::argb(0x1F000000),
    error: Rgba::argb(0xFFB3261E),
};

/// Colours taken from the current album art.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dominant: Rgba,
    pub vibrant: Rgba,
    pub muted: Rgba,
    pub on_background: Rgba,
}

/// blossom's own colours, used before any artwork is known.
pub const DEFAULT_PALETTE: Palette = Palette {
    dominant: Rgba::argb(0xFF2A1B3D),
    vibrant: Rgba::argb(0xFFE86A9A),
    muted: Rgba::argb(0xFF3B4A6B),
    on_background: Rgba::WHITE,
};

pub const RADIUS_SMALL: f32 = 12.0;
pub const RADIUS_MEDIUM: f32 = 20.0;
pub const RADIUS_LARGE: f32 = 28.0;
/// A radius no element reaches: the corners become half the shorter side, as with `CircleShape`.
pub const RADIUS_FULL: f32 = f32::INFINITY;
