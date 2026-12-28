// SPDX-License-Identifier: AGPL-3.0-or-later
//! `feature:sync`: the same library on all your devices. Each one appends its operations to files of its own in a place
//! all of them reach, or hands them over on the local network once two devices were paired. The files and the messages
//! are those of the Android and iOS apps.

mod backends;
pub mod codec;
mod controller;
mod crypto;
mod discovery;
mod engine;
mod lan;
pub mod pairing;
#[cfg(test)]
mod testing;

use std::fmt;

pub use backends::{Backend, BackendConfig, BackendKind, Keys};
pub use controller::{Controller, Heard, Pairing, Row, default_name};
pub use engine::{Engine, Report};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Signed out, or signing in was declined: the user has to do it again.
    SignIn,
    /// The other device refused: a wrong secret, an unknown device, or someone else at that address.
    Rejected(String),
    /// This file isn't there.
    Missing(String),
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::SignIn => f.write_str("sign-in required"),
            Self::Missing(path) => write!(f, "not found: {path}"),
            Self::Rejected(why) | Self::Other(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

fn other(e: impl fmt::Display) -> Error {
    Error::Other(e.to_string())
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        other(e)
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // An address can hold what nobody else should see.
        other(e.without_url())
    }
}

impl From<blossom_library::Error> for Error {
    fn from(e: blossom_library::Error) -> Self {
        other(e)
    }
}
