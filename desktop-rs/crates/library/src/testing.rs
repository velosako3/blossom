// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the tests share.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

use blossom_sources::{ArtistRef, SourceKind, Track, TrackId};
use rusqlite::Connection;

use crate::{Library, NewEntry};

/// Chance that comes out the same in every run.
pub struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, n: usize) -> usize {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }
}

pub fn track(n: usize) -> Track {
    Track {
        id: TrackId::new(SourceKind::YoutubeMusic, &format!("v{n}")),
        title: format!("Song {n}"),
        artists: vec![ArtistRef::named(format!("Artist {n}"))],
        album: None,
        duration_ms: 180_000,
        artwork_url: None,
        explicit: false,
    }
}

pub fn entry(n: usize) -> NewEntry {
    track(n).into()
}

pub struct Device {
    pub library: Library,
    pub clock: Arc<AtomicI64>,
}

pub fn device(id: &str, offset: i64) -> Device {
    let clock = Arc::new(AtomicI64::new(1_800_000_000_000 + offset));
    let wall = clock.clone();
    Device { library: Library::with(Connection::open_in_memory().unwrap(), id, move || wall.load(Relaxed)).unwrap(), clock }
}
