//! Fixed-slot, thread-local opt-in timing for offline route evaluation only.
//! Nested stage durations are inclusive and must not be summed.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Stage {
    SpatialInput,
    SpatialIndex,
    FreeSpace,
    Reachability,
    Territory,
    OpponentTracking,
    OpponentMotion,
    OpponentPrediction,
    OpponentThreat,
    CandidateGeneration,
    EscapeAnalysis,
    EscapeRevalidation,
    RouteScoring,
    Ranking,
    CsvSerialization,
    SnapshotValidation,
}

#[cfg(feature = "route-tail-profile")]
pub(crate) const COUNT: usize = 16;
#[cfg(all(feature = "route-tail-profile", test))]
pub(crate) struct TraceResult {
    pub elapsed_ns: [u64; COUNT],
    pub calls: [u32; COUNT],
    pub max_wall_ns: [u64; COUNT],
    pub max_cpu_ns: [u64; COUNT],
    pub max_cycles: [u64; COUNT],
}
#[cfg(all(feature = "route-tail-profile", test))]
pub(crate) const NAMES: [&str; COUNT] = [
    "spatial_input",
    "spatial_index",
    "free_space",
    "reachability",
    "territory",
    "opponent_tracking",
    "opponent_motion",
    "opponent_prediction",
    "opponent_threat",
    "candidate_generation",
    "escape_analysis",
    "escape_revalidation",
    "route_scoring",
    "ranking",
    "csv_serialization",
    "snapshot_validation",
];

#[cfg(feature = "route-tail-profile")]
mod enabled {
    use super::{COUNT, Stage};
    use std::{cell::Cell, time::Instant};

    #[derive(Clone, Copy)]
    struct State {
        active: bool,
        elapsed_ns: [u64; COUNT],
        calls: [u32; COUNT],
        max_wall_ns: [u64; COUNT],
        max_cpu_ns: [u64; COUNT],
        max_cycles: [u64; COUNT],
    }
    impl State {
        const fn empty() -> Self {
            Self {
                active: false,
                elapsed_ns: [0; COUNT],
                calls: [0; COUNT],
                max_wall_ns: [0; COUNT],
                max_cpu_ns: [0; COUNT],
                max_cycles: [0; COUNT],
            }
        }
    }
    thread_local! { static STATE: Cell<State> = const { Cell::new(State::empty()) }; }

    #[cfg(test)]
    pub(super) fn start() {
        STATE.with(|slot| {
            slot.set(State {
                active: true,
                ..State::empty()
            })
        });
    }
    #[cfg(test)]
    pub(super) fn finish() -> super::TraceResult {
        STATE.with(|slot| {
            let state = slot.get();
            slot.set(State::empty());
            super::TraceResult {
                elapsed_ns: state.elapsed_ns,
                calls: state.calls,
                max_wall_ns: state.max_wall_ns,
                max_cpu_ns: state.max_cpu_ns,
                max_cycles: state.max_cycles,
            }
        })
    }
    pub(super) fn timed<T>(stage: Stage, f: impl FnOnce() -> T) -> T {
        if !STATE.with(|slot| slot.get().active) {
            return f();
        }
        let started = Instant::now();
        #[cfg(windows)]
        let cpu_start = if matches!(stage, Stage::FreeSpace | Stage::Reachability) {
            thread_cpu_ns()
        } else {
            0
        };
        #[cfg(windows)]
        let cycles_start = if matches!(stage, Stage::FreeSpace | Stage::Reachability) {
            thread_cycles()
        } else {
            0
        };
        let result = f();
        let ns = started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        #[cfg(windows)]
        let cpu_ns = if matches!(stage, Stage::FreeSpace | Stage::Reachability) {
            thread_cpu_ns().saturating_sub(cpu_start)
        } else {
            0
        };
        #[cfg(windows)]
        let cycles = if matches!(stage, Stage::FreeSpace | Stage::Reachability) {
            thread_cycles().saturating_sub(cycles_start)
        } else {
            0
        };
        STATE.with(|slot| {
            let mut state = slot.get();
            state.elapsed_ns[stage as usize] = state.elapsed_ns[stage as usize].saturating_add(ns);
            state.calls[stage as usize] = state.calls[stage as usize].saturating_add(1);
            if matches!(stage, Stage::FreeSpace | Stage::Reachability)
                && ns > state.max_wall_ns[stage as usize]
            {
                state.max_wall_ns[stage as usize] = ns;
                #[cfg(windows)]
                {
                    state.max_cpu_ns[stage as usize] = cpu_ns;
                    state.max_cycles[stage as usize] = cycles;
                }
            }
            slot.set(state);
        });
        result
    }

    #[cfg(windows)]
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn GetThreadTimes(
            thread: *mut std::ffi::c_void,
            created: *mut FileTime,
            exited: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn QueryThreadCycleTime(thread: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
    }
    #[cfg(windows)]
    fn thread_cpu_ns() -> u64 {
        let (mut created, mut exited, mut kernel, mut user) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        if unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return 0;
        }
        ((u64::from(kernel.high) << 32 | u64::from(kernel.low))
            + (u64::from(user.high) << 32 | u64::from(user.low)))
        .saturating_mul(100)
    }
    #[cfg(windows)]
    fn thread_cycles() -> u64 {
        let mut cycles = 0;
        if unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) } == 0 {
            return 0;
        }
        cycles
    }
}

#[inline]
pub(crate) fn timed<T>(stage: Stage, f: impl FnOnce() -> T) -> T {
    #[cfg(feature = "route-tail-profile")]
    {
        enabled::timed(stage, f)
    }
    #[cfg(not(feature = "route-tail-profile"))]
    {
        let _ = stage;
        f()
    }
}

#[cfg(all(feature = "route-tail-profile", test))]
pub(crate) fn start() {
    enabled::start();
}
#[cfg(all(feature = "route-tail-profile", test))]
pub(crate) fn finish() -> TraceResult {
    enabled::finish()
}
