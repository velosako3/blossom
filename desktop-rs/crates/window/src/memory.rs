// SPDX-License-Identifier: AGPL-3.0-or-later
//! What this process's memory goes to, for the log: which part is ours and which the graphics driver's.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The system's allocator, which also knows how much of the heap is Rust's. The rest is Skia's, SQLite's and the driver's.
pub struct Counted;

static OWN: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        OWN.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        OWN.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        OWN.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        OWN.fetch_add(size, Relaxed);
        OWN.fetch_sub(layout.size(), Relaxed);
        unsafe { System.realloc(at, layout, size) }
    }
}

/// Megabytes in all, as Task Manager counts them. Quick, unlike [`report`]; None on a Windows too old to say.
#[cfg(windows)]
pub fn total() -> Option<f32> {
    counters().map(|counters| counters.0)
}

/// Megabytes in memory that are the app's alone, and those it was promised.
#[cfg(windows)]
fn counters() -> Option<(f32, f32)> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: plain data of the size given, filled in by the call.
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
        let size = size_of_val(&counters) as u32;
        (K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size) != 0).then_some((counters.PrivateWorkingSetSize as f32 / 1048576.0, counters.PrivateUsage as f32 / 1048576.0))
    }
}

#[cfg(target_os = "linux")]
pub fn total() -> Option<f32> {
    let rollup = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let pss = rollup.lines().find_map(|line| line.strip_prefix("Pss:"))?;
    Some(pss.trim().trim_end_matches(" kB").parse::<f32>().ok()? / 1024.0)
}

/// Kilobytes that count, by what they are for: private working set on Windows, PSS on Linux. Largest first.
pub fn report() -> String {
    let mut parts: Vec<_> = parts().into_iter().filter(|(_, kb)| *kb > 0).collect();
    parts.sort_by_key(|(name, kb)| (std::cmp::Reverse(*kb), name.clone()));
    let mb = |kb: usize| kb as f32 / 1024.0;
    let total: usize = parts.iter().map(|(_, kb)| kb).sum();
    let mut line = format!("memory={:.1}MB | Rust's {:.1}", mb(total), mb(OWN.load(Relaxed) / 1024));
    #[cfg(windows)]
    if let Some((_, promised)) = counters() {
        line += &format!(" | promised {promised:.1}");
    }
    for (name, kb) in parts.iter().take(14) {
        line += &format!(" | {name} {:.1}", mb(*kb));
    }
    line
}

#[cfg(target_os = "linux")]
fn parts() -> HashMap<String, usize> {
    let mut parts = HashMap::new();
    let mut name = String::new();
    for line in std::fs::read_to_string("/proc/self/smaps").unwrap_or_default().lines() {
        if let Some(size) = line.strip_prefix("Pss:") {
            let kb: usize = size.trim().trim_end_matches(" kB").parse().unwrap_or(0);
            *parts.entry(name.clone()).or_default() += kb;
        } else if line.split(' ').next().is_some_and(|range| range.contains('-')) {
            let file = line.split_whitespace().nth(5).unwrap_or("unnamed");
            name = file.rsplit('/').next().unwrap_or(file).to_owned();
        }
    }
    parts
}

