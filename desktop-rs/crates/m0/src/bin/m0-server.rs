// SPDX-License-Identifier: AGPL-3.0-or-later
//! `m0-server COVERS_DIR AUDIO_FILE PORT`: stands in for the internet. `/cover/N` is a cover, `/audio` the stream; both
//! honour ranges. `/count` says how many different covers were asked for. A process of its own, so its memory isn't counted as the app's. With port 0 it picks a free port,
//! prints it, and quits when its standard input closes, that is, when whoever started it is gone.

use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use blossom_m0::covers;

fn main() -> io::Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let [covers, audio, port] = args.as_slice() else {
        eprintln!("usage: m0-server COVERS_DIR AUDIO_FILE PORT");
        std::process::exit(2);
    };
    let port: u16 = port.to_str().and_then(|p| p.parse().ok()).expect("a port number");
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    if port == 0 {
        println!("{}", listener.local_addr()?.port());
        std::thread::spawn(|| {
            let _ = io::copy(&mut io::stdin(), &mut io::sink());
            std::process::exit(0);
        });
    }
    let files = Arc::new((covers.clone(), audio.clone(), Mutex::new(HashSet::new())));
    for stream in listener.incoming().flatten() {
        let files = files.clone();
        std::thread::spawn(move || {
            let _ = serve(stream, &files.0, &files.1, &files.2);
        });
    }
    Ok(())
}

fn serve(mut stream: TcpStream, covers: &std::path::Path, audio: &std::path::Path, asked: &Mutex<HashSet<usize>>) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    loop {
        let mut request = String::new();
        if reader.read_line(&mut request)? == 0 {
            return Ok(());
        }
        let mut range = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                break;
            }
            if let Some(spec) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                range = spec.trim().split_once('-').and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok())));
            }
        }
        let path = request.split(' ').nth(1).unwrap_or("");
        let file = match path.strip_prefix("/cover/").and_then(|n| n.parse::<usize>().ok()) {
            Some(n) => {
                asked.lock().unwrap().insert(n);
                covers.join(format!("cover_{:03}.jpg", n % covers::COUNT))
            }
            None if path == "/audio" => audio.to_path_buf(),
            None if path == "/count" => {
                let count = asked.lock().unwrap().len().to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{count}", count.len())?;
                continue;
            }
            None => {
                stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
                continue;
            }
        };
        let data = std::fs::read(file)?;
        let last = data.len() - 1;
        match range {
            Some((from, to)) if from <= last => {
                let to = to.unwrap_or(last).min(last);
                write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\n\r\n", data.len(), to - from + 1)?;
                stream.write_all(&data[from..=to])?;
            }
            Some(_) => write!(stream, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\n\r\n", data.len())?,
            None => {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", data.len())?;
                stream.write_all(&data)?;
            }
        }
    }
}
