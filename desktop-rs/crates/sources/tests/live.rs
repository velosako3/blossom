// SPDX-License-Identifier: AGPL-3.0-or-later
//! Asks YouTube Music for real: `cargo test -p blossom-sources --test live -- --ignored --nocapture`.

use std::time::Instant;

use blossom_sources::ytm::Ytm;
use blossom_sources::{AudioQuality, SearchFilter};

fn ytm() -> Ytm {
    Ytm::new(blossom_sources::http_client().unwrap(), Box::new(|| None))
}

#[test]
#[ignore = "needs the network"]
fn searches_and_browses() {
    let ytm = ytm();
    let songs = ytm.search("Daft Punk One More Time", SearchFilter::Songs).unwrap().songs;
    println!("{} songs, first {} by {}", songs.len(), songs[0].title, songs[0].artist_names());
    assert!(songs.len() > 5);
    let albums = ytm.search("Daft Punk Discovery", SearchFilter::Albums).unwrap().albums;
    let album = ytm.album(&albums[0].id).unwrap();
    println!("{} has {} songs", album.title, album.tracks.len());
    assert!(!album.tracks.is_empty());
    assert!(!ytm.home().unwrap().is_empty());
    assert!(ytm.radio(&songs[0].id).unwrap().len() > 5);
}

#[test]
#[ignore = "needs the network, *.googlevideo.com included"]
fn finds_a_stream_that_plays() {
    let ytm = ytm();
    let song = ytm.search("Blinding Lights The Weeknd", SearchFilter::Songs).unwrap().songs.remove(0);
    let started = Instant::now();
    let stream = ytm.stream(&song.id, AudioQuality::High).unwrap();
    println!("{} {:?} kbps after {:?}, {} headers", stream.mime_type, stream.bitrate_kbps, started.elapsed(), stream.headers.len());
}
