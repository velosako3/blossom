// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where frames go: an OpenGL window through Skia's Ganesh, or a CPU buffer handed to the window system. On Windows
//! OpenGL is ANGLE's, on Direct3D 11, or the driver's own.

use std::error::Error;
use std::ffi::{CStr, CString, c_char, c_void};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext};
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface as GlWindowSurface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use blossom_ui::text::surface_props;
use skia_safe::gpu::{self, Budgeted, DirectContext, Mipmapped, SurfaceOrigin, ganesh};
use skia_safe::{Canvas, ColorType, Image, ImageInfo, Surface, surfaces};
use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::HasWindowHandle;
use winit::window::{Window, WindowAttributes};

#[cfg(windows)]
use crate::angle::Angle;

const GL_RGBA8: u32 = 0x8058;
/// Glyphs on the GPU; the default is 8 MB.
const GLYPH_ATLAS: usize = 2 * 1024 * 1024;
/// Pictures Skia works out on the processor before they go to the graphics card. Unasked, it keeps hundreds of megabytes.
const WORKED_OUT: usize = 1024 * 1024;
const MB: usize = 1024 * 1024;
/// What a frame has not used for this long is let go.
const UNUSED: Duration = Duration::from_secs(2);

/// The most Skia may keep on the graphics card for a window of this size: about 11 MB are in use at 1920x1080, and
/// 30 while pages fade over each other. Too little is
/// far worse than too much. A cache that can't hold a frame makes every texture anew in every frame, and the driver keeps
/// tens of megabytes of main memory for those it has yet to delete.
fn cache_limit(size: PhysicalSize<u32>) -> usize {
    let screens = size.width as f32 * size.height as f32 / (1920.0 * 1080.0);
    (64.0 * screens.max(1.0)) as usize * MB
}

pub enum Renderer {
    Gl(Box<Gl>),
    Raster(Raster),
}

pub struct Gl {
    // Dropped in this order: Skia's surface and context need the GL context, which needs the window.
    target: Surface,
    skia: DirectContext,
    screen: Screen,
    stencil: usize,
    /// What the driver calls itself.
    name: String,
    /// None: from the size of the window.
    cache: Option<usize>,
    tidied: Instant,
    /// Frames wait for the desktop's clock instead of the driver's.
    #[cfg(windows)]
    with_desktop: bool,
    window: Rc<Window>,
}

/// Whose OpenGL it is.
enum Screen {
    Driver { surface: GlWindowSurface<WindowSurface>, context: PossiblyCurrentContext },
    #[cfg(windows)]
    Angle(Angle),
}

impl Screen {
    fn swap(&self) -> Result<(), Box<dyn Error>> {
        match self {
            Self::Driver { surface, context } => Ok(surface.swap_buffers(context)?),
            #[cfg(windows)]
            Self::Angle(angle) => angle.swap(),
        }
    }

    fn resize(&self, window: &Window) -> Result<(), Box<dyn Error>> {
        match self {
            Self::Driver { surface, context } => window.resize_surface(surface, context),
            #[cfg(windows)]
            Self::Angle(angle) => angle.resize()?,
        }
        Ok(())
    }

    /// Not every driver can be told; frames then come as fast as the window system asks for them.
    fn wait_for_screen(&self, wait: bool) -> bool {
        match self {
            Self::Driver { surface, context } => {
                let interval = if wait { SwapInterval::Wait(NonZeroU32::MIN) } else { SwapInterval::DontWait };
                surface.set_swap_interval(context, interval).is_ok()
            }
            #[cfg(windows)]
            Self::Angle(angle) => angle.wait_for_screen(wait),
        }
    }
}

impl Gl {
    fn new(window: Rc<Window>, screen: Screen, stencil: usize, load: &dyn Fn(&CStr) -> *const c_void, cache: Option<usize>) -> Result<Self, Box<dyn Error>> {
        let (skia, target, name) = skia(&window, stencil, load, cache)?;
        let mut gl = Self {
            target,
            skia,
            screen,
            stencil,
            name,
            cache,
            tidied: Instant::now(),
            #[cfg(windows)]
            with_desktop: false,
            window,
        };
        gl.choose_clock();
        Ok(gl)
    }

