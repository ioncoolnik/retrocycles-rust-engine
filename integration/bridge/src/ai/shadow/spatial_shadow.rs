//! Optional, read-only spatial side channel. The game thread owns the copied
//! snapshot before a pointer-free job can enter this independent queue.
use super::*;
use crate::{
    free_space::FreeSpace,
    observation::{
        ArenaBounds, ArenaCaptureSummary, ArenaGameState, ArenaWallSegment,
        MAX_OBSERVATION_PLAYERS, MAX_OBSERVATION_WALLS, arena_validate_and_construct,
    },
    reachability::{Reachability, ReachabilityConfig},
    spatial_index::{IndexConfig, SpatialIndex},
    spatial_input::OwnedSpatialInput,
    territory::{TerritoryConfig, TerritoryEstimate},
};
use std::sync::mpsc::{Receiver, TryRecvError, TrySendError};

const TERRITORY_VISIT_GATE: usize = 8192;

pub(super) struct Snapshot {
    generation: u64,
    tick: u64,
    bounds: ArenaBounds,
    game_state: ArenaGameState,
    reserved: [u64; 4],
    walls: Vec<ArenaWallSegment>,
    players: Vec<ArenaPlayerState>,
    ready: Instant,
    copy_us: f64,
    enqueue_us: f64,
}

impl Snapshot {
    pub(super) fn new() -> Result<Self, std::collections::TryReserveError> {
        let mut walls = Vec::new();
        let mut players = Vec::new();
        walls.try_reserve_exact(MAX_OBSERVATION_WALLS)?;
        players.try_reserve_exact(MAX_OBSERVATION_PLAYERS)?;
        Ok(Self {
            generation: 0,
            tick: 0,
            bounds: ArenaBounds {
                min: crate::observation::ArenaCoord { x: 0.0, y: 0.0 },
                max: crate::observation::ArenaCoord { x: 0.0, y: 0.0 },
            },
            game_state: ArenaGameState {
                round_number: 0,
                round_tick: 0,
                game_mode: 0,
                alive_players: 0,
                total_players: 0,
                arena_area: 0.0,
                reserved: [0; 4],
            },
            reserved: [0; 4],
            walls,
            players,
            ready: Instant::now(),
            copy_us: 0.0,
            enqueue_us: 0.0,
        })
    }

    /// SAFETY: The caller keeps validated C++ arrays alive through this call.
    pub(super) unsafe fn copy(&mut self, obs: &ArenaObservation) -> bool {
        let mut summary = ArenaCaptureSummary::default();
        if unsafe {
            arena_validate_and_construct(obs, obs.generation, obs.capture_tick, &mut summary)
        } != 0
        {
            return false;
        }
        self.generation = obs.generation;
        self.tick = obs.capture_tick;
        self.bounds = obs.bounds;
        self.game_state = obs.game_state;
        self.reserved = obs.reserved;
        self.walls.clear();
        self.players.clear();
        self.walls.extend_from_slice(unsafe { obs.walls() });
        self.players.extend_from_slice(unsafe { obs.players() });
        self.ready = Instant::now();
        true
    }

    pub(super) fn observation(&self) -> ArenaObservation {
        ArenaObservation {
            abi_version: crate::observation::ARENA_OBSERVATION_ABI_VERSION,
            generation: self.generation,
            capture_tick: self.tick,
            bounds: self.bounds,
            game_state: self.game_state,
            walls: self.walls.as_ptr(),
            wall_count: self.walls.len(),
            players: self.players.as_ptr(),
            player_count: self.players.len(),
            reserved: self.reserved,
        }
    }

    pub(super) fn age(&self) -> Duration {
        self.ready.elapsed()
    }
}

#[derive(Clone, Copy)]
struct ResultRow {
    tick: u64,
    generation: u64,
    status: &'static str,
    territory: &'static str,
    regions: usize,
    available: usize,
    unknown: usize,
    copy_us: f64,
    enqueue_us: f64,
    worker_us: f64,
    age_us: f64,
    checksum: u64,
    allocation: Option<crate::spatial_alloc::Stats>,
}

