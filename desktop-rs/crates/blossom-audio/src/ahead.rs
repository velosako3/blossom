// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reads a song from the network ahead of where it plays, on a thread of its own: a slow answer or a broken connection
//! in the middle of a song is over before anyone hears it.

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use symphonia::core::io::MediaSource;

use crate::http::{CHUNK, HttpStatus};
use crate::note;

/// How many chunks are kept: half a minute and more of nearly everything, and more of files that take more per second.
const CHUNKS: std::ops::RangeInclusive<u64> = 2..=8;
/// Kept behind the place that is read: demuxers go back a little.
const BEHIND: usize = 64 * 1024;
const BLOCK: usize = 32 * 1024;
const SLOW: Duration = Duration::from_secs(2);

struct State {
    data: VecDeque<u8>,
    /// Where `data` begins, and where the next read is.
    from: u64,
    at: u64,
    /// Somewhere else, which the thread hasn't got to yet.
    seek: Option<u64>,
    over: bool,
    error: Option<io::Error>,
    closed: bool,
}

impl State {
    fn end(&self) -> u64 {
        self.from + self.data.len() as u64
    }

    fn left(&self) -> u64 {
        self.end() - self.at
    }
}

pub struct ReadAhead {
    shared: Arc<(Mutex<State>, Condvar)>,
    length: Option<u64>,
}

impl ReadAhead {
    /// `inner` has to be at its beginning.
    pub fn new(inner: impl Read + Seek + Send + 'static, length: Option<u64>) -> io::Result<Self> {
        let chunks = (length.unwrap_or(0) / (8 * CHUNK)).clamp(*CHUNKS.start(), *CHUNKS.end());
        let data = VecDeque::with_capacity((chunks * CHUNK) as usize + BEHIND + 2 * BLOCK);
        let state = State { data, from: 0, at: 0, seek: None, over: false, error: None, closed: false };
        let shared = Arc::new((Mutex::new(state), Condvar::new()));
        let of_thread = shared.clone();
        std::thread::Builder::new().name("audio-read".into()).stack_size(512 * 1024).spawn(move || fetch(inner, &of_thread, (chunks - 1) * CHUNK))?;
        Ok(Self { shared, length })
    }
}

/// Fills up by a whole chunk whenever no more than `low` is left: no answer stays open until the server gives up on it.
fn fetch(mut inner: impl Read + Seek, (state, changed): &(Mutex<State>, Condvar), low: u64) {
    let mut block = vec![0; BLOCK];
    let mut until = 0;
    let mut attempts = 0;
    loop {
        let to = {
            let mut state = state.lock().unwrap();
            loop {
                if state.closed {
                    return;
                }
                if let Some(to) = state.seek {
                    (until, attempts) = (to, 0);
                    break Some(to);
                }
                if !state.over && state.error.is_none() {
                    if state.end() >= until && state.left() <= low {
                        until = state.end() + CHUNK;
                    }
                    if state.end() < until {
                        break None;
                    }
                }
                state = changed.wait(state).unwrap();
            }
        };
        let asked = Instant::now();
        let read = match to {
            Some(to) => inner.seek(SeekFrom::Start(to)).map(|_| 0),
            None => inner.read(&mut block),
        };
        let mut state = state.lock().unwrap();
        if let Some(to) = to {
            // Another seek may wait behind this one.
            state.seek.take_if(|waiting| *waiting == to);
        } else if state.seek.is_some() {
            continue;
        }
        if asked.elapsed() > SLOW {
            note(&format!("the song's server took {:.1} s to answer, with {} KB of it left", asked.elapsed().as_secs_f32(), state.left() / 1024));
        }
        match read {
            Ok(_) if to.is_some() => {}
            Ok(0) => state.over = true,
            Ok(n) => {
                attempts = 0;
                state.data.extend(&block[..n]);
            }
            Err(e) => {
                attempts += 1;
                // An expired address stays so. Otherwise there is time until the song runs out.
                let refused = e.get_ref().and_then(|e| e.downcast_ref::<HttpStatus>()).is_some_and(|status| (400..500).contains(&status.0) && status.0 != 429);
                note(&format!("reading the song failed with {} KB of it left: {e}", state.left() / 1024));
                if refused || to.is_some() || attempts > 1 && state.left() == 0 {
                    state.error = Some(e);
                } else {
                    let wait = Duration::from_millis(250 << attempts.min(4));
                    drop(changed.wait_timeout_while(state, wait, |state| !state.closed && state.seek.is_none() && state.left() > 0).unwrap());
                }
            }
        }
        changed.notify_all();
    }
}

impl Read for ReadAhead {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let (state, changed) = &*self.shared;
        let waits = |state: &mut State| state.seek.is_some() || state.left() == 0 && !state.over && state.error.is_none();
        let mut state: MutexGuard<State> = changed.wait_while(state.lock().unwrap(), waits).unwrap();
        let n = state.left().min(buffer.len() as u64) as usize;
        if n == 0 {
            return state.error.take().map_or(Ok(0), Err);
        }
        let start = (state.at - state.from) as usize;
        let (first, second) = state.data.as_slices();
        let from_first = &first[start.min(first.len())..];
        let split = n.min(from_first.len());
        buffer[..split].copy_from_slice(&from_first[..split]);
        let rest = start.saturating_sub(first.len());
        buffer[split..n].copy_from_slice(&second[rest..rest + n - split]);
        state.at += n as u64;
        let old = (state.at - state.from) as usize;
        if old > BEHIND + BLOCK {
            state.data.drain(..old - BEHIND);
            state.from = state.at - BEHIND as u64;
        }
        changed.notify_all();
        Ok(n)
    }
}

