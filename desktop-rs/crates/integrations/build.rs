// SPDX-License-Identifier: AGPL-3.0-or-later
//! The developer keys, from the git-ignored `secrets.properties` or the environment, as the Kotlin app takes them. A
//! missing one is "" and hides what needs it.

use std::path::Path;

const KEYS: [&str; 6] = [
    "LASTFM_API_KEY", "LASTFM_API_SECRET", "DISCORD_APPLICATION_ID", "GOOGLE_OAUTH_DESKTOP_CLIENT_ID", "GOOGLE_OAUTH_DESKTOP_CLIENT_SECRET", "DROPBOX_APP_KEY",
];

fn main() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../secrets.properties");
    println!("cargo:rerun-if-changed={}", path.display());
    let file = std::fs::read_to_string(&path).unwrap_or_default();
    let in_file = |key: &str| file.lines().filter_map(|line| line.split_once('=')).find(|(name, _)| name.trim() == key).map(|(_, value)| value.trim().to_owned());
    for key in KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        let value = in_file(key).or_else(|| std::env::var(key).ok()).unwrap_or_default();
        println!("cargo:rustc-env=BLOSSOM_{key}={}", value.trim());
    }
    // Only the builds of a release know their commit; others never look for a newer one.
    for key in ["BLOSSOM_COMMIT", "BLOSSOM_BUILT_AT_MS", "BLOSSOM_PUBLIC"] {
        println!("cargo:rerun-if-env-changed={key}");
        println!("cargo:rustc-env={key}={}", std::env::var(key).unwrap_or_default());
    }
}
