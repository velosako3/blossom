// SPDX-License-Identifier: AGPL-3.0-or-later
//! What Windows doesn't say by itself: whether anything of the window can be seen, and when the desktop is put together.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Area {
    fn holds(self, other: Area) -> bool {
        self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
    }
}

/// Whether one of `above` hides all of `window`. Several that do so together don't count: the window is then drawn for
/// nobody, which costs only what it cost before.
fn hidden_by(window: Area, above: impl IntoIterator<Item = Area>) -> bool {
    above.into_iter().any(|other| other.holds(window))
}

/// Whether the window is on another virtual desktop, or lies completely under one other window. `window` is its handle.
#[cfg(windows)]
pub fn covered(window: isize) -> bool {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, RGN_ERROR};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GW_HWNDPREV, GWL_EXSTYLE, GetWindow, GetWindowLongW, IsIconic, IsWindowVisible, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };

    /// More windows than anyone has. The order can change while it is walked, which could otherwise go round in circles.
    const MOST: usize = 1_000;

    // SAFETY: these take any handle, also one that is gone by now, and write to live variables of the size given.
    let cloaked = |window: HWND| unsafe {
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), size_of::<u32>() as u32) == 0 && cloaked != 0
    };
    // SAFETY: as above.
    let area = |window: HWND| unsafe {
        let mut area: RECT = std::mem::zeroed();
        let found = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut area).cast(), size_of::<RECT>() as u32) == 0;
        found.then_some(Area { left: area.left, top: area.top, right: area.right, bottom: area.bottom })
    };
    // Layered windows can be see-through, and those with a region can have holes.
    // SAFETY: as above; the region is ours and deleted again.
    let solid = |window: HWND| unsafe {
        if IsWindowVisible(window) == 0 || IsIconic(window) != 0 || GetWindowLongW(window, GWL_EXSTYLE) as u32 & (WS_EX_LAYERED | WS_EX_TRANSPARENT) != 0 {
            return false;
        }
        let region = CreateRectRgn(0, 0, 0, 0);
        let whole = GetWindowRgn(window, region) == RGN_ERROR;
        DeleteObject(region);
        whole && !cloaked(window)
    };

    let window = window as HWND;
    if cloaked(window) {
        return true;
    }
    let Some(own) = area(window) else { return false };
    // SAFETY: as above; null ends the walk.
    let above = std::iter::successors(Some(window), |&window| Some(unsafe { GetWindow(window, GW_HWNDPREV) }).filter(|above| !above.is_null()));
    hidden_by(own, above.skip(1).take(MOST).filter(|&above| solid(above)).filter_map(area))
}

/// Waits until the desktop has been put together once more. False if there is no telling.
#[cfg(windows)]
pub fn wait_for_composition() -> bool {
    // SAFETY: takes nothing.
    unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area { left, top, right, bottom }
    }

    #[test]
    fn only_a_window_over_all_of_it_hides_it() {
        let window = area(100, 100, 500, 400);
        assert!(hidden_by(window, [area(0, 0, 50, 50), area(100, 100, 500, 400)]));
        assert!(hidden_by(window, [area(-8, -8, 1928, 1088)]));
        assert!(!hidden_by(window, [area(101, 0, 1920, 1080)]));
        assert!(!hidden_by(window, [area(0, 0, 300, 1080), area(300, 0, 1920, 1080)]));
        assert!(!hidden_by(window, []));
    }

    /// Real windows, put over each other.
    #[cfg(windows)]
    #[test]
    fn windows_says_what_lies_above() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, WS_EX_LAYERED, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
        };
        let window = |style: u32, at: (i32, i32), size: (i32, i32)| {
            let null = std::ptr::null_mut();
            // SAFETY: the class is the system's own, and both strings end in a zero.
            let window = unsafe {
                CreateWindowExW(style | WS_EX_TOPMOST, windows_sys::w!("STATIC"), windows_sys::w!(""), WS_POPUP | WS_VISIBLE, at.0, at.1, size.0, size.1, null, null, null, null as _)
            };
            assert!(!window.is_null(), "{}", std::io::Error::last_os_error());
            window
        };
        let below = window(0, (200, 200), (300, 200));
        assert!(!covered(below as isize));
        let glass = window(WS_EX_LAYERED, (100, 100), (600, 500));
        assert!(!covered(below as isize), "a layered window may be see-through");
        let beside = window(0, (260, 100), (600, 500));
        assert!(!covered(below as isize), "part of it can be seen");
        let above = window(0, (100, 100), (600, 500));
        assert!(covered(below as isize));
        // SAFETY: windows of this thread, each destroyed once.
        unsafe {
            ShowWindow(above, SW_HIDE);
            assert!(!covered(below as isize), "a hidden window hides nothing");
            ShowWindow(above, SW_SHOWNOACTIVATE);
            assert!(covered(below as isize));
            for window in [above, beside, glass] {
                DestroyWindow(window);
            }
            assert!(!covered(below as isize));
            DestroyWindow(below);
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_desktop_sets_the_pace() {
        let began = std::time::Instant::now();
        assert!((0..30).all(|_| wait_for_composition()));
        println!("30 compositions took {:?}", began.elapsed());
        assert!(began.elapsed() < std::time::Duration::from_secs(5));
    }
}
