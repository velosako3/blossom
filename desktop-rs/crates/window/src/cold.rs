// SPDX-License-Identifier: AGPL-3.0-or-later
//! Memory nobody has touched for a while goes back to Windows. A graphics driver sets up tens of megabytes when it starts
//! and hardly looks at most of them again. Windows takes such pages from an app too, but only once memory runs short.
//!
//! What was taken stays valid: the first touch brings it back, usually from the pages Windows still has in memory. So
//! only what is in use stays. The memory remains promised to the app ("commit size" in Task Manager).

use std::time::Duration;

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
    VirtualUnlock,
};

use crate::memory;

/// In megabytes. Below this everything may stay.
const ENOUGH: f32 = 6.0;
/// Once through everything takes this long, and then it begins again. What isn't used in that time is gone after the
/// next, so how much is left hardly moves. Taking all of it at once now and then made it go up and down.
const ROUND: Duration = Duration::from_secs(2);
/// A little at a time: what is in use comes back a few pages per frame.
const STEPS: u32 = 50;
/// Bytes to expect before anyone has counted them.
const FIRST: usize = 100 * 1024 * 1024;
/// Taken at once at most, so that nobody waits long for the list of pages.
const PART: usize = 256 * 1024;

/// Begins to look after it, for as long as the app runs.
pub fn give_back_what_is_unused() {
    _ = std::thread::Builder::new().name("unused memory".into()).stack_size(128 * 1024).spawn(|| {
        let mut round = Round { at: 0, step: FIRST / STEPS as usize, seen: 0 };
        loop {
            std::thread::sleep(ROUND / STEPS);
            if round.at == 0 {
                // A Windows too old to say how much it is goes without.
                let Some(megabytes) = memory::total() else { return };
                if megabytes < ENOUGH {
                    std::thread::sleep(ROUND);
                    continue;
                }
            }
            round.go_on();
        }
    });
}

struct Round {
    /// The address it got to.
    at: usize,
    /// Bytes per step, after how many there were the last time, and how many there are so far this time.
    step: usize,
    seen: usize,
}

impl Round {
    fn go_on(&mut self) {
        let mut taken = 0;
        while taken <= self.step {
            // SAFETY: plain data that lives through the call; any address may be asked about.
            let region = unsafe {
                let mut region: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                if VirtualQuery(self.at as _, &mut region, size_of_val(&region)) == 0 {
                    *self = Self { at: 0, step: self.seen / STEPS as usize, seen: 0 };
                    return;
                }
                region
            };
            let end = region.BaseAddress as usize + region.RegionSize;
            let writable = region.Protect & (PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY) != 0;
            let own = region.Type == MEM_PRIVATE || region.Type == MEM_IMAGE && writable;
            if region.State != MEM_COMMIT || !own || region.Protect & PAGE_GUARD != 0 {
                self.at = end;
                continue;
            }
            let size = PART.min(end - self.at);
            // SAFETY: takes the pages out of the working set and changes nothing about what is in them. Should the
            // region be gone by now, the call fails. That it reports pages "not locked" is what is wanted.
            unsafe { VirtualUnlock(self.at as _, size) };
            self.at += size;
            taken += size;
            self.seen += size;
        }
    }
}
