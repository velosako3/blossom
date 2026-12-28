// SPDX-License-Identifier: AGPL-3.0-or-later
//! A web server on this computer that gives the same answer to everyone and keeps what it was asked.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};

pub struct Request {
    pub path: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(n, _)| n == name).map_or("", |(_, value)| value)
    }
}

pub fn serve(answer: &'static str) -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (send, requests) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = || {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                line.trim_end().to_owned()
            };
            let path = line().split(' ').nth(1).unwrap().to_owned();
            let headers: Vec<(String, String)> = std::iter::from_fn(|| line().split_once(": ").map(|(name, value)| (name.to_lowercase(), value.to_owned()))).collect();
            let mut request = Request { path, headers, body: String::new() };
            let length = request.header("content-length").parse().unwrap_or(0);
            reader.take(length).read_to_string(&mut request.body).unwrap();
            write!(&stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
            if send.send(request).is_err() {
                return;
            }
        }
    });
    (base, requests)
}

/// Doesn't go through a proxy.
pub fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().no_proxy().build().unwrap()
}
