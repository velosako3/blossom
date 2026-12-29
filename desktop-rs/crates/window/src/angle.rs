// SPDX-License-Identifier: AGPL-3.0-or-later
//! OpenGL ES on Direct3D 11 through ANGLE, whose library lies next to the program. The compiler for shaders is slow, so
//! what it made is kept in a folder.

use std::error::Error;
use std::ffi::{CStr, c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice1, IDXGIDevice3};
use windows::core::Interface;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

const LIBRARY: &str = "av_libglesv2.dll";
/// All shaders of the app are well below this. More is left over from other versions.
const MOST_KEPT: u64 = 32 * 1024 * 1024;

const TRUE: u32 = 1;
const NONE: i32 = 0x3038;
const PLATFORM_DEVICE: u32 = 0x313F;
const D3D11_DEVICE: i32 = 0x33A1;
const OPENGL_ES_API: u32 = 0x30A0;
const ALPHA_SIZE: i32 = 0x3021;
const BLUE_SIZE: i32 = 0x3022;
const GREEN_SIZE: i32 = 0x3023;
const RED_SIZE: i32 = 0x3024;
const DEPTH_SIZE: i32 = 0x3025;
const STENCIL_SIZE: i32 = 0x3026;
const SAMPLES: i32 = 0x3031;
const SURFACE_TYPE: i32 = 0x3033;
const WINDOW_BIT: i32 = 4;
const RENDERABLE_TYPE: i32 = 0x3040;
const OPENGL_ES3_BIT: i32 = 0x40;
const CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const EXTENSIONS: i32 = 0x3055;

type Handle = *mut c_void;
type SetBlob = extern "system" fn(*const u8, isize, *const u8, isize);
type GetBlob = extern "system" fn(*const u8, isize, *mut u8, isize) -> isize;

