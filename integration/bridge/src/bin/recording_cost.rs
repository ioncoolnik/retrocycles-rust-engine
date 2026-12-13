//! Offline, same-input allocation and CPU measurement for shadow recording.
//! This binary is separate from the integrated game executable.
#[cfg(not(feature = "spatial-allocation-profile"))]
use std::alloc::{GlobalAlloc, Layout, System};
use std::{
    ffi::CString,
    path::PathBuf,
    sync::atomic::{AtomicI64, AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use retrocycles_arena_bridge::replay_worker_cycles;
#[cfg(feature = "recording-cpu-profile")]
use retrocycles_arena_bridge::replay_worker_profile;
use retrocycles_arena_bridge::{
    arena_shadow_begin_replay, arena_shadow_finish, arena_shadow_submit_replay,
    replay_processed_count, verify_shadow_replay,
};

#[cfg(not(feature = "spatial-allocation-profile"))]
struct CountingAllocator;
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static ALLOCATED_BYTES: AtomicU64 = AtomicU64::new(0);
static DEALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static DEALLOCATED_BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicI64 = AtomicI64::new(0);
static PEAK_BYTES: AtomicI64 = AtomicI64::new(0);

// The spatial diagnostic build supplies its own per-thread allocator wrapper.
#[cfg(not(feature = "spatial-allocation-profile"))]
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[cfg(not(feature = "spatial-allocation-profile"))]
fn allocated(bytes: usize) {
    ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    ALLOCATED_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
    let live = LIVE_BYTES.fetch_add(bytes as i64, Ordering::Relaxed) + bytes as i64;
    PEAK_BYTES.fetch_max(live, Ordering::Relaxed);
}

#[cfg(not(feature = "spatial-allocation-profile"))]
fn deallocated(bytes: usize) {
    DEALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    DEALLOCATED_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
    LIVE_BYTES.fetch_sub(bytes as i64, Ordering::Relaxed);
}

#[cfg(not(feature = "spatial-allocation-profile"))]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        deallocated(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            deallocated(layout.size());
            allocated(new_size);
        }
        new_ptr
    }
}

#[derive(Clone, Copy)]
struct Counters {
    allocations: u64,
    allocated_bytes: u64,
    deallocations: u64,
    deallocated_bytes: u64,
    live_bytes: i64,
}

fn counters() -> Counters {
    Counters {
        allocations: ALLOCATIONS.load(Ordering::Relaxed),
        allocated_bytes: ALLOCATED_BYTES.load(Ordering::Relaxed),
        deallocations: DEALLOCATIONS.load(Ordering::Relaxed),
        deallocated_bytes: DEALLOCATED_BYTES.load(Ordering::Relaxed),
        live_bytes: LIVE_BYTES.load(Ordering::Relaxed),
    }
}

#[cfg(windows)]
fn process_cpu_us() -> Result<u64, Box<dyn std::error::Error>> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(
            process: *mut c_void,
            created: *mut u64,
            exited: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
    }
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok((kernel + user) / 10)
}

#[cfg(not(windows))]
fn process_cpu_us() -> Result<u64, Box<dyn std::error::Error>> {
    Err("recording_cost requires Windows process CPU counters".into())
}

#[cfg(windows)]
fn current_thread_cycles() -> Result<u64, Box<dyn std::error::Error>> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn QueryThreadCycleTime(thread: *mut c_void, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0;
    if unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(cycles)
}

