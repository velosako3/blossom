// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod accounts;
mod app;
mod covers;
mod files;
mod keys;
mod log;
mod network;
mod online;
mod script;

use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use app::{App, Event, Wish};
use blossom_shell::model::{Destination, Message, Page};
use blossom_sources::model::TrackId;
use blossom_store::Properties;
use blossom_ui::background::{Backdrop, STILL_PHASE, phase_at};
use blossom_ui::motion::NANOS_PER_MS;
use blossom_ui::theme::DEFAULT_PALETTE;
use blossom_ui::tree::{Theme, Tree, Wheel};
#[cfg(windows)]
use blossom_window::desktop;
use blossom_window::{memory, process};
use blossom_window::renderer::Renderer;
use crate::script::{Next, Script};
use files::{MIN_SIZE, SavedWindow};
use skia_safe::{AlphaType, ColorType, Data, FilterMode, Image, ImageInfo, MipmapMode, SamplingOptions};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{CursorIcon, Icon, ResizeDirection, Window, WindowAttributes, WindowId};

#[global_allocator]
static ALLOCATOR: memory::Counted = memory::Counted;

/// The edge of the undecorated window that resizes it, in dp.
const BORDER: f64 = 8.0;
/// The window's place is written down once it has rested this long.
const REST: Duration = Duration::from_millis(500);
/// When the log gets a line on what the memory goes to, in seconds after the start.
const MEMORY_REPORTS: [u64; 8] = [20, 60, 300, 900, 1_800, 3_600, 7_200, 14_400];
/// When what starting up left behind is given back.
const SETTLED: Duration = Duration::from_secs(12);
/// The same after another song or page.
const CHANGED: Duration = Duration::from_secs(5);
/// A longer time without a frame has other reasons than slow drawing, unless the drawing itself took it.
const INTERRUPTED: Duration = Duration::from_millis(200);
/// A screen reader hears of changes at most this often: a song that plays would otherwise keep it busy.
/// How often to look whether the window can be seen, while it can and while it can't.
#[cfg(windows)]
const LOOK: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(100)];
/// A window that nobody has seen for this long isn't about to come back.
const UNSEEN: Duration = Duration::from_secs(10);
const TELL: Duration = Duration::from_millis(100);
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// How far apart two clicks can be, and how far a press may wander before it moves the window, in dp.
const NEAR: f64 = 4.0;

/// How long a new graphics device may take.
const PATIENCE: Duration = Duration::from_secs(10);

const TITLE: &str = "blossom";

struct SystemClipboard(Option<arboard::Clipboard>);

impl SystemClipboard {
    /// Opened when it is first used, and kept: on X11 what was copied is gone with it.
    fn open(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.0.is_none() {
            self.0 = arboard::Clipboard::new().inspect_err(|e| log::line(&format!("no clipboard: {e}"))).ok();
        }
        self.0.as_mut()
    }
}

impl keys::Clipboard for SystemClipboard {
    fn copy(&mut self, text: &str) {
        if let Some(Err(e)) = self.open().map(|clipboard| clipboard.set_text(text)) {
            log::line(&format!("could not copy: {e}"));
        }
    }

    fn paste(&mut self) -> Option<String> {
        self.open()?.get_text().ok()
    }
}

/// The mouse, as far as the tree doesn't deal with it.
struct Pointer {
    at: PhysicalPosition<f64>,
    /// Pressed on the title bar, and not moved yet.
    on_title_bar: Option<PhysicalPosition<f64>>,
    clicks: u32,
    last_click: Option<(Instant, PhysicalPosition<f64>)>,
}

struct Shown {
    /// What screen readers talk to. It has to go before the window.
    access: accesskit_winit::Adapter,
    /// When to tell them what changed.
    tell_at: Option<Instant>,
    renderer: Renderer,
    tree: Tree<Message>,
    backdrop: Backdrop,
    cursor: CursorIcon,
    ime: bool,
    minimized: bool,
    /// Nothing of the window can be seen, says the system.
    covered: bool,
    /// When to look again whether it is, on Windows, which doesn't tell.
    look_at: Option<Instant>,
    /// A frame of an animation is due.
    animating: bool,
    last_frame: Instant,
    /// The shortest time between two frames.
    pace: Duration,
}

