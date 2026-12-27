// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod demo;
mod loader;
mod options;
mod process;
mod renderer;

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::time::{Duration, Instant};

use blossom_audio::{Decoder, HttpRangeReader, Player};
use blossom_m0::scene::{CARD, Look, Scene};
use blossom_ui::background::{STILL_PHASE, phase_at};
use demo::Server;
use loader::{Loader, Request};
use options::{Backend, Options, USAGE};
use renderer::Renderer;
use skia_safe::{EncodedImageFormat, Image};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

/// The cover of the track that is playing.
const PLAYING: usize = 0;
/// Speed of `--sweep` in dp a second.
const SWEEP: f32 = 2_400.0;
const WHEEL_LINE: f32 = 64.0;

enum Event {
    Cover(Request, Option<Image>),
    Audio(Result<Player, String>),
}

/// Loaded covers, least recently drawn first out.
#[derive(Default)]
struct Covers {
    images: HashMap<Request, (Image, u64)>,
    failed: HashSet<Request>,
    bytes: usize,
    loaded: usize,
}

impl Covers {
    fn insert(&mut self, request: Request, image: Image, frame: u64, limit: usize) {
        self.loaded += 1;
        self.bytes += bytes(request);
        if self.images.insert(request, (image, frame)).is_some() {
            self.bytes -= bytes(request);
        }
        while self.bytes > limit {
            // What the last frame used stays, even over the limit.
            let Some((&oldest, _)) = self.images.iter().filter(|(_, used)| used.1 + 1 < frame).min_by_key(|(_, used)| used.1) else { break };
            self.images.remove(&oldest);
            self.bytes -= bytes(oldest);
        }
    }
}

/// The playing track's cover, which the bar shows from the same picture as the grid, and the cards in view.
fn wanted(scene: &Scene) -> impl Iterator<Item = usize> {
    std::iter::once(PLAYING).chain(scene.visible().filter(|i| *i != PLAYING))
}

fn bytes(request: Request) -> usize {
    (request.edge * request.edge * 4) as usize
}

/// Durations of the frames since the last report.
#[derive(Default)]
struct FrameTimes {
    drawing: Vec<Duration>,
    between: Vec<Duration>,
}

fn summary(times: &mut [Duration]) -> String {
    if times.is_empty() {
        return "none".into();
    }
    times.sort_unstable();
    let ms = |q: f32| times[((times.len() - 1) as f32 * q) as usize].as_secs_f32() * 1000.0;
    format!("p50 {:.1} p95 {:.1} max {:.1} ms", ms(0.5), ms(0.95), ms(1.0))
}

struct Running {
    scene: Scene,
    renderer: Renderer,
    scale: f32,
}

struct App {
    options: Options,
    proxy: EventLoopProxy<Event>,
    running: Option<Running>,
    loader: Option<Loader>,
    server: Option<Server>,
    player: Option<Player>,
    covers: Covers,
    times: FrameTimes,
    frame: u64,
    animation_start: Instant,
    last_frame: Option<Instant>,
    sweeping_since: Option<Instant>,
    next_log: Option<Instant>,
    all_loaded: bool,
}

