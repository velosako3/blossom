// SPDX-License-Identifier: AGPL-3.0-or-later
//! `QueueManager.kt`: order, shuffle, repeat and edits, and nothing else.

use blossom_sources::Track;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Move {
    To(usize),
    Restart,
    End,
}

const RESTART_THRESHOLD_MS: i64 = 3_000;

#[derive(Default)]
pub struct Queue {
    tracks: Vec<Track>,
    current: Option<usize>,
    pub repeat: Repeat,
    shuffled: bool,
    /// The order before shuffling, while shuffled.
    original: Vec<Track>,
}

impl Queue {
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn index(&self) -> Option<usize> {
        self.current
    }

    pub fn shuffled(&self) -> bool {
        self.shuffled
    }

    pub fn current(&self) -> Option<&Track> {
        self.tracks.get(self.current?)
    }

    pub fn set(&mut self, tracks: Vec<Track>, start: usize) {
        self.current = (!tracks.is_empty()).then(|| start.min(tracks.len() - 1));
        self.tracks = tracks;
        self.original.clear();
        self.shuffled = false;
    }

    pub fn jump_to(&mut self, index: usize) {
        if index < self.tracks.len() {
            self.current = Some(index);
        }
    }

    /// Skips the user asks for move on even with repeat one: the button means "next song".
    pub fn next(&mut self, by_user: bool) -> Move {
        let Some(current) = self.current else { return Move::End };
        if self.repeat == Repeat::One && !by_user {
            return Move::To(current);
        }
        let next = if current + 1 < self.tracks.len() {
            current + 1
        } else if self.repeat != Repeat::Off {
            0
        } else {
            return Move::End;
        };
        self.current = Some(next);
        Move::To(next)
    }

    /// The song that follows on its own, without moving there.
    pub fn up_next(&self) -> Option<&Track> {
        match self.repeat {
            Repeat::One => None,
            Repeat::All => self.tracks.get(self.current? + 1).or(self.tracks.first()),
            Repeat::Off => self.tracks.get(self.current? + 1),
        }
    }

    /// More than three seconds in starts the song again; otherwise one back.
    pub fn previous(&mut self, position_ms: i64) -> Move {
        match self.current {
            Some(current @ 1..) if position_ms <= RESTART_THRESHOLD_MS => {
                self.current = Some(current - 1);
                Move::To(current - 1)
            }
            _ => Move::Restart,
        }
    }

    /// Shuffling keeps the current song first; turning it off restores the order.
    pub fn set_shuffle(&mut self, on: bool, seed: u64) {
        if on == self.shuffled {
            return;
        }
        let current = self.current().cloned();
        if on {
            self.original = self.tracks.clone();
            if let Some(index) = self.current {
                self.tracks[..=index].rotate_right(1);
                self.current = Some(0);
            }
            let rest = &mut self.tracks[usize::from(current.is_some())..];
            let mut random = SplitMix(seed);
            for i in (1..rest.len()).rev() {
                rest.swap(i, (random.next() % (i as u64 + 1)) as usize);
            }
        } else {
            let original = std::mem::take(&mut self.original);
            let extra: Vec<Track> = self.tracks.iter().filter(|t| !original.contains(t)).cloned().collect();
            let kept = original.into_iter().filter(|t| self.tracks.contains(t)).collect();
            self.tracks = kept;
            self.tracks.extend(extra);
            self.current = current.and_then(|c| self.tracks.iter().position(|t| *t == c));
        }
        self.shuffled = on;
    }

    pub fn add_next(&mut self, track: Track) {
        self.insert(self.current.map_or(0, |c| c + 1), vec![track]);
    }

    pub fn append(&mut self, tracks: Vec<Track>) {
        self.insert(self.tracks.len(), tracks);
    }

    fn insert(&mut self, at: usize, tracks: Vec<Track>) {
        if self.shuffled {
            self.original.extend(tracks.iter().cloned());
        }
        self.tracks.splice(at..at, tracks);
        if self.current.is_none() && !self.tracks.is_empty() {
            self.current = Some(0);
        }
    }

    pub fn move_track(&mut self, from: usize, to: usize) {
        if from >= self.tracks.len() || to >= self.tracks.len() || from == to {
            return;
        }
        let track = self.tracks.remove(from);
        self.tracks.insert(to, track);
        self.current = self.current.map(|current| match current {
            c if c == from => to,
            c if from < c && c <= to => c - 1,
            c if to <= c && c < from => c + 1,
            c => c,
        });
    }