struct Main {
    app: App,
    proxy: EventLoopProxy<Event>,
    data: Option<PathBuf>,
    window_file: Properties,
    saved: SavedWindow,
    /// What the settings say about the next window; `saved` is about this one.
    next_title_bar: bool,
    save_at: Option<Instant>,
    shown: Option<Shown>,
    pointer: Pointer,
    held: ModifiersState,
    clipboard: SystemClipboard,
    started: Instant,
    /// The app has something new to show.
    changed: bool,
    /// Print a line a second with what is going on.
    log_at: Option<Instant>,
    frames: u32,
    /// How many of [`MEMORY_REPORTS`] have been written.
    reports: usize,
    script: Option<Script>,
    give_back_at: Option<Instant>,
    /// The page and song that were last cleaned up after.
    at: (Destination, Option<TrackId>),
    /// When a window nobody sees lets go of what it needs only for drawing.
    rest_at: Option<Instant>,
    /// When the last of the reports was written, and what processors had done for the app by then.
    worked: (Instant, Duration),
}

impl Shown {
    /// Whether anything of the window can be seen.
    fn visible(&self) -> bool {
        !self.minimized && !self.covered
    }
}

/// What the memory was at a step of the start.
fn note_memory(step: &str) {
    if let Some(mb) = memory::total() {
        log::line(&format!("{mb:.1} MB {step}"));
    }
}

