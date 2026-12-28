// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the operating system knows about this process.

use std::time::Duration;

/// Time since the system started this process, loading of the executable included.
#[cfg(target_os = "linux")]
pub fn age() -> Option<Duration> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // The name in brackets may hold spaces; the start time is field 22, the 20th after it.
    let started: f64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
    // SAFETY: `now` is a valid timespec to write to, and sysconf takes a plain value.
    let (now, ticks) = unsafe {
        let mut now = std::mem::zeroed::<libc::timespec>();
        libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now);
        (now, libc::sysconf(libc::_SC_CLK_TCK) as f64)
    };
    Duration::try_from_secs_f64(now.tv_sec as f64 + now.tv_nsec as f64 / 1e9 - started / ticks).ok()
}

#[cfg(windows)]
pub fn age() -> Option<Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;

    let [created, ..] = times()?;
    let mut now = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: a live FILETIME to write to.
    unsafe { GetSystemTimePreciseAsFileTime(&mut now) };
    Some(Duration::from_nanos(ticks(now).checked_sub(created)? * 100))
}

/// How long processors have worked for this process so far.
#[cfg(target_os = "linux")]
pub fn worked() -> Option<Duration> {
    // SAFETY: `used` is plain data to write to.
    let used = unsafe {
        let mut used = std::mem::zeroed::<libc::rusage>();
        (libc::getrusage(libc::RUSAGE_SELF, &mut used) == 0).then_some(used)
    }?;
    let time = |t: libc::timeval| Duration::from_secs(t.tv_sec as u64) + Duration::from_micros(t.tv_usec as u64);
    Some(time(used.ru_utime) + time(used.ru_stime))
}

#[cfg(windows)]
pub fn worked() -> Option<Duration> {
    let [_, kernel, user] = times()?;
    Some(Duration::from_nanos((kernel + user) * 100))
}

/// When the process was created, and its time in the kernel and outside, in steps of 100 ns.
#[cfg(windows)]
fn times() -> Option<[u64; 3]> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: every pointer is to a live FILETIME, and the pseudo handle needs no closing.
    let known = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) } != 0;
    known.then(|| [created, kernel, user].map(ticks))
}

#[cfg(windows)]
fn ticks(t: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// glibc keeps an arena per thread and grows its mmap threshold after the first large free, so every decoded cover
/// would stay on some thread's heap. One arena pair and a fixed threshold give that memory back at once.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn tune_allocator() {
    // SAFETY: called before any other thread exists; plain values.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn tune_allocator() {}

/// Gives back what starting up needed and nothing uses any more: compiled shaders, decoded pictures, parsed answers.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn give_back_memory() {
    // SAFETY: may be called at any time from any thread.
    unsafe { libc::malloc_trim(0) };
}

/// The same on Windows: every heap in the process, the graphics driver's included, drops the free blocks it hoards.
#[cfg(windows)]
pub fn give_back_memory() {
    use windows_sys::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
    use windows_sys::Win32::System::SystemServices::{HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION};
    let how = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, Flags: 0 };
    // SAFETY: no heap means all of them; the structure is the one this class takes, with its size.
    unsafe { HeapSetInformation(std::ptr::null_mut(), HeapOptimizeResources, (&raw const how).cast(), size_of_val(&how)) };
}

#[cfg(not(any(windows, all(target_os = "linux", target_env = "gnu"))))]
pub fn give_back_memory() {}

/// The name the Start menu entry carries too, by which Windows finds blossom's name and icon for its player controls.
#[cfg(windows)]
pub fn identify() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    // SAFETY: a constant string that ends in a zero.
    unsafe { SetCurrentProcessExplicitAppUserModelID(windows_sys::w!("blossom.preview")) };
}

#[cfg(not(windows))]
pub fn identify() {}

/// A message box, for a start by double click, which has no console to print to.
#[cfg(windows)]
pub fn show_error(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide(title));
    // SAFETY: both strings end in a zero and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// Shows a page in the browser.
#[cfg(windows)]
pub fn open_url(url: &str) -> std::io::Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (open, url) = (wide("open"), wide(url));
    let none = std::ptr::null();
    // SAFETY: both strings end in a zero and outlive the call; the others may be null.
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), open.as_ptr(), url.as_ptr(), none, none, SW_SHOWNORMAL) };
    // Up to 32 it is an error, as the documentation has it.
    if result as usize > 32 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(target_os = "linux")]
pub fn open_url(url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("xdg-open").arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // Someone has to wait for it, or it stays behind as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}
