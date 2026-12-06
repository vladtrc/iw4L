use std::{
    alloc::{GlobalAlloc, Layout},
    cell::Cell,
    ffi::CStr,
    future::Future,
    pin::Pin,
    sync::atomic::{AtomicI64, AtomicU8, AtomicU64, AtomicUsize, Ordering},
    task::{Context, Poll},
};

use serde::Serialize;

const FALLBACK_SLOT: usize = 0;
const MAX_THREADS: usize = 256;
const MIN_TAG_PREFIX: usize = 16;

/// Coarse allocation ownership bucket (Unreal LLM-style).
///
/// Active only when `IW4L_ALLOC_TAGS` is set in the environment. When unset,
/// `ProcessCountingAllocator` adds zero bytes and zero tagging overhead.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub enum AllocTag {
    #[default]
    Untagged = 0,
    CommonAssets = 1,
    Localization = 2,
    MapAssets = 3,
    Images = 4,
    WorldImages = 5,
    Programs = 6,
    Shaders = 7,
    GpuTextures = 8,
    Pipelines = 9,
    FirstPerson = 10,
    Audio = 11,
    Navigation = 12,
    Render = 13,
    Sim = 14,
    Net = 15,
    Ui = 16,
    Perf = 17,
}

impl AllocTag {
    pub const COUNT: usize = 18;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Untagged,
        Self::CommonAssets,
        Self::Localization,
        Self::MapAssets,
        Self::Images,
        Self::WorldImages,
        Self::Programs,
        Self::Shaders,
        Self::GpuTextures,
        Self::Pipelines,
        Self::FirstPerson,
        Self::Audio,
        Self::Navigation,
        Self::Render,
        Self::Sim,
        Self::Net,
        Self::Ui,
        Self::Perf,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Untagged => "untagged",
            Self::CommonAssets => "common_assets",
            Self::Localization => "localization",
            Self::MapAssets => "map_assets",
            Self::Images => "images",
            Self::WorldImages => "world_images",
            Self::Programs => "programs",
            Self::Shaders => "shaders",
            Self::GpuTextures => "gpu_textures",
            Self::Pipelines => "pipelines",
            Self::FirstPerson => "first_person",
            Self::Audio => "audio",
            Self::Navigation => "navigation",
            Self::Render => "render",
            Self::Sim => "sim",
            Self::Net => "net",
            Self::Ui => "ui",
            Self::Perf => "perf",
        }
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::CommonAssets,
            2 => Self::Localization,
            3 => Self::MapAssets,
            4 => Self::Images,
            5 => Self::WorldImages,
            6 => Self::Programs,
            7 => Self::Shaders,
            8 => Self::GpuTextures,
            9 => Self::Pipelines,
            10 => Self::FirstPerson,
            11 => Self::Audio,
            12 => Self::Navigation,
            13 => Self::Render,
            14 => Self::Sim,
            15 => Self::Net,
            16 => Self::Ui,
            17 => Self::Perf,
            _ => Self::Untagged,
        }
    }
}

#[repr(C, align(64))]
struct TagCounters {
    live_bytes: AtomicI64,
    peak_bytes: AtomicI64,
    alloc_count: AtomicU64,
}

impl TagCounters {
    const fn new() -> Self {
        Self {
            live_bytes: AtomicI64::new(0),
            peak_bytes: AtomicI64::new(0),
            alloc_count: AtomicU64::new(0),
        }
    }
}

static TAG_COUNTERS: [TagCounters; AllocTag::COUNT] =
    [const { TagCounters::new() }; AllocTag::COUNT];

thread_local! {
    static CURRENT_TAG: Cell<u8> = const { Cell::new(AllocTag::Untagged as u8) };
}

/// Current thread's active allocation tag.
#[inline]
pub fn current_alloc_tag() -> AllocTag {
    AllocTag::from_u8(current_tag_u8())
}

#[inline]
fn current_tag_u8() -> u8 {
    CURRENT_TAG
        .try_with(Cell::get)
        .unwrap_or(AllocTag::Untagged as u8)
}

/// RAII guard that sets the thread-local allocation tag until dropped.
pub struct AllocScope {
    prev: u8,
}

impl Drop for AllocScope {
    #[inline]
    fn drop(&mut self) {
        let prev = self.prev;
        let _ = CURRENT_TAG.try_with(|c| c.set(prev));
    }
}

/// Enter an allocation tag scope on the current thread.
#[inline]
pub fn alloc_scope(tag: AllocTag) -> AllocScope {
    let prev = CURRENT_TAG
        .try_with(|c| c.replace(tag as u8))
        .unwrap_or(AllocTag::Untagged as u8);
    AllocScope { prev }
}

