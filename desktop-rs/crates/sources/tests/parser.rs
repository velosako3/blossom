// SPDX-License-Identifier: AGPL-3.0-or-later
//! The parser against what the Kotlin app's makes of the same recorded answers (`DesktopRsReferenceTest`).

use std::fmt::Write;

use blossom_sources::ytm::{HomeItem, HomeSection, parser};
use blossom_sources::{AlbumSummary, ArtistRef, ArtistSummary, PlaylistSummary, Track};
use serde_json::Value;

const EXPECTED: &str = include_str!("data/ytm.txt");

fn fixture(name: &str) -> Value {
    let path = format!("{}/../../../source/youtubemusic/src/commonTest/resources/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[derive(Default)]
struct Out(String);

fn or_dash<T: ToString>(value: &Option<T>) -> String {
    value.as_ref().map_or("-".into(), T::to_string)
}

fn of(artists: &[ArtistRef]) -> String {
    artists.iter().map(|a| format!("{}={}", or_dash(&a.id), a.name)).collect::<Vec<_>>().join(";")
}

impl Out {
    fn line(&mut self, parts: &[&str]) {
        writeln!(self.0, "{}", parts.join("|").replace('\n', "\\n")).unwrap();
    }

    fn track(&mut self, t: &Track) {
        let album = or_dash(&t.album.as_ref().map(|a| format!("{}={}", or_dash(&a.id), a.title)));
        let (length, explicit) = (t.duration_ms.to_string(), t.explicit.to_string());
        self.line(&["track", t.id.as_str(), &t.title, &of(&t.artists), &album, &length, &or_dash(&t.artwork_url), &explicit]);
    }

    fn album(&mut self, a: &AlbumSummary) {
        self.line(&["album", &a.id, &a.title, &of(&a.artists), &or_dash(&a.year), &or_dash(&a.artwork_url)]);
    }

    fn artist(&mut self, a: &ArtistSummary) {
        self.line(&["artist", &a.id, &a.name, &or_dash(&a.artwork_url)]);
    }

    fn playlist(&mut self, p: &PlaylistSummary) {
        self.line(&["playlist", &p.id, &p.title, &or_dash(&p.author), &or_dash(&p.artwork_url)]);
    }

    fn section(&mut self, s: &HomeSection) {
        self.line(&["section", &s.title, &or_dash(&s.strapline)]);
        for item in &s.items {
            match item {
                HomeItem::Song(t) => self.track(t),
                HomeItem::Album(a) => self.album(a),
                HomeItem::Artist(a) => self.artist(a),
                HomeItem::Playlist(p) => self.playlist(p),
            }
        }
    }
}

#[test]
fn reads_every_answer_like_the_kotlin_app() {
    let mut out = Out::default();
    out.line(&["# search_songs"]);
    parser::search_songs(&fixture("search_songs")).iter().for_each(|t| out.track(t));
    for name in ["search_songs", "artist", "home"] {
        out.line(&[&format!("# search {name}")]);
        let found = parser::search(&fixture(name));
        found.songs.iter().for_each(|t| out.track(t));
        found.albums.iter().for_each(|a| out.album(a));
        found.artists.iter().for_each(|a| out.artist(a));
        found.playlists.iter().for_each(|p| out.playlist(p));
    }
    out.line(&["# home"]);
    parser::home(&fixture("home")).iter().for_each(|s| out.section(s));
    out.line(&["# album"]);
    let page = parser::album("MPREb_7ltM34kr0mH", &fixture("album"));
    out.line(&["page", &page.id, &page.title, &of(&page.artists), &or_dash(&page.year), &or_dash(&page.artwork_url), &or_dash(&page.playlist_id)]);
    page.tracks.iter().for_each(|t| out.track(t));
    out.line(&["# artist"]);
    let page = parser::artist("UCRr1xG_2WIDs18a6cIiCxeA", &fixture("artist"));
    out.line(&["page", &page.id, &page.name, &or_dash(&page.artwork_url), &or_dash(&page.description)]);
    page.top_songs.iter().for_each(|t| out.track(t));
    page.sections.iter().for_each(|s| out.section(s));
    out.line(&["# playlist"]);
    let page = parser::playlist("P", &fixture("playlist_page1"));
    out.line(&["page", &page.id, &page.title, &or_dash(&page.author), &or_dash(&page.artwork_url), &or_dash(&page.continuation)]);
    page.tracks.iter().for_each(|t| out.track(t));
    out.line(&["# continuation"]);
    let (tracks, next) = parser::continuation_tracks(&fixture("playlist_page2"));
    out.line(&["page", &or_dash(&next)]);
    tracks.iter().for_each(|t| out.track(t));
    out.line(&["# next"]);
    parser::watch_queue(&fixture("next")).iter().for_each(|t| out.track(t));

    for (i, (ours, kotlin)) in out.0.lines().zip(EXPECTED.lines()).enumerate() {
        assert_eq!(ours, kotlin, "line {}", i + 1);
    }
    assert_eq!(out.0.lines().count(), EXPECTED.lines().count());
}
