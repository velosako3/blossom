// SPDX-License-Identifier: AGPL-3.0-or-later
//! `YtmImporter.kt`: everything here plays as it is, so nothing has to be matched.

use super::{Ytm, parser};
use crate::import::{ImportError, ImportedPlaylist, ImportedTrack};
use crate::links::{Kind, Link};
use crate::{PlaylistOrigin, SourceKind, Track, names};

impl Ytm {
    pub fn import(&self, link: &Link) -> Result<ImportedPlaylist, ImportError> {
        let id = link.url.rsplit(['=', '/']).next().unwrap_or_default();
        let (name, description, tracks) = match link.kind {
            Kind::Playlist => {
                let page = self.playlist(id)?;
                (page.title, page.author, page.tracks)
            }
            Kind::Album => {
                let page = self.album(id)?;
                (page.title, Some(names(&page.artists)).filter(|names| !names.trim().is_empty()), page.tracks)
            }
            Kind::Track => {
                let track = parser::watch_queue(&self.client.next(id)?).into_iter().find(|track| track.id.source_id() == id).ok_or(ImportError::NotFound)?;
                (track.title.clone(), None, vec![track])
            }
        };
        let origin = PlaylistOrigin { source: Some(SourceKind::YoutubeMusic), service: "YouTube Music".into(), url: link.url.clone() };
        let imported = |track: Track| ImportedTrack { duration_ms: Some(track.duration_ms).filter(|ms| *ms > 0), ..track.into() };
        Ok(ImportedPlaylist { name, description, origin, tracks: tracks.into_iter().map(imported).collect() })
    }
}