    /// Drivers such as NVIDIA's wait for the screen by asking over and over whether it is time, which keeps a processor busy.
    /// The desktop's clock lets the thread sleep. With screens of different speeds it is unclear whose clock that is, so
    /// there the driver waits.
    #[cfg(windows)]
    fn choose_clock(&mut self) {
        let mut rates = self.window.available_monitors().map(|screen| screen.refresh_rate_millihertz());
        let first = rates.next().flatten();
        self.with_desktop = first.is_some() && rates.all(|rate| rate == first) && self.screen.wait_for_screen(false);
        if !self.with_desktop {
            self.screen.wait_for_screen(true);
        }
    }

    #[cfg(not(windows))]
    fn choose_clock(&mut self) {
        self.screen.wait_for_screen(true);
    }
}

impl Drop for Gl {
    fn drop(&mut self) {
        // Every uploaded cover keeps Skia's context alive. Left to the last of them, Skia would tidy up after the OpenGL
        // context is gone, and wait forever for a driver such as NVIDIA's to stop reporting that as an error.
        self.skia.release_resources_and_abandon();
    }
}

pub struct Raster {
    /// Of the buffer. The window's own is ahead of it until the app hears of the change.
    size: PhysicalSize<u32>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    window: Rc<Window>,
}

impl Renderer {
    pub fn gl(event_loop: &ActiveEventLoop, attributes: WindowAttributes, cache: Option<usize>) -> Result<Self, Box<dyn Error>> {
        let template = ConfigTemplateBuilder::new().with_alpha_size(8).with_depth_size(0).with_stencil_size(8);
        let (window, config) = DisplayBuilder::new().with_window_attributes(Some(attributes)).build(event_loop, template, |configs| {
            configs.min_by_key(|c| (c.num_samples(), c.depth_size(), c.stencil_size())).expect("an OpenGL configuration")
        })?;
        let window = Rc::new(window.ok_or("no window")?);
        let display = config.display();
        let attributes = ContextAttributesBuilder::new().with_context_api(ContextApi::OpenGl(None)).build(Some(window.window_handle()?.as_raw()));
        // SAFETY: the window handle is valid, and `Gl` keeps the window for longer than the context and surface.
        let (context, surface) = unsafe {
            let context = display.create_context(&config, &attributes)?;
            let surface = display.create_window_surface(&config, &window.build_surface_attributes(Default::default())?)?;
            (context, surface)
        };
        let context = context.make_current(&surface)?;
        let load = |name: &CStr| display.get_proc_address(name);
        Ok(Self::Gl(Box::new(Gl::new(window, Screen::Driver { surface, context }, config.stencil_size() as usize, &load, cache)?)))
    }

    /// OpenGL ES on Direct3D 11. `shaders` is the folder for compiled shaders.
    #[cfg(windows)]
    pub fn angle(event_loop: &ActiveEventLoop, attributes: WindowAttributes, cache: Option<usize>, shaders: Option<&std::path::Path>) -> Result<Self, Box<dyn Error>> {
        let window = Rc::new(event_loop.create_window(attributes)?);
        let angle = Angle::new(&window, shaders)?;
        let (display, stencil) = (angle.functions(), angle.stencil());
        Ok(Self::Gl(Box::new(Gl::new(window, Screen::Angle(angle), stencil, &display, cache)?)))
    }

    pub fn raster(event_loop: &ActiveEventLoop, attributes: WindowAttributes) -> Result<Self, Box<dyn Error>> {
        let window = Rc::new(event_loop.create_window(attributes)?);
        let context = softbuffer::Context::new(window.clone())?;
        let mut surface = softbuffer::Surface::new(&context, window.clone())?;
        let size = resize_raster(&mut surface, &window)?;
        Ok(Self::Raster(Raster { size, surface, window }))
    }

