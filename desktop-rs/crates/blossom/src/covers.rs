// SPDX-License-Identifier: AGPL-3.0-or-later
//! Album covers: from the network or the disk, decoded at the size they are shown at, and forgotten when out of sight.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use blossom_ui::{palette, theme::Palette, tree::FindImage};
use reqwest::blocking::Client;
use skia_safe::{
    AlphaType, Codec, ColorType, Data, EncodedImageFormat, FilterMode, Image, ImageInfo, MipmapMode, Paint, Rect, SamplingOptions, canvas::SrcRectConstraint, codec::EncodedOrigin,
    images, surfaces,
};
use url::Url;

use crate::log;

const THREADS: usize = 4;
/// Of decoded pictures. What is in view stays even if it is more.
const MEMORY: usize = 8 * 1024 * 1024;
const DISK: u64 = 100 * 1024 * 1024;
/// Until a cover that couldn't be had is asked for again, twice as long after each time.
const RETRY: Duration = Duration::from_secs(2);
const RETRIES_APART: u32 = 5;
/// The Kotlin app's, from its HTTP library: some servers refuse whoever doesn't say.
const USER_AGENT: &str = "ktor-client";

#[derive(Clone, PartialEq, Eq, Debug)]
struct Request {
    url: Arc<str>,
    /// Pixels square.
    edge: i32,
}

/// What a worker thread made of a request.
pub struct Loaded {
    request: Request,
    image: Result<Image, String>,
}

#[derive(Default)]
struct Queue {
    wanted: Vec<Request>,
    busy: Vec<Request>,
    closed: bool,
}

/// Another address for a cover that can't be had at its own.
type Other = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Fetches files, and keeps them on the disk.
struct Store {
    client: Client,
    folder: Option<PathBuf>,
    other: Other,
}

impl Store {
    fn get(&self, url: &str) -> Result<Data, String> {
        let found = self.get_at(url, url);
        found.or_else(|e| self.other(url).map_or(Err(e), |other| self.get_at(&other, url)))
    }

    fn other(&self, url: &str) -> Option<String> {
        (self.other)(url).filter(|other| other != url)
    }

    /// Where a cover is kept. The signature at the end of an address is another one every time.
    fn place(&self, url: &str) -> Option<PathBuf> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        let (path, _) = url.split_once('?').filter(|(path, _)| path.contains("/object/sign/")).unwrap_or((url, ""));
        path.hash(&mut hasher);
        self.folder.as_ref().map(|folder| folder.join(format!("{:016x}", hasher.finish())))
    }

    /// Reads `url`, and keeps it as what is at `known_as`.
    fn get_at(&self, url: &str, known_as: &str) -> Result<Data, String> {
        if url.starts_with("file:") {
            // The cover of a music file, which is on the disk already.
            let path = Url::parse(url).ok().and_then(|url| url.to_file_path().ok()).ok_or("not a path here")?;
            return std::fs::read(path).map(|bytes| Data::new_copy(&bytes)).map_err(|e| e.to_string());
        }
        let path = self.place(known_as);
        if let Some(bytes) = path.as_ref().and_then(|path| std::fs::read(path).ok()).filter(|bytes| is_picture(bytes)) {
            return Ok(Data::new_copy(&bytes));
        }
        let answer = self.client.get(url).header("User-Agent", USER_AGENT).send().and_then(|answer| answer.error_for_status()?.bytes());
        // Without the address, which may be signed.
        let bytes = answer.map_err(|e| e.without_url().to_string())?;
        if !is_picture(&bytes) {
            return Err(format!("{} bytes that are no picture this app can read", bytes.len()));
        }
        if let Some(path) = path {
            // Two threads can fetch the same picture for two sizes, so each writes a file of its own.
            let new = path.with_extension(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
            let _ = std::fs::write(&new, &bytes).and_then(|()| std::fs::rename(&new, &path));
        }
        Ok(Data::new_copy(&bytes))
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

fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

fn is_picture(bytes: &[u8]) -> bool {
    // SAFETY: the data doesn't outlive this line, and the bytes do.
    is_webp(bytes) || Codec::from_data(unsafe { Data::new_bytes(bytes) }).is_some()
}

/// The whole picture. Skia as it is built here has no WebP.
fn picture(encoded: Data) -> Option<Image> {
    if !is_webp(encoded.as_bytes()) {
        return Image::from_encoded(encoded);
    }
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(encoded.as_bytes())).ok()?;
    decoder.set_memory_limit(64 * 1024 * 1024);
    let (w, h) = decoder.dimensions();
    let mut pixels = vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut pixels).ok()?;
    let opaque = !decoder.has_alpha();
    if opaque {
        pixels = pixels.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect();
    }
    let info = ImageInfo::new((w as i32, h as i32), ColorType::RGBA8888, if opaque { AlphaType::Opaque } else { AlphaType::Unpremul }, None);
    images::raster_from_data(&info, Data::new_copy(&pixels), w as usize * 4)
}