/// The window as Windows knows it.
#[cfg(windows)]
fn handle(window: &Window) -> isize {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

#[cfg(not(windows))]
fn handle(_: &Window) -> isize {
    0
}

fn window_icon() -> Option<Icon> {
    let image = Image::from_encoded(Data::new_copy(include_bytes!("../../../../composeApp/icons/blossom.png")))?;
    let info = ImageInfo::new((64, 64), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut pixels = vec![0u8; 64 * 64 * 4];
    let pixmap = skia_safe::Pixmap::new(&info, &mut pixels, 64 * 4)?;
    let smooth = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
    if !image.scale_pixels(&pixmap, smooth, None) {
        return None;
    }
    Icon::from_rgba(pixels, 64, 64).ok()
}

impl Main {
    fn attributes(&self, event_loop: &ActiveEventLoop) -> WindowAttributes {
        let SavedWindow { size, at, maximized, system_title_bar } = self.saved;
        let mut attributes = Window::default_attributes()
            .with_title(TITLE)
            .with_window_icon(window_icon())
            .with_inner_size(LogicalSize::new(size.0, size.1))
            .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1))
            .with_maximized(maximized)
            .with_decorations(system_title_bar)
            // Until what screen readers talk to is there.
            .with_visible(false);
        // Only where there still is a screen.
        let on_screen = |(x, y): &(i32, i32)| {
            event_loop.available_monitors().any(|monitor| {
                let corner: LogicalPosition<f64> = monitor.position().to_logical(monitor.scale_factor());
                let extent: LogicalSize<f64> = monitor.size().to_logical(monitor.scale_factor());
                let (x, y) = (*x as f64 + 100.0 - corner.x, *y as f64 + 20.0 - corner.y);
                (0.0..extent.width).contains(&x) && (0.0..extent.height).contains(&y)
            })
        };
        if let Some((x, y)) = at.filter(on_screen) {
            attributes = attributes.with_position(LogicalPosition::new(x, y));
        }
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            attributes = attributes.with_name("blossom", "blossom");
        }
        attributes
    }

    /// `BLOSSOM_DRAW` leaves out the ones before it, to compare them: `angle`, `gl` or `cpu`.
    fn renderer(&self, event_loop: &ActiveEventLoop) -> Result<Renderer, Box<dyn Error>> {
        let from = std::env::var("BLOSSOM_DRAW").unwrap_or_default();
        #[cfg(windows)]
        if !matches!(&*from, "gl" | "cpu") {
            let shaders = self.data.as_ref().map(|data| data.join("shaders"));
            match Renderer::angle(event_loop, self.attributes(event_loop), None, shaders.as_deref()) {
                Ok(renderer) => return Ok(renderer),
                Err(e) => log::line(&format!("no Direct3D, trying OpenGL: {e}")),
            }
        }
        if from != "cpu" {
            match Renderer::gl(event_loop, self.attributes(event_loop), None) {
                Ok(renderer) => return Ok(renderer),
                Err(e) => log::line(&format!("no OpenGL, drawing on the processor: {e}")),
            }
        }
        Renderer::raster(event_loop, self.attributes(event_loop))
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Box<dyn Error>> {
        note_memory("before the window");
        let renderer = self.renderer(event_loop)?;
        note_memory("with OpenGL");
        let window = renderer.window().clone();
        let access = accesskit_winit::Adapter::with_event_loop_proxy(event_loop, &window, self.proxy.clone());
        window.set_visible(true);
        // X11 only listens once the window is there.
        if cfg!(target_os = "linux") && self.saved.maximized {
            window.set_maximized(true);
        }
        let size = window.inner_size();
        let rate = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).unwrap_or(60_000).max(1_000);
        // The graphics driver waits for the screen. Should it not, this keeps it from drawing without a pause.
        let pace = Duration::from_secs_f64(1_000.0 / rate as f64) / if matches!(renderer, Renderer::Gl(_)) { 2 } else { 1 };
        self.app.system_dark = window.theme() == Some(winit::window::Theme::Dark);
        let theme = Theme {
            colors: self.app.colors(),
            palette: DEFAULT_PALETTE,
            quality: self.app.quality(),
            reduce_motion: self.app.reduce_motion(),
            scale: window.scale_factor() as f32,
        };
        self.app.maximized = window.is_maximized();
        self.app.size = (size.width as f32 / theme.scale, size.height as f32 / theme.scale);
        let mut tree = Tree::new(theme, (size.width as f32, size.height as f32));
        tree.show(self.app.view());
        note_memory("with the page laid out");
        self.shown = Some(Shown {
            access,
            tell_at: None,
            renderer,
            tree,
            backdrop: Backdrop::new(&DEFAULT_PALETTE),
            cursor: CursorIcon::Default,
            ime: false,
            minimized: false,
            covered: false,
            look_at: cfg!(windows).then(Instant::now),
            animating: false,
            last_frame: Instant::now(),
            pace,
        });
        self.draw()?;
        let age = process::age().ok_or("process start time")?;
        let about = format!("size={}x{} scale={} renderer={}", size.width, size.height, window.scale_factor(), self.shown.as_ref().map_or("", |shown| shown.renderer.name()));
        log::line(&format!("first_frame_ms={:.0} {about}", age.as_secs_f64() * 1000.0));
        note_memory("after the first frame");
        // The window can be used; only now touch the network and the sound card.
        self.app.start(self.data.clone(), handle(&window))?;
        note_memory("with the library and the player");
        #[cfg(windows)]
        if std::env::var_os("BLOSSOM_KEEP").is_none() {
            blossom_window::give_back_what_is_unused();
        }
        Ok(())
    }

    /// Direct3D loses its device when the driver is updated or stops answering, and takes a moment to have a new one.
    fn revive(&mut self, lost: Box<dyn Error>) -> Result<(), Box<dyn Error>> {
        let Some(shown) = &mut self.shown else { return Err(lost) };
        let began = Instant::now();
        loop {
            match shown.renderer.revive() {
                Ok(true) => break,
                Ok(false) => return Err(lost),
                Err(e) if began.elapsed() > PATIENCE => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
        log::line(&format!("the graphics device was lost and is back: {lost}"));
        shown.tree.rest();
        shown.renderer.window().request_redraw();
        if let Some(covers) = self.app.covers() {
            covers.forget();
        }
        Ok(())
    }

    fn draw(&mut self) -> Result<(), Box<dyn Error>> {
        let Some(shown) = &mut self.shown else { return Ok(()) };
        let Shown { renderer, tree, backdrop, .. } = shown;
        let began = Instant::now();
        // Only a frame that followed the last one at once tells how long that took.
        let since_last = shown.animating.then(|| began - shown.last_frame);
        shown.last_frame = began;
        let elapsed = self.started.elapsed();
        let now = elapsed.as_nanos() as i64;
        let resizing = self.app.frame(now);
        if resizing {
            tree.show(self.app.view());
        }
        let moving = tree.frame(now) || resizing;
        let theme = *tree.theme();
        let fading = backdrop.frame(&theme.palette, theme.reduce_motion, now);
        // The background drifts for as long as it can be seen.
        shown.animating = moving || fading || !theme.reduce_motion;
        let phase = if theme.reduce_motion { STILL_PHASE } else { phase_at(elapsed.as_secs_f64() * 1000.0) };
        let mut covers = self.app.covers();
        if let Some(covers) = &mut covers {
            covers.want(&tree.artworks());
        }
        if tree.is_told() && tree.dirty() {
            shown.tell_at.get_or_insert(began + TELL);
        }
        let find = |url: &std::rc::Rc<str>, edge: i32| covers.as_ref()?.find(url, edge);
        let background = backdrop.at(tree.size(), theme.colors.is_dark, phase);
        if let Err(e) = renderer.frame(|canvas| tree.draw(canvas, &background, &find)) {
            return self.revive(e);
        }
        tree.drawn();
        self.frames += 1;
        // While the window is moved or was hidden, nothing is drawn; that says nothing about the glass.
        let took = since_last.filter(|gap| *gap < INTERRUPTED).unwrap_or(began.elapsed()).max(began.elapsed());
        if since_last.is_some() && self.app.frame_took(took.as_secs_f64() * 1_000.0, now / NANOS_PER_MS) {
            self.changed = true;
        }
        Ok(())
    }

    /// The system says, or it was found, that the window can or can't be seen.
    fn cover(&mut self, covered: bool) {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.covered != covered) else { return };
        shown.covered = covered;
        shown.animating |= !covered;
        self.rest_at = covered.then(|| Instant::now() + UNSEEN);
    }

    /// A screen reader came, went, or wants something done.
    fn access(&mut self, event: accesskit_winit::WindowEvent) {
        let Some(Shown { access, tree, .. }) = &mut self.shown else { return };
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                log::line("a screen reader or the like reads the window");
                access.update_if_active(|| tree.tell_all(TITLE));
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => tree.asked(&request),
            accesskit_winit::WindowEvent::AccessibilityDeactivated => tree.tell_no_more(),
        }
    }

    /// Hands on what the controls sent and shows what came of it.
    fn settle(&mut self, event_loop: &ActiveEventLoop) {
        let Some(shown) = &mut self.shown else { return };
        for _ in 0..8 {
            for message in shown.tree.take_messages() {
                self.app.message(message);
                self.changed = true;
            }
            for wish in std::mem::take(&mut self.app.wishes) {
                let window = shown.renderer.window();
                match wish {
                    Wish::Minimize => window.set_minimized(true),
                    Wish::ToggleMaximize => window.set_maximized(!window.is_maximized()),
                    Wish::Close => return self.close(event_loop),
                    Wish::Copy(text) => keys::Clipboard::copy(&mut self.clipboard, &text),
                    Wish::ReadClipboard => {
                        let text = keys::Clipboard::paste(&mut self.clipboard);
                        self.app.clipboard(text);
                    }
                    Wish::OpenUrl(url) => {
                        if let Err(e) = process::open_url(&url) {
                            log::line(&format!("could not open {url}: {e}"));
                        }
                    }
                    Wish::SystemTitleBar(on) => {
                        self.next_title_bar = on;
                        self.save_at = Some(Instant::now());
                    }
                    Wish::FocusSearch => {
                        shown.tree.show(self.app.view());
                        shown.tree.focus_input();
                    }
                }
            }
            if !std::mem::take(&mut self.changed) {
                break;
            }
            let theme = Theme {
                colors: self.app.colors(),
                palette: self.app.palette.unwrap_or(DEFAULT_PALETTE),
                quality: self.app.quality(),
                reduce_motion: self.app.reduce_motion(),
                scale: shown.tree.theme().scale,
            };
            if theme != *shown.tree.theme() {
                shown.tree.set_theme(theme);
            }
            shown.tree.show(self.app.view());
        }
        // Input methods are for text; elsewhere they would swallow the space bar.
        let typing = shown.tree.typing();
        if shown.ime != typing {
            shown.ime = typing;
            shown.renderer.window().set_ime_allowed(typing);
        }
        if let Some(area) = typing.then(|| shown.tree.cursor_area()).flatten() {
            let window = shown.renderer.window();
            window.set_ime_cursor_area(PhysicalPosition::new(area.left, area.top), PhysicalSize::new(area.width(), area.height()));
        }
        if shown.tree.dirty() && shown.visible() {
            shown.renderer.window().request_redraw();
        }
    }

    fn close(&mut self, event_loop: &ActiveEventLoop) {
        self.save_window();
        self.app.finish();
        event_loop.exit();
    }

    fn save_window(&mut self) {
        self.save_at = None;
        let Some(shown) = &self.shown else { return };
        let window = shown.renderer.window();
        if window.is_minimized() == Some(true) {
            return;
        }
        self.saved.maximized = window.is_maximized();
        if !self.saved.maximized {
            let scale = window.scale_factor();
            let size: LogicalSize<i32> = window.inner_size().to_logical(scale);
            self.saved.size = (size.width, size.height);
            // Wayland doesn't tell.
            self.saved.at = window.outer_position().ok().map(|at| at.to_logical::<i32>(scale)).map(|at| (at.x, at.y));
        }
        SavedWindow { system_title_bar: self.next_title_bar, ..self.saved }.store(&mut self.window_file);
        if let Err(e) = self.window_file.save() {
            log::line(&format!("could not save the window's place: {e}"));
        }
    }

    /// The edge of the window the pointer is on.
    fn border(&self) -> Option<ResizeDirection> {
        let window = self.shown.as_ref()?.renderer.window();
        if self.saved.system_title_bar || self.app.maximized {
            return None;
        }
        let (size, border, at) = (window.inner_size(), BORDER * window.scale_factor(), self.pointer.at);
        let (left, right) = (at.x < border, at.x >= size.width as f64 - border);
        let (top, bottom) = (at.y < border, at.y >= size.height as f64 - border);
        Some(match (left, right, top, bottom) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return None,
        })
    }

    fn near(&self, a: PhysicalPosition<f64>, b: PhysicalPosition<f64>) -> bool {
        let scale = self.shown.as_ref().map_or(1.0, |shown| shown.renderer.window().scale_factor());
        (a.x - b.x).abs().max((a.y - b.y).abs()) <= NEAR * scale
    }

    fn moved(&mut self, at: PhysicalPosition<f64>) {
        self.pointer.at = at;
        if let Some(from) = self.pointer.on_title_bar
            && !self.near(from, at)
        {
            self.pointer.on_title_bar = None;
            if let Some(shown) = &self.shown
                && let Err(e) = shown.renderer.window().drag_window()
            {
                log::line(&format!("could not move the window: {e}"));
            }
            return;
        }
        let border = self.border();
        let Some(shown) = &mut self.shown else { return };
        shown.tree.pointer_moved(at.x as f32, at.y as f32);
        let cursor = match border {
            Some(direction) => direction.into(),
            None if shown.tree.over_text() => CursorIcon::Text,
            None => CursorIcon::Default,
        };
        if shown.cursor != cursor {
            shown.cursor = cursor;
            shown.renderer.window().set_cursor(cursor);
        }
    }

    fn pressed(&mut self) {
        let border = self.border();
        let at = self.pointer.at;
        let again = self.pointer.last_click.is_some_and(|(when, place)| when.elapsed() < DOUBLE_CLICK && self.near(place, at));
        self.pointer.clicks = if again { self.pointer.clicks + 1 } else { 1 };
        self.pointer.last_click = Some((Instant::now(), at));
        let Some(shown) = &mut self.shown else { return };
        if let Some(direction) = border {
            if let Err(e) = shown.renderer.window().drag_resize_window(direction) {
                log::line(&format!("could not resize the window: {e}"));
            }
        } else if shown.tree.over_title_bar() {
            if self.pointer.clicks == 2 {
                self.pointer.clicks = 0;
                self.app.message(Message::ToggleMaximize);
            } else {
                self.pointer.on_title_bar = Some(at);
            }
        } else {
            shown.tree.pointer_down_again(self.pointer.clicks);
        }
    }

    fn wheel(&mut self, delta: MouseScrollDelta) {
        let Some(shown) = &mut self.shown else { return };
        let (x, y): (Option<Wheel>, Option<Wheel>) = match delta {
            MouseScrollDelta::LineDelta(x, y) => ((x != 0.0).then_some(Wheel::Notches(x)), (y != 0.0).then_some(Wheel::Notches(y))),
            MouseScrollDelta::PixelDelta(p) => ((p.x != 0.0).then_some(Wheel::Pixels(p.x as f32)), (p.y != 0.0).then_some(Wheel::Pixels(p.y as f32))),
        };
        let (x, y) = if self.held.shift_key() { (x.or(y), None) } else { (x, y) };
        if let Some(x) = x {
            shown.tree.wheel_sideways(x);
        }
        if let Some(y) = y {
            shown.tree.wheel(y);
        }
    }

    fn resized(&mut self, size: PhysicalSize<u32>) -> Result<(), Box<dyn Error>> {
        let Some(shown) = &mut self.shown else { return Ok(()) };
        // On Windows a minimized window has no size.
        shown.minimized = size.width == 0 || size.height == 0;
        self.rest_at = shown.minimized.then(|| Instant::now() + UNSEEN);
        if shown.minimized {
            return Ok(());
        }
        if let Err(e) = shown.renderer.resize() {
            self.revive(e)?;
        }
        let Some(shown) = &mut self.shown else { return Ok(()) };
        shown.tree.resize((size.width as f32, size.height as f32));
        self.app.maximized = shown.renderer.window().is_maximized();
        let scale = shown.tree.theme().scale;
        self.app.size = (size.width as f32 / scale, size.height as f32 / scale);
        self.save_at = Some(Instant::now() + REST);
        self.changed = true;
        Ok(())
    }

    fn input(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) -> Result<(), Box<dyn Error>> {
        match event {
            WindowEvent::CloseRequested => self.close(event_loop),
            WindowEvent::Resized(size) => self.resized(size)?,
            WindowEvent::Moved(_) => self.save_at = Some(Instant::now() + REST),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(shown) = &mut self.shown {
                    let theme = *shown.tree.theme();
                    let (scale, size) = (scale_factor as f32, shown.renderer.window().inner_size());
                    shown.tree.set_theme(Theme { scale, ..theme });
                    self.app.size = (size.width as f32 / scale, size.height as f32 / scale);
                    self.changed = true;
                }
            }
            WindowEvent::ThemeChanged(theme) => {
                self.app.system_dark = theme == winit::window::Theme::Dark;
                self.changed = true;
            }
            WindowEvent::Occluded(hidden) => {
                self.cover(hidden);
            }
            WindowEvent::Focused(active) => {
                self.held = ModifiersState::empty();
                self.pointer.on_title_bar = None;
                if active && cfg!(windows) {
                    self.cover(false);
                }
                if let Some(shown) = &mut self.shown {
                    shown.tree.set_active(active);
                }
            }
            WindowEvent::ModifiersChanged(held) => self.held = held.state(),
            WindowEvent::CursorMoved { position, .. } => self.moved(position),
            WindowEvent::CursorLeft { .. } => {
                if let Some(shown) = &mut self.shown {
                    shown.tree.pointer_left();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => self.pressed(),
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                self.pointer.on_title_bar = None;
                if let Some(shown) = &mut self.shown {
                    shown.tree.pointer_up();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if let Some(shown) = &mut self.shown {
                    if event.state == ElementState::Pressed {
                        keys::pressed(&event, self.held, &mut shown.tree, &mut self.app, &mut self.clipboard);
                    } else {
                        keys::released(&event, self.held, &mut shown.tree);
                    }
                    self.changed = true;
                }
            }
            WindowEvent::Ime(ime) => {
                if let Some(shown) = &mut self.shown {
                    match ime {
                        Ime::Preedit(text, _) => shown.tree.compose(&text),
                        Ime::Commit(text) => shown.tree.type_text(&text),
                        Ime::Enabled | Ime::Disabled => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => self.draw()?,
            _ => {}
        }
        Ok(())
    }
}

fn check(event_loop: &ActiveEventLoop, result: Result<(), Box<dyn Error>>) {
    if let Err(e) = result {
        log::line(&e.to_string());
        #[cfg(windows)]
        process::show_error("blossom", &e.to_string());
        event_loop.exit();
    }
}

impl ApplicationHandler<Event> for Main {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.shown.is_none() {
            let result = self.start(event_loop);
            check(event_loop, result);
            self.settle(event_loop);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        if let Event::Access(event) = event {
            self.access(event);
            return self.settle(event_loop);
        }
        let Some(shown) = &mut self.shown else { return };
        // A cover changes a picture, not what is where.
        let cover = matches!(event, Event::Cover(_));
        self.app.event(event, |image| shown.renderer.upload(image));
        self.changed |= !cover;
        if cover && shown.visible() {
            shown.renderer.window().request_redraw();
        }
        self.settle(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(shown) = &mut self.shown {
            shown.access.process_event(shown.renderer.window(), &event);
        }
        let drawn = matches!(event, WindowEvent::RedrawRequested);
        let result = self.input(event_loop, event);
        check(event_loop, result);
        // A button held for long enough says so in the middle of a frame, and a slow frame changes the glass.
        if !drawn || self.changed || self.shown.as_ref().is_some_and(|shown| shown.tree.has_messages()) {
            self.settle(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.app.tick(now) {
            self.changed = true;
            self.settle(event_loop);
        }
        if self.save_at.is_some_and(|at| now >= at) {
            self.save_window();
        }
        if self.log_at.is_some_and(|at| now >= at) {
            let (bytes, count) = self.shown.as_ref().map_or((0, 0), |shown| shown.renderer.gpu_cache());
            println!("frames={} memory={:.1}MB gpu={}KB/{count} {}", std::mem::take(&mut self.frames), memory::total().unwrap_or(0.0), bytes / 1024, self.app.status());
            self.log_at = Some(now + Duration::from_secs(1));
        }
        // Loading a page or a song needs far more than showing or playing it does.
        let (page, song) = self.app.at();
        if (page, song) != (&self.at.0, self.at.1.as_ref()) {
            self.at = (page.clone(), song.cloned());
            self.give_back_at = Some(self.give_back_at.unwrap_or(now).max(now + CHANGED));
        }
        if self.give_back_at.is_some_and(|at| now >= at) {
            self.give_back_at = None;
            note_memory("before giving back");
            skia_safe::graphics::purge_resource_cache();
            if let Some(shown) = &self.shown {
                shown.tree.forget();
                shown.renderer.trim();
            }
            process::give_back_memory();
            note_memory("after giving back");
        }
        if self.rest_at.is_some_and(|at| now >= at) {
            self.rest_at = None;
            if let Some(shown) = self.shown.as_mut().filter(|shown| !shown.visible()) {
                shown.tree.rest();
                shown.renderer.rest();
                process::give_back_memory();
            }
        }
        #[cfg(windows)]
        if let Some(shown) = self.shown.as_mut().filter(|shown| !shown.minimized && shown.look_at.is_some_and(|at| now >= at)) {
            let covered = desktop::covered(handle(shown.renderer.window()));
            shown.look_at = Some(now + LOOK[covered as usize]);
            self.cover(covered);
        }
        if let (Some(script), Some(Shown { tree, renderer, .. })) = (&mut self.script, &mut self.shown) {
            match script.go_on(now, tree, renderer.window()) {
                Ok(Next::GoOn) => {}
                Ok(Next::Lose) => {
                    if let Err(e) = self.revive("the script lost it".into()) {
                        return check(event_loop, Err(e));
                    }
                }
                Ok(Next::Quit) => return self.close(event_loop),
                Err(e) => return check(event_loop, Err(e.into())),
            }
            self.settle(event_loop);
        }
        let script_at = self.script.as_ref().map(|script| script.at);
        let look_at = self.shown.as_ref().filter(|shown| !shown.minimized).and_then(|shown| shown.look_at);
        let mut report_at = MEMORY_REPORTS.get(self.reports).map(|after| self.started + Duration::from_secs(*after));
        if report_at.is_some_and(|at| now >= at) {
            let worked = process::worked().unwrap_or_default();
            let (since, before) = std::mem::replace(&mut self.worked, (now, worked));
            let busy = worked.saturating_sub(before).as_secs_f64() / (now - since).as_secs_f64().max(0.001);
            let (size, (bytes, _)) = self.shown.as_ref().map_or_else(Default::default, |shown| (shown.renderer.window().inner_size(), shown.renderer.gpu_cache()));
            let window = format!("window={}x{} gpu={}KB", size.width, size.height, bytes / 1024);
            log::line(&format!("cpu={:.1}% of one core | {} | {window} | {}", busy * 100.0, memory::report(), self.app.status()));
            self.reports += 1;
            report_at = None;
        }
        let mut tell_at = None;
        if let Some(Shown { access, tree, tell_at: due, .. }) = &mut self.shown {
            if due.take_if(|at| now >= *at).is_some()
                && let Some(update) = tree.tell(TITLE)
            {
                access.update_if_active(|| update);
            }
            tell_at = *due;
        }
        let next_frame = self.shown.as_ref().filter(|shown| shown.animating && shown.visible()).map(|shown| shown.last_frame + shown.pace);
        if let (Some(at), Some(shown)) = (next_frame, &self.shown)
            && now >= at
        {
            shown.renderer.window().request_redraw();
        }
        let next = [self.app.wakes_at(), tell_at, self.save_at, self.log_at, report_at, self.give_back_at, self.rest_at, look_at, script_at, next_frame.filter(|at| now < *at)].into_iter().flatten().min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    process::tune_allocator();
    process::identify();
    #[cfg(windows)]
    if !matches!(std::env::var("BLOSSOM_DRAW").as_deref(), Ok("gl" | "cpu")) {
        blossom_window::prepare();
    }
    let data = files::data_folder();
    if let Some(folder) = &data {
        log::open(folder);
        blossom_audio::use_notes(log::line);
    }
    let (window_file, saved, preferences) = files::open_settings(data.as_deref(), files::kotlin_folder().as_deref());
    let event_loop = EventLoop::with_user_event().build()?;
    let (proxy, send) = (event_loop.create_proxy(), event_loop.create_proxy());
    let started = Instant::now();
    let app = App::new(preferences, saved.system_title_bar, started, move |event| _ = send.send_event(event));
    let mut main = Main {
        app,
        proxy,
        data,
        window_file,
        saved,
        next_title_bar: saved.system_title_bar,
        save_at: None,
        shown: None,
        pointer: Pointer { at: PhysicalPosition::new(-1.0, -1.0), on_title_bar: None, clicks: 0, last_click: None },
        held: ModifiersState::empty(),
        clipboard: SystemClipboard(None),
        started,
        changed: false,
        log_at: std::env::var_os("BLOSSOM_LOG").map(|_| Instant::now()),
        frames: 0,
        reports: 0,
        give_back_at: Some(Instant::now() + SETTLED),
        at: (Destination::Top(Page::Home), None),
        script: Script::from_environment(),
        rest_at: None,
        worked: (Instant::now(), Duration::ZERO),
    };
    event_loop.run_app(&mut main)?;
    Ok(())
}
