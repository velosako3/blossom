// SPDX-License-Identifier: AGPL-3.0-or-later
//! The window's content: what there is to show ([`model`]) and how it looks ([`shell`]).

pub mod model;
pub mod screens;
pub mod shell;
/// The app's texts by the names they have in `strings.xml`.
pub mod strings {
    #![allow(dead_code)]
    include!(concat!(env!("OUT_DIR"), "/strings.rs"));
}
