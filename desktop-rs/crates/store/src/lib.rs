// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the app keeps in files of its own and in the system's keyring, both the way the Kotlin app does.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod keyring;
#[cfg(windows)]
#[path = "windows.rs"]
mod keyring;
mod properties;
mod secrets;

pub use properties::Properties;
pub use secrets::Secrets;