/// Future adapter that activates `tag` for the duration of every `poll`.
pub struct TaggedFuture<F> {
    tag: AllocTag,
    inner: F,
}

impl<F: Future> Future for TaggedFuture<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let _guard = alloc_scope(self.tag);
        // SAFETY: `inner` is structurally pinned inside `TaggedFuture`.
        unsafe { self.map_unchecked_mut(|s| &mut s.inner) }.poll(cx)
    }
}

/// Wrap a future so every `poll` attributes its heap allocations to `tag`.
#[inline]
pub fn tag_future<F: Future>(tag: AllocTag, inner: F) -> TaggedFuture<F> {
    TaggedFuture { tag, inner }
}

/// Snapshot of one allocation tag's live and peak heap bytes.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct AllocTagStat {
    pub tag: AllocTag,
    pub live_bytes: u64,
    pub peak_bytes: u64,
    pub alloc_count: u64,
}

/// Per-tag heap snapshot when `IW4L_ALLOC_TAGS` is enabled.
pub fn alloc_tag_stats() -> Option<[AllocTagStat; AllocTag::COUNT]> {
    if !alloc_tags_enabled() {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let c = &TAG_COUNTERS[i];
        AllocTagStat {
            tag: AllocTag::ALL[i],
            live_bytes: c.live_bytes.load(Ordering::Relaxed).max(0) as u64,
            peak_bytes: c.peak_bytes.load(Ordering::Relaxed).max(0) as u64,
            alloc_count: c.alloc_count.load(Ordering::Relaxed),
        }
    }))
}

/// One-line summary of non-trivial tags sorted by descending live MiB.
pub fn format_alloc_tag_summary(min_mib: f64) -> Option<String> {
    let mut stats = alloc_tag_stats()?.to_vec();
    stats.sort_by(|a, b| b.live_bytes.cmp(&a.live_bytes));
    let mut parts = Vec::new();
    let mut total_live: u64 = 0;
    for s in &stats {
        total_live = total_live.saturating_add(s.live_bytes);
        let live_mib = s.live_bytes as f64 / (1024.0 * 1024.0);
        let peak_mib = s.peak_bytes as f64 / (1024.0 * 1024.0);
        if live_mib >= min_mib || peak_mib >= min_mib * 2.0 {
            parts.push(format!(
                "{}={:.1}MiB(pk={:.1})",
                s.tag.as_str(),
                live_mib,
                peak_mib
            ));
        }
    }
    let total_mib = total_live as f64 / (1024.0 * 1024.0);
    Some(format!("total={total_mib:.1}MiB {}", parts.join(" ")))
}

#[inline]
fn record_tag_alloc(tag: u8, size: u64) {
    let idx = usize::from(tag).min(AllocTag::COUNT - 1);
    let c = &TAG_COUNTERS[idx];
    let prev = c.live_bytes.fetch_add(size as i64, Ordering::Relaxed);
    c.peak_bytes
        .fetch_max(prev.saturating_add(size as i64), Ordering::Relaxed);
    c.alloc_count.fetch_add(1, Ordering::Relaxed);
}

#[inline]
fn record_tag_dealloc(tag: u8, size: u64) {
    let idx = usize::from(tag).min(AllocTag::COUNT - 1);
    TAG_COUNTERS[idx]
        .live_bytes
        .fetch_sub(size as i64, Ordering::Relaxed);
}

#[inline]
fn tag_prefix(layout: Layout) -> usize {
    layout.align().max(MIN_TAG_PREFIX)
}

/// Whether per-tag allocation accounting (`IW4L_ALLOC_TAGS`) is enabled.
/// Read once on the first allocation and fixed for the lifetime of the process.
#[inline]
pub fn alloc_tags_enabled() -> bool {
    static STATE: AtomicU8 = AtomicU8::new(2);
    match STATE.load(Ordering::Relaxed) {
        0 => false,
        1 => true,
        _ => {
            let on = env_key_present(c"IW4L_ALLOC_TAGS");
            STATE.store(u8::from(on), Ordering::Relaxed);
            on
        }
    }
}

#[repr(C, align(64))]
struct ThreadCounters {
    alloc_count: AtomicU64,
    alloc_bytes: AtomicU64,
    dealloc_count: AtomicU64,
    dealloc_bytes: AtomicU64,
}

impl ThreadCounters {
    const fn new() -> Self {
        Self {
            alloc_count: AtomicU64::new(0),
            alloc_bytes: AtomicU64::new(0),
            dealloc_count: AtomicU64::new(0),
            dealloc_bytes: AtomicU64::new(0),
        }
    }
}

static SLOTS: [ThreadCounters; MAX_THREADS] = [const { ThreadCounters::new() }; MAX_THREADS];

