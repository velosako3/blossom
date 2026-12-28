// SPDX-License-Identifier: AGPL-3.0-or-later
//! What blossom looks like: colours, the animated background, liquid glass, text and icons, drawn with Skia.
//! Everything here draws the same calls the Compose app makes, so both give the same pixels.

pub mod background;
pub mod budget;
pub mod color;
pub mod components;
pub mod glass;
pub mod icons;
pub mod lettering;
pub mod motion;
pub mod painter;
pub mod palette;
pub mod text;
pub mod theme;
pub mod tree;
pub mod view;