    pub fn remove(&mut self, index: usize) {
        if index >= self.tracks.len() {
            return;
        }
        let removed = self.tracks.remove(index);
        if let Some(at) = self.original.iter().position(|t| *t == removed) {
            self.original.remove(at);
        }
        self.current = match self.current {
            _ if self.tracks.is_empty() => None,
            Some(current) if index < current => Some(current - 1),
            current => current.map(|c| c.min(self.tracks.len() - 1)),
        };
    }
}

/// Order for shuffling; nothing secret hangs on it.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// `QueueManagerTest.kt`.
#[cfg(test)]
pub mod tests {
    use blossom_sources::{ArtistRef, SourceKind, TrackId};

    use super::*;

    pub fn tracks(count: usize) -> Vec<Track> {
        let track = |i| Track {
            id: TrackId::new(SourceKind::YoutubeMusic, &format!("t{i}")),
            title: format!("Song {i}"),
            artists: vec![ArtistRef::named("Artist")],
            album: None,
            duration_ms: 200_000,
            artwork_url: None,
            explicit: false,
        };
        (0..count).map(track).collect()
    }

    fn queue_at(index: usize, size: usize) -> Queue {
        let mut queue = Queue::default();
        queue.set(tracks(size), index);
        queue
    }

    fn ids(queue: &Queue) -> Vec<&str> {
        queue.tracks().iter().map(|t| t.id.source_id()).collect()
    }

    #[test]
    fn the_end_wraps_ends_or_stays() {
        let next = |repeat, by_user| {
            let mut queue = Queue { repeat, ..queue_at(4, 5) };
            let up_next = queue.up_next().map(|t| t.id.source_id().to_owned());
            (queue.next(by_user), queue.index(), up_next)
        };
        assert_eq!(next(Repeat::All, false), (Move::To(0), Some(0), Some("t0".into())));
        assert_eq!(next(Repeat::Off, false), (Move::End, Some(4), None));
        assert_eq!(next(Repeat::One, false), (Move::To(4), Some(4), None));
        assert_eq!(next(Repeat::One, true), (Move::To(0), Some(0), None));
    }

    #[test]
    fn previous_early_goes_back_late_restarts() {
        assert_eq!(queue_at(2, 5).previous(4_000), Move::Restart);
        assert_eq!(queue_at(2, 5).previous(2_000), Move::To(1));
        assert_eq!(queue_at(0, 5).previous(0), Move::Restart);
    }

    #[test]
    fn shuffle_keeps_the_current_song_first_and_every_song_once() {
        let mut queue = queue_at(3, 10);
        queue.set_shuffle(true, 42);
        assert_eq!((queue.index(), queue.current().unwrap().id.source_id()), (Some(0), "t3"));
        let mut sorted = ids(&queue);
        assert_ne!(sorted[1..], ["t0", "t1", "t2", "t4", "t5", "t6", "t7", "t8", "t9"]);
        sorted.sort_unstable();
        assert_eq!(sorted, ["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9"]);
        let added = tracks(11).pop().unwrap();
        queue.add_next(added);
        assert_eq!(ids(&queue)[1], "t10");
        queue.set_shuffle(false, 0);
        assert_eq!(ids(&queue), ["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "t10"]);
        assert_eq!(queue.index(), Some(3));
    }

    #[test]
    fn edits_keep_the_current_song() {
        let mut queue = queue_at(2, 5);
        queue.move_track(1, 4);
        assert_eq!(ids(&queue), ["t0", "t2", "t3", "t4", "t1"]);
        assert_eq!(queue.index(), Some(1));
        queue.move_track(4, 0);
        assert_eq!((ids(&queue), queue.index()), (vec!["t1", "t0", "t2", "t3", "t4"], Some(2)));
        queue.move_track(2, 4);
        assert_eq!((ids(&queue), queue.index()), (vec!["t1", "t0", "t3", "t4", "t2"], Some(4)));
        queue.remove(0);
        assert_eq!(queue.current().unwrap().id.source_id(), "t2");
        queue.remove(3);
        assert_eq!(queue.current().unwrap().id.source_id(), "t4");
        (0..3).for_each(|_| queue.remove(0));
        assert_eq!((queue.index(), queue.next(true)), (None, Move::End));
        queue.append(tracks(2));
        assert_eq!(queue.index(), Some(0));
    }
}