static NEXT_SLOT: AtomicUsize = AtomicUsize::new(1);

static SATURATED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static SLOT: Cell<usize> = const { Cell::new(usize::MAX) };
}

fn slot() -> &'static ThreadCounters {
    let idx = SLOT
        .try_with(|cell| {
            let mut idx = cell.get();
            if idx == usize::MAX {
                idx = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
                if idx >= MAX_THREADS {
                    SATURATED.fetch_add(1, Ordering::Relaxed);
                    idx = MAX_THREADS - 1;
                    NEXT_SLOT.store(MAX_THREADS, Ordering::Relaxed);
                }
                cell.set(idx);
            }
            idx
        })
        .unwrap_or(FALLBACK_SLOT);
    &SLOTS[idx]
}

fn record_alloc(size: u64) {
    if !counting_enabled() {
        return;
    }
    let s = slot();
    s.alloc_count.fetch_add(1, Ordering::Relaxed);
    s.alloc_bytes.fetch_add(size, Ordering::Relaxed);
}

fn record_dealloc(size: u64) {
    if !counting_enabled() {
        return;
    }
    let s = slot();
    s.dealloc_count.fetch_add(1, Ordering::Relaxed);
    s.dealloc_bytes.fetch_add(size, Ordering::Relaxed);
}

/// Whether the counting allocator is actually counting. It is off unless
/// `IW4L_COUNTING_ALLOC` is set, so every figure derived from it is absent
/// rather than zero on an ordinary run — and a caller that cannot tell those
/// apart will report "no allocations" for "nobody was counting".
pub fn counting_enabled() -> bool {
    static STATE: AtomicU8 = AtomicU8::new(2);
    match STATE.load(Ordering::Relaxed) {
        0 => false,
        1 => true,
        _ => {
            let on = env_key_present(c"IW4L_COUNTING_ALLOC") || alloc_tags_enabled();
            STATE.store(u8::from(on), Ordering::Relaxed);
            on
        }
    }
}

fn env_key_present(key: &CStr) -> bool {
    // This runs inside GlobalAlloc; std::env::var_os may allocate recursively.
    // CStr supplies a valid terminated name; the returned storage is never read.
    !unsafe { getenv(key.as_ptr()) }.is_null()
}

unsafe extern "C" {
    fn getenv(name: *const core::ffi::c_char) -> *mut core::ffi::c_char;
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn malloc_trim(pad: usize) -> core::ffi::c_int;
}

pub fn release_freed_heap() -> std::time::Duration {
    let at = std::time::Instant::now();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe { malloc_trim(0) };
    }
    at.elapsed()
}

#[cfg(windows)]
static BACKING: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(not(windows))]
static BACKING: std::alloc::System = std::alloc::System;

pub struct ProcessCountingAllocator;

