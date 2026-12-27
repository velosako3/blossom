// SPDX-License-Identifier: AGPL-3.0-or-later
//! `StreamResolver.kt`: every address is kept until five minutes before it expires.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use blossom_sources::{Error, StreamInfo, TrackId};

#[derive(Debug)]
pub enum Lookup {
    Ready(StreamInfo),
    /// Can't be played at all: move on.
    Unavailable(String),
    /// The lookup failed on the way; the song itself may be fine.
    Failed(String),
}

const EXPIRY_MARGIN: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct StreamCache(Mutex<HashMap<TrackId, StreamInfo>>);

impl StreamCache {
    /// The stored stream, or what `find` comes back with. The lock isn't held meanwhile.
    pub fn resolve(&self, id: &TrackId, find: impl FnOnce() -> Result<StreamInfo, Error>) -> Lookup {
        let fresh = |stream: &StreamInfo| stream.expires_at.is_none_or(|at| SystemTime::now() + EXPIRY_MARGIN < at);
        self.0.lock().unwrap().retain(|_, stream| fresh(stream));
        if let Some(stream) = self.0.lock().unwrap().get(id) {
            return Lookup::Ready(stream.clone());
        }
        match find() {
            Ok(stream) => {
                self.0.lock().unwrap().insert(id.clone(), stream.clone());
                Lookup::Ready(stream)
            }
            Err(Error::Unavailable(why)) => Lookup::Unavailable(why),
            Err(Error::Failed(why)) => Lookup::Failed(why),
        }
    }

    pub fn invalidate(&self, id: &TrackId) {
        self.0.lock().unwrap().remove(id);
    }
}

#[cfg(test)]
mod tests {
    use blossom_sources::SourceKind;

    use super::*;

    #[test]
    fn addresses_are_kept_until_shortly_before_they_expire() {
        let cache = StreamCache::default();
        let id = TrackId::new(SourceKind::YoutubeMusic, "a");
        let ask = |lifetime: u64| {
            let mut asked = false;
            let expires_at = Some(SystemTime::now() + Duration::from_secs(lifetime));
            let stream = StreamInfo { url: "u".into(), headers: Vec::new(), mime_type: "audio/webm".into(), bitrate_kbps: None, expires_at };
            cache.resolve(&id, || {
                asked = true;
                Ok(stream)
            });
            asked
        };
        assert!(ask(3_600));
        assert!(!ask(3_600));
        cache.invalidate(&id);
        assert!(ask(299), "asked anew after the old one failed");
        assert!(ask(3_600), "too close to its end to start with");
        assert!(!ask(3_600));
    }
}
