//! Default-off, independent opponent diagnostics. Only owned snapshots cross
//! this queue; no result can enter the planner or game controls.

use super::{AGE_LIMIT, LOG_LIMIT, spatial_shadow::Snapshot};
use crate::{
    free_space::FreeSpace,
    observation::{
        ArenaObservation, ArenaPlayerState, ArenaWallSegment, MAX_OBSERVATION_PLAYERS,
        MAX_OBSERVATION_WALLS,
    },
    opponent_input::{LocalState, OpponentInput},
    opponent_threat::{ThreatLevel, analyze as analyze_threat},
    opponent_tracker::{OpponentTracker, TrackEventKind},
    spatial_index::{IndexConfig, SpatialIndex},
    spatial_input::OwnedSpatialInput,
};
use std::{
    io::{BufWriter, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

const VERSION: u32 = 1;

#[derive(Clone, Copy)]
struct Row {
    generation: u64,
    tick: u64,
    phase: &'static str,
    status: &'static str,
    tracks: usize,
    pairs: usize,
    overlap: usize,
    proximity: usize,
    unknown: usize,
    identity_resets: usize,
    copy_us: f64,
    worker_us: f64,
    age_us: f64,
    checksum: u64,
    allocation: Option<crate::spatial_alloc::Stats>,
}

impl Row {
    fn new(obs: &ArenaObservation, status: &'static str) -> Self {
        Self {
            generation: obs.generation,
            tick: obs.capture_tick,
            phase: "enqueue",
            status,
            tracks: 0,
            pairs: 0,
            overlap: 0,
            proximity: 0,
            unknown: 0,
            identity_resets: 0,
            copy_us: 0.0,
            worker_us: 0.0,
            age_us: 0.0,
            checksum: 0,
            allocation: None,
        }
    }

    fn finalize(&mut self) {
        let mut hash = 0xcbf29ce484222325_u64;
        for value in [
            self.generation,
            self.tick,
            self.tracks as u64,
            self.pairs as u64,
            self.overlap as u64,
            self.proximity as u64,
            self.unknown as u64,
            self.identity_resets as u64,
        ] {
            hash = (hash ^ value).wrapping_mul(0x100000001b3);
        }
        for byte in self.phase.bytes().chain(self.status.bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
        self.checksum = hash;
    }
}

fn process(snapshot: &Snapshot, generation: u64, tracker: &mut OpponentTracker) -> Row {
    let obs = snapshot.observation();
    let mut row = Row::new(&obs, "worker_failure");
    row.phase = "analysis";
    row.age_us = snapshot.age().as_secs_f64() * 1e6;
    if obs.generation != generation || snapshot.age() > AGE_LIMIT {
        row.status = "stale";
        row.finalize();
        return row;
    }
    let input = unsafe { OwnedSpatialInput::from_live(&obs, obs.generation, obs.capture_tick) };
    let Ok(input) = input else {
        row.status = "invalid";
        row.finalize();
        return row;
    };
    let stage1 = OpponentInput::from_owned(&input, tracker.sequence_marker());
    let Ok(stage1) = stage1 else {
        row.status = "invalid";
        row.finalize();
        return row;
    };
    let events = tracker.observe(&stage1);
    let Ok(events) = events else {
        row.status = "invalid";
        row.finalize();
        return row;
    };
    row.tracks = tracker.tracks().len();
    row.identity_resets = events
        .iter()
        .filter(|event| {
            matches!(
                event.kind,
                TrackEventKind::IdentityReset
                    | TrackEventKind::ReappearedReset
                    | TrackEventKind::RoundReset
                    | TrackEventKind::GapReset
            )
        })
        .count();
    let index = SpatialIndex::build(&input, IndexConfig::default());
    let Ok(index) = index else {
        row.status = "capacity_exceeded";
        row.finalize();
        return row;
    };
    let space = FreeSpace::analyze(&input, &index);
    let Ok(space) = space else {
        row.status = "invalid";
        row.finalize();
        return row;
    };
    let report = analyze_threat(&input, &index, &space, tracker.tracks());
    let Ok(report) = report else {
        row.status = "invalid";
        row.finalize();
        return row;
    };
    row.pairs = report.pairs_examined;
    for evidence in report.opponents {
        match evidence.level {
            ThreatLevel::EnvelopeOverlap => row.overlap += 1,
            ThreatLevel::PotentialProximity => row.proximity += 1,
            ThreatLevel::Unknown => row.unknown += 1,
            ThreatLevel::SeparatedHypotheses => {}
        }
    }
    row.status = if stage1.local == LocalState::Ambiguous || row.identity_resets > 0 {
        "ambiguous"
    } else {
        "accepted"
    };
    row.finalize();
    row
}

fn guarded(
    snapshot: &Snapshot,
    generation: u64,
    tracker: &mut OpponentTracker,
    analyze: impl FnOnce(&Snapshot, u64, &mut OpponentTracker) -> Row,
) -> Row {
    match catch_unwind(AssertUnwindSafe(|| {
        crate::spatial_alloc::measure(|| analyze(snapshot, generation, tracker))
    })) {
        Ok((mut row, allocation)) => {
            row.allocation = allocation;
            row
        }
        Err(_) => {
            *tracker = OpponentTracker::default();
            let mut failure = Row::new(&snapshot.observation(), "worker_failure");
            failure.phase = "analysis";
            failure.finalize();
            failure
        }
    }
}

pub(super) struct OpponentSession {
    sender: SyncSender<Snapshot>,
    returned: Receiver<Snapshot>,
    available: Option<Snapshot>,
    worker: JoinHandle<(Vec<Row>, u64)>,
    events: Vec<Row>,
    queue_full: u64,
    log_dropped: u64,
}

impl OpponentSession {
    pub(super) fn start(generation: Arc<AtomicU64>) -> std::io::Result<Self> {
        let available = Snapshot::new().map_err(std::io::Error::other)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let (return_tx, returned) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("arena-opponent-shadow".into())
            .spawn(move || {
                let mut rows = Vec::with_capacity(LOG_LIMIT);
                let mut tracker = OpponentTracker::default();
                let mut dropped = 0_u64;
                for snapshot in receiver {
                    if rows.len() < LOG_LIMIT {
                        let started = Instant::now();
                        let mut row = guarded(
                            &snapshot,
                            generation.load(Ordering::Acquire),
                            &mut tracker,
                            process,
                        );
                        row.worker_us = started.elapsed().as_secs_f64() * 1e6;
                        rows.push(row);
                    } else {
                        dropped += 1;
                    }
                    if return_tx.send(snapshot).is_err() {
                        break;
                    }
                }
                (rows, dropped)
            })?;
        Ok(Self {
            sender,
            returned,
            available: Some(available),
            worker,
            events: Vec::with_capacity(LOG_LIMIT),
            queue_full: 0,
            log_dropped: 0,
        })
    }

    /// # Safety
    /// The native arrays must remain valid and immutable for this call.
    pub(super) unsafe fn submit(&mut self, obs: &ArenaObservation) {
        let mut snapshot = if let Some(value) = self.available.take() {
            value
        } else {
            match self.returned.try_recv() {
                Ok(value) => value,
                Err(TryRecvError::Empty) => {
                    self.queue_full += 1;
                    self.event(obs, "queue_full", 0.0);
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    self.event(obs, "worker_failure", 0.0);
                    return;
                }
            }
        };
        let start = Instant::now();
        if !unsafe { snapshot.copy(obs) } {
            self.available = Some(snapshot);
            self.event(obs, "invalid", start.elapsed().as_secs_f64() * 1e6);
            return;
        }
        let copy_us = start.elapsed().as_secs_f64() * 1e6;
        match self.sender.try_send(snapshot) {
            Ok(()) => self.event(obs, "accepted", copy_us),
            Err(TrySendError::Full(snapshot)) => {
                self.available = Some(snapshot);
                self.queue_full += 1;
                self.event(obs, "queue_full", copy_us);
            }
            Err(TrySendError::Disconnected(snapshot)) => {
                self.available = Some(snapshot);
                self.event(obs, "worker_failure", copy_us);
            }
        }
    }

    fn event(&mut self, obs: &ArenaObservation, status: &'static str, copy_us: f64) {
        if self.events.len() < LOG_LIMIT {
            let mut row = Row::new(obs, status);
            row.copy_us = copy_us;
            row.finalize();
            self.events.push(row);
        } else {
            self.log_dropped += 1;
        }
    }

    pub(super) fn finish(self, path: Option<&str>) {
        let Self {
            sender,
            worker,
            events,
            queue_full,
            log_dropped,
            ..
        } = self;
        drop(sender);
        let Ok((rows, worker_dropped)) = worker.join() else {
            return;
        };
        let Some(path) = path else { return };
        let Ok(file) = std::fs::File::create(format!("{path}.opponent-v1.csv")) else {
            return;
        };
        let mut out = BufWriter::new(file);
        let _ = writeln!(
            out,
            "# schema={VERSION} enabled=1 queue_full={queue_full} dropped={} buffer_bytes={} note=diagnostic_hypotheses_not_native_collision",
            log_dropped + worker_dropped,
            MAX_OBSERVATION_WALLS * std::mem::size_of::<ArenaWallSegment>()
                + MAX_OBSERVATION_PLAYERS * std::mem::size_of::<ArenaPlayerState>()
        );
        let _ = writeln!(
            out,
            "generation,tick,phase,status,tracks,pairs,overlap,proximity,unknown,identity_resets,copy_us,worker_us,age_us,checksum,allocation_measured,allocations,allocated_bytes,peak_live_bytes"
        );
        let mut combined = events;
        combined.extend(rows);
        combined.sort_by_key(|row| {
            (
                row.generation,
                row.tick,
                if row.phase == "enqueue" { 0 } else { 1 },
            )
        });
        for row in combined {
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{},{},{},{},{:.3},{:.3},{:.3},{:016x},{},{},{},{}",
                row.generation,
                row.tick,
                row.phase,
                row.status,
                row.tracks,
                row.pairs,
                row.overlap,
                row.proximity,
                row.unknown,
                row.identity_resets,
                row.copy_us,
                row.worker_us,
                row.age_us,
                row.checksum,
                u8::from(row.allocation.is_some()),
                row.allocation.map_or(0, |a| a.allocations),
                row.allocation.map_or(0, |a| a.allocated_bytes),
                row.allocation.map_or(0, |a| a.peak_live_bytes)
            );
        }
        if log_dropped + worker_dropped > 0 {
            let _ = writeln!(out, "0,0,summary,dropped,0,0,0,0,0,0,0,0,0,0,0,0,0,0");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{
        ARENA_OBSERVATION_ABI_VERSION, ArenaBounds, ArenaCoord, ArenaGameState,
    };

    struct Fixture {
        generation: u64,
        tick: u64,
        time: f64,
        walls: [ArenaWallSegment; 4],
        players: Vec<ArenaPlayerState>,
    }

    impl Fixture {
        fn new(generation: u64, tick: u64, x: f32, local_count: usize) -> Self {
            let time = tick as f64 * 0.1;
            let corners = [
                ArenaCoord { x: 0.0, y: 0.0 },
                ArenaCoord { x: 64.0, y: 0.0 },
                ArenaCoord { x: 64.0, y: 64.0 },
                ArenaCoord { x: 0.0, y: 64.0 },
            ];
            let walls = std::array::from_fn(|i| ArenaWallSegment {
                start: corners[i],
                end: corners[(i + 1) % 4],
                height: 1.0,
                obstacle: 1,
                owner_id: 0,
                team_id: 0,
                creation_tick: 0,
                segment_id: i as u64 + 1,
            });
            let mut players = vec![ArenaPlayerState {
                player_id: 7,
                team_id: 2,
                position: ArenaCoord { x, y: 24.0 },
                direction: ArenaCoord { x: 1.0, y: 0.0 },
                speed: 10.0,
                face_index: 0,
                flags: 3,
                round_number: generation as u32,
                last_turn_tick: 0,
                reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
            }];
            for id in 0..local_count {
                players.push(ArenaPlayerState {
                    player_id: 100 + id as u32,
                    team_id: 3,
                    position: ArenaCoord { x: 40.0, y: 24.0 },
                    direction: ArenaCoord { x: 1.0, y: 0.0 },
                    speed: 0.0,
                    face_index: 0,
                    flags: 0xb,
                    round_number: generation as u32,
                    last_turn_tick: 0,
                    reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
                });
            }
            Self {
                generation,
                tick,
                time,
                walls,
                players,
            }
        }

        fn observation(&self) -> ArenaObservation {
            ArenaObservation {
                abi_version: ARENA_OBSERVATION_ABI_VERSION,
                generation: self.generation,
                capture_tick: self.tick,
                bounds: ArenaBounds {
                    min: ArenaCoord { x: 0.0, y: 0.0 },
                    max: ArenaCoord { x: 64.0, y: 64.0 },
                },
                game_state: ArenaGameState {
                    round_number: self.generation as u32,
                    round_tick: self.tick,
                    game_mode: 0,
                    alive_players: self.players.len() as u32,
                    total_players: self.players.len() as u32,
                    arena_area: 4096.0,
                    reserved: [0; 4],
                },
                walls: self.walls.as_ptr(),
                wall_count: self.walls.len(),
                players: self.players.as_ptr(),
                player_count: self.players.len(),
                reserved: [self.time.to_bits(), 0, 0, 0],
            }
        }
    }

    fn copied(fixture: &Fixture) -> Snapshot {
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&fixture.observation()) });
        snapshot
    }

    fn digest(records: &[Fixture]) -> u64 {
        let mut hash = 0xcbf29ce484222325_u64;
        for fixture in records {
            for value in [
                fixture.generation,
                fixture.tick,
                fixture.time.to_bits(),
                fixture.walls.len() as u64,
                fixture.players.len() as u64,
            ] {
                hash = (hash ^ value).wrapping_mul(0x100000001b3);
            }
            for wall in &fixture.walls {
                for value in [
                    wall.start.x.to_bits() as u64,
                    wall.start.y.to_bits() as u64,
                    wall.end.x.to_bits() as u64,
                    wall.end.y.to_bits() as u64,
                    wall.height.to_bits() as u64,
                    wall.obstacle as u64,
                    wall.owner_id as u64,
                    wall.team_id as u64,
                    wall.creation_tick,
                    wall.segment_id,
                ] {
                    hash = (hash ^ value).wrapping_mul(0x100000001b3);
                }
            }
            for player in &fixture.players {
                for value in [
                    player.player_id as u64,
                    player.team_id as u64,
                    player.position.x.to_bits() as u64,
                    player.position.y.to_bits() as u64,
                    player.direction.x.to_bits() as u64,
                    player.direction.y.to_bits() as u64,
                    player.speed.to_bits() as u64,
                    player.flags as u64,
                    player.round_number as u64,
                    player.reserved[0],
                    player.reserved[1],
                ] {
                    hash = (hash ^ value).wrapping_mul(0x100000001b3);
                }
            }
        }
        hash
    }

    struct Replay {
        version: u32,
        count: usize,
        checksum: u64,
        records: Vec<Fixture>,
    }

    impl Replay {
        fn validate(&self) -> bool {
            self.version == ARENA_OBSERVATION_ABI_VERSION
                && self.count == self.records.len()
                && self.records.windows(2).all(|pair| {
                    pair[0].generation < pair[1].generation
                        || (pair[0].generation == pair[1].generation && pair[0].tick < pair[1].tick)
                })
                && self.checksum == digest(&self.records)
        }
    }

    fn replay() -> Replay {
        let records = vec![
            Fixture::new(1, 1, 20.0, 1),
            Fixture::new(1, 2, 21.0, 1),
            Fixture::new(1, 3, 22.0, 2),
            Fixture::new(2, 1, 20.0, 1),
            Fixture::new(2, 2, 21.0, 1),
        ];
        Replay {
            version: ARENA_OBSERVATION_ABI_VERSION,
            count: records.len(),
            checksum: digest(&records),
            records,
        }
    }

    #[test]
    fn versioned_abi_v2_sequence_replay_is_deterministic_and_integrity_checked() {
        let fixture_replay = replay();
        assert!(fixture_replay.validate());
        let mut sequences = Vec::new();
        for _ in 0..5 {
            let mut tracker = OpponentTracker::default();
            let rows: Vec<_> = fixture_replay
                .records
                .iter()
                .map(|record| {
                    let snapshot = copied(record);
                    let row = process(&snapshot, record.generation, &mut tracker);
                    (row.status, row.checksum)
                })
                .collect();
            sequences.push(rows);
        }
        assert!(sequences.windows(2).all(|pair| pair[0] == pair[1]));
        assert_eq!(
            sequences[0].iter().map(|row| row.0).collect::<Vec<_>>(),
            vec!["accepted", "accepted", "ambiguous", "ambiguous", "accepted"]
        );
        let mut bad = replay();
        bad.count += 1;
        assert!(!bad.validate());
        let mut bad = replay();
        bad.records[1].tick = 1;
        assert!(!bad.validate());
        let mut bad = replay();
        bad.records[0].players[0].position.x += 1.0;
        assert!(!bad.validate());
        let mut bad = replay();
        bad.records[2].players[1].team_id += 1;
        assert!(!bad.validate());
        let mut bad = replay();
        bad.records[0].walls[2].height += 1.0;
        assert!(!bad.validate());
        let mut bad = replay();
        bad.version += 1;
        assert!(!bad.validate());
    }

    #[test]
    fn stale_invalid_and_worker_panic_are_contained() {
        let fixture = Fixture::new(1, 1, 20.0, 1);
        let snapshot = copied(&fixture);
        let mut tracker = OpponentTracker::default();
        assert_eq!(process(&snapshot, 2, &mut tracker).status, "stale");
        assert_eq!(
            guarded(&snapshot, 1, &mut tracker, |_, _, _| panic!("test failure")).status,
            "worker_failure"
        );
        assert!(tracker.tracks().is_empty());
        let mut bad = Fixture::new(1, 1, 20.0, 1);
        bad.players[0].speed = f32::NAN;
        assert!(!unsafe { Snapshot::new().unwrap().copy(&bad.observation()) });
    }

    #[test]
    fn over_capacity_geometry_is_reported_without_worker_failure() {
        let fixture = Fixture::new(1, 1, 20.0, 1);
        let mut obs = fixture.observation();
        obs.bounds.max = ArenaCoord {
            x: 10_000.0,
            y: 10_000.0,
        };
        obs.game_state.arena_area = 100_000_000.0;
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&obs) });
        let mut tracker = OpponentTracker::default();
        assert_eq!(
            process(&snapshot, 1, &mut tracker).status,
            "capacity_exceeded"
        );
    }

    #[test]
    fn queue_and_log_saturation_remain_bounded() {
        let fixture = Fixture::new(1, 1, 20.0, 1);
        let mut session = OpponentSession::start(Arc::new(AtomicU64::new(1))).unwrap();
        session.available = None;
        unsafe { session.submit(&fixture.observation()) };
        assert_eq!(session.queue_full, 1);
        assert_eq!(session.events[0].status, "queue_full");
        for _ in 0..=LOG_LIMIT {
            session.event(&fixture.observation(), "dropped", 0.0);
        }
        assert_eq!(session.events.len(), LOG_LIMIT);
        assert_eq!(session.log_dropped, 2);
        let base = std::env::temp_dir().join(format!("opponent-side-{}", std::process::id()));
        let path = base.to_str().unwrap();
        session.finish(Some(path));
        let csv = std::path::PathBuf::from(format!("{path}.opponent-v1.csv"));
        let text = std::fs::read_to_string(&csv).unwrap();
        assert!(text.contains("schema=1 enabled=1 queue_full=1 dropped=2"));
        assert!(text.contains("summary,dropped"));
        std::fs::remove_file(csv).unwrap();
    }

    #[test]
    fn copied_snapshot_outlives_native_arrays_and_worker_outputs_no_action() {
        let mut fixture = Fixture::new(1, 1, 20.0, 1);
        let snapshot = copied(&fixture);
        fixture.players[0].position.x = 40.0;
        let owned = snapshot.observation();
        assert_eq!(unsafe { owned.players() }[0].position.x, 20.0);
        let _: unsafe fn(&mut OpponentSession, &ArenaObservation) -> () = OpponentSession::submit;
        let mut tracker = OpponentTracker::default();
        assert_eq!(process(&snapshot, 1, &mut tracker).status, "accepted");
    }

    #[test]
    fn disabled_and_enabled_modes_leave_planner_separate() {
        for enabled in [false, true] {
            let session = super::super::begin_with_options(false, enabled);
            assert!(!session.is_null());
            assert_eq!(unsafe { &*session }.opponent.is_some(), enabled);
            unsafe { super::super::arena_shadow_finish(session, std::ptr::null()) };
        }
    }

    #[test]
    fn versioned_output_preserves_observation_order() {
        let mut session = OpponentSession::start(Arc::new(AtomicU64::new(1))).unwrap();
        for tick in 1..=2 {
            let fixture = Fixture::new(1, tick, 20.0 + tick as f32, 1);
            unsafe { session.submit(&fixture.observation()) };
            let returned = session
                .returned
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap();
            session.available = Some(returned);
        }
        let base = std::env::temp_dir().join(format!("opponent-ordered-{}", std::process::id()));
        let path = base.to_str().unwrap();
        session.finish(Some(path));
        let csv = std::path::PathBuf::from(format!("{path}.opponent-v1.csv"));
        let text = std::fs::read_to_string(&csv).unwrap();
        let rows: Vec<_> = text.lines().skip(2).collect();
        assert_eq!(rows.len(), 4);
        assert!(rows[0].starts_with("1,1,enqueue,accepted,"));
        assert!(rows[1].starts_with("1,1,analysis,accepted,"));
        assert!(rows[2].starts_with("1,2,enqueue,accepted,"));
        assert!(rows[3].starts_with("1,2,analysis,accepted,"));
        std::fs::remove_file(csv).unwrap();
    }

    #[test]
    #[ignore = "synthetic copy/enqueue benchmark, not live game timing"]
    fn synthetic_copy_enqueue_profile() {
        let mut session = OpponentSession::start(Arc::new(AtomicU64::new(1))).unwrap();
        for tick in 1..=600 {
            let fixture = Fixture::new(1, tick, 20.0, 1);
            unsafe { session.submit(&fixture.observation()) };
            let returned = session
                .returned
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap();
            session.available = Some(returned);
        }
        assert_eq!(session.queue_full, 0);
        let mut copies: Vec<_> = session.events.iter().map(|row| row.copy_us).collect();
        copies.sort_by(f64::total_cmp);
        println!(
            "STAGE5_COPY passes=600 median_us={:.3} p95_us={:.3} max_us={:.3} queue_full={}",
            copies[copies.len() / 2],
            copies[(copies.len() * 95).div_ceil(100) - 1],
            copies[copies.len() - 1],
            session.queue_full
        );
        session.finish(None);
    }

    #[test]
    #[ignore = "requires canonical recorded planner replay via STAGE6_REPLAY_FILE"]
    fn canonical_planner_checksum_unchanged_with_opponent_worker() {
        let file = std::env::var("STAGE6_REPLAY_FILE").expect("set STAGE6_REPLAY_FILE");
        let jobs = super::super::replay::load_jobs(std::path::Path::new(&file)).unwrap();
        let mut digests = [0_u64; 2];
        let mut decisions = [Vec::new(), Vec::new()];
        for mode in 0..2 {
            let mut opponent =
                (mode == 1).then(|| OpponentSession::start(Arc::new(AtomicU64::new(1))).unwrap());
            for (index, job) in jobs.iter().enumerate() {
                let (turn, margin) =
                    super::super::planner::plan_scored(&job.obs, &job.look).unwrap();
                if let Some(side) = &mut opponent {
                    let fixture = Fixture::new(1, index as u64 + 1, 20.0, 1);
                    unsafe { side.submit(&fixture.observation()) };
                    let returned = side
                        .returned
                        .recv_timeout(std::time::Duration::from_secs(1))
                        .unwrap();
                    side.available = Some(returned);
                    assert_eq!(side.queue_full, 0);
                }
                decisions[mode].push((turn, margin.to_bits()));
                digests[mode] = digests[mode]
                    .wrapping_mul(0x100000001b3)
                    .wrapping_add(job.tick ^ turn as u64 ^ margin.to_bits());
            }
            if let Some(side) = opponent {
                side.finish(None);
            }
        }
        assert_eq!(decisions[0], decisions[1]);
        assert_eq!(digests[0], digests[1]);
        println!(
            "STAGE5_OPPONENT_REPLAY records={} baseline_checksum={:016x} enabled_checksum={:016x}",
            jobs.len(),
            digests[0],
            digests[1]
        );
    }

    #[cfg(feature = "spatial-allocation-profile")]
    #[test]
    #[ignore = "synthetic release worker profile; not a live game measurement"]
    fn synthetic_opponent_worker_profile() {
        for players in [1, MAX_OBSERVATION_PLAYERS] {
            let mut tracker = OpponentTracker::default();
            let mut times = Vec::new();
            let mut allocations = Vec::new();
            let mut bytes = Vec::new();
            let mut peaks = Vec::new();
            for tick in 1..=600 {
                let mut fixture = Fixture::new(1, tick, 20.0, usize::from(players == 1));
                if players > 1 {
                    let base = fixture.players[0];
                    fixture.players = (1..=players)
                        .map(|id| ArenaPlayerState {
                            player_id: id as u32,
                            ..base
                        })
                        .collect();
                }
                let snapshot = copied(&fixture);
                let start = Instant::now();
                let row = guarded(&snapshot, 1, &mut tracker, process);
                times.push(start.elapsed().as_secs_f64() * 1e6);
                assert_eq!(row.status, "accepted");
                let stats = row.allocation.expect("profile feature enabled");
                allocations.push(stats.allocations);
                bytes.push(stats.allocated_bytes);
                peaks.push(stats.peak_live_bytes);
            }
            times.sort_by(f64::total_cmp);
            allocations.sort_unstable();
            bytes.sort_unstable();
            peaks.sort_unstable();
            let middle = times.len() / 2;
            let p95 = (times.len() * 95).div_ceil(100) - 1;
            println!(
                "STAGE5_WORKER players={players} passes=600 median_us={:.3} p95_us={:.3} max_us={:.3} median_allocations={} median_bytes={} peak_live_bytes={} buffer_bytes={}",
                times[middle],
                times[p95],
                times[times.len() - 1],
                allocations[middle],
                bytes[middle],
                peaks[peaks.len() - 1],
                MAX_OBSERVATION_WALLS * std::mem::size_of::<ArenaWallSegment>()
                    + MAX_OBSERVATION_PLAYERS * std::mem::size_of::<ArenaPlayerState>()
            );
        }
    }
}