macro_rules! functions {
    ($($field:ident: $name:literal, fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        #[derive(Clone, Copy)]
        struct Egl { $($field: unsafe extern "system" fn($($argument),*) $(-> $result)?,)* }

        impl Egl {
            /// # Safety
            /// `library` is ANGLE's.
            unsafe fn load(library: HMODULE) -> Option<Self> {
                // SAFETY: the types are those of EGL 1.5 and its extensions.
                unsafe { Some(Self { $($field: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn($($argument),*) $(-> $result)?>(GetProcAddress(library, concat!($name, "\0").as_ptr())?),)* }) }
            }
        }
    };
}

functions! {
    get_error: "EGL_GetError", fn() -> i32;
    get_platform_display: "EGL_GetPlatformDisplayEXT", fn(u32, Handle, *const i32) -> Handle;
    create_device: "EGL_CreateDeviceANGLE", fn(i32, Handle, *const isize) -> Handle;
    release_device: "EGL_ReleaseDeviceANGLE", fn(Handle) -> u32;
    initialize: "EGL_Initialize", fn(Handle, *mut i32, *mut i32) -> u32;
    terminate: "EGL_Terminate", fn(Handle) -> u32;
    query_string: "EGL_QueryString", fn(Handle, i32) -> *const c_char;
    bind_api: "EGL_BindAPI", fn(u32) -> u32;
    choose_config: "EGL_ChooseConfig", fn(Handle, *const i32, *mut Handle, i32, *mut i32) -> u32;
    get_config_attribute: "EGL_GetConfigAttrib", fn(Handle, Handle, i32, *mut i32) -> u32;
    create_context: "EGL_CreateContext", fn(Handle, Handle, Handle, *const i32) -> Handle;
    destroy_context: "EGL_DestroyContext", fn(Handle, Handle) -> u32;
    create_window_surface: "EGL_CreateWindowSurface", fn(Handle, Handle, Handle, *const i32) -> Handle;
    destroy_surface: "EGL_DestroySurface", fn(Handle, Handle) -> u32;
    make_current: "EGL_MakeCurrent", fn(Handle, Handle, Handle, Handle) -> u32;
    swap_interval: "EGL_SwapInterval", fn(Handle, i32) -> u32;
    swap_buffers: "EGL_SwapBuffers", fn(Handle, Handle) -> u32;
    get_proc_address: "EGL_GetProcAddress", fn(*const c_char) -> *const c_void;
}

/// Current on the thread that made it for as long as it lives.
pub struct Angle {
    egl: Egl,
    /// Direct3D's, and ANGLE's handle for it.
    device: ID3D11Device,
    handle: Handle,
    display: Handle,
    /// Null until they are made.
    context: Handle,
    surface: Handle,
    stencil: usize,
}

impl Angle {
    /// The window has to live longer. `shaders` is the folder for compiled shaders.
    pub fn new(window: &Window, shaders: Option<&Path>) -> Result<Self, Box<dyn Error>> {
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else { return Err("no Win32 window".into()) };
        let library = load_library()?;
        // SAFETY: the library is ANGLE's.
        let egl = unsafe { Egl::load(library) }.ok_or("ANGLE lacks a function")?;
        // SAFETY: EGL is called with handles it gave out itself, a window that is there, lists that end in NONE, and room
        // for as many results as it is told.
        unsafe {
            let fail = |what: &str| -> Box<dyn Error> { format!("ANGLE: {what} (0x{:x})", (egl.get_error)()).into() };
            let device = PREPARED.lock().unwrap().take().and_then(|device| device.join().ok()).unwrap_or_else(new_device)?;
            // From here on, dropping it tidies up.
            let mut angle = Self { egl, handle: (egl.create_device)(D3D11_DEVICE, device.as_raw(), null()), device, display: null_mut(), context: null_mut(), surface: null_mut(), stencil: 0 };
            let display = if angle.handle.is_null() { null_mut() } else { (egl.get_platform_display)(PLATFORM_DEVICE, angle.handle, null()) };
            if display.is_null() {
                return Err(fail("no display"));
            }
            angle.display = display;
            if (egl.initialize)(display, null_mut(), null_mut()) != TRUE || (egl.bind_api)(OPENGL_ES_API) != TRUE {
                return Err(fail("no Direct3D 11"));
            }
            if let Some(folder) = shaders {
                angle.keep_shaders(folder);
            }
            let wanted = [SURFACE_TYPE, WINDOW_BIT, RENDERABLE_TYPE, OPENGL_ES3_BIT, RED_SIZE, 8, GREEN_SIZE, 8, BLUE_SIZE, 8, ALPHA_SIZE, 8, STENCIL_SIZE, 8, NONE];
            let mut configs = [null_mut(); 64];
            let mut count = 0;
            if (egl.choose_config)(display, wanted.as_ptr(), configs.as_mut_ptr(), configs.len() as i32, &mut count) != TRUE {
                return Err(fail("no configuration"));
            }
            let about = |config: Handle, what: i32| {
                let mut value = 0;
                (egl.get_config_attribute)(display, config, what, &mut value);
                value
            };
            let eight_bits = |config: &Handle| [RED_SIZE, GREEN_SIZE, BLUE_SIZE, ALPHA_SIZE].iter().all(|&channel| about(*config, channel) == 8);
            let config = configs[..count as usize].iter().copied().filter(eight_bits).min_by_key(|&config| [SAMPLES, DEPTH_SIZE, STENCIL_SIZE].map(|what| about(config, what)));
            let config = config.ok_or("ANGLE has no configuration with 8 bits per channel")?;
            angle.stencil = about(config, STENCIL_SIZE) as usize;
            angle.context = (egl.create_context)(display, config, null_mut(), [CONTEXT_MAJOR_VERSION, 3, NONE].as_ptr());
            if angle.context.is_null() {
                return Err(fail("no OpenGL ES 3"));
            }
            angle.surface = (egl.create_window_surface)(display, config, handle.hwnd.get() as Handle, null());
            if angle.surface.is_null() {
                return Err(fail("the window can't be drawn to"));
            }
            angle.make_current()?;
            Ok(angle)
        }
    }

    /// Has the driver let go of what it keeps to be quick, and will make again when it needs it.
    pub fn trim(&self) {
        // SAFETY: a function of the context that is current, without arguments.
        unsafe {
            let release = (self.egl.get_proc_address)(c"glReleaseShaderCompiler".as_ptr());
            if !release.is_null() {
                std::mem::transmute::<*const c_void, unsafe extern "system" fn()>(release)();
            }
        }
        if let Ok(device) = self.device.cast::<IDXGIDevice3>() {
            // SAFETY: a device of its own.
            unsafe { device.Trim() };
        }
    }

    /// Begins anew after the graphics device was lost, as when its driver is updated.
    pub fn revive(&mut self, window: &Window) -> Result<(), Box<dyn Error>> {
        // A window takes one surface at a time, and the new display has the old one's handle.
        self.close();
        *self = Self::new(window, SHADERS.get().map(PathBuf::as_path))?;
        Ok(())
    }

    pub fn stencil(&self) -> usize {
        self.stencil
    }

    /// Finds OpenGL's functions.
    pub fn functions(&self) -> impl Fn(&CStr) -> *const c_void + use<> {
        let find = self.egl.get_proc_address;
        // SAFETY: only looks the name up, in a library that stays loaded.
        move |name| unsafe { find(name.as_ptr()) }
    }

    pub fn wait_for_screen(&self, wait: bool) -> bool {
        // SAFETY: a display of its own.
        unsafe { (self.egl.swap_interval)(self.display, wait.into()) == TRUE }
    }

    pub fn swap(&self) -> Result<(), Box<dyn Error>> {
        // SAFETY: a display and surface of its own.
        if unsafe { (self.egl.swap_buffers)(self.display, self.surface) } == TRUE { Ok(()) } else { Err(self.failed("a frame could not be shown")) }
    }

    /// Takes over the window's new size. ANGLE asks for it when a surface becomes current, and passes over one that is.
    pub fn resize(&self) -> Result<(), Box<dyn Error>> {
        // SAFETY: a display of its own.
        unsafe { (self.egl.make_current)(self.display, null_mut(), null_mut(), null_mut()) };
        self.make_current()
    }

    fn make_current(&self) -> Result<(), Box<dyn Error>> {
        // SAFETY: a display, surface and context of its own.
        let done = unsafe { (self.egl.make_current)(self.display, self.surface, self.surface, self.context) } == TRUE;
        if done { Ok(()) } else { Err(self.failed("the window can't be drawn to")) }
    }

    fn failed(&self, what: &str) -> Box<dyn Error> {
        // SAFETY: takes nothing.
        format!("ANGLE: {what} (0x{:x})", unsafe { (self.egl.get_error)() }).into()
    }

    /// Without it, ANGLE keeps them in memory, and compiles them again at every start.
    fn keep_shaders(&self, folder: &Path) {
        if std::fs::create_dir_all(folder).is_err() {
            return;
        }
        let files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().collect();
        if files.iter().filter_map(|file| file.metadata().ok()).map(|file| file.len()).sum::<u64>() > MOST_KEPT {
            files.iter().for_each(|file| _ = std::fs::remove_file(file.path()));
        }
        let _ = SHADERS.set(folder.into());
        // SAFETY: the display is initialized, the extension there, and the functions are of the types it asks for.
        unsafe {
            let extensions = (self.egl.query_string)(self.display, EXTENSIONS);
            if extensions.is_null() || !CStr::from_ptr(extensions).to_string_lossy().contains("EGL_ANDROID_blob_cache") {
                return;
            }
            let set = (self.egl.get_proc_address)(c"eglSetBlobCacheFuncsANDROID".as_ptr());
            if !set.is_null() {
                let set: extern "system" fn(Handle, SetBlob, GetBlob) = std::mem::transmute(set);
                set(self.display, write_shader, read_shader);
            }
        }
    }
}

impl Drop for Angle {
    fn drop(&mut self) {
        self.close();
    }
}

impl Angle {
    fn close(&mut self) {
        // SAFETY: handles of its own, unused from here on.
        unsafe {
            if !self.display.is_null() {
                (self.egl.make_current)(self.display, null_mut(), null_mut(), null_mut());
            }
            if !self.surface.is_null() {
                (self.egl.destroy_surface)(self.display, self.surface);
            }
            if !self.context.is_null() {
                (self.egl.destroy_context)(self.display, self.context);
            }
            if !self.display.is_null() {
                (self.egl.terminate)(self.display);
            }
            if !self.handle.is_null() {
                (self.egl.release_device)(self.handle);
            }
        }
        (self.handle, self.display, self.surface, self.context) = (null_mut(), null_mut(), null_mut(), null_mut());
    }
}

/// Loading the graphics driver takes a good part of the start, and can go on while the window is made.
static PREPARED: Mutex<Option<JoinHandle<windows::core::Result<ID3D11Device>>>> = Mutex::new(None);

/// Begins to make the device the first [`Angle`] will use.
pub fn prepare() {
    *PREPARED.lock().unwrap() = std::thread::Builder::new().name("graphics device".into()).spawn(new_device).ok();
}

/// ANGLE would make one too, but with threads of the driver's that only help apps with much more to draw.
fn new_device() -> windows::core::Result<ID3D11Device> {
    let mut device = None;
    let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
    // SAFETY: `device` lives through the call, and what isn't wanted may be left out.
    unsafe {
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, None)?;
    }
    let device = device.ok_or_else(windows::core::Error::empty)?;
    // The driver keeps the buffers of every frame that waits. Without this up to three do.
    // SAFETY: the device was just made.
    unsafe { device.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)? };
    Ok(device)
}

