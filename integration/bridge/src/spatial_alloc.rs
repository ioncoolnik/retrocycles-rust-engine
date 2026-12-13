//! Opt-in per-thread allocation measurement for the spatial worker only.
//! The default build retains the platform allocator without this wrapper.

#[derive(Clone, Copy, Default)]
pub(crate) struct Stats {
    pub allocations: u64,
    pub allocated_bytes: u64,
    pub deallocations: u64,
    pub deallocated_bytes: u64,
    pub peak_live_bytes: u64,
}

#[cfg(feature = "spatial-allocation-profile")]
mod enabled {
    use super::Stats;
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
        sync::atomic::{AtomicBool, AtomicU64, Ordering},
    };

    static ROUTE_ACTIVE: AtomicBool = AtomicBool::new(false);
    static ROUTE_LIVE: AtomicU64 = AtomicU64::new(0);
    static ROUTE_PEAK: AtomicU64 = AtomicU64::new(0);
    static ROUTE_CALLS: AtomicU64 = AtomicU64::new(0);
    static ROUTE_BYTES: AtomicU64 = AtomicU64::new(0);
    static ROUTE_STACK_RESERVE: AtomicU64 = AtomicU64::new(0);
    static ROUTE_STACK_COMMITTED: AtomicU64 = AtomicU64::new(0);
    static ROUTE_STACK_SAMPLE_FAILURES: AtomicU64 = AtomicU64::new(0);
    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
        fn VirtualQuery(
            address: *const std::ffi::c_void,
            info: *mut MemoryBasicInformation,
            length: usize,
        ) -> usize;
    }
    #[cfg(windows)]
    #[repr(C)]
    #[derive(Default)]
    struct MemoryBasicInformation {
        base_address: *mut std::ffi::c_void,
        allocation_base: *mut std::ffi::c_void,
        allocation_protect: u32,
        #[cfg(target_pointer_width = "64")]
        alignment: u32,
        region_size: usize,
        state: u32,
        protect: u32,
        kind: u32,
        #[cfg(target_pointer_width = "64")]
        alignment_end: u32,
    }
    thread_local! { static ROUTE_THREAD: Cell<bool> = const { Cell::new(false) }; }

    #[derive(Clone, Copy, Default)]
    struct State {
        active: bool,
        live_bytes: u64,
        stats: Stats,
    }

    thread_local! { static STATE: Cell<State> = const { Cell::new(State { active: false, live_bytes: 0, stats: Stats { allocations: 0, allocated_bytes: 0, deallocations: 0, deallocated_bytes: 0, peak_live_bytes: 0 } }) }; }

    struct ProfileAllocator;
    #[global_allocator]
    static ALLOCATOR: ProfileAllocator = ProfileAllocator;

    fn record_allocate(bytes: usize) {
        let _ = ROUTE_THREAD.try_with(|tag| {
            if tag.get() {
                ROUTE_CALLS.fetch_add(1, Ordering::Relaxed);
                ROUTE_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
                let live = ROUTE_LIVE.fetch_add(bytes as u64, Ordering::Relaxed) + bytes as u64;
                ROUTE_PEAK.fetch_max(live, Ordering::Relaxed);
            }
        });
        let _ = STATE.try_with(|state| {
            let mut s = state.get();
            if s.active {
                s.stats.allocations += 1;
                s.stats.allocated_bytes += bytes as u64;
                s.live_bytes += bytes as u64;
                s.stats.peak_live_bytes = s.stats.peak_live_bytes.max(s.live_bytes);
                state.set(s);
            }
        });
    }

    fn record_deallocate(bytes: usize) {
        let _ = ROUTE_THREAD.try_with(|tag| {
            if tag.get() {
                let _ = ROUTE_LIVE.try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                    Some(current.saturating_sub(bytes as u64))
                });
            }
        });
        let _ = STATE.try_with(|state| {
            let mut s = state.get();
            if s.active {
                s.stats.deallocations += 1;
                s.stats.deallocated_bytes += bytes as u64;
                s.live_bytes = s.live_bytes.saturating_sub(bytes as u64);
                state.set(s);
            }
        });
    }

    unsafe impl GlobalAlloc for ProfileAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let ptr = unsafe { System.alloc(layout) };
            if !ptr.is_null() {
                record_allocate(layout.size());
            }
            ptr
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let ptr = unsafe { System.alloc_zeroed(layout) };
            if !ptr.is_null() {
                record_allocate(layout.size());
            }
            ptr
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            record_deallocate(layout.size());
            unsafe { System.dealloc(ptr, layout) };
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let next = unsafe { System.realloc(ptr, layout, new_size) };
            if !next.is_null() {
                record_deallocate(layout.size());
                record_allocate(new_size);
            }
            next
        }
    }

    pub(super) fn measure<T>(f: impl FnOnce() -> T) -> (T, Option<Stats>) {
        STATE.with(|state| {
            state.set(State {
                active: true,
                ..State::default()
            })
        });
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                STATE.with(|state| state.set(State::default()));
            }
        }
        let reset = Reset;
        let value = f();
        let stats = STATE.with(|state| state.get().stats);
        drop(reset);
        (value, Some(stats))
    }

    #[cfg(test)]
    pub(super) fn route_heap<T>(f: impl FnOnce() -> T) -> (T, u64, u64, u64, u64, u64, u64, u64) {
        ROUTE_LIVE.store(0, Ordering::Relaxed);
        ROUTE_PEAK.store(0, Ordering::Relaxed);
        ROUTE_CALLS.store(0, Ordering::Relaxed);
        ROUTE_BYTES.store(0, Ordering::Relaxed);
        ROUTE_STACK_RESERVE.store(0, Ordering::Relaxed);
        ROUTE_STACK_COMMITTED.store(0, Ordering::Relaxed);
        ROUTE_STACK_SAMPLE_FAILURES.store(0, Ordering::Relaxed);
        ROUTE_ACTIVE.store(true, Ordering::Release);
        ROUTE_THREAD.with(|tag| tag.set(true));
        let value = f();
        ROUTE_THREAD.with(|tag| tag.set(false));
        ROUTE_ACTIVE.store(false, Ordering::Release);
        (
            value,
            ROUTE_PEAK.load(Ordering::Relaxed),
            ROUTE_LIVE.load(Ordering::Relaxed),
            ROUTE_CALLS.load(Ordering::Relaxed),
            ROUTE_BYTES.load(Ordering::Relaxed),
            ROUTE_STACK_RESERVE.load(Ordering::Relaxed),
            ROUTE_STACK_COMMITTED.load(Ordering::Relaxed),
            ROUTE_STACK_SAMPLE_FAILURES.load(Ordering::Relaxed),
        )
    }

    pub(super) fn route_worker_begin() {
        if ROUTE_ACTIVE.load(Ordering::Acquire) {
            ROUTE_THREAD.with(|tag| tag.set(true));
            #[cfg(windows)]
            {
                let (mut low, mut high) = (0, 0);
                unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
                ROUTE_STACK_RESERVE.store(high.saturating_sub(low) as u64, Ordering::Relaxed);
                route_stack_sample();
            }
        }
    }

    #[cfg(windows)]
    pub(super) fn route_stack_sample() {
        if !ROUTE_ACTIVE.load(Ordering::Acquire) {
            return;
        }
        let (mut low, mut high) = (0, 0);
        unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
        let mut cursor = low;
        let mut committed = 0_u64;
        while cursor < high {
            let mut info = MemoryBasicInformation::default();
            if unsafe {
                VirtualQuery(
                    cursor as *const _,
                    &mut info,
                    std::mem::size_of::<MemoryBasicInformation>(),
                )
            } != std::mem::size_of::<MemoryBasicInformation>()
            {
                ROUTE_STACK_SAMPLE_FAILURES.fetch_add(1, Ordering::Relaxed);
                return;
            }
            let end = (info.base_address as usize)
                .saturating_add(info.region_size)
                .min(high);
            if end <= cursor {
                ROUTE_STACK_SAMPLE_FAILURES.fetch_add(1, Ordering::Relaxed);
                return;
            }
            if info.state == 0x1000 {
                committed = committed.saturating_add((end - cursor) as u64);
            }
            cursor = end;
        }
        ROUTE_STACK_COMMITTED.fetch_max(committed, Ordering::Relaxed);
    }
}

