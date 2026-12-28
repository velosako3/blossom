// SPDX-License-Identifier: AGPL-3.0-or-later
//! `ChunkedCipher.kt`: AES-256-GCM in chunks of 64 KiB, so that any place can be read without decrypting the rest.
//!
//! 17 bytes come first: `BLSM`, version 2, the size of a chunk, and 8 random bytes. Then each chunk and its tag of 16
//! bytes. The nonce of a chunk is the random bytes and its number; the number and whether it is the last one are signed
//! too, so chunks can't be swapped and the file can't be cut short.

use std::io::{self, Read, Seek, SeekFrom, Write};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};

pub const CHUNK: usize = 65_536;
pub const TAG: usize = 16;
pub const HEADER: usize = 17;
/// A chunk in the file.
pub const SEALED: usize = CHUNK + TAG;

pub type Prefix = [u8; 8];

pub struct Key(LessSafeKey);

impl Key {
    pub fn new(bytes: &[u8; 32]) -> Self {
        Self(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, bytes).expect("32 bytes")))
    }

    fn seal(&self, prefix: &Prefix, index: u64, last: bool, data: &mut Vec<u8>) {
        self.0.seal_in_place_append_tag(nonce(prefix, index), Aad::from(signed(index, last)), data).expect("a chunk is never too long");
    }

    /// How long the chunk is, now that it can be read, or nothing if it isn't what was written.
    fn open(&self, prefix: &Prefix, index: u64, last: bool, data: &mut [u8]) -> Option<usize> {
        self.0.open_in_place(nonce(prefix, index), Aad::from(signed(index, last)), data).ok().map(|plain| plain.len())
    }
}

