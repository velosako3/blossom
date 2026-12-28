// SPDX-License-Identifier: AGPL-3.0-or-later
//! `ExplicitVersions.kt`: songs play uncensored. YouTube Music often has a clean and an explicit upload of the same
//! song, and search, imports and radio can land on the clean one. Before a song plays or is saved, its explicit version
//! is looked for (same title, same main artist, same length).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use regex_lite::Regex;

use crate::text::{is_letter, is_number, words};
use crate::{Error, SourceKind, Track, TrackId};

#[derive(Default)]
pub struct ExplicitVersions {
    known: Mutex<HashMap<TrackId, TrackId>>,
}

impl ExplicitVersions {
    /// The explicit version, or the song itself if it is explicit, has none, or the search fails.
    pub fn of(&self, track: &Track, search: impl Fn(&str) -> Result<Vec<Track>, Error>) -> TrackId {
        if track.id.kind() != SourceKind::YoutubeMusic || track.explicit {
            return track.id.clone();
        }
        if let Some(known) = self.known.lock().unwrap().get(&track.id) {
            return known.clone();
        }
        let query = [Some(track.title.as_str()), track.artists.first().map(|artist| artist.name.as_str())];
        let query = query.into_iter().flatten().collect::<Vec<_>>().join(" ");
        // A failure isn't remembered: the next time may work.
        let Ok(found) = search(&query) else { return track.id.clone() };
        let twin = found.into_iter().find(|song| song.explicit && is_same_song(song, track)).map_or_else(|| track.id.clone(), |song| song.id);
        self.known.lock().unwrap().insert(track.id.clone(), twin.clone());
        twin
    }
}

fn plain(text: &str) -> String {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[(\[][^)\]]*\b(clean|explicit|radio edit|edited)\b[^)\]]*[)\]]").unwrap());
    words(&VERSION.replace_all(&text.to_lowercase(), " "), |c| is_letter(c) || is_number(c))
}

/// The same recording: title and main artist match, and the lengths are within 3 seconds, as far as both are known.
fn is_same_song(a: &Track, b: &Track) -> bool {
    let artist = |track: &Track| track.artists.first().map(|artist| plain(&artist.name)).unwrap_or_default();
    let same_length = a.duration_ms <= 0 || b.duration_ms <= 0 || (a.duration_ms - b.duration_ms).abs() <= 3_000;
    plain(&a.title) == plain(&b.title) && artist(a) == artist(b) && same_length
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArtistRef;

    fn song(id: &str, title: &str, duration_ms: i64, explicit: bool) -> Track {
        let artists = vec![ArtistRef::named("Kendrick Lamar")];
        Track { id: TrackId::new(SourceKind::YoutubeMusic, id), title: title.into(), artists, album: None, duration_ms, artwork_url: None, explicit }
    }

    #[test]
    fn a_clean_song_becomes_its_explicit_version_once() {
        let versions = ExplicitVersions::default();
        let clean = song("clean", "HUMBLE. (Clean Version)", 177_000, false);
        let search = |query: &str| {
            assert_eq!(query, "HUMBLE. (Clean Version) Kendrick Lamar");
            Ok(vec![song("clean", "HUMBLE.", 177_000, false), song("live", "HUMBLE.", 200_000, true), song("twin", "HUMBLE.", 178_000, true)])
        };
        assert_eq!(versions.of(&clean, search).source_id(), "twin");
        assert_eq!(versions.of(&clean, |_| panic!("it is known")).source_id(), "twin");
        let explicit = song("x", "HUMBLE.", 0, true);
        assert_eq!(versions.of(&explicit, |_| panic!("it is explicit")).source_id(), "x");
        let other = song("other", "Other", 0, false);
        assert_eq!(versions.of(&other, |_| Err(Error::Failed("no".into()))).source_id(), "other");
        assert_eq!(versions.of(&other, |_| Ok(vec![song("now", "other", 5, true)])).source_id(), "now", "a failure isn't remembered");
    }
}
