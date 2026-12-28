// SPDX-License-Identifier: AGPL-3.0-or-later
//! A device to talk to: `peer FOLDER` keeps its library there and does what is said on each line. The Kotlin app's
//! `DesktopRsInteropTest` runs it to see that both understand each other.

use std::io::BufRead;
use std::path::Path;

use blossom_library::Library;
use blossom_sources::{SourceKind, Track, TrackId};
use blossom_store::Secrets;
use blossom_sync::{BackendConfig, BackendKind, Controller, Keys, Report};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let folder = std::env::args().nth(1).ok_or("peer FOLDER")?;
    let folder = Path::new(&folder);
    let mut library = Library::open(&folder.join("library.db"), "rust")?;
    let secrets = Secrets::in_file(folder.join("secrets")).into();
    let opener = library.opener().ok_or("no file")?;
    let http = reqwest::blocking::Client::new();
    let device = Controller::new(opener, secrets, http, Keys::default(), "rust", "Rust ✦", |page| println!("browse {page}"), |_| {});
    let said = |report: Report| format!("pushed {} pulled {} {}", report.pushed, report.pulled, report.errors.join("; "));
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let (what, with) = line.split_once(' ').unwrap_or((&line, ""));
        let answer = match what {
            "like" => {
                let track = Track { id: TrackId::new(SourceKind::YoutubeMusic, with), title: format!("Song {with} ✦"), artists: Vec::new(), album: None, duration_ms: 1, artwork_url: None, explicit: true };
                library.like(track).map(|()| "liked".to_owned())?
            }
            "liked" => {
                let mut liked: Vec<String> = library.liked()?.iter().map(|track| track.id.as_str().to_owned()).collect();
                liked.sort();
                liked.join(" ")
            }
            "show" => device.start_pairing().map_or_else(|e| e.to_string(), |shown| format!("{}|{}", shown.link, shown.words.unwrap_or_default())),
            "pair" => device.pair(with).unwrap_or_else(|e| format!("error: {e}")),
            "sync" => said(device.sync(None)),
            "folder" => said(device.sync(Some(&BackendConfig { kind: BackendKind::Folder, location: with.into(), username: String::new() }))),
            _ => "what?".into(),
        };
        println!("{answer}");
    }
    Ok(())
}