impl App {
    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Box<dyn Error>> {
        let (w, h) = self.options.size;
        let attributes = Window::default_attributes()
            .with_title("blossom M0")
            .with_inner_size(PhysicalSize::new(w, h))
            .with_position(PhysicalPosition::new(0, 0))
            // Borderless like the app, whose title bar is its own; a framed 1920x1080 window doesn't fit that screen.
            .with_decorations(false);
        let renderer = match self.options.backend {
            Backend::Gl => Renderer::gl(event_loop, attributes, self.options.gpu_cache)?,
            Backend::Raster => Renderer::raster(event_loop, attributes)?,
        };
        let scale = self.options.scale.unwrap_or(renderer.window().scale_factor() as f32);
        let size = renderer.window().inner_size();
        let look = Look { quality: self.options.quality, dark: self.options.dark, scale };
        let mut scene = Scene::new((size.width as f32, size.height as f32), look, self.options.covers);
        scene.scroll_to(self.options.scroll);
        self.running = Some(Running { scene, renderer, scale });
        self.animation_start = Instant::now();
        self.draw()?;
        println!("first_frame_ms={:.0}", process::age().ok_or("process start time")?.as_secs_f64() * 1000.0);

        if let Some(running) = &self.running {
            println!("window={}x{} scale={scale} renderer={}", size.width, size.height, running.renderer.name());
        }

        // The window is up; only now touch the network and the sound card.
        let client = HttpRangeReader::client()?;
        let base = match &self.options.base {
            Some(base) => base.clone(),
            None => self.server.insert(Server::start()?).base.clone(),
        };
        let proxy = self.proxy.clone();
        self.loader = Some(Loader::new(client.clone(), base.clone(), move |request, image| {
            let _ = proxy.send_event(Event::Cover(request, image));
        }));
        if self.options.play {
            let (proxy, url) = (self.proxy.clone(), format!("{base}/audio"));
            std::thread::Builder::new().name("audio-open".into()).spawn(move || {
                let player = || -> Result<Player, Box<dyn Error>> { Player::repeat(Decoder::new(Box::new(HttpRangeReader::open(client, url, Vec::new())?))?) };
                let _ = proxy.send_event(Event::Audio(player().map_err(|e| e.to_string())));
            })?;
        }
        if self.options.sweep {
            self.sweeping_since = Some(Instant::now());
        }
        self.next_log = self.options.log_every.map(|every| Instant::now() + every);
        self.request_covers();
        Ok(())
    }

    fn animating(&self) -> bool {
        !self.options.still || self.sweeping_since.is_some()
    }

    fn redraw(&self) {
        if let Some(running) = &self.running {
            running.renderer.window().request_redraw();
        }
    }

    fn draw(&mut self) -> Result<(), Box<dyn Error>> {
        let Some(Running { scene, renderer, scale }) = &mut self.running else { return Ok(()) };
        let started = Instant::now();
        if let Some(since) = self.sweeping_since {
            scene.scroll_to(since.elapsed().as_secs_f32() * SWEEP);
            if scene.scroll() >= scene.max_scroll() {
                self.sweeping_since = None;
                println!("sweep_done covers_loaded={}", self.covers.loaded);
            }
        }
        self.frame += 1;
        let card = |index| Request { index, edge: (CARD * *scale).round() as i32 };
        for request in wanted(scene).map(card) {
            if let Some((_, used)) = self.covers.images.get_mut(&request) {
                *used = self.frame;
            }
        }
        let images = &self.covers.images;
        let phase = if self.options.still { STILL_PHASE } else { phase_at(self.animation_start.elapsed().as_secs_f64() * 1000.0) };
        let image = |request| images.get(&request).map(|(image, _)| image);
        renderer.frame(|canvas| scene.draw(canvas, phase, &|i| image(card(i)).cloned(), image(card(PLAYING))))?;
        self.times.drawing.push(started.elapsed());
        if let Some(last) = self.last_frame.replace(started) {
            self.times.between.push(started - last);
        }
        Ok(())
    }

    /// Asks for the covers in view that aren't there yet.
    fn request_covers(&mut self) {
        let (Some(Running { scene, scale, .. }), Some(loader)) = (&self.running, &self.loader) else { return };
        let requests = wanted(scene).map(|index| Request { index, edge: (CARD * scale).round() as i32 });
        let missing: Vec<Request> = requests.filter(|r| !self.covers.images.contains_key(r) && !self.covers.failed.contains(r)).collect();
        if missing.is_empty() && !self.all_loaded {
            self.all_loaded = true;
            println!("covers_in_view_ms={:.0}", process::age().unwrap_or_default().as_secs_f64() * 1000.0);
        }
        loader.want(missing.into_iter());
    }

    fn screenshot(&mut self) -> Result<(), Box<dyn Error>> {
        let (Some(path), Some(Running { scene, renderer, scale })) = (&self.options.screenshot, &mut self.running) else { return Ok(()) };
        let card = |index| self.covers.images.get(&Request { index, edge: (CARD * *scale).round() as i32 }).map(|(image, _)| image);
        let picture = renderer.capture(|canvas| scene.draw(canvas, STILL_PHASE, &|i| card(i).cloned(), card(PLAYING))).ok_or("screenshot")?;
        std::fs::write(path, picture.encode(None, EncodedImageFormat::PNG, None).ok_or("PNG")?.as_bytes())?;
        Ok(())
    }

