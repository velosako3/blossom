// SPDX-License-Identifier: AGPL-3.0-or-later
//! Memory nobody has touched for a while goes back to Windows. A graphics driver sets up tens of megabytes when it starts
//! and hardly looks at most of them again. Windows takes such pages from an app too, but only once memory runs short.
//!
//! What was taken stays valid: the first touch brings it back, usually from the pages Windows still has in memory. So
//! only what is in use stays. The memory remains promised to the app ("commit size" in Task Manager).

use std::time::{Duration, Instant};

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
    VirtualUnlock,
};

use crate::memory;

/// In megabytes. Below this everything may stay.
const ENOUGH: f32 = 18.0;
/// Between two looks at how much it is.
const LOOK: Duration = Duration::from_secs(1);
/// What isn't used from one round to the next is gone after the second.
const ROUND: Duration = Duration::from_secs(5);
/// So many megabytes more than the last round left, say after a page was opened, and the next one doesn't wait.
const MUCH_MORE: f32 = 4.0;
/// Taken at once, and the pause after it: what is in use comes back a few pages per frame, not all in one.
const STEP: usize = 1024 * 1024;
const PAUSE: Duration = Duration::from_millis(20);

/// Begins to look after it, for as long as the app runs.
pub fn give_back_what_is_unused() {
    _ = std::thread::Builder::new().name("unused memory".into()).stack_size(128 * 1024).spawn(|| {
        let mut left = 0.0;
        let mut rounded = Instant::now();
        loop {
            std::thread::sleep(LOOK);
            // A Windows too old to say how much it is goes without.
            let Some(megabytes) = memory::total() else { return };
            if megabytes > ENOUGH && (rounded.elapsed() > ROUND || megabytes > left + MUCH_MORE) {
                round();
                // What is in use comes back within a few frames.
                std::thread::sleep(LOOK);
                left = memory::total().unwrap_or(megabytes);
                rounded = Instant::now();
            }
        }
    });
}

/// Once through everything that is the app's alone.
fn round() {
    let mut at = 0usize;
    let mut taken = 0;
    loop {
        // SAFETY: plain data that lives through the call; any address may be asked about.
        let region = unsafe {
            let mut region: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if VirtualQuery(at as _, &mut region, size_of_val(&region)) == 0 {
                return;
            }
            region
        };
        let start = region.BaseAddress as usize;
        let end = start + region.RegionSize;
        let writable = region.Protect & (PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY) != 0;
        let own = region.Type == MEM_PRIVATE || region.Type == MEM_IMAGE && writable;
        if region.State == MEM_COMMIT && own && region.Protect & PAGE_GUARD == 0 {
            for part in (start..end).step_by(STEP) {
                let size = STEP.min(end - part);
                // SAFETY: takes the pages out of the working set and changes nothing about what is in them. Should the
                // region be gone by now, the call fails. That it reports pages "not locked" is what is wanted.
                unsafe { VirtualUnlock(part as _, size) };
                taken += size;
                if taken >= STEP {
                    taken = 0;
                    std::thread::sleep(PAUSE);
                }
            }
        }
        at = end;
    }
}
