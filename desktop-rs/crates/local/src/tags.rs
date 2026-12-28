// SPDX-License-Identifier: AGPL-3.0-or-later
//! `LocalTracks.kt` and `FileLocalLyricsSource.kt`: what is written in a music file.

use std::path::Path;

use aws_lc_rs::digest::{Digest, SHA1_FOR_LEGACY_USE_ONLY, digest};
use blossom_sources::{AlbumRef, ArtistRef, SourceKind, Track, TrackId};
use lofty::config::ParseOptions;
use lofty::error::FileParseError;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::ItemKey;
use url::Url;

fn hex(digest: &Digest) -> String {
    digest.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The same for the same song in another folder or on another device: it is made of what the tags say.
pub fn id(title: &str, artist: &str, album: &str) -> TrackId {
    let norm = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let key = format!("{}|{}|{}", norm(title), norm(artist), norm(album));
    TrackId::new(SourceKind::Local, &hex(&digest(&SHA1_FOR_LEGACY_USE_ONLY, key.as_bytes())))
}

fn open(path: &Path, pictures: bool) -> Result<TaggedFile, FileParseError> {
    let mut options = ParseOptions::new();
    options.read_cover_art(pictures);
    // By what is in it: names lie.
    Probe::open(path)?.options(options).guess_file_type()?.read()
}

fn tag(file: &TaggedFile, key: ItemKey) -> Option<&str> {
    let tags = file.primary_tag().into_iter().chain(file.tags());
    tags.filter_map(|tag| tag.get_string(key)).map(|text| text.trim_matches('\0')).find(|text| !text.trim().is_empty())
}

pub fn read(path: &Path, artwork: &Path) -> Track {
    let file = open(path, true).ok();
    let read = |key| file.as_ref().and_then(|file| tag(file, key)).map(str::to_owned);
    let name = || path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let title = read(ItemKey::TrackTitle).unwrap_or_else(name);
    let artist = read(ItemKey::TrackArtist).unwrap_or_else(|| "Unknown artist".into());
    let album = read(ItemKey::AlbumTitle);
    let id = id(&title, &artist, album.as_deref().unwrap_or_default());
    let picture = file.as_ref().and_then(|file| file.tags().iter().find_map(|tag| tag.pictures().first()));
    Track {
        artwork_url: picture.and_then(|picture| save(picture.data(), &id, artwork)),
        id,
        title,
        artists: vec![ArtistRef::named(artist)],
        album: album.map(|title| AlbumRef { id: None, title }),
        duration_ms: file.map_or(0, |file| file.properties().duration().as_millis() as i64),
        explicit: false,
    }
}

/// Writes the cover to a file whose name changes with it, so that no old one is shown.
fn save(picture: &[u8], id: &TrackId, folder: &Path) -> Option<String> {
    let name = format!("{}-{}.img", id.source_id(), &hex(&digest(&SHA1_FOR_LEGACY_USE_ONLY, picture))[..16]);
    let path = folder.join(name);
    if !path.exists() {
        std::fs::create_dir_all(folder).ok()?;
        std::fs::write(&path, picture).ok()?;
    }
    Url::from_file_path(path).ok().map(Into::into)
}

/// The lyrics kept with a file: `<name>.lrc` next to it, or else its tag. Each is tried until `parse` can read one.
pub fn lyrics<T>(path: &Path, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
    let beside = std::fs::read(path.with_extension("lrc")).ok();
    beside.and_then(|bytes| parse(&String::from_utf8_lossy(&bytes))).or_else(|| {
        let file = open(path, false).ok()?;
        parse(tag(&file, ItemKey::Lyrics).or_else(|| tag(&file, ItemKey::UnsyncLyrics))?)
    })
}