    fn log(&mut self) {
        let mb = |bytes: usize| bytes as f32 / 1024.0 / 1024.0;
        let gpu = self.running.as_ref().map_or(0, |r| r.renderer.gpu_cache_bytes());
        println!(
            "t={:.0}s frames={} drawing: {}; between: {}; skia_gpu={:.1}MB fonts={:.1}MB skia_cpu={:.1}MB covers={:.1}MB loaded={} failed={} audio={:?}",
            process::age().unwrap_or_default().as_secs_f32(),
            self.times.drawing.len(),
            summary(&mut self.times.drawing),
            summary(&mut self.times.between),
            mb(gpu),
            mb(skia_safe::graphics::font_cache_used()),
            mb(skia_safe::graphics::resource_cache_total_bytes_used()),
            mb(self.covers.bytes),
            self.covers.loaded,
            self.covers.failed.len(),
            self.player.as_ref().map(Player::stats),
        );
        self.times.drawing.clear();
        self.times.between.clear();
    }
}

fn check(event_loop: &ActiveEventLoop, result: Result<(), Box<dyn Error>>) {
    if let Err(e) = result {
        eprintln!("{e}");
        #[cfg(windows)]
        if std::env::args_os().len() == 1 {
            process::show_error(&e.to_string());
        }
        event_loop.exit();
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_none() {
            let result = self.start(event_loop);
            check(event_loop, result);
            self.redraw();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        if let (Event::Cover(request, _), Some(loader)) = (&event, &self.loader) {
            loader.finished(*request);
        }
        match event {
            Event::Cover(request, Some(image)) => {
                if let Some(running) = &mut self.running {
                    let image = running.renderer.upload(image);
                    self.covers.insert(request, image, self.frame, self.options.cover_cache);
                }
                self.request_covers();
                self.redraw();
            }
            Event::Cover(request, None) => {
                eprintln!("cover {} could not be loaded", request.index);
                self.covers.failed.insert(request);
                self.request_covers();
            }
            Event::Audio(Ok(player)) => {
                println!("audio_started_ms={:.0}", process::age().unwrap_or_default().as_secs_f64() * 1000.0);
                self.player = Some(player);
            }
            Event::Audio(Err(e)) => eprintln!("no audio: {e}"),
        }
        if self.all_loaded && self.options.screenshot.is_some() {
            let result = self.screenshot();
            check(event_loop, result);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(Running { scene, renderer, .. }) = &mut self.running {
                    let result = renderer.resize();
                    scene.resize((size.width as f32, size.height as f32));
                    check(event_loop, result);
                }
                self.request_covers();
                self.redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(Running { scene, scale, .. }) = &mut self.running {
                    let by = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y * WHEEL_LINE,
                        MouseScrollDelta::PixelDelta(p) => p.y as f32 / *scale,
                    };
                    scene.scroll_to(scene.scroll() - by);
                }
                self.request_covers();
                self.redraw();
            }
            WindowEvent::RedrawRequested => {
                let sweeping = self.sweeping_since.is_some();
                let result = self.draw();
                check(event_loop, result);
                if sweeping {
                    self.request_covers();
                }
                if self.animating() {
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.next_log.is_some_and(|at| now >= at) {
            self.log();
            self.next_log = self.options.log_every.map(|every| now + every);
        }
        let end = self.options.exit_after.map(|after| self.animation_start + after);
        if end.is_some_and(|at| now >= at) {
            self.log();
            event_loop.exit();
        }
        event_loop.set_control_flow(match [self.next_log, end].into_iter().flatten().min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    process::tune_allocator();
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    let event_loop = EventLoop::with_user_event().build()?;
    let now = Instant::now();
    let mut app = App {
        proxy: event_loop.create_proxy(),
        options,
        running: None,
        loader: None,
        server: None,
        player: None,
        covers: Covers::default(),
        times: FrameTimes::default(),
        frame: 0,
        animation_start: now,
        last_frame: None,
        sweeping_since: None,
        next_log: None,
        all_loaded: false,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
