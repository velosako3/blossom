// SPDX-License-Identifier: AGPL-3.0-or-later
//! Between the operating system and the app: where frames go, and what is known about the process.

#[cfg(windows)]
mod angle;
#[cfg(windows)]
pub use angle::prepare;
/// Only Windows needs it: elsewhere the window system tells.
#[cfg(any(windows, test))]
pub mod desktop;
pub mod memory;
pub mod process;
pub mod renderer;
