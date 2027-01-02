// SPDX-License-Identifier: AGPL-3.0-or-later
//! A remote stream as a seekable byte source: `HttpRangeReader.kt`. Every header is sent, and upstream is read in
//! ranges because some googlevideo clients refuse longer reads.

use std::io::{self, Read, Seek, SeekFrom};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::CONTENT_RANGE;
use symphonia::core::io::MediaSource;

pub const CHUNK: u64 = 512 * 1024;

/// A server's refusal, kept inside the [`io::Error`] it causes.
#[derive(Debug)]
pub struct HttpStatus(pub u16);

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}", self.0)
    }
}

impl std::error::Error for HttpStatus {}

pub struct HttpRangeReader {
    client: Client,
    url: String,
    headers: Vec<(String, String)>,
    position: u64,
    total: Option<u64>,
    /// The open response and the offset its last byte has.
    body: Option<(Response, u64)>,
    /// Where the connection last broke with nothing read since.
    broken_at: Option<u64>,
}

impl HttpRangeReader {
    /// Opens the stream and learns its length.
    pub fn open(client: Client, url: String, headers: Vec<(String, String)>) -> io::Result<Self> {
        let mut reader = Self { client, url, headers, position: 0, total: None, body: None, broken_at: None };
        reader.open_chunk()?;
        Ok(reader)
    }

    pub fn client() -> reqwest::Result<Client> {
        Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(30)).pool_max_idle_per_host(1).build()
    }

    fn open_chunk(&mut self) -> io::Result<()> {
        self.body = None;
        let end = self.position + CHUNK - 1;
        let end = self.total.map_or(end, |total| end.min(total - 1));
        let mut request = self.client.get(&self.url).header("Range", format!("bytes={}-{end}", self.position));
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        // Without the address: it is signed, and errors end up in messages.
        let mut response = request.send().map_err(|e| io::Error::other(e.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(io::Error::other(HttpStatus(status.as_u16())));
        }
        let end = if status == StatusCode::PARTIAL_CONTENT {
            let (last, total) = response.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()).and_then(parse_content_range).unwrap_or((end, None));
            self.total = total.or(self.total);
            last
        } else {
            // The server ignored the range: the whole file follows.
            self.total = response.content_length().or(self.total);
            io::copy(&mut response.by_ref().take(self.position), &mut io::sink())?;
            self.total.unwrap_or(u64::MAX) - 1
        };
        self.body = Some((response, end));
        Ok(())
    }
}

/// `bytes 0-1048575/3200000` to the last offset and the total length.
fn parse_content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split_once('-')?.1.parse().ok()?, total.parse().ok()))
}

impl Read for HttpRangeReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if self.total.is_some_and(|total| self.position >= total) {
                self.body = None;
                return Ok(0);
            }
            let Some((response, end)) = &mut self.body else {
                self.open_chunk()?;
                continue;
            };
            if self.position > *end {
                self.body = None;
                continue;
            }
            let room = (*end - self.position + 1).min(buffer.len() as u64) as usize;
            let read = response.read(&mut buffer[..room]);
            if let Ok(n @ 1..) = read {
                self.position += n as u64;
                self.broken_at = None;
                return Ok(n);
            }
            self.body = None;
            // Without a length, the end of the body is the end of the file; with one it was cut short.
            if read.is_ok() && self.total.is_none() {
                return Ok(0);
            }
            // Servers hang up during a long pause. Ask again from here, but only once.
            if self.broken_at.replace(self.position) == Some(self.position) {
                return Err(read.err().unwrap_or(io::ErrorKind::UnexpectedEof.into()));
            }
        }
    }
}

impl Seek for HttpRangeReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.total.ok_or(io::ErrorKind::Unsupported)?.checked_add_signed(n),
        };
        let target = target.ok_or(io::ErrorKind::InvalidInput)?;
        if target != self.position {
            self.body = None;
            self.position = target;
        }
        Ok(target)
    }
}