/// The middle of the picture, `edge` pixels square. Coil takes the nearest pixel, and so does this.
fn decode(encoded: Data, edge: i32) -> Option<Image> {
    by_rows(&encoded, edge).or_else(|| shrink(&picture(encoded)?, edge))
}

fn shrink(image: &Image, edge: i32) -> Option<Image> {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let side = w.min(h);
    let middle = Rect::from_xywh((w - side) / 2.0, (h - side) / 2.0, side, side);
    let mut surface = surfaces::raster(&ImageInfo::new_n32_premul((edge, edge), None), None, None)?;
    let nearest = SamplingOptions::new(FilterMode::Nearest, MipmapMode::None);
    let to = Rect::from_iwh(edge, edge);
    surface.canvas().draw_image_rect_with_sampling_options(image, Some((&middle, SrcRectConstraint::Fast)), to, nearest, &Paint::default());
    Some(surface.image_snapshot())
}

/// The same for a JPEG without ever having all of it in memory: a big cover takes tens of megabytes.
fn by_rows(encoded: &Data, edge: i32) -> Option<Image> {
    let mut codec = Codec::from_data(encoded.clone()).filter(|codec| codec.encoded_format() == EncodedImageFormat::JPEG && codec.origin() == EncodedOrigin::TopLeft)?;
    let (w, h) = (codec.dimensions().width, codec.dimensions().height);
    let (side, edge) = (w.min(h), edge.max(1));
    let info = ImageInfo::new((w, h), ColorType::N32, AlphaType::Opaque, codec.info().color_space());
    (codec.start_scanline_decode(&info, None) == skia_safe::codec::Result::Success).then_some(())?;
    // The pixel under the middle of each one that is wanted; of two, Skia takes the first.
    let from = |at: i32, all: i32| (((at as f32 + 0.5) * (side as f32 / edge as f32) + (all - side) as f32 / 2.0 - 1.0 / 1024.0) as i32).clamp(0, all - 1);
    let columns: Vec<usize> = (0..edge).map(|x| from(x, w) as usize * 4).collect();
    let mut row = vec![0; w as usize * 4];
    let mut pixels = Vec::with_capacity((edge * edge * 4) as usize);
    let mut read = 0;
    for y in 0..edge {
        let wanted = from(y, h);
        while read <= wanted {
            (codec.get_scanlines(&mut row, 1, w as usize * 4) == 1).then_some(())?;
            read += 1;
        }
        columns.iter().for_each(|&x| pixels.extend_from_slice(&row[x..x + 4]));
    }
    let info = ImageInfo::new_n32_premul((edge, edge), None);
    images::raster_from_data(&info, Data::new_copy(&pixels), edge as usize * 4)
}