fn nonce(prefix: &Prefix, index: u64) -> Nonce {
    let mut bytes = [0; 12];
    bytes[..8].copy_from_slice(prefix);
    // 2^31 chunks of 64 KiB are far beyond any song.
    bytes[8..].copy_from_slice(&u32::try_from(index).expect("a song").to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}

fn signed(index: u64, last: bool) -> [u8; 9] {
    let mut bytes = [0; 9];
    bytes[..8].copy_from_slice(&index.to_be_bytes());
    bytes[8] = last.into();
    bytes
}

fn header(prefix: &Prefix) -> [u8; HEADER] {
    let mut bytes = [0; HEADER];
    bytes[..4].copy_from_slice(b"BLSM");
    bytes[4] = 2;
    bytes[5..9].copy_from_slice(&(CHUNK as u32).to_be_bytes());
    bytes[9..].copy_from_slice(prefix);
    bytes
}

pub fn read_header(mut from: impl Read) -> io::Result<Prefix> {
    let mut bytes = [0; HEADER];
    from.read_exact(&mut bytes)?;
    let prefix = bytes[9..].try_into().expect("8 bytes");
    if bytes == header(&prefix) { Ok(prefix) } else { Err(damaged("not a saved song")) }
}

fn damaged(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Encrypts as the bytes arrive. A full chunk is held back until more shows that it isn't the last, so every chunk in
/// the file is final and a broken download can go on after them.
pub struct Encryptor<'a, W> {
    out: W,
    key: &'a Key,
    prefix: Prefix,
    index: u64,
    pending: Vec<u8>,
}

impl<'a, W: Write> Encryptor<'a, W> {
    pub fn new(mut out: W, key: &'a Key) -> io::Result<Self> {
        let mut prefix = [0; 8];
        aws_lc_rs::rand::fill(&mut prefix).map_err(|_| io::Error::other("no random numbers"))?;
        out.write_all(&header(&prefix))?;
        Ok(Self::go_on(out, key, prefix, 0))
    }

    /// `out` is after the first `index` chunks of a file with this prefix.
    pub fn go_on(out: W, key: &'a Key, prefix: Prefix, index: u64) -> Self {
        Self { out, key, prefix, index, pending: Vec::with_capacity(SEALED) }
    }

    pub fn write(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            if self.pending.len() == CHUNK {
                self.flush(false)?;
            }
            let (now, rest) = data.split_at(data.len().min(CHUNK - self.pending.len()));
            self.pending.extend_from_slice(now);
            data = rest;
        }
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.flush(true)?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn flush(&mut self, last: bool) -> io::Result<()> {
        self.key.seal(&self.prefix, self.index, last, &mut self.pending);
        self.out.write_all(&self.pending)?;
        self.index += 1;
        self.pending.clear();
        Ok(())
    }
}

/// `DecryptingReader.kt`: reads any place of a file, and keeps the chunk it read last.
pub struct Reader<K, F> {
    key: K,
    file: F,
    prefix: Prefix,
    size: u64,
    chunks: u64,
    position: u64,
    /// Which chunk `chunk` holds.
    held: Option<u64>,
    chunk: Vec<u8>,
}

impl<K: std::ops::Deref<Target = Key>, F: Read + Seek> Reader<K, F> {
    pub fn new(key: K, mut file: F) -> io::Result<Self> {
        let size = file.seek(SeekFrom::End(0))?;
        file.rewind()?;
        let prefix = read_header(&mut file)?;
        let body = size - HEADER as u64;
        let chunks = body.div_ceil(SEALED as u64);
        if chunks == 0 || body < chunks * TAG as u64 {
            return Err(damaged("no chunks"));
        }
        Ok(Self { key, file, prefix, size, chunks, position: 0, held: None, chunk: Vec::new() })
    }

    /// Of what was encrypted.
    pub fn length(&self) -> u64 {
        self.size - HEADER as u64 - self.chunks * TAG as u64
    }

    /// Whether the last chunk is there and is the last one.
    pub fn is_whole(&mut self) -> bool {
        self.load(self.chunks - 1).is_ok()
    }

    fn load(&mut self, index: u64) -> io::Result<()> {
        if self.held == Some(index) {
            return Ok(());
        }
        self.held = None;
        let start = HEADER as u64 + index * SEALED as u64;
        let size = (self.size - start).min(SEALED as u64) as usize;
        self.chunk.resize(size, 0);
        self.file.seek(SeekFrom::Start(start))?;
        self.file.read_exact(&mut self.chunk)?;
        let plain = self.key.open(&self.prefix, index, index == self.chunks - 1, &mut self.chunk).ok_or_else(|| damaged("a chunk is not what was written"))?;
        self.chunk.truncate(plain);
        self.held = Some(index);
        Ok(())
    }
}

impl<K: std::ops::Deref<Target = Key>, F: Read + Seek> Read for Reader<K, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.position >= self.length() {
            return Ok(0);
        }
        let index = self.position / CHUNK as u64;
        self.load(index)?;
        let from = &self.chunk[(self.position % CHUNK as u64) as usize..];
        let count = from.len().min(buffer.len());
        buffer[..count].copy_from_slice(&from[..count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl<K: std::ops::Deref<Target = Key>, F: Read + Seek> Seek for Reader<K, F> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.length().checked_add_signed(n),
        };
        self.position = target.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

/// `ChunkedCipherTest.kt`.
#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn noise(length: usize) -> Vec<u8> {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let next = |_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        };
        (0..length).map(next).collect()
    }

    fn key(first: u8) -> Key {
        Key::new(&std::array::from_fn(|i| first.wrapping_add(i as u8 * 5)))
    }

    fn encrypted(plain: &[u8], key: &Key) -> Vec<u8> {
        let mut encryptor = Encryptor::new(Vec::new(), key).unwrap();
        plain.chunks(50_000).for_each(|part| encryptor.write(part).unwrap());
        encryptor.finish().unwrap()
    }

    fn reader(file: Vec<u8>, key: &Key) -> Reader<&Key, Cursor<Vec<u8>>> {
        Reader::new(key, Cursor::new(file)).unwrap()
    }

    fn at(reader: &mut Reader<&Key, Cursor<Vec<u8>>>, place: u64, count: usize) -> io::Result<Vec<u8>> {
        let mut out = vec![0; count];
        reader.seek(SeekFrom::Start(place))?;
        reader.read_exact(&mut out).map(|()| out)
    }

    #[test]
    fn what_goes_in_comes_out_from_any_place() {
        let key = key(1);
        for length in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 1024 * 1024 + 3] {
            let plain = noise(length);
            let file = encrypted(&plain, &key);
            assert_eq!(file.len(), HEADER + length + length.div_ceil(CHUNK).max(1) * TAG);
            let mut reader = reader(file, &key);
            let mut all = Vec::new();
            reader.read_to_end(&mut all).unwrap();
            assert!(all == plain && reader.length() == length as u64 && reader.is_whole(), "{length}");
        }
        let plain = noise(1024 * 1024 + 3);
        let mut reader = reader(encrypted(&plain, &key), &key);
        assert_eq!(at(&mut reader, 70_000, 100).unwrap(), plain[70_000..70_100]);
        assert_eq!(at(&mut reader, CHUNK as u64 - 100, 200).unwrap(), plain[CHUNK - 100..CHUNK + 100]);
    }

    #[test]
    fn damage_is_noticed_where_it_is() {
        let (key, plain) = (key(1), noise(1024 * 1024 + 3));
        let file = encrypted(&plain, &key);
        let mut touched = file.clone();
        touched[HEADER + 2 * SEALED + 10] ^= 1;
        let mut damaged = reader(touched, &key);
        assert!(at(&mut damaged, 2 * CHUNK as u64 + 5, 10).is_err());
        assert_eq!(at(&mut damaged, 5, 10).unwrap(), plain[5..15]);
        // Cut after a whole chunk: that one says it isn't the last.
        let mut cut = reader(file[..HEADER + 3 * SEALED].to_vec(), &key);
        assert!(!cut.is_whole() && at(&mut cut, 2 * CHUNK as u64, 10).is_err());
        assert!(at(&mut cut, 0, 10).is_ok());
        assert!(at(&mut reader(file.clone(), &self::key(2)), 0, 10).is_err());
        for bad in [&file[..HEADER], &file[..HEADER + 10], &file[..5], b"ID3\x04 something else altogether"] {
            assert!(Reader::new(&key, Cursor::new(bad.to_vec())).is_err());
        }
        assert_ne!(file[9..17], [0; 8]);
    }

    #[test]
    fn a_broken_download_goes_on() {
        let (key, plain) = (key(1), noise(4 * CHUNK + 9));
        let whole = 2;
        let mut encryptor = Encryptor::new(Vec::new(), &key).unwrap();
        encryptor.write(&plain[..whole * CHUNK + 77]).unwrap();
        let file = encryptor.out;
        assert_eq!(file.len(), HEADER + whole * SEALED);
        let prefix = read_header(&file[..]).unwrap();
        let mut encryptor = Encryptor::go_on(file, &key, prefix, whole as u64);
        encryptor.write(&plain[whole * CHUNK..]).unwrap();
        let mut all = Vec::new();
        reader(encryptor.finish().unwrap(), &key).read_to_end(&mut all).unwrap();
        assert!(all == plain);
    }

    #[test]
    fn a_file_of_the_kotlin_app_opens() {
        // Written by ChunkedCipher.encrypt.
        let key = key(1);
        let mut reader = reader(include_bytes!("../tests/data/kotlin.blsm").to_vec(), &key);
        let mut all = Vec::new();
        reader.read_to_end(&mut all).unwrap();
        assert!(all.len() == CHUNK + 700 && all.iter().enumerate().all(|(i, byte)| *byte == (i * 7 + i / 256) as u8));
    }
}