#[cfg(not(windows))]
fn current_thread_cycles() -> Result<u64, Box<dyn std::error::Error>> {
    Err("recording_cost requires Windows thread cycle counters".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let replay = PathBuf::from(
        args.next()
            .ok_or("usage: recording_cost REPLAY on|off OUTPUT [REPEATS]")?,
    );
    let mode = args.next().ok_or("missing mode")?;
    let output = PathBuf::from(args.next().ok_or("missing output")?);
    let repeats = args
        .next()
        .map_or(Ok(1), |n| n.to_string_lossy().parse::<usize>())?;
    if args.next().is_some() || (mode != "on" && mode != "off") || !(1..=100).contains(&repeats) {
        return Err("expected REPLAY on|off OUTPUT [REPEATS 1..100]".into());
    }
    let outputs: Vec<PathBuf> = (0..repeats)
        .map(|i| {
            if repeats == 1 {
                output.clone()
            } else {
                output.with_file_name(format!(
                    "{}-{i:03}.csv",
                    output.file_stem().unwrap().to_string_lossy()
                ))
            }
        })
        .collect();
    if outputs
        .iter()
        .any(|p| p.exists() || p.with_extension("csv.replay").exists())
    {
        return Err("output already exists".into());
    }
    let (count, canonical_digest) = verify_shadow_replay(&replay)?;
    if count != 229 {
        return Err("expected 229 canonical replay records".into());
    }
    let recording = mode == "on";
    // No other threads exist when the environment variable is changed.
    unsafe {
        std::env::set_var(
            "RETROCYCLES_ARENA_RECORD",
            if recording { "1" } else { "0" },
        )
    };
    let input = CString::new(replay.to_string_lossy().as_bytes())?;
    let output_names: Vec<CString> = outputs
        .iter()
        .map(|p| CString::new(p.to_string_lossy().as_bytes()))
        .collect::<Result<_, _>>()?;
    let baseline = counters();
    PEAK_BYTES.store(baseline.live_bytes, Ordering::Relaxed);
    let cpu_start = process_cpu_us()?;
    let wall_start = Instant::now();
    let mut finish_cycles = 0;
    let mut worker_cycles = 0;
    #[cfg(feature = "recording-cpu-profile")]
    let (mut plan_ns, mut store_ns, mut bookkeeping_ns) = (0_u64, 0_u64, 0_u64);
    for output_name in &output_names {
        let session = unsafe { arena_shadow_begin_replay(input.as_ptr()) };
        if session.is_null() {
            return Err("bridge rejected canonical replay".into());
        }
        for expected in 1..=count {
            unsafe { arena_shadow_submit_replay(session) };
            let deadline = Instant::now() + Duration::from_secs(2);
            while unsafe { replay_processed_count(session) } < expected as u64 {
                if Instant::now() >= deadline {
                    return Err(format!("worker did not process replay job {expected}").into());
                }
                thread::sleep(Duration::from_micros(200));
            }
        }
        #[cfg(feature = "recording-cpu-profile")]
        {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let snapshot =
                    unsafe { replay_worker_profile(session) }.ok_or("missing worker profile")?;
                if snapshot.completed == count as u64 {
                    plan_ns += snapshot.plan_ns;
                    store_ns += snapshot.store_ns;
                    bookkeeping_ns += snapshot.bookkeeping_ns;
                    break;
                }
                if Instant::now() >= deadline {
                    return Err("worker profile incomplete".into());
                }
                thread::sleep(Duration::from_micros(200));
            }
        }
        #[cfg(windows)]
        {
            worker_cycles += unsafe { replay_worker_cycles(session)? };
        }
        let before_finish = current_thread_cycles()?;
        unsafe { arena_shadow_finish(session, output_name.as_ptr()) };
        finish_cycles += current_thread_cycles()? - before_finish;
    }
    let wall_us = wall_start.elapsed().as_micros();
    let cpu_us = process_cpu_us()? - cpu_start;
    let end = counters();
    let peak = PEAK_BYTES.load(Ordering::Relaxed);
    let mut log_bytes = 0;
    for output in &outputs {
        let header = std::fs::read_to_string(output)?;
        let first = header.lines().next().ok_or("missing shadow log header")?;
        if !first.contains("processed=229")
            || !first.contains("dropped=0")
            || !first.contains("adapter_failures=0")
            || !first.contains("decision_checksum=fa1cec27bebf19f5")
        {
            return Err(format!("incomplete bridge run: {first}").into());
        }
        if header.lines().count() != if recording { count + 2 } else { 2 } {
            return Err("shadow CSV row count differs from recording mode".into());
        }
        let replay_output = output.with_extension("csv.replay");
        if recording {
            let (written, digest) = verify_shadow_replay(&replay_output)?;
            if written != count || digest != canonical_digest {
                return Err("written replay differs from canonical input".into());
            }
        } else if replay_output.exists() {
            return Err("recording-off unexpectedly wrote a replay file".into());
        }
        log_bytes += output.metadata()?.len();
    }
    println!(
        "mode={},repeats={},cpu_us={},wall_us={},finish_cycles={},worker_cycles={},allocations={},allocated_bytes={},deallocations={},deallocated_bytes={},peak_extra_live_bytes={},log_bytes={}",
        if recording { "on" } else { "off" },
        repeats,
        cpu_us,
        wall_us,
        finish_cycles,
        worker_cycles,
        end.allocations - baseline.allocations,
        end.allocated_bytes - baseline.allocated_bytes,
        end.deallocations - baseline.deallocations,
        end.deallocated_bytes - baseline.deallocated_bytes,
        peak.saturating_sub(baseline.live_bytes).max(0),
        log_bytes,
    );
    #[cfg(feature = "recording-cpu-profile")]
    println!(
        "profile_plan_ns={plan_ns},profile_store_ns={store_ns},profile_bookkeeping_ns={bookkeeping_ns}"
    );
    Ok(())
}
