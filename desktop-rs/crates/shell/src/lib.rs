// SPDX-License-Identifier: AGPL-3.0-or-later
//! The window's content: what there is to show ([`model`]) and how it looks ([`shell`]).

pub mod import;
pub mod library;
pub mod lyrics;
pub mod model;
pub mod player;
pub mod screens;
pub mod settings;
pub mod sheets;
pub mod shell;
pub mod stats;
pub mod sync;
pub mod unreleased;
pub mod welcome;
pub mod wrapped;
/// The app's texts by the names they have in `strings.xml`.
pub mod strings {
    #![allow(dead_code)]
    include!(concat!(env!("OUT_DIR"), "/strings.rs"));
}