fn analyze(snapshot: &Snapshot, current_generation: u64, territory_enabled: bool) -> ResultRow {
    let start = Instant::now();
    let mut row = ResultRow {
        tick: snapshot.tick,
        generation: snapshot.generation,
        status: "analysis_failure",
        territory: "disabled",
        regions: 0,
        available: 0,
        unknown: 0,
        copy_us: snapshot.copy_us,
        enqueue_us: snapshot.enqueue_us,
        worker_us: 0.0,
        age_us: snapshot.ready.elapsed().as_secs_f64() * 1e6,
        checksum: 0,
        allocation: None,
    };
    if snapshot.generation != current_generation || snapshot.ready.elapsed() > AGE_LIMIT {
        row.status = "stale";
    } else {
        let obs = snapshot.observation();
        let input =
            unsafe { OwnedSpatialInput::from_live(&obs, snapshot.generation, snapshot.tick) };
        match input {
            Err(_) => row.status = "invalid_input",
            Ok(input) => match SpatialIndex::build(&input, IndexConfig::default()) {
                Err(_) => row.status = "capacity_or_geometry",
                Ok(index) => match FreeSpace::analyze(&input, &index) {
                    Err(_) => row.status = "analysis_failure",
                    Ok(space) => {
                        let seeds: Vec<_> = input.players.iter().map(|p| p.position).collect();
                        match Reachability::analyze(
                            &input,
                            &index,
                            &space,
                            &seeds,
                            ReachabilityConfig::default(),
                        ) {
                            Err(_) => row.status = "capacity_or_geometry",
                            Ok(reach) => {
                                row.status = "ok";
                                row.regions = reach.regions.len();
                                row.unknown = reach.unknown_cells;
                                row.available =
                                    index.cell_count() - reach.unknown_cells - reach.occupied_cells;
                                if territory_enabled {
                                    if input.players.len().saturating_mul(index.cell_count())
                                        > TERRITORY_VISIT_GATE
                                    {
                                        row.territory = "skipped_workload";
                                    } else {
                                        row.territory = if TerritoryEstimate::analyze(
                                            &input,
                                            &index,
                                            &space,
                                            &reach,
                                            TerritoryConfig::default(),
                                        )
                                        .is_ok()
                                        {
                                            "ok"
                                        } else {
                                            "analysis_failure"
                                        };
                                    }
                                }
                            }
                        }
                    }
                },
            },
        }
    }
    row.worker_us = start.elapsed().as_secs_f64() * 1e6;
    let mut hash = 0xcbf29ce484222325_u64;
    for value in [
        row.tick,
        row.generation,
        row.regions as u64,
        row.available as u64,
        row.unknown as u64,
    ] {
        hash = (hash ^ value).wrapping_mul(0x100000001b3);
    }
    for byte in row.status.bytes().chain(row.territory.bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    row.checksum = hash;
    row
}

pub(super) struct SpatialSession {
    sender: SyncSender<Snapshot>,
    returned: Receiver<Snapshot>,
    available: Option<Snapshot>,
    worker: JoinHandle<Vec<ResultRow>>,
    events: Vec<ResultRow>,
    dropped: u64,
}

impl SpatialSession {
    pub(super) fn start(generation: Arc<AtomicU64>, territory: bool) -> std::io::Result<Self> {
        let available = Snapshot::new().map_err(std::io::Error::other)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let (return_tx, returned) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("arena-spatial-shadow".into())
            .spawn(move || {
                let mut rows = Vec::with_capacity(LOG_LIMIT);
                for snapshot in receiver {
                    if rows.len() < LOG_LIMIT {
                        let (mut row, allocation) = crate::spatial_alloc::measure(|| {
                            analyze(&snapshot, generation.load(Ordering::Acquire), territory)
                        });
                        row.allocation = allocation;
                        rows.push(row);
                    }
                    if return_tx.send(snapshot).is_err() {
                        break;
                    }
                }
                rows
            })?;
        Ok(Self {
            sender,
            returned,
            available: Some(available),
            worker,
            events: Vec::with_capacity(LOG_LIMIT),
            dropped: 0,
        })
    }

    /// SAFETY: Native arrays stay valid and immutable for the duration of submit.
    pub(super) unsafe fn submit(&mut self, obs: &ArenaObservation) {
        let mut snapshot_value = if let Some(snapshot) = self.available.take() {
            snapshot
        } else {
            match self.returned.try_recv() {
                Ok(snapshot) => snapshot,
                Err(TryRecvError::Empty) => {
                    self.dropped += 1;
                    self.event(obs, "queue_saturated", 0.0, 0.0);
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    self.event(obs, "analysis_failure", 0.0, 0.0);
                    return;
                }
            }
        };
        let start = Instant::now();
        if !unsafe { snapshot_value.copy(obs) } {
            self.available = Some(snapshot_value);
            self.event(
                obs,
                "invalid_input",
                start.elapsed().as_secs_f64() * 1e6,
                0.0,
            );
            return;
        }
        snapshot_value.copy_us = start.elapsed().as_secs_f64() * 1e6;
        let copy_us = snapshot_value.copy_us;
        let enqueue = Instant::now();
        match self.sender.try_send(snapshot_value) {
            Ok(()) => self.event(
                obs,
                "queued",
                copy_us,
                enqueue.elapsed().as_secs_f64() * 1e6,
            ),
            Err(TrySendError::Full(snapshot_value)) => {
                self.event(
                    obs,
                    "queue_saturated",
                    snapshot_value.copy_us,
                    enqueue.elapsed().as_secs_f64() * 1e6,
                );
                self.available = Some(snapshot_value);
                self.dropped += 1;
            }
            Err(TrySendError::Disconnected(snapshot_value)) => {
                self.event(
                    obs,
                    "analysis_failure",
                    snapshot_value.copy_us,
                    enqueue.elapsed().as_secs_f64() * 1e6,
                );
                self.available = Some(snapshot_value);
            }
        }
    }

    fn event(
        &mut self,
        obs: &ArenaObservation,
        status: &'static str,
        copy_us: f64,
        enqueue_us: f64,
    ) {
        if self.events.len() < LOG_LIMIT {
            self.events.push(ResultRow {
                tick: obs.capture_tick,
                generation: obs.generation,
                status,
                territory: "disabled",
                regions: 0,
                available: 0,
                unknown: 0,
                copy_us,
                enqueue_us,
                worker_us: 0.0,
                age_us: 0.0,
                checksum: 0,
                allocation: None,
            });
        }
    }

    pub(super) fn finish(self, path: Option<&str>) {
        let Self {
            sender,
            worker,
            events,
            dropped,
            ..
        } = self;
        drop(sender);
        let Ok(rows) = worker.join() else {
            return;
        };
        let Some(path) = path else {
            return;
        };
        let Ok(file) = std::fs::File::create(format!("{path}.spatial.csv")) else {
            return;
        };
        let mut out = BufWriter::new(file);
        let _ = writeln!(
            out,
            "# spatial_shadow=1 dropped={dropped} buffer_bytes={} note=synthetic_or_live_measure_separately",
            MAX_OBSERVATION_WALLS * std::mem::size_of::<ArenaWallSegment>()
                + MAX_OBSERVATION_PLAYERS * std::mem::size_of::<ArenaPlayerState>()
        );
        let _ = writeln!(
            out,
            "tick,generation,status,territory,regions,available,unknown,copy_us,enqueue_us,worker_us,age_us,checksum,allocation_measured,allocations,allocated_bytes,deallocations,deallocated_bytes,peak_live_bytes"
        );
        for row in events.into_iter().chain(rows) {
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:016x},{},{},{},{},{},{}",
                row.tick,
                row.generation,
                row.status,
                row.territory,
                row.regions,
                row.available,
                row.unknown,
                row.copy_us,
                row.enqueue_us,
                row.worker_us,
                row.age_us,
                row.checksum,
                u8::from(row.allocation.is_some()),
                row.allocation.map_or(0, |a| a.allocations),
                row.allocation.map_or(0, |a| a.allocated_bytes),
                row.allocation.map_or(0, |a| a.deallocations),
                row.allocation.map_or(0, |a| a.deallocated_bytes),
                row.allocation.map_or(0, |a| a.peak_live_bytes)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{ARENA_OBSERVATION_ABI_VERSION, ArenaCoord};

    #[cfg(windows)]
    fn thread_cpu_us() -> Option<f64> {
        use std::ffi::c_void;
        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct FileTime {
            low: u32,
            high: u32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut c_void;
            fn GetThreadTimes(
                thread: *mut c_void,
                created: *mut FileTime,
                exited: *mut FileTime,
                kernel: *mut FileTime,
                user: *mut FileTime,
            ) -> i32;
        }
        let mut created = FileTime::default();
        let mut exited = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let ok = unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return None;
        }
        let ticks = |time: FileTime| (u64::from(time.high) << 32) | u64::from(time.low);
        Some((ticks(kernel) + ticks(user)) as f64 / 10.0)
    }

    #[cfg(not(windows))]
    fn thread_cpu_us() -> Option<f64> {
        None
    }

    #[cfg(windows)]
    fn thread_cycles() -> Option<u64> {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut c_void;
            fn QueryThreadCycleTime(thread: *mut c_void, cycles: *mut u64) -> i32;
        }
        let mut cycles = 0;
        let ok = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) };
        (ok != 0).then_some(cycles)
    }

    #[cfg(not(windows))]
    fn thread_cycles() -> Option<u64> {
        None
    }

    fn fixture(walls: &[ArenaWallSegment]) -> ArenaObservation {
        ArenaObservation {
            abi_version: ARENA_OBSERVATION_ABI_VERSION,
            generation: 2,
            capture_tick: 7,
            bounds: ArenaBounds {
                min: ArenaCoord { x: 0.0, y: 0.0 },
                max: ArenaCoord { x: 32.0, y: 32.0 },
            },
            game_state: ArenaGameState {
                round_number: 2,
                round_tick: 7,
                game_mode: 0,
                alive_players: 0,
                total_players: 0,
                arena_area: 1024.0,
                reserved: [0; 4],
            },
            walls: walls.as_ptr(),
            wall_count: walls.len(),
            players: std::ptr::null(),
            player_count: 0,
            reserved: [1.0_f64.to_bits(), 0, 0, 0],
        }
    }

    fn rim() -> [ArenaWallSegment; 4] {
        let p = |x, y| ArenaCoord { x, y };
        [
            (p(0.0, 0.0), p(32.0, 0.0)),
            (p(32.0, 0.0), p(32.0, 32.0)),
            (p(32.0, 32.0), p(0.0, 32.0)),
            (p(0.0, 32.0), p(0.0, 0.0)),
        ]
        .map(|(start, end)| ArenaWallSegment {
            start,
            end,
            height: 1.0,
            obstacle: 1,
            owner_id: 0,
            team_id: 0,
            creation_tick: 0,
            segment_id: 1,
        })
    }

    #[test]
    fn copy_owns_snapshot_and_revalidation_detects_corruption() {
        let mut walls = rim();
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let obs = fixture(&walls);
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&obs) });
        walls[0].start.x = 19.0;
        assert_eq!(walls[0].start.x, 19.0);
        assert_eq!(snapshot.walls[0].start.x, 0.0);
        let original = analyze(&snapshot, 2, false);
        assert_eq!(original.status, "ok");
        snapshot.walls[0].start.x = f32::NAN;
        assert_eq!(analyze(&snapshot, 2, false).status, "invalid_input");
    }

    #[test]
    fn generation_age_and_deterministic_replay() {
        let mut walls = rim();
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&fixture(&walls)) });
        let first = analyze(&snapshot, 2, false);
        assert_eq!(first.checksum, analyze(&snapshot, 2, false).checksum);
        assert_eq!(analyze(&snapshot, 3, false).status, "stale");
        snapshot.ready = Instant::now() - AGE_LIMIT - Duration::from_millis(1);
        assert_eq!(analyze(&snapshot, 2, false).status, "stale");
    }

    #[test]
    fn queue_saturation_and_invalid_input_are_independent() {
        let mut walls = rim();
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let obs = fixture(&walls);
        let generation = Arc::new(AtomicU64::new(2));
        let mut session = SpatialSession::start(generation, false).unwrap();
        unsafe { session.submit(&obs) };
        unsafe { session.submit(&obs) };
        assert_eq!(session.dropped, 1);
        let mut bad = obs;
        bad.abi_version = 99;
        // Wait for the buffer to return, then validate the bad observation.
        let returned = session
            .returned
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        session.available = Some(returned);
        unsafe { session.submit(&bad) };
        assert!(session.events.iter().any(|r| r.status == "invalid_input"));
        session.finish(None);
    }

    #[test]
    fn capacity_failure_is_logged_without_an_action() {
        let mut walls = rim();
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&fixture(&walls)) });
        snapshot.bounds.max.x = 2000.0;
        snapshot.bounds.max.y = 2000.0;
        snapshot.game_state.arena_area = 4_000_000.0;
        assert_eq!(analyze(&snapshot, 2, false).status, "capacity_or_geometry");
    }

    #[test]
    fn spatial_analysis_cannot_change_planner_input_or_decision() {
        let mut walls = rim();
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let planner_input = crate::ai::tests::observation();
        let look = ArenaAiLookahead {
            version: VERSION,
            size: 72,
            horizon_seconds: 0.35,
            headings: [crate::ArenaCoord { x: 1.0, y: 0.0 }; 3],
            exits: [[20.0; 3]; 3],
        };
        let before = planner::plan_scored(&planner_input, &look);
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&fixture(&walls)) });
        assert_eq!(analyze(&snapshot, 2, true).status, "ok");
        let after = planner::plan_scored(&planner_input, &look);
        assert_eq!(before, after);
    }

    #[test]
    fn spatial_submit_interface_returns_no_action() {
        let _: unsafe fn(&mut SpatialSession, &ArenaObservation) -> () = SpatialSession::submit;
        let _: fn(&Snapshot, u64, bool) -> ResultRow = analyze;
    }

    fn max_fixture() -> (
        Vec<ArenaWallSegment>,
        Vec<ArenaPlayerState>,
        ArenaObservation,
    ) {
        let mut walls = rim().to_vec();
        for wall in &mut walls {
            wall.start.x *= 32.0;
            wall.start.y *= 32.0;
            wall.end.x *= 32.0;
            wall.end.y *= 32.0;
        }
        for _ in 4..MAX_OBSERVATION_WALLS {
            let mut wall = walls[0];
            wall.start = ArenaCoord { x: 1.0, y: 1.0 };
            wall.end = ArenaCoord { x: 2.0, y: 2.0 };
            wall.owner_id = 1;
            wall.team_id = 1;
            wall.obstacle = 0;
            wall.height = 0.0;
            walls.push(wall);
        }
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let players: Vec<_> = (0..MAX_OBSERVATION_PLAYERS)
            .map(|i| ArenaPlayerState {
                player_id: i as u32 + 1,
                team_id: i as u32 + 1,
                position: ArenaCoord {
                    x: 100.0 + i as f32,
                    y: 100.0,
                },
                direction: ArenaCoord { x: 1.0, y: 0.0 },
                speed: 20.0,
                face_index: 0,
                flags: 3,
                round_number: 2,
                last_turn_tick: 0,
                reserved: [1.0_f64.to_bits(), 0, 0],
            })
            .collect();
        let mut obs = fixture(&walls);
        obs.bounds.max = ArenaCoord {
            x: 1024.0,
            y: 1024.0,
        };
        obs.game_state.arena_area = 1024.0 * 1024.0;
        obs.game_state.alive_players = MAX_OBSERVATION_PLAYERS as u32;
        obs.game_state.total_players = MAX_OBSERVATION_PLAYERS as u32;
        obs.players = players.as_ptr();
        obs.player_count = players.len();
        (walls, players, obs)
    }

    #[test]
    fn maximum_input_is_owned_and_territory_work_is_skipped() {
        let (_walls, _players, obs) = max_fixture();
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&obs) });
        assert_eq!(snapshot.walls.len(), MAX_OBSERVATION_WALLS);
        assert_eq!(snapshot.players.len(), MAX_OBSERVATION_PLAYERS);
        let row = analyze(&snapshot, 2, true);
        assert_eq!(row.status, "ok");
        assert_eq!(row.territory, "skipped_workload");
        assert_eq!(analyze(&snapshot, 2, true).checksum, row.checksum);
    }

    #[test]
    fn repeated_round_changes_reject_old_snapshots() {
        let mut walls = rim();
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let mut snapshot = Snapshot::new().unwrap();
        for generation in 2..=50 {
            let mut obs = fixture(&walls);
            obs.generation = generation;
            obs.game_state.round_number = generation as u32;
            obs.capture_tick = generation + 5;
            obs.game_state.round_tick = 1;
            assert!(unsafe { snapshot.copy(&obs) });
            assert_eq!(analyze(&snapshot, generation, false).status, "ok");
            assert_eq!(analyze(&snapshot, generation + 1, false).status, "stale");
        }
    }

    #[test]
    #[ignore = "offline canonical replay requires recorded fixture"]
    fn canonical_replay_checksum_unchanged_with_spatial_analysis() {
        let file = std::env::var("STAGE6_REPLAY_FILE").expect("set STAGE6_REPLAY_FILE");
        let jobs = replay::load_jobs(std::path::Path::new(&file)).unwrap();
        let mut walls = rim();
        for (i, wall) in walls.iter_mut().enumerate() {
            wall.segment_id = i as u64 + 1;
        }
        let obs = fixture(&walls);
        let mut spatial = SpatialSession::start(Arc::new(AtomicU64::new(2)), false).unwrap();
        let mut digests = [0_u64; 2];
        let mut sequences = [Vec::new(), Vec::new()];
        for mode in 0..2 {
            for job in &jobs {
                if mode == 1 {
                    unsafe { spatial.submit(&obs) };
                }
                let (turn, margin) = planner::plan_scored(&job.obs, &job.look).unwrap();
                if mode == 1 {
                    let returned = spatial
                        .returned
                        .recv_timeout(Duration::from_secs(1))
                        .unwrap();
                    spatial.available = Some(returned);
                }
                sequences[mode].push((turn, margin.to_bits()));
                digests[mode] = digests[mode]
                    .wrapping_mul(0x100000001b3)
                    .wrapping_add(job.tick ^ turn as u64 ^ margin.to_bits());
            }
        }
        assert_eq!(sequences[0], sequences[1]);
        assert_eq!(digests[0], digests[1]);
        assert_eq!(spatial.dropped, 0);
        spatial.finish(None);
        println!(
            "\nSTAGE6_REPLAY records={} baseline_checksum={:016x} spatial_checksum={:016x}",
            jobs.len(),
            digests[0],
            digests[1]
        );
    }

    #[test]
    #[ignore = "synthetic benchmark, not live game timing"]
    fn synthetic_worker_profile() {
        let (_walls, _players, obs) = max_fixture();
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&obs) });
        let mut durations = Vec::new();
        let mut allocations = Vec::new();
        let mut bytes = Vec::new();
        let mut peaks = Vec::new();
        let cpu_start = thread_cpu_us();
        let cycles_start = thread_cycles();
        for _ in 0..600 {
            snapshot.ready = Instant::now();
            let (row, stats) = crate::spatial_alloc::measure(|| analyze(&snapshot, 2, true));
            assert_eq!(row.status, "ok");
            assert_eq!(row.territory, "skipped_workload");
            durations.push(row.worker_us);
            let stats = stats.expect("build with spatial-allocation-profile");
            allocations.push(stats.allocations);
            bytes.push(stats.allocated_bytes);
            peaks.push(stats.peak_live_bytes);
        }
        durations.sort_by(f64::total_cmp);
        allocations.sort_unstable();
        bytes.sort_unstable();
        peaks.sort_unstable();
        let cpu_us = cpu_start.zip(thread_cpu_us()).map(|(a, b)| b - a);
        let cycles = cycles_start.zip(thread_cycles()).map(|(a, b)| b - a);
        println!(
            "\nSTAGE6_WORKER samples=600 median_us={:.3} p95_us={:.3} allocations_median={} allocated_bytes_median={} peak_live_bytes_median={} total_thread_cpu_us={:.1} total_thread_cycles={}",
            durations[300],
            durations[569],
            allocations[300],
            bytes[300],
            peaks[300],
            cpu_us.unwrap_or(f64::NAN),
            cycles.unwrap_or(0)
        );
    }

    #[test]
    #[ignore = "synthetic timing only"]
    fn synthetic_copy_enqueue_baseline() {
        let (_walls, _players, obs) = max_fixture();
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut snapshot = Snapshot::new().unwrap();
        let mut copy_us = Vec::new();
        let mut enqueue_us = Vec::new();
        let cpu_start = thread_cpu_us();
        let cycles_start = thread_cycles();
        for _ in 0..1000 {
            let start = Instant::now();
            assert!(unsafe { snapshot.copy(&obs) });
            copy_us.push(start.elapsed().as_secs_f64() * 1e6);
            let start = Instant::now();
            sender.try_send(snapshot).unwrap();
            enqueue_us.push(start.elapsed().as_secs_f64() * 1e6);
            snapshot = receiver.try_recv().unwrap();
        }
        copy_us.sort_by(f64::total_cmp);
        enqueue_us.sort_by(f64::total_cmp);
        let cpu_us = cpu_start.zip(thread_cpu_us()).map(|(a, b)| b - a);
        let cycles = cycles_start.zip(thread_cycles()).map(|(a, b)| b - a);
        println!(
            "\nSTAGE6_COPY_ENQUEUE samples=1000 spans=4096 players=64 copy_median_us={:.3} copy_p95_us={:.3} enqueue_median_us={:.3} enqueue_p95_us={:.3} total_thread_cpu_us={:.1} total_thread_cycles={}",
            copy_us[500],
            copy_us[949],
            enqueue_us[500],
            enqueue_us[949],
            cpu_us.unwrap_or(f64::NAN),
            cycles.unwrap_or(0)
        );
    }
}
