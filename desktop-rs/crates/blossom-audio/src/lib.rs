// SPDX-License-Identifier: AGPL-3.0-or-later
//! Audio without libVLC: an HTTP range reader, symphonia (plus libopus) for decoding, cpal for output.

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