impl Seek for ReadAhead {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (state, changed) = &*self.shared;
        let mut state = state.lock().unwrap();
        let target = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => state.at.checked_add_signed(n),
            SeekFrom::End(n) => self.length.ok_or(io::ErrorKind::Unsupported)?.checked_add_signed(n),
        };
        let target = target.ok_or(io::ErrorKind::InvalidInput)?;
        let here = state.seek.is_none() && (state.from..=state.end()).contains(&target);
        state.at = target;
        if !here {
            state.data.clear();
            (state.from, state.seek, state.over, state.error) = (target, Some(target), false, None);
        }
        changed.notify_all();
        Ok(target)
    }
}

impl MediaSource for ReadAhead {
    fn is_seekable(&self) -> bool {
        self.length.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.length
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().closed = true;
        self.shared.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::*;

    type Trouble = (u64, fn() -> io::Result<usize>);

    /// Counts what is read, and stands still, breaks or refuses at a place.
    struct Flaky {
        data: io::Cursor<Vec<u8>>,
        read: Arc<AtomicU64>,
        trouble: Option<Trouble>,
    }

    impl Read for Flaky {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if let Some((_, trouble)) = self.trouble.take_if(|(at, _)| self.data.position() >= *at) {
                return trouble();
            }
            let n = self.data.read(buffer)?;
            self.read.fetch_add(n as u64, Relaxed);
            Ok(n)
        }
    }

    impl Seek for Flaky {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.data.seek(to)
        }
    }

    fn song(length: u64, trouble: Option<Trouble>) -> (Vec<u8>, ReadAhead, Arc<AtomicU64>) {
        let data: Vec<u8> = (0..length).map(|i| ((i * 31) >> 3) as u8).collect();
        let read = Arc::new(AtomicU64::new(0));
        let inner = Flaky { data: io::Cursor::new(data.clone()), read: read.clone(), trouble };
        (data, ReadAhead::new(inner, Some(length)).unwrap(), read)
    }

    fn settled(read: &AtomicU64) -> u64 {
        loop {
            let before = read.load(Relaxed);
            std::thread::sleep(Duration::from_millis(60));
            if before == read.load(Relaxed) {
                return before;
            }
        }
    }

    #[test]
    fn stays_ahead_and_no_further() {
        let (data, mut ahead, read) = song(CHUNK * 5 + 123, None);
        assert_eq!(settled(&read), 2 * CHUNK);
        let mut some = vec![0; CHUNK as usize + 1];
        ahead.read_exact(&mut some).unwrap();
        assert!(some == data[..some.len()]);
        assert_eq!(settled(&read), 3 * CHUNK);
        let mut rest = Vec::new();
        ahead.read_to_end(&mut rest).unwrap();
        assert!(rest == data[some.len()..]);
    }

    #[test]
    fn goes_anywhere() {
        let (data, mut ahead, read) = song(CHUNK * 6, None);
        let mut ten = [0; 10];
        for at in [CHUNK * 5, 3, CHUNK * 6 - 10, CHUNK, CHUNK + 40_000, CHUNK + 20_000] {
            ahead.seek(SeekFrom::Start(at)).unwrap();
            ahead.read_exact(&mut ten).unwrap();
            assert_eq!(ten, data[at as usize..at as usize + 10], "{at}");
        }
        // The last two were there already.
        let before = settled(&read);
        ahead.seek(SeekFrom::Current(-5)).unwrap();
        ahead.read_exact(&mut ten).unwrap();
        assert_eq!(settled(&read), before);
        assert_eq!(ahead.seek(SeekFrom::End(0)).unwrap(), CHUNK * 6);
        assert_eq!(ahead.read(&mut ten).unwrap(), 0);
    }

    #[test]
    fn a_broken_connection_is_not_noticed() {
        let broken = || Err(io::ErrorKind::ConnectionReset.into());
        let (data, mut ahead, _) = song(CHUNK * 3, Some((CHUNK, broken)));
        let mut all = Vec::new();
        ahead.read_to_end(&mut all).unwrap();
        assert!(all == data);
    }

    #[test]
    fn what_was_read_before_a_refusal_still_plays() {
        let refused = || Err(io::Error::other(HttpStatus(403)));
        let (data, mut ahead, _) = song(CHUNK * 3, Some((CHUNK, refused)));
        let mut all = Vec::new();
        let error = ahead.read_to_end(&mut all).unwrap_err();
        assert!(all == data[..CHUNK as usize]);
        assert_eq!(error.to_string(), "HTTP 403");
    }

    #[test]
    fn a_short_standstill_keeps_nobody_waiting() {
        let slow = || {
            std::thread::sleep(Duration::from_millis(700));
            Err(io::ErrorKind::TimedOut.into())
        };
        let (data, mut ahead, read) = song(CHUNK * 4, Some((CHUNK * 2, slow)));
        settled(&read);
        let mut half = vec![0; CHUNK as usize * 2];
        ahead.read_exact(&mut half[..CHUNK as usize + 1]).unwrap();
        let began = Instant::now();
        ahead.read_exact(&mut half[CHUNK as usize + 1..]).unwrap();
        assert!(began.elapsed() < Duration::from_millis(300), "{:?}", began.elapsed());
        assert!(half == data[..half.len()]);
    }
}