/// Only from the program's own folder. It is never unloaded.
fn load_library() -> Result<HMODULE, Box<dyn Error>> {
    let path = std::env::current_exe()?.with_file_name(LIBRARY);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a string that ends in zero.
    let library = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if library.is_null() { Err(format!("{LIBRARY}: {}", std::io::Error::last_os_error()).into()) } else { Ok(library) }
}

/// ANGLE's functions for this take no argument of the caller's.
static SHADERS: OnceLock<PathBuf> = OnceLock::new();

/// # Safety
/// `key` points to `length` bytes.
unsafe fn shader_file(key: *const u8, length: isize) -> Option<PathBuf> {
    // SAFETY: as promised above.
    let key = unsafe { std::slice::from_raw_parts(key, usize::try_from(length).ok()?) };
    Some(SHADERS.get()?.join(key.iter().map(|byte| format!("{byte:02x}")).collect::<String>()))
}

extern "system" fn write_shader(key: *const u8, key_length: isize, value: *const u8, length: isize) {
    let Ok(size) = usize::try_from(length) else { return };
    // SAFETY: ANGLE passes a key and a value of these lengths.
    let (file, value) = unsafe { (shader_file(key, key_length), std::slice::from_raw_parts(value, size)) };
    let Some(file) = file else { return };
    // Half a shader must never be read, not even after a power cut in between.
    let part = file.with_extension(format!("{}", std::process::id()));
    if std::fs::write(&part, value).and_then(|()| std::fs::rename(&part, &file)).is_err() {
        let _ = std::fs::remove_file(part);
    }
}

/// The length of what is kept under the key, which is written to `value` if there is room for it.
extern "system" fn read_shader(key: *const u8, key_length: isize, value: *mut u8, room: isize) -> isize {
    // SAFETY: ANGLE passes a key of this length.
    let Some(file) = (unsafe { shader_file(key, key_length) }) else { return 0 };
    let Ok(room) = usize::try_from(room) else { return 0 };
    if room == 0 {
        return std::fs::metadata(file).map_or(0, |file| file.len() as isize);
    }
    let Ok(kept) = std::fs::read(file) else { return 0 };
    if kept.len() <= room {
        // SAFETY: ANGLE has room for `room` bytes at `value`.
        unsafe { std::ptr::copy_nonoverlapping(kept.as_ptr(), value, kept.len()) };
    }
    kept.len() as isize
}
