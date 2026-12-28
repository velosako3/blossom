// SPDX-License-Identifier: AGPL-3.0-or-later
//! Album covers: from the network or the disk, decoded at the size they are shown at, and forgotten when out of sight.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use blossom_ui::{palette, theme::Palette, tree::FindImage};
use reqwest::blocking::Client;
use skia_safe::{Data, FilterMode, Image, ImageInfo, MipmapMode, Paint, Rect, SamplingOptions, canvas::SrcRectConstraint, surfaces};
use url::Url;

const THREADS: usize = 4;
/// Of decoded pictures. What is in view stays even if it is more.
const MEMORY: usize = 8 * 1024 * 1024;
const DISK: u64 = 100 * 1024 * 1024;
const RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, PartialEq, Eq, Debug)]
struct Request {
    url: Arc<str>,
    /// Pixels square.
    edge: i32,
}

/// What a worker thread made of a request.
pub struct Loaded {
    request: Request,
    image: Option<Image>,
}

#[derive(Default)]
struct Queue {
    wanted: Vec<Request>,
    busy: Vec<Request>,
    closed: bool,
}

/// Fetches files, and keeps them on the disk.
struct Store {
    client: Client,
    folder: Option<PathBuf>,
}

impl Store {
    fn get(&self, url: &str) -> Option<Data> {
        if url.starts_with("file:") {
            // The cover of a music file, which is on the disk already.
            let path = Url::parse(url).ok()?.to_file_path().ok()?;
            return std::fs::read(path).ok().map(|bytes| Data::new_copy(&bytes));
        }
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        url.hash(&mut hasher);
        let path = self.folder.as_ref().map(|folder| folder.join(format!("{:016x}", hasher.finish())));
        if let Some(bytes) = path.as_ref().and_then(|path| std::fs::read(path).ok()) {
            return Some(Data::new_copy(&bytes));
        }
        let bytes = self.client.get(url).send().and_then(|r| r.error_for_status()?.bytes()).ok()?;
        if let Some(path) = path {
            // Two threads can fetch the same picture for two sizes, so each writes a file of its own.
            let new = path.with_extension(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
            let _ = std::fs::write(&new, &bytes).and_then(|()| std::fs::rename(&new, &path));
        }
        Some(Data::new_copy(&bytes))
    }

    /// Deletes the oldest files until the rest fits.
    fn trim(&self) {
        let Some(entries) = self.folder.as_ref().and_then(|folder| std::fs::read_dir(folder).ok()) else { return };
        let file = |entry: std::io::Result<std::fs::DirEntry>| {
            let entry = entry.ok()?;
            let about = entry.metadata().ok()?;
            Some((about.modified().unwrap_or(SystemTime::UNIX_EPOCH), about.len(), entry.path()))
        };
        let mut files: Vec<_> = entries.filter_map(file).collect();
        files.sort();
        let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
        for (_, size, path) in files {
            if total <= DISK {
                break;
            }
            total -= size;
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The middle of the picture, `edge` pixels square. Coil takes the nearest pixel, and so does this.
fn decode(encoded: Data, edge: i32) -> Option<Image> {
    let image = Image::from_encoded(encoded)?;
    let (w, h) = (image.width() as f32, image.height() as f32);
    let side = w.min(h);
    let middle = Rect::from_xywh((w - side) / 2.0, (h - side) / 2.0, side, side);
    let mut surface = surfaces::raster(&ImageInfo::new_n32_premul((edge, edge), None), None, None)?;
    let nearest = SamplingOptions::new(FilterMode::Nearest, MipmapMode::None);
    let to = Rect::from_iwh(edge, edge);
    surface.canvas().draw_image_rect_with_sampling_options(&image, Some((&middle, SrcRectConstraint::Fast)), to, nearest, &Paint::default());
    Some(surface.image_snapshot())
}

struct Cover {
    edge: i32,
    /// None if it couldn't be had, with the time that was found out.
    image: Result<Image, Instant>,
    used: u64,
}

pub struct Covers {
    covers: HashMap<Rc<str>, Vec<Cover>>,
    bytes: usize,
    frame: u64,
    queue: Arc<(Mutex<Queue>, Condvar)>,
    store: Arc<Store>,
}

impl Covers {
    /// `done` runs on a worker thread; its argument goes to [`Covers::finished`].
    pub fn new(client: Client, folder: Option<PathBuf>, done: impl Fn(Loaded) + Send + Sync + 'static) -> Self {
        if let Some(folder) = &folder {
            let _ = std::fs::create_dir_all(folder);
        }
        let store = Arc::new(Store { client, folder });
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let done = Arc::new(done);
        for i in 0..THREADS {
            let (queue, store, done) = (queue.clone(), store.clone(), done.clone());
            let work = move || {
                if i == 0 {
                    store.trim();
                }
                while let Some(request) = next(&queue) {
                    let image = store.get(&request.url).and_then(|file| decode(file, request.edge));
                    done(Loaded { request, image });
                }
            };
            std::thread::Builder::new().name("covers".into()).stack_size(512 * 1024).spawn(work).expect("a thread for covers");
        }
        Self { covers: HashMap::new(), bytes: 0, frame: 0, queue, store }
    }

    pub fn find(&self, url: &str, edge: i32) -> Option<Image> {
        self.covers.get(url)?.iter().find(|cover| cover.edge == edge)?.image.as_ref().ok().cloned()
    }

    /// Notes what is in view now, and sends for what of it is missing. What was still waiting is forgotten.
    pub fn want(&mut self, in_view: &[(Rc<str>, i32)]) {
        self.frame += 1;
        let mut queue = self.queue.0.lock().expect("covers");
        queue.wanted.clear();
        for (url, edge) in in_view.iter().rev().filter(|(_, edge)| *edge > 0) {
            let known = self.covers.get_mut(url).and_then(|covers| covers.iter_mut().find(|cover| cover.edge == *edge));
            if let Some(cover) = known {
                cover.used = self.frame;
                if cover.image.as_ref().is_ok() || cover.image.as_ref().is_err_and(|at| at.elapsed() < RETRY) {
                    continue;
                }
            }
            if !queue.busy.iter().any(|busy| busy.edge == *edge && *busy.url == **url) {
                queue.wanted.push(Request { url: (&**url).into(), edge: *edge });
            }
        }
        if !queue.wanted.is_empty() {
            self.queue.1.notify_all();
        }
    }

    /// Takes in what a worker loaded. `upload` moves it to the graphics card.
    pub fn finished(&mut self, Loaded { request, image }: Loaded, upload: impl FnOnce(Image) -> Image) {
        self.queue.0.lock().expect("covers").busy.retain(|busy| *busy != request);
        let size = |cover: &Cover| if cover.image.is_ok() { (cover.edge * cover.edge * 4) as usize } else { 0 };
        let cover = Cover { edge: request.edge, image: image.map(upload).ok_or_else(Instant::now), used: self.frame };
        self.bytes += size(&cover);
        let covers = self.covers.entry((&*request.url).into()).or_default();
        if let Some(old) = covers.iter().position(|old| old.edge == request.edge) {
            self.bytes -= size(&covers.swap_remove(old));
        }
        covers.push(cover);
        while self.bytes > MEMORY {
            let old = self.covers.iter().flat_map(|(url, covers)| covers.iter().map(move |c| (c.used, url, c.edge))).min();
            let Some((_, url, edge)) = old.filter(|(used, ..)| *used < self.frame) else { break };
            let url = url.clone();
            let covers = self.covers.get_mut(&url).expect("just found");
            let gone = covers.swap_remove(covers.iter().position(|c| c.edge == edge).expect("just found"));
            self.bytes -= size(&gone);
            if covers.is_empty() {
                self.covers.remove(&url);
            }
        }
    }

    /// Gets some pictures at their sizes, and does something with them, on a thread of its own.
    pub fn with_pictures(&self, wanted: Vec<(String, i32)>, work: impl FnOnce(FindImage) + Send + 'static) {
        let store = self.store.clone();
        let run = move || {
            let found: HashMap<_, _> = wanted.into_iter().filter_map(|(url, edge)| Some((url.clone(), decode(store.get(&url)?, edge)?))).collect();
            work(&|url, _| found.get(&**url).cloned());
        };
        std::thread::Builder::new().name("pictures".into()).spawn(run).expect("a thread for pictures");
    }

    /// The graphics card has lost them all.
    pub fn forget(&mut self) {
        self.covers.clear();
        self.bytes = 0;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Finds the colours of a cover on a thread of its own.
    pub fn palette(&self, url: String, done: impl FnOnce(String, Option<Palette>) + Send + 'static) {
        let store = self.store.clone();
        let work = move || {
            let palette = store.get(&url).and_then(Image::from_encoded).map(|image| palette::extract(&image));
            done(url, palette);
        };
        std::thread::Builder::new().name("palette".into()).spawn(work).expect("a thread for the colours");
    }
}

impl Drop for Covers {
    fn drop(&mut self) {
        self.queue.0.lock().expect("covers").closed = true;
        self.queue.1.notify_all();
    }
}

fn next(queue: &(Mutex<Queue>, Condvar)) -> Option<Request> {
    let mut state = queue.0.lock().expect("covers");
    loop {
        if state.closed {
            return None;
        }
        if let Some(request) = state.wanted.pop() {
            state.busy.push(request.clone());
            return Some(request);
        }
        state = queue.1.wait(state).expect("covers");
    }
}

#[cfg(test)]
mod tests {
    use skia_safe::{Color, EncodedImageFormat};

    use super::*;

    #[test]
    fn a_wide_picture_is_cropped_to_its_middle() {
        let mut surface = surfaces::raster_n32_premul((300, 100)).unwrap();
        surface.canvas().clear(Color::RED);
        surface.canvas().draw_rect(Rect::from_xywh(100.0, 0.0, 100.0, 100.0), &Paint::new(skia_safe::colors::BLUE, None));
        let png = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, None).unwrap();
        let image = decode(png, 50).unwrap();
        let pixels = image.peek_pixels().unwrap();
        assert_eq!((image.width(), image.height()), (50, 50));
        for at in [(0, 0), (49, 49), (25, 25)] {
            assert_eq!(pixels.get_color(at), Color::BLUE);
        }
    }
}
