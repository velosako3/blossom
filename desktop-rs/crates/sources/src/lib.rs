// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where music comes from: searching, browsing and finding the stream behind a song.

pub mod model;
pub mod ytm;

pub use model::*;

/// The HTTP client all sources share: `Http.kt`'s limits.
pub fn http_client() -> reqwest::Result<reqwest::blocking::Client> {
    let limit = std::time::Duration::from_secs;
    reqwest::blocking::Client::builder().connect_timeout(limit(15)).timeout(limit(30)).pool_max_idle_per_host(2).build()
}
