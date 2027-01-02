// SPDX-License-Identifier: AGPL-3.0-or-later
//! Audio without libVLC: an HTTP range reader, symphonia (plus libopus) for decoding, cpal for output.

mod ahead;
mod decode;
mod equalizer;
mod http;
mod output;
mod voice;

pub use decode::{Decoder, Error};
pub use http::HttpRangeReader;
pub use output::{Player, Stats};
pub use equalizer::Equalizer;
pub use symphonia::core::io::MediaSource;
pub use voice::{Begin, Event, Opened, Opener, Source, Voice};

static NOTE: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

/// Who hears about sound that stopped, slow servers and lost devices.
pub fn use_notes(write: fn(&str)) {
    let _ = NOTE.set(write);
}

fn note(text: &str) {
    if let Some(write) = NOTE.get() {
        write(text);
    }
}
