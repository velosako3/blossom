// SPDX-License-Identifier: AGPL-3.0-or-later
//! The playlists of HLS streams, as SoundCloud serves some songs: the parts of a song, one after the other, are one file.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use regex_lite::Regex;
use reqwest::blocking::{Client, RequestBuilder, Response};
use url::Url;

use crate::StreamInfo;

/// What a stream of this kind is called in [`crate::StreamInfo::mime_type`].
pub fn is_playlist(mime_type: &str) -> bool {
    mime_type.to_ascii_lowercase().contains("mpegurl")
}

#[derive(Debug, PartialEq)]
enum Playlist {
    /// The same song in several qualities: the address of the first.
    Variant(String),
    /// The addresses of all parts, the one that starts the file first.
    Parts { addresses: Vec<String>, duration_ms: i64 },
}

/// Reads the playlist that came from `base`.
fn parse(base: &str, text: &str) -> Result<Playlist, &'static str> {
    static MAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"URI="([^"]+)""#).unwrap());
    let base = Url::parse(base).map_err(|_| "a playlist without an address")?;
    let resolve = |address: &str| base.join(address).map_or_else(|_| address.to_owned(), String::from);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let start = |tag: &str| lines.iter().position(|line| line.starts_with(tag));
    if let Some(at) = start("#EXT-X-STREAM-INF") {
        let address = lines[at + 1..].iter().find(|line| !line.starts_with('#')).ok_or("a variant without an address")?;
        return Ok(Playlist::Variant(resolve(address)));
    }
    // Better nothing than noise, or a whole file for every part.
    if lines.iter().any(|line| line.starts_with("#EXT-X-KEY") && !line.contains("METHOD=NONE")) {
        return Err("the stream is encrypted");
    }
    if start("#EXT-X-BYTERANGE").is_some() {
        return Err("the parts of the stream are ranges of a file");
    }
    let first = start("#EXT-X-MAP").and_then(|at| MAP.captures(lines[at])).map(|found| resolve(&found[1]));
    let mut parts: Vec<String> = lines.iter().filter(|line| !line.starts_with('#')).map(|line| resolve(line)).collect();
    if parts.is_empty() {
        return Err("an empty playlist");
    }
    parts.splice(0..0, first);
    let length = |line: &&str| line.strip_prefix("#EXTINF:")?.split(',').next()?.trim().parse::<f64>().ok();
    let duration_ms = lines.iter().filter_map(length).map(|seconds| (seconds * 1000.0) as i64).sum();
    Ok(Playlist::Parts { addresses: parts, duration_ms })
}

/// How many parts are asked for their size at once.
const ASKING: usize = 8;

/// A song served in parts, as one file that can be read from any place: `HlsReader.kt`.
pub struct Reader {
    client: Client,
    headers: Vec<(String, String)>,
    /// The address of each part, and where it ends in the whole.
    parts: Vec<(String, u64)>,
    duration_ms: i64,
    position: u64,
    /// What is left of the part that is being read.
    body: Option<Response>,
    /// Where the connection last broke with nothing read since.
    broken_at: Option<u64>,
}

fn failed(e: reqwest::Error) -> io::Error {
    // The address is signed, and errors end up in messages.
    io::Error::other(e.without_url())
}

impl Reader {
    /// Reads the playlist and asks how long each part is.
    pub fn open(client: Client, stream: &StreamInfo) -> io::Result<Self> {
        let mut reader = Self { client, headers: stream.headers.clone(), parts: Vec::new(), duration_ms: 0, position: 0, body: None, broken_at: None };
        let mut address = stream.url.clone();
        for _ in 0..3 {
            let text = reader.with_headers(reader.client.get(&address)).send().and_then(Response::error_for_status).and_then(Response::text).map_err(failed)?;
            match parse(&address, &text).map_err(io::Error::other)? {
                Playlist::Variant(variant) => address = variant,
                Playlist::Parts { addresses: parts, duration_ms } => {
                    let mut end = 0;
                    reader.duration_ms = duration_ms;
                    let sizes = reader.sizes(&parts)?;
                    reader.parts = parts.into_iter().zip(sizes).map(|(part, size)| { end += size; (part, end) }).collect();
                    return Ok(reader);
                }
            }
        }
        Err(io::Error::other("a playlist that only leads to others"))
    }

    pub fn length(&self) -> u64 {
        self.parts.last().map_or(0, |(_, end)| *end)
    }

    pub fn duration_ms(&self) -> i64 {
        self.duration_ms
    }

    fn with_headers(&self, request: RequestBuilder) -> RequestBuilder {
        // The sizes have to be those of the bytes that are read.
        self.headers.iter().fold(request.header("Accept-Encoding", "identity"), |request, (name, value)| request.header(name, value))
    }

    fn sizes(&self, parts: &[String]) -> io::Result<Vec<u64>> {
        let next = AtomicUsize::new(0);
        let work = || {
            let mut found = Vec::new();
            while let Some((i, part)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, parts.get(i)?))) {
                found.push((i, self.size(part)?));
            }
            Ok(found)
        };
        let found: io::Result<Vec<Vec<(usize, u64)>>> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..ASKING.min(parts.len())).map(|_| scope.spawn(work)).collect();
            threads.into_iter().map(|thread| thread.join().unwrap_or_else(|_| Err(io::ErrorKind::Other.into()))).collect()
        });
        let mut sizes = vec![0; parts.len()];
        found?.into_iter().flatten().for_each(|(i, size)| sizes[i] = size);
        Ok(sizes)
    }

    fn size(&self, part: &str) -> io::Result<u64> {
        let number = |response: &Response, name| response.headers().get(name).and_then(|value| value.to_str().ok()?.rsplit('/').next()?.parse::<u64>().ok());
        let answer = self.with_headers(self.client.head(part)).send().map_err(failed)?;
        if let Some(size) = number(&answer, "Content-Length").filter(|size| answer.status().is_success() && *size > 0) {
            return Ok(size);
        }
        // One byte tells the size too.
        let answer = self.with_headers(self.client.get(part)).header("Range", "bytes=0-0").send().map_err(failed)?;
        number(&answer, "Content-Range").ok_or_else(|| io::Error::other("a part of unknown size"))
    }

    /// The part that is being read and where it begins and ends.
    fn part(&self) -> (usize, u64, u64) {
        let i = self.parts.partition_point(|(_, end)| *end <= self.position);
        (i, i.checked_sub(1).map_or(0, |before| self.parts[before].1), self.parts[i].1)
    }

    fn ask(&self, part: usize, from: u64) -> io::Result<Response> {
        let mut request = self.with_headers(self.client.get(&self.parts[part].0));
        if from > 0 {
            request = request.header("Range", format!("bytes={from}-"));
        }
        let mut response = request.send().and_then(Response::error_for_status).map_err(failed)?;
        if response.status() != 206 {
            // The whole part came.
            io::copy(&mut response.by_ref().take(from), &mut io::sink())?;
        }
        Ok(response)
    }
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.position >= self.length() {
            return Ok(0);
        }
        loop {
            let (part, start, end) = self.part();
            let mut body = match self.body.take() {
                Some(body) => body,
                None => self.ask(part, self.position - start)?,
            };
            let room = (end - self.position).min(buffer.len() as u64) as usize;
            match body.read(&mut buffer[..room]) {
                Ok(count @ 1..) => {
                    self.position += count as u64;
                    self.broken_at = None;
                    self.body = (self.position < end).then_some(body);
                    return Ok(count);
                }
                // Servers hang up during a long pause. Asked again from here, but only once.
                result if self.broken_at.replace(self.position) == Some(self.position) => return Err(result.err().unwrap_or(io::ErrorKind::UnexpectedEof.into())),
                _ => {}
            }
        }
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.length().checked_add_signed(n),
        };
        let target = target.ok_or(io::ErrorKind::InvalidInput)?;
        if target != self.position {
            self.body = None;
            self.position = target;
        }
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{client, ok, serve, status};

    #[test]
    fn the_parts_are_one_file() {
        let server = serve(|request, base| match request.url.path() {
            "/master" => ok("#EXT-X-STREAM-INF:X\nlist"),
            "/list" => ok(format!("#EXT-X-MAP:URI=\"init\"\n{base}/a\nb\nc")),
            "/init" => ok("INIT-"),
            "/a" => ok("aaaaaaaaaa"),
            "/b" => ok("0123456789"),
            "/c" => ok("cc"),
            _ => status(404),
        });
        let stream = |path: &str| StreamInfo { url: format!("{}{path}", server.base), headers: Vec::new(), mime_type: String::new(), bitrate_kbps: None, expires_at: None };
        let mut reader = Reader::open(client(), &stream("/master")).unwrap();
        assert_eq!(reader.length(), 27);
        let mut all = String::new();
        reader.read_to_string(&mut all).unwrap();
        assert_eq!(all, "INIT-aaaaaaaaaa0123456789cc");
        // Within a part of a server that knows no ranges.
        reader.seek(SeekFrom::Start(18)).unwrap();
        let mut few = [0; 9];
        reader.read_exact(&mut few).unwrap();
        assert_eq!(&few, b"3456789cc");
        assert_eq!((reader.seek(SeekFrom::End(0)).unwrap(), reader.read(&mut few).unwrap()), (27, 0));
        assert!(Reader::open(client(), &stream("/nowhere")).is_err());
    }

    #[test]
    fn playlists() {
        let at = "https://cdn/x/list.m3u8?sig=1";
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n\nhigh/a.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=0\nlow.m3u8";
        assert_eq!(parse(at, master), Ok(Playlist::Variant("https://cdn/x/high/a.m3u8".into())));
        let parts = "#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:9.9,\nhttps://other/1.m4s\n#EXTINF:3,\n/2.m4s\n#EXT-X-ENDLIST";
        assert_eq!(parse(at, parts), Ok(Playlist::Parts { addresses: vec!["https://cdn/x/init.mp4".into(), "https://other/1.m4s".into(), "https://cdn/2.m4s".into()], duration_ms: 12_900 }));
        for refused in ["#EXTM3U", "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n1.ts", "#EXT-X-BYTERANGE:5@0\n1.ts"] {
            assert!(parse(at, refused).is_err(), "{refused}");
        }
    }
}