    pub fn window(&self) -> &Rc<Window> {
        match self {
            Self::Gl(gl) => &gl.window,
            Self::Raster(raster) => &raster.window,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Gl(gl) => &gl.name,
            Self::Raster(_) => "CPU",
        }
    }

    pub fn resize(&mut self) -> Result<(), Box<dyn Error>> {
        match self {
            Self::Gl(gl) => {
                gl.screen.resize(&gl.window)?;
                gl.target = target(&mut gl.skia, &gl.window, gl.stencil)?;
                gl.skia.set_resource_cache_limit(gl.cache.unwrap_or_else(|| cache_limit(gl.window.inner_size())));
                gl.choose_clock();
                Ok(())
            }
            Self::Raster(raster) => {
                raster.size = resize_raster(&mut raster.surface, &raster.window)?;
                Ok(())
            }
        }
    }

    /// Begins anew after the graphics device was lost. Every picture that was uploaded is gone. False if this renderer can't.
    pub fn revive(&mut self) -> Result<bool, Box<dyn Error>> {
        match self {
            #[cfg(windows)]
            Self::Gl(gl) => {
                let Screen::Angle(angle) = &mut gl.screen else { return Ok(false) };
                gl.skia.abandon();
                angle.revive(&gl.window)?;
                gl.stencil = angle.stencil();
                (gl.skia, gl.target, gl.name) = skia(&gl.window, gl.stencil, &angle.functions(), gl.cache)?;
                gl.choose_clock();
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Moves a decoded picture to where it will be drawn from.
    pub fn upload(&mut self, image: Image) -> Image {
        match self {
            Self::Gl(gl) => gpu::images::texture_from_image(&mut gl.skia, &image, Mipmapped::No, Budgeted::No).unwrap_or(image),
            Self::Raster(_) => image,
        }
    }

    /// Draws and shows one frame.
    pub fn frame(&mut self, draw: impl FnOnce(&Canvas)) -> Result<(), Box<dyn Error>> {
        match self {
            Self::Gl(gl) => {
                draw(gl.target.canvas());
                gl.skia.flush_and_submit();
                gl.window.pre_present_notify();
                gl.screen.swap()?;
                #[cfg(windows)]
                if gl.with_desktop && !crate::desktop::wait_for_composition() {
                    gl.with_desktop = false;
                    gl.screen.wait_for_screen(true);
                }
                if gl.tidied.elapsed() > Duration::from_secs(1) {
                    gl.tidied = Instant::now();
                    gl.skia.perform_deferred_cleanup(UNUSED, None);
                }
            }
            Self::Raster(raster) => {
                let size = raster.size;
                let mut buffer = raster.surface.buffer_mut()?;
                let info = ImageInfo::new((size.width as i32, size.height as i32), ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
                // SAFETY: u32 pixels viewed as their own bytes.
                let bytes = unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), buffer.len() * 4) };
                draw(surfaces::wrap_pixels(&info, bytes, None, Some(&surface_props())).ok_or("frame buffer")?.canvas());
                raster.window.pre_present_notify();
                buffer.present()?;
            }
        }
        Ok(())
    }

    /// A frame as a picture, for the screenshot.
    pub fn capture(&mut self, draw: impl FnOnce(&Canvas)) -> Option<Image> {
        let size = self.window().inner_size();
        let info = ImageInfo::new_n32_premul((size.width as i32, size.height as i32), None);
        match self {
            Self::Gl(gl) => {
                let mut surface = ganesh::surface_ganesh::render_target(&mut gl.skia, Budgeted::No, &info, None, SurfaceOrigin::BottomLeft, Some(&surface_props()), false, None)?;
                draw(surface.canvas());
                surface.image_snapshot().make_raster_image(&mut gl.skia, None)
            }
            Self::Raster(_) => {
                let mut surface = surfaces::raster(&info, None, Some(&surface_props()))?;
                draw(surface.canvas());
                Some(surface.image_snapshot())
            }
        }
    }

    /// Has the graphics driver let go of what it can make again.
    pub fn trim(&self) {
        #[cfg(windows)]
        if let Self::Gl(gl) = self
            && let Screen::Angle(angle) = &gl.screen
        {
            angle.trim();
        }
    }

    /// Lets go of what can be made again, for a window that isn't seen for a while.
    pub fn rest(&mut self) {
        if let Self::Gl(gl) = self {
            gl.skia.free_gpu_resources();
        }
        self.trim();
    }

    /// Bytes in Skia's GPU cache, uploaded covers not included, and how many things they are.
    pub fn gpu_cache(&self) -> (usize, usize) {
        match self {
            Self::Gl(gl) => {
                let usage = gl.skia.resource_cache_usage();
                (usage.resource_bytes, usage.resource_count)
            }
            Self::Raster(_) => (0, 0),
        }
    }
}

/// Skia on the OpenGL that is current, what it draws the window on, and what the driver calls itself.
fn skia(window: &Window, stencil: usize, load: &dyn Fn(&CStr) -> *const c_void, cache: Option<usize>) -> Result<(DirectContext, Surface, String), Box<dyn Error>> {
    // GLX answers every name with a pointer, so Skia would take its EGL extras for present and call them.
    let load = |name: &str| match CString::new(name) {
        Ok(function) if !name.starts_with("egl") => load(&function),
        _ => std::ptr::null(),
    };
    let interface = gpu::gl::Interface::new_load_with(load).ok_or("incomplete OpenGL")?;
    let name = driver_name(&load);
    let mut options = gpu::ContextOptions::new();
    options.glyph_cache_texture_maximum_bytes = GLYPH_ATLAS;
    // Analytic anti-aliasing everywhere; multisampled targets would take four times the memory.
    options.internal_multisample_count = 0;
    // Asking for errors makes a driver that works on a thread of its own, such as NVIDIA's, catch up first.
    options.skip_gl_error_checks = gpu::ganesh::context_options::Enable::Yes;
    let mut skia = gpu::direct_contexts::make_gl(interface, &options).ok_or("Skia found no usable OpenGL")?;
    skia.set_resource_cache_limit(cache.unwrap_or_else(|| cache_limit(window.inner_size())));
    skia_safe::graphics::set_resource_cache_total_bytes_limit(WORKED_OUT);
    let target = target(&mut skia, window, stencil)?;
    Ok((skia, target, name))
}

fn driver_name(load: &dyn Fn(&str) -> *const c_void) -> String {
    const GL_RENDERER: u32 = 0x1F01;
    const GL_VERSION: u32 = 0x1F02;
    let function = load("glGetString");
    if function.is_null() {
        return "unknown".into();
    }
    // SAFETY: glGetString's own signature; the context is current, and the strings it returns live as long.
    let get = |name| unsafe {
        let get: extern "system" fn(u32) -> *const c_char = std::mem::transmute(function);
        let text = get(name);
        if text.is_null() { "?".into() } else { CStr::from_ptr(text).to_string_lossy() }
    };
    format!("{}, OpenGL {}", get(GL_RENDERER), get(GL_VERSION))
}

fn target(skia: &mut DirectContext, window: &Window, stencil: usize) -> Result<Surface, Box<dyn Error>> {
    let size = window.inner_size();
    let framebuffer = gpu::gl::FramebufferInfo { fboid: 0, format: GL_RGBA8, ..Default::default() };
    let target = gpu::backend_render_targets::make_gl((size.width.max(1) as i32, size.height.max(1) as i32), 0, stencil, framebuffer);
    Ok(gpu::surfaces::wrap_backend_render_target(skia, &target, SurfaceOrigin::BottomLeft, ColorType::RGBA8888, None, Some(&surface_props())).ok_or("window surface")?)
}

fn resize_raster(surface: &mut softbuffer::Surface<Rc<Window>, Rc<Window>>, window: &Window) -> Result<PhysicalSize<u32>, Box<dyn Error>> {
    let size = window.inner_size();
    let (width, height) = (size.width.try_into().unwrap_or(NonZeroU32::MIN), size.height.try_into().unwrap_or(NonZeroU32::MIN));
    surface.resize(width, height)?;
    Ok(PhysicalSize::new(width.get(), height.get()))
}