impl MediaSource for HttpRangeReader {
    fn is_seekable(&self) -> bool {
        self.total.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.total
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;

    /// Serves `data` until the test process ends; `ranges` false ignores the Range header like some servers do.
    fn serve(data: Vec<u8>, ranges: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut range = None;
                let mut token = false;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_ascii_lowercase();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(r) = line.strip_prefix("range: bytes=") {
                        let (a, b) = r.split_once('-').unwrap();
                        range = Some((a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()));
                    }
                    token |= line == "x-token: yes";
                }
                assert!(token, "every request carries the stream's headers");
                let (from, to) = if ranges { range.unwrap() } else { (0, data.len() - 1) };
                let to = to.min(data.len() - 1);
                let head = if ranges {
                    format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\n", data.len())
                } else {
                    "HTTP/1.1 200 OK\r\n".into()
                };
                let _ = write!(stream, "{head}Content-Length: {}\r\nConnection: close\r\n\r\n", to - from + 1);
                let _ = stream.write_all(&data[from..=to]);
            }
        });
        url
    }

    fn open(url: String) -> HttpRangeReader {
        HttpRangeReader::open(HttpRangeReader::client().unwrap(), url, vec![("X-Token".into(), "yes".into())]).unwrap()
    }

    #[test]
    fn reads_across_chunks_and_seeks() {
        let data: Vec<u8> = (0..CHUNK as usize * 2 + 777).map(|i| ((i * 31) >> 3) as u8).collect();
        for ranges in [true, false] {
            let mut reader = open(serve(data.clone(), ranges));
            assert_eq!(reader.byte_len(), Some(data.len() as u64));
            let mut all = Vec::new();
            reader.read_to_end(&mut all).unwrap();
            assert!(all == data);
            reader.seek(SeekFrom::Start(CHUNK - 5)).unwrap();
            let mut ten = [0; 10];
            reader.read_exact(&mut ten).unwrap();
            assert_eq!(ten, data[CHUNK as usize - 5..CHUNK as usize + 5]);
            assert_eq!(reader.seek(SeekFrom::End(0)).unwrap(), data.len() as u64);
            assert_eq!(reader.read(&mut ten).unwrap(), 0);
        }
    }

    #[test]
    fn content_range() {
        assert_eq!(parse_content_range("bytes 5-9/100"), Some((9, Some(100))));
        assert_eq!(parse_content_range("bytes 5-9/*"), Some((9, None)));
        assert_eq!(parse_content_range("5-9"), None);
    }

    /// Answers the first request with a promise of ten bytes and gives four, and the second as asked.
    #[test]
    fn a_connection_that_breaks_is_taken_up_again() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut ranges = Vec::new();
            for body in ["0123", "456789"] {
                let mut stream = listener.accept().unwrap().0;
                let lines = BufReader::new(stream.try_clone().unwrap()).lines().map(|l| l.unwrap().to_ascii_lowercase());
                let lines: Vec<String> = lines.take_while(|l| !l.is_empty()).collect();
                ranges.push(lines.into_iter().find(|l| l.starts_with("range:")).unwrap());
                let from = 10 - if body.len() == 4 { 10 } else { 6 };
                write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-9/10\r\nContent-Length: {}\r\n\r\n{body}", 10 - from).unwrap();
            }
            ranges
        });
        let mut all = String::new();
        open(url).read_to_string(&mut all).unwrap();
        assert_eq!(all, "0123456789");
        assert_eq!(server.join().unwrap(), ["range: bytes=0-524287", "range: bytes=4-9"]);
    }

    #[test]
    fn a_refusal_keeps_its_status() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut stream = listener.accept().unwrap().0;
            BufReader::new(stream.try_clone().unwrap()).lines().take_while(|l| !l.as_ref().unwrap().is_empty()).count();
            write!(stream, "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").unwrap();
        });
        let error = HttpRangeReader::open(HttpRangeReader::client().unwrap(), url, Vec::new()).err().unwrap();
        assert_eq!(crate::Error::from(symphonia::core::errors::Error::IoError(error)).http_status(), Some(403));
    }
}
