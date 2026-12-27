// SPDX-License-Identifier: AGPL-3.0-or-later
//! Downloads and decodes covers away from the UI thread. Only what is on screen is wanted; the rest is forgotten.

use std::sync::{Arc, Condvar, Mutex};

use blossom_m0::covers;
use reqwest::blocking::Client;
use skia_safe::{Data, Image};

const THREADS: usize = 2;

#[derive(Default)]
struct Queue {
    wanted: Vec<Request>,
    /// Handed to a worker and not yet reported to [`Loader::finished`].
    busy: Vec<Request>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Request {
    pub index: usize,
    /// Pixels square.
    pub edge: i32,
}

pub struct Loader {
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

impl Loader {
    /// `done` runs on a worker thread, with no image when the cover could not be loaded.
    pub fn new(client: Client, base: String, done: impl Fn(Request, Option<Image>) + Send + Sync + 'static) -> Self {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let shared = Arc::new((client, base, done));
        for _ in 0..THREADS {
            let (queue, shared) = (queue.clone(), shared.clone());
            std::thread::Builder::new()
                .name("covers".into())
                .stack_size(256 * 1024)
                .spawn(move || {
                    let (client, base, done) = &*shared;
                    loop {
                        let request = next(&queue);
                        let bytes = client.get(format!("{base}/cover/{}", request.index)).send().and_then(|r| r.error_for_status()?.bytes());
                        let image = bytes.ok().and_then(|b| covers::decode(Data::new_copy(&b), request.edge));
                        done(request, image);
                    }
                })
                .expect("cover thread");
        }
        Self { queue }
    }

    /// The UI thread has taken `request`'s result, so it may be asked for again.
    pub fn finished(&self, request: Request) {
        self.queue.0.lock().expect("queue").busy.retain(|r| *r != request);
    }

    /// Replaces what is waiting; `wanted` is in reading order.
    pub fn want(&self, wanted: impl Iterator<Item = Request>) {
        let mut queue = self.queue.0.lock().expect("queue");
        queue.wanted.clear();
        let busy = std::mem::take(&mut queue.busy);
        queue.wanted.extend(wanted.filter(|r| !busy.contains(r)));
        queue.wanted.reverse();
        queue.busy = busy;
        if !queue.wanted.is_empty() {
            self.queue.1.notify_all();
        }
    }
}

fn next(queue: &(Mutex<Queue>, Condvar)) -> Request {
    let mut state = queue.0.lock().expect("queue");
    loop {
        if let Some(request) = state.wanted.pop() {
            state.busy.push(request);
            return request;
        }
        state = queue.1.wait(state).expect("queue");
    }
}