struct Cover {
    edge: i32,
    /// Or else when to ask again, and how often that was for nothing.
    image: Result<Image, (Instant, u32)>,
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
    /// `other` knows another address for some covers that can't be had at theirs.
    pub fn new(client: Client, folder: Option<PathBuf>, other: impl Fn(&str) -> Option<String> + Send + Sync + 'static, done: impl Fn(Loaded) + Send + Sync + 'static) -> Self {
        if let Some(folder) = &folder {
            let _ = std::fs::create_dir_all(folder);
        }
        let store = Arc::new(Store { client, folder, other: Box::new(other) });
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let done = Arc::new(done);
        for i in 0..THREADS {
            let (queue, store, done) = (queue.clone(), store.clone(), done.clone());
            let work = move || {
                if i == 0 {
                    store.trim();
                }
                while let Some(request) = next(&queue) {
                    let found = store.get(&request.url).and_then(|file| decode(file, request.edge).ok_or("a damaged picture".into()));
                    done(Loaded { request, image: found });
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
                if cover.image.as_ref().is_ok() || cover.image.as_ref().is_err_and(|(at, _)| *at > Instant::now()) {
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
        let covers = self.covers.entry((&*request.url).into()).or_default();
        let times = covers.iter().find(|old| old.edge == request.edge).and_then(|old| old.image.as_ref().err()).map_or(0, |(_, times)| times + 1);
        if let Err(e) = &image
            && times == 0
        {
            // No more than where it is from: the rest may be signed, or a name.
            let from = Url::parse(&request.url).ok();
            log::line(&format!("no cover from {}: {e}", from.as_ref().and_then(|url| url.host_str()).unwrap_or("this device")));
        }
        let image = image.map(upload).map_err(|_| (Instant::now() + RETRY * (1 << times.min(RETRIES_APART)), times));
        let cover = Cover { edge: request.edge, image, used: self.frame };
        self.bytes += size(&cover);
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
            let found: HashMap<_, _> = wanted.into_iter().filter_map(|(url, edge)| Some((url.clone(), decode(store.get(&url).ok()?, edge)?))).collect();
            work(&|url, _| found.get(&**url).cloned());
        };
        std::thread::Builder::new().name("pictures".into()).spawn(run).expect("a thread for pictures");
    }

    /// What couldn't be had is asked for again right away: there is a network again, or the music folders were read.
    pub fn try_again(&mut self) {
        for covers in self.covers.values_mut() {
            covers.retain(|cover| cover.image.is_ok());
        }
        self.covers.retain(|_, covers| !covers.is_empty());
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
            let palette = store.get(&url).ok().and_then(picture).map(|image| palette::extract(&image));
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

    fn gradient(w: i32, h: i32) -> Image {
        let pixels: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| [(x * 255 / w) as u8, (y * 255 / h) as u8, (x * y) as u8, 255])).collect();
        let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Opaque, None);
        skia_safe::images::raster_from_data(&info, Data::new_copy(&pixels), w as usize * 4).unwrap()
    }

    fn pixels(image: &Image) -> Vec<u8> {
        image.peek_pixels().unwrap().bytes().unwrap().to_vec()
    }

    #[test]
    fn a_jpeg_read_row_by_row_is_the_same() {
        for (w, h) in [(544, 544), (1000, 700), (333, 501), (60, 60)] {
            let jpeg = gradient(w, h).encode(None, EncodedImageFormat::JPEG, 90).unwrap();
            for edge in [40, 48, 56, 97, 160, 220, 333, 512] {
                let whole = shrink(&Image::from_encoded(jpeg.clone()).unwrap(), edge).unwrap();
                let (rows, whole) = (pixels(&by_rows(&jpeg, edge).unwrap()), pixels(&whole));
                let wrong = rows.as_chunks::<4>().0.iter().zip(whole.as_chunks::<4>().0).filter(|(a, b)| a != b).count();
                assert_eq!(wrong, 0, "{w}x{h} at {edge}");
            }
        }
    }

    #[test]
    fn webp_is_read() {
        let image = decode(Data::new_copy(include_bytes!("../tests/cover.webp")), 50).unwrap();
        let color = image.peek_pixels().unwrap().get_color((49, 0));
        assert!(color.r() > 180 && color.g() < 20, "{color:?}");
    }

    fn store(client: Client, folder: &std::path::Path, other: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Store {
        Store { client, folder: Some(folder.into()), other: Box::new(other) }
    }

    /// Answers `/good` with a picture, `/page` with a page, and says no to everything else.
    fn serve() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::<std::sync::atomic::AtomicUsize>::default();
        let count = asked.clone();
        std::thread::spawn(move || {
            let png = gradient(20, 20).encode(None, EncodedImageFormat::PNG, None).unwrap();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines: Vec<String> = BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap).take_while(|line| !line.is_empty()).collect();
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let (status, body) = match lines[0].split(' ').nth(1).unwrap() {
                    path if path.contains("good") => ("200 OK", png.as_bytes()),
                    "/page" => ("200 OK", &b"<html>Too many requests</html>"[..]),
                    _ => ("400 Bad Request", &b""[..]),
                };
                write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                stream.write_all(body).unwrap();
            }
        });
        (address, asked)
    }

    #[test]
    fn only_pictures_are_kept_and_signatures_dont_matter() {
        let folder = std::env::temp_dir().join(format!("blossom-covers-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (address, asked) = serve();
        let asked = || asked.load(std::sync::atomic::Ordering::Relaxed);
        let http = Client::new();
        let plain = store(http.clone(), &folder, |_| None);
        assert!(plain.get(&format!("{address}/page")).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        // What an older version kept is thrown away.
        std::fs::write(plain.place(&format!("{address}/good")).unwrap(), "<html>").unwrap();
        assert!(plain.get(&format!("{address}/good")).is_ok());

        let expired = format!("{address}/storage/v1/object/sign/art/a.png?token=old");
        let fresh = format!("{address}/storage/v1/object/sign/good/a.png?token=new");
        assert!(plain.get(&expired).is_err());
        assert!(store(http, &folder, move |_| Some(fresh.clone())).get(&expired).is_ok());
        let before = asked();
        assert!(plain.get(&format!("{address}/storage/v1/object/sign/art/a.png?token=another")).is_ok());
        assert_eq!(asked(), before, "it was kept");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