#[cfg(windows)]
fn parts() -> HashMap<String, usize> {
    use windows_sys::Win32::System::Memory::{
        GetProcessHeaps, HeapLock, HeapUnlock, HeapWalk, MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PROCESS_HEAP_ENTRY,
        VirtualQuery,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    const PAGE: usize = 4096;
    const VALID: usize = 1;
    const SHARED: usize = 1 << 15;
    let query = |at: usize| {
        // SAFETY: the structure is plain data and lives through the call; any address may be asked about.
        unsafe {
            let mut region: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            (VirtualQuery(at as _, &mut region, size_of_val(&region)) != 0).then_some(region)
        }
    };

    // All of a reservation that is committed.
    let size = |base: usize| {
        let (mut at, mut committed) = (base, 0);
        while let Some(region) = query(at).filter(|region| region.AllocationBase as usize == base) {
            at += region.RegionSize;
            committed += if region.State == MEM_COMMIT { region.RegionSize } else { 0 };
        }
        committed
    };

    // Which reservations are heaps. Their addresses are looked up after the walk: nothing may allocate while a heap is locked.
    let mut heaps = [std::ptr::null_mut(); 64];
    // SAFETY: the array is as long as said.
    let count = unsafe { GetProcessHeaps(heaps.len() as u32, heaps.as_mut_ptr()) } as usize;
    // Walking a heap touches all of it, which brings back what `cold` had given away. Unasked, its memory counts as "other".
    let detailed = std::env::var_os("BLOSSOM_BLOCKS").is_some();
    let firsts: Vec<usize> = heaps[..count.min(heaps.len())].iter().filter_map(|&heap| query(heap as usize)).map(|region| region.AllocationBase as usize).collect();
    let count = if detailed { count } else { 0 };
    let mut blocks = vec![0usize; 100_000];
    let mut found = 0;
    let mut used = 0;
    // Made before a heap is locked, for it can't grow while one is walked.
    let mut sizes: Vec<(usize, usize)> = Vec::with_capacity(if detailed { 400_000 } else { 0 });
    for (index, &heap) in heaps[..count.min(heaps.len())].iter().enumerate() {
        // SAFETY: a heap of this process, locked while it is walked; the entry is plain data that starts zeroed.
        unsafe {
            if HeapLock(heap) == 0 {
                continue;
            }
            let mut entry: PROCESS_HEAP_ENTRY = std::mem::zeroed();
            let mut last = 0;
            while found < blocks.len() && HeapWalk(heap, &mut entry) != 0 {
                if entry.wFlags & 4 != 0 {
                    used += entry.cbData as usize;
                    if sizes.len() < sizes.capacity() {
                        sizes.push((index, entry.cbData as usize));
                    }
                }
                // One address per 64 KB is enough to find the reservation.
                if entry.lpData as usize >> 16 != last {
                    last = entry.lpData as usize >> 16;
                    blocks[found] = entry.lpData as usize;
                    found += 1;
                }
            }
            HeapUnlock(heap);
        }
    }
    let heaps: std::collections::HashSet<usize> = blocks[..found].iter().filter_map(|&at| query(at)).map(|region| region.AllocationBase as usize).collect();

    let mut parts: HashMap<String, usize> = HashMap::new();
    let mut stacks = std::collections::HashSet::new();
    let mut private = Vec::new();
    let mut at = 0usize;
    while let Some(region) = query(at) {
        let (start, base) = (region.BaseAddress as usize, region.AllocationBase as usize);
        at = start + region.RegionSize;
        if region.State != MEM_COMMIT {
            continue;
        }
        if region.Protect & PAGE_GUARD != 0 {
            stacks.insert(base);
            continue;
        }
        let mut resident = 0;
        let mut pages: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = Vec::new();
        for chunk in (start..at).step_by(PAGE * 512) {
            pages.clear();
            // SAFETY: an array of plain data, filled in by the call; `Flags` is one view of a union of integers.
            unsafe {
                pages.extend((chunk..at.min(chunk + PAGE * 512)).step_by(PAGE).map(|page| {
                    let mut info: PSAPI_WORKING_SET_EX_INFORMATION = std::mem::zeroed();
                    info.VirtualAddress = page as _;
                    info
                }));
                if K32QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr().cast(), size_of_val(&*pages) as u32) != 0 {
                    resident += pages.iter().filter(|page| page.VirtualAttributes.Flags & (VALID | SHARED) == VALID).count() * PAGE / 1024;
                }
            }
        }
        if resident == 0 {
            continue;
        }
        if region.Type == MEM_IMAGE {
            let mut path = [0u16; 512];
            // SAFETY: the base of a loaded module is its handle, and the length is the array's.
            let length = unsafe { GetModuleFileNameW(base as _, path.as_mut_ptr(), path.len() as u32) } as usize;
            let path = String::from_utf16_lossy(&path[..length]);
            *parts.entry(path.rsplit('\\').next().unwrap_or_default().to_lowercase()).or_default() += resident;
        } else if region.Type == MEM_MAPPED {
            *parts.entry("mapped".into()).or_default() += resident;
        } else {
            private.push((base, resident));
        }
    }
    let mut other: HashMap<usize, usize> = HashMap::new();
    let mut reserved: HashMap<usize, usize> = HashMap::new();
    for (base, resident) in private {
        if heaps.contains(&base) {
            *parts.entry(format!("heap (in use {:.1})", used as f32 / 1048576.0)).or_default() += resident;
        } else if stacks.contains(&base) {
            *parts.entry("stacks".into()).or_default() += resident;
        } else {
            *other.entry(base).or_default() += resident;
            reserved.entry(base).or_insert_with(|| size(base));
        }
    }
    if detailed {
        let mut per_heap: HashMap<usize, (usize, HashMap<usize, usize>)> = HashMap::new();
        for (heap, size) in sizes {
            let (total, by_size) = per_heap.entry(heap).or_default();
            *total += size;
            *by_size.entry(size).or_default() += 1;
        }
        for (heap, (total, by_size)) in per_heap {
            let mut by_size: Vec<_> = by_size.into_iter().collect();
            by_size.sort_by_key(|(size, count)| std::cmp::Reverse(size * count));
            let largest: Vec<_> = by_size.iter().take(25).map(|(size, count)| format!("{count}x{size}")).collect();
            eprintln!("heap {heap}: {} KB in use, mostly {}", total / 1024, largest.join(" "));
        }
        let mut sizes: std::collections::BTreeMap<usize, usize> = Default::default();
        other.values().for_each(|kb| *sizes.entry(*kb).or_default() += 1);
        eprintln!("blocks by size in KB: {}", sizes.iter().rev().take(60).map(|(kb, n)| format!("{n}x{kb}")).collect::<Vec<_>>().join(" "));
    }
    // What is left of the largest in MB, and of how much; "h" where a heap begins.
    let mut largest: Vec<_> = other.iter().map(|(base, kb)| (*kb, *base)).collect();
    largest.sort_unstable_by(|a, b| b.cmp(a));
    let largest = largest.iter().take(14).map(|(kb, base)| {
        let heap = if firsts.contains(base) { "h" } else { "" };
        format!("{heap}{:.1}/{:.1}", *kb as f32 / 1024.0, reserved[base] as f32 / 1048576.0)
    });
    parts.insert(format!("other ({} blocks: {})", other.len(), largest.collect::<Vec<_>>().join(" ")), other.values().sum());
    parts
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_parts_add_up_to_something() {
        let report = super::report();
        let total: f32 = report.strip_prefix("memory=").unwrap().split("MB").next().unwrap().parse().unwrap();
        assert!(total > 0.5, "{report}");
    }
}