#[cfg(all(test, feature = "spatial-allocation-profile"))]
pub(crate) fn route_heap<T>(f: impl FnOnce() -> T) -> (T, u64, u64, u64, u64, u64, u64, u64) {
    enabled::route_heap(f)
}

#[cfg(feature = "spatial-allocation-profile")]
pub(crate) fn route_worker_begin() {
    enabled::route_worker_begin()
}

#[cfg(all(windows, feature = "spatial-allocation-profile"))]
pub(crate) fn route_stack_sample() {
    enabled::route_stack_sample()
}

pub(crate) fn measure<T>(f: impl FnOnce() -> T) -> (T, Option<Stats>) {
    #[cfg(feature = "spatial-allocation-profile")]
    {
        enabled::measure(f)
    }
    #[cfg(not(feature = "spatial-allocation-profile"))]
    {
        (f(), None)
    }
}

#[cfg(all(test, feature = "spatial-allocation-profile"))]
mod tests {
    use super::*;
    #[test]
    fn counts_worker_allocations_and_peak_without_cross_thread_noise() {
        let (_, Some(stats)) = measure(|| {
            let mut bytes = Vec::<u8>::new();
            bytes.try_reserve_exact(4096).unwrap();
            std::thread::spawn(|| {
                let mut other = Vec::<u8>::new();
                other.try_reserve_exact(1_000_000).unwrap();
                std::hint::black_box(&other);
            })
            .join()
            .unwrap();
            std::hint::black_box(&bytes);
        }) else {
            panic!("profile disabled")
        };
        assert!(stats.allocations >= 1);
        assert!(stats.allocated_bytes >= 4096);
        assert!(stats.peak_live_bytes >= 4096);
        assert!(stats.deallocations >= 1);
        assert!(stats.peak_live_bytes < 1_000_000);
    }
}