unsafe impl GlobalAlloc for ProcessCountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !alloc_tags_enabled() {
            let ptr = unsafe { BACKING.alloc(layout) };
            if !ptr.is_null() {
                record_alloc(layout.size() as u64);
            }
            return ptr;
        }
        unsafe { alloc_tagged(layout, false) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !alloc_tags_enabled() {
            let ptr = unsafe { BACKING.alloc_zeroed(layout) };
            if !ptr.is_null() {
                record_alloc(layout.size() as u64);
            }
            return ptr;
        }
        unsafe { alloc_tagged(layout, true) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if !alloc_tags_enabled() {
            record_dealloc(layout.size() as u64);
            unsafe { BACKING.dealloc(ptr, layout) };
            return;
        }
        unsafe { dealloc_tagged(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if !alloc_tags_enabled() {
            let resized = unsafe { BACKING.realloc(ptr, layout, new_size) };
            if !resized.is_null() {
                record_alloc(new_size as u64);
                record_dealloc(layout.size() as u64);
            }
            return resized;
        }
        unsafe { realloc_tagged(ptr, layout, new_size) }
    }
}

unsafe fn alloc_tagged(layout: Layout, zeroed: bool) -> *mut u8 {
    let prefix = tag_prefix(layout);
    let Some(total) = layout.size().checked_add(prefix) else {
        return std::ptr::null_mut();
    };
    let Ok(backing) = Layout::from_size_align(total, prefix) else {
        return std::ptr::null_mut();
    };
    let raw = if zeroed {
        unsafe { BACKING.alloc_zeroed(backing) }
    } else {
        unsafe { BACKING.alloc(backing) }
    };
    if raw.is_null() {
        return std::ptr::null_mut();
    }
    let tag = current_tag_u8();
    let user = unsafe { raw.add(prefix) };
    unsafe { *user.sub(1) = tag };
    record_alloc(layout.size() as u64);
    record_tag_alloc(tag, layout.size() as u64);
    user
}

unsafe fn dealloc_tagged(ptr: *mut u8, layout: Layout) {
    let prefix = tag_prefix(layout);
    let tag = unsafe { *ptr.sub(1) };
    let raw = unsafe { ptr.sub(prefix) };
    let backing = unsafe { Layout::from_size_align_unchecked(layout.size() + prefix, prefix) };
    record_dealloc(layout.size() as u64);
    record_tag_dealloc(tag, layout.size() as u64);
    unsafe { BACKING.dealloc(raw, backing) };
}

unsafe fn realloc_tagged(ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
    let prefix = tag_prefix(layout);
    let tag = unsafe { *ptr.sub(1) };
    let raw = unsafe { ptr.sub(prefix) };
    let old_backing = unsafe { Layout::from_size_align_unchecked(layout.size() + prefix, prefix) };
    let Some(new_total) = new_size.checked_add(prefix) else {
        return std::ptr::null_mut();
    };
    if Layout::from_size_align(new_total, prefix).is_err() {
        return std::ptr::null_mut();
    }
    let new_raw = unsafe { BACKING.realloc(raw, old_backing, new_total) };
    if new_raw.is_null() {
        return std::ptr::null_mut();
    }
    let new_user = unsafe { new_raw.add(prefix) };
    unsafe { *new_user.sub(1) = tag };
    record_alloc(new_size as u64);
    record_dealloc(layout.size() as u64);
    record_tag_alloc(tag, new_size as u64);
    record_tag_dealloc(tag, layout.size() as u64);
    new_user
}

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
pub struct ProcessAllocationStats {
    pub process_allocations: u64,
    pub process_allocation_bytes: u64,
    pub process_deallocations: u64,
    pub process_deallocation_bytes: u64,

    pub process_allocation_saturated: u64,
}

pub fn process_allocations() -> ProcessAllocationStats {
    let n = NEXT_SLOT.load(Ordering::Relaxed).clamp(1, MAX_THREADS);
    let mut stats = ProcessAllocationStats::default();
    for slot in &SLOTS[..n] {
        stats.process_allocations += slot.alloc_count.load(Ordering::Relaxed);
        stats.process_allocation_bytes += slot.alloc_bytes.load(Ordering::Relaxed);
        stats.process_deallocations += slot.dealloc_count.load(Ordering::Relaxed);
        stats.process_deallocation_bytes += slot.dealloc_bytes.load(Ordering::Relaxed);
    }
    stats.process_allocation_saturated = SATURATED.load(Ordering::Relaxed);
    stats
}

pub fn process_live_heap_bytes() -> Option<u64> {
    if !counting_enabled() {
        return None;
    }
    let stats = process_allocations();
    Some(
        stats
            .process_allocation_bytes
            .saturating_sub(stats.process_deallocation_bytes),
    )
}

pub fn process_allocation_slots_used() -> usize {
    NEXT_SLOT.load(Ordering::Relaxed).clamp(1, MAX_THREADS)
}

pub fn process_allocation_saturated() -> u64 {
    SATURATED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tagged_alloc_zeroed_realloc_and_cross_thread_dealloc() {
        let base_live = TAG_COUNTERS[AllocTag::Pipelines as usize]
            .live_bytes
            .load(Ordering::Relaxed);

        let ptr = {
            let _g = alloc_scope(AllocTag::Pipelines);
            assert_eq!(current_alloc_tag(), AllocTag::Pipelines);
            let layout = Layout::from_size_align(128, 64).unwrap();
            let p = unsafe { alloc_tagged(layout, true) };
            assert!(!p.is_null());
            assert_eq!(p as usize % 64, 0);
            let slice = unsafe { std::slice::from_raw_parts(p, 128) };
            assert!(slice.iter().all(|&b| b == 0));
            let grown = unsafe { realloc_tagged(p, layout, 512) };
            assert!(!grown.is_null());
            assert_eq!(grown as usize % 64, 0);
            grown
        };
        assert_eq!(current_alloc_tag(), AllocTag::Untagged);

        let mid_live = TAG_COUNTERS[AllocTag::Pipelines as usize]
            .live_bytes
            .load(Ordering::Relaxed);
        assert_eq!(mid_live - base_live, 512);

        // Deallocate on a different thread under a different active tag.
        let addr = ptr as usize;
        std::thread::spawn(move || {
            let _g = alloc_scope(AllocTag::Audio);
            let layout = Layout::from_size_align(512, 64).unwrap();
            unsafe { dealloc_tagged(addr as *mut u8, layout) };
        })
        .join()
        .unwrap();

        let end_live = TAG_COUNTERS[AllocTag::Pipelines as usize]
            .live_bytes
            .load(Ordering::Relaxed);
        assert_eq!(end_live, base_live);
    }
}
