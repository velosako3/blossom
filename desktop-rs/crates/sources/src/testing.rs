// SPDX-License-Identifier: AGPL-3.0-or-later
//! A web server on this computer that answers like the real ones.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use url::Url;

pub struct Request {
    pub url: Url,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, value)| value.as_str())
    }

    pub fn query(&self, name: &str) -> Option<String> {
        self.url.query_pairs().find(|(n, _)| n == name).map(|(_, value)| value.into_owned())
    }
}

pub struct Answer {
    pub status: u16,
    pub location: Option<&'static str>,
    pub body: String,
}

pub fn ok(body: impl Into<String>) -> Answer {
    Answer { status: 200, location: None, body: body.into() }
}

pub fn status(status: u16) -> Answer {
    Answer { status, location: None, body: String::new() }
}

pub struct Server {
    pub base: String,
    pub requests: Arc<Mutex<Vec<Request>>>,
}

/// `answer` gets the server's own address, for answers that contain it. It runs until the tests end.
pub fn serve(answer: impl Fn(&Request, &str) -> Answer + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requests: Arc<Mutex<Vec<Request>>> = Arc::default();
    let (seen, own) = (requests.clone(), base.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(&stream).lines().map_while(Result::ok).take_while(|line| !line.is_empty());
            let Some(first) = lines.next() else { continue };
            let headers = lines.filter_map(|line| line.split_once(": ").map(|(name, value)| (name.to_lowercase(), value.to_owned()))).collect();
            let url = Url::parse(&own).unwrap().join(first.split(' ').nth(1).unwrap()).unwrap();
            let request = Request { url, headers };
            let answer = answer(&request, &own);
            let location = answer.location.map(|to| format!("Location: {to}\r\n")).unwrap_or_default();
            let length = if answer.status == 204 { String::new() } else { format!("Content-Length: {}\r\n", answer.body.len()) };
            // First, so that whoever gets the answer finds the request here.
            seen.lock().unwrap().push(request);
            let _ = write!(stream, "HTTP/1.1 {} x\r\n{location}{length}Connection: close\r\n\r\n{}", answer.status, answer.body);
        }
    });
    Server { base, requests }
}

/// Doesn't go through a proxy.
pub fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().no_proxy().build().unwrap()
}
