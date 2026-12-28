// SPDX-License-Identifier: AGPL-3.0-or-later
//! What blossom tells other services about what plays, and what GitHub tells it about new versions. All of it is
//! optional, and everything here that uses the network waits for it.

pub mod discord;
pub mod scrobble;
pub mod update;

/// The developer keys of this build; "" for those it doesn't have.
pub mod keys {
    pub const LASTFM_API_KEY: &str = env!("BLOSSOM_LASTFM_API_KEY");
    pub const LASTFM_API_SECRET: &str = env!("BLOSSOM_LASTFM_API_SECRET");
    pub const DISCORD_APPLICATION_ID: &str = env!("BLOSSOM_DISCORD_APPLICATION_ID");
    pub const GOOGLE_CLIENT_ID: &str = env!("BLOSSOM_GOOGLE_OAUTH_DESKTOP_CLIENT_ID");
    pub const GOOGLE_CLIENT_SECRET: &str = env!("BLOSSOM_GOOGLE_OAUTH_DESKTOP_CLIENT_SECRET");
    pub const DROPBOX_APP_KEY: &str = env!("BLOSSOM_DROPBOX_APP_KEY");
}

#[cfg(test)]
mod testing;
