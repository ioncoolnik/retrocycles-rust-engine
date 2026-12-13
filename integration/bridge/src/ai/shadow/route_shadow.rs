//! Default-off independent route diagnostics. No route result enters planner or controls.

use super::{AGE_LIMIT, spatial_shadow::Snapshot};
use crate::{
    observation::{
        ArenaObservation, ArenaPlayerState, ArenaWallSegment, MAX_OBSERVATION_PLAYERS,
        MAX_OBSERVATION_WALLS,
    },
    opponent_input::OpponentInput,
    opponent_tracker::OpponentTracker,
    route_candidates::{self, CandidateError},
    route_escape,
    route_input::{EvidenceIdentity, RouteEvidenceKey, RouteFrame, RouteInputError},
    route_rank::{self, MAX_RANKED, RankStatus, RankedRoute},
    route_score::{self, TrackedEvidence},
    route_trace::{self, Stage as TraceStage},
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
const LOG_LIMIT: usize = 256;

#[derive(Clone, Copy)]
struct Row {
    generation: u64,
    tick: u64,
    phase: &'static str,
    status: &'static str,
    identity: Option<EvidenceIdentity>,
    rank_status: Option<RankStatus>,
    top: [Option<RankedRoute>; MAX_RANKED],
    top_count: usize,
    copy_us: f64,
    worker_us: f64,
    rank_csv_us: f64,
    age_us: f64,
    score_operations: usize,
    checksum: u64,
    allocation: Option<crate::spatial_alloc::Stats>,
}

impl Row {
    fn new(obs: &ArenaObservation, phase: &'static str, status: &'static str) -> Self {
        Self {
            generation: obs.generation,
            tick: obs.capture_tick,
            phase,
            status,
            identity: None,
            rank_status: None,
            top: [None; MAX_RANKED],
            top_count: 0,
            copy_us: 0.0,
            worker_us: 0.0,
            rank_csv_us: 0.0,
            age_us: 0.0,
            score_operations: 0,
            checksum: 0,
            allocation: None,
        }
    }
    fn digest(&mut self) {
        let mut hash = 0xcbf29ce484222325_u64;
        for word in [
            self.generation,
            self.tick,
            self.top_count as u64,
            self.score_operations as u64,
        ] {
            hash = (hash ^ word).wrapping_mul(0x100000001b3);
        }
        for byte in self.phase.bytes().chain(self.status.bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
        if let Some(id) = self.identity {
            for word in [
                id.key.generation,
                id.key.capture_tick,
                id.geometry_digest,
                id.observation_digest,
            ] {
                hash = (hash ^ word).wrapping_mul(0x100000001b3);
            }
        }
        for route in self.top.iter().flatten() {
            for cell in &route.path.cells[..usize::from(route.path.len)] {
                hash = (hash ^ u64::from(cell.x)).wrapping_mul(0x100000001b3);
                hash = (hash ^ u64::from(cell.y)).wrapping_mul(0x100000001b3);
            }
            hash = (hash ^ route.terms.complete_total.unwrap_or(i64::MIN) as u64)
                .wrapping_mul(0x100000001b3);
        }
        self.checksum = hash;
    }
}

fn input_status(error: RouteInputError) -> &'static str {
    match error {
        RouteInputError::Stale
        | RouteInputError::OutOfOrder
        | RouteInputError::SequenceMismatch => "stale",
        RouteInputError::MissingLocal
        | RouteInputError::AmbiguousLocal
        | RouteInputError::DuplicateIdentity => "ambiguous",
        RouteInputError::Capacity | RouteInputError::AllocationFailed => "capacity_exceeded",
        RouteInputError::IncompleteGeometry => "partial_evidence",
        _ => "invalid",
    }
}

fn process(
    snapshot: &Snapshot,
    generation: u64,
    previous: &mut Option<RouteEvidenceKey>,
    tracker: &mut OpponentTracker,
) -> Row {
    let obs = snapshot.observation();
    let mut row = Row::new(&obs, "analysis", "worker_failure");
    row.age_us = snapshot.age().as_secs_f64() * 1e6;
    if obs.generation != generation || snapshot.age() > AGE_LIMIT {
        row.status = "stale";
        row.digest();
        return row;
    }
    // SAFETY: Snapshot owns both arrays and stays alive throughout this call.
    let frame = route_trace::timed(TraceStage::SnapshotValidation, || unsafe {
        RouteFrame::from_live(&obs, obs.generation, obs.capture_tick, *previous)
    });
    let frame = match frame {
        Ok(value) => value,
        Err(error) => {
            row.status = input_status(error);
            row.digest();
            return row;
        }
    };
    *previous = Some(frame.identity().key);
    row.identity = Some(frame.identity());
    let opponent = route_trace::timed(TraceStage::OpponentTracking, || {
        OpponentInput::from_owned(frame.geometry(), tracker.sequence_marker())
    });
    let opponent = match opponent {
        Ok(value) => value,
        Err(_) => {
            *tracker = OpponentTracker::default();
            row.status = "ambiguous";
            row.digest();
            return row;
        }
    };
    if route_trace::timed(TraceStage::OpponentTracking, || tracker.observe(&opponent)).is_err() {
        *tracker = OpponentTracker::default();
        row.status = "ambiguous";
        row.digest();
        return row;
    }
    let candidates = match route_trace::timed(TraceStage::CandidateGeneration, || {
        route_candidates::generate(&frame)
    }) {
        Ok(value) => value,
        Err(error) => {
            row.status = match error {
                CandidateError::NoConfirmedRoute
                | CandidateError::BlockedSeed
                | CandidateError::UnknownSeed => "no_confirmed_route",
                CandidateError::Capacity
                | CandidateError::VisitLimit
                | CandidateError::AllocationFailed => "capacity_exceeded",
                CandidateError::IncompleteEvidence => "partial_evidence",
                _ => "invalid",
            };
            row.digest();
            return row;
        }
    };
    let escape = match route_trace::timed(TraceStage::EscapeAnalysis, || {
        route_escape::analyze(&frame, &candidates)
    }) {
        Ok(value) => value,
        Err(error) => {
            row.status = match error {
                route_escape::EscapeError::Capacity
                | route_escape::EscapeError::OperationLimit
                | route_escape::EscapeError::AllocationFailed => "capacity_exceeded",
                route_escape::EscapeError::IncompleteEvidence => "partial_evidence",
                _ => "invalid",
            };
            row.digest();
            return row;
        }
    };
    let tracked = TrackedEvidence {
        identity: frame.identity(),
        tracks: tracker.tracks(),
    };
    let score = match route_trace::timed(TraceStage::RouteScoring, || {
        route_score::score(&frame, &candidates, &escape, Some(&tracked))
    }) {
        Ok(value) => value,
        Err(error) => {
            row.status = match error {
                route_score::ScoreError::Capacity
                | route_score::ScoreError::OperationLimit
                | route_score::ScoreError::AllocationFailed => "capacity_exceeded",
                _ => "invalid",
            };
            row.digest();
            return row;
        }
    };
    row.score_operations = score.operation_count;
    let rank = match route_trace::timed(TraceStage::Ranking, || {
        route_rank::rank(&candidates, &escape, &score)
    }) {
        Ok(value) => value,
        Err(error) => {
            row.status = match error {
                route_rank::RankError::Capacity | route_rank::RankError::AllocationFailed => {
                    "capacity_exceeded"
                }
                route_rank::RankError::IncompleteEvidence => "partial_evidence",
                _ => "invalid",
            };
            row.digest();
            return row;
        }
    };
    let rank_csv_start = Instant::now();
    let rank_csv = route_trace::timed(TraceStage::CsvSerialization, || rank.to_csv());
    row.rank_csv_us = rank_csv_start.elapsed().as_secs_f64() * 1e6;
    if rank_csv.is_err() {
        row.status = "capacity_exceeded";
        row.digest();
        return row;
    }
    row.rank_status = Some(rank.status);
    row.top_count = rank.top.len();
    for (i, route) in rank.top.into_iter().enumerate() {
        row.top[i] = Some(route);
    }
    row.status = if score.territory_skipped {
        "skipped_work"
    } else if rank.status == RankStatus::Complete {
        "accepted"
    } else {
        "partial_evidence"
    };
    row.digest();
    row
}

fn guarded(
    snapshot: &Snapshot,
    generation: u64,
    previous: &mut Option<RouteEvidenceKey>,
    tracker: &mut OpponentTracker,
    analyze: impl FnOnce(&Snapshot, u64, &mut Option<RouteEvidenceKey>, &mut OpponentTracker) -> Row,
) -> Row {
    match catch_unwind(AssertUnwindSafe(|| {
        crate::spatial_alloc::measure(|| analyze(snapshot, generation, previous, tracker))
    })) {
        Ok((mut row, allocation)) => {
            row.allocation = allocation;
            row
        }
        Err(_) => {
            *previous = None;
            *tracker = OpponentTracker::default();
            let mut row = Row::new(&snapshot.observation(), "analysis", "worker_failure");
            row.digest();
            row
        }
    }
}

pub(super) struct RouteSession {
    sender: SyncSender<Snapshot>,
    returned: Receiver<Snapshot>,
    available: Option<Snapshot>,
    worker: JoinHandle<(Vec<Row>, u64)>,
    events: Vec<Row>,
    queue_full: u64,
    dropped: u64,
}

impl RouteSession {
    pub(super) fn start(generation: Arc<AtomicU64>) -> std::io::Result<Self> {
        let available = Snapshot::new().map_err(std::io::Error::other)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let (return_tx, returned) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("arena-route-shadow".into())
            .spawn(move || {
                #[cfg(feature = "spatial-allocation-profile")]
                crate::spatial_alloc::route_worker_begin();
                let mut rows = Vec::with_capacity(LOG_LIMIT);
                let mut previous = None;
                let mut tracker = OpponentTracker::default();
                let mut dropped = 0_u64;
                for snapshot in receiver {
                    if rows.len() < LOG_LIMIT {
                        let started = Instant::now();
                        let mut row = guarded(
                            &snapshot,
                            generation.load(Ordering::Acquire),
                            &mut previous,
                            &mut tracker,
                            process,
                        );
                        #[cfg(all(windows, feature = "spatial-allocation-profile"))]
                        crate::spatial_alloc::route_stack_sample();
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
            dropped: 0,
        })
    }

    /// # Safety
    /// C++ arrays must remain readable and immutable for this call only.
    pub(super) unsafe fn submit(&mut self, obs: &ArenaObservation) {
        if obs.wall_count > MAX_OBSERVATION_WALLS || obs.player_count > MAX_OBSERVATION_PLAYERS {
            self.event(obs, "capacity_exceeded", 0.0);
            return;
        }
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
        let started = Instant::now();
        if !unsafe { snapshot.copy(obs) } {
            self.available = Some(snapshot);
            self.event(obs, "invalid", started.elapsed().as_secs_f64() * 1e6);
            return;
        }
        let copy_us = started.elapsed().as_secs_f64() * 1e6;
        match self.sender.try_send(snapshot) {
            Ok(()) => self.event(obs, "accepted", copy_us),
            Err(TrySendError::Full(value)) => {
                self.available = Some(value);
                self.queue_full += 1;
                self.event(obs, "queue_full", copy_us);
            }
            Err(TrySendError::Disconnected(value)) => {
                self.available = Some(value);
                self.event(obs, "worker_failure", copy_us);
            }
        }
    }

    fn event(&mut self, obs: &ArenaObservation, status: &'static str, copy_us: f64) {
        if self.events.len() < LOG_LIMIT {
            let mut row = Row::new(obs, "enqueue", status);
            row.copy_us = copy_us;
            row.digest();
            self.events.push(row);
        } else {
            self.dropped += 1;
        }
    }

    pub(super) fn finish(self, path: Option<&str>) {
        let Self {
            sender,
            worker,
            events,
            queue_full,
            dropped,
            ..
        } = self;
        drop(sender);
        let result = worker.join();
        let Some(path) = path else {
            return;
        };
        let Ok(file) = std::fs::File::create(format!("{path}.route-v1.csv")) else {
            return;
        };
        let mut out = BufWriter::new(file);
        let (rows, worker_dropped, worker_failed) = match result {
            Ok((rows, count)) => (rows, count, false),
            Err(_) => (Vec::new(), 0, true),
        };
        let _ = writeln!(
            out,
            "# schema={VERSION} enabled=1 queue_full={queue_full} dropped={} buffer_bytes={} max_event_rows={LOG_LIMIT} max_analysis_rows={LOG_LIMIT} note=geometric_diagnostics_not_native_safety",
            dropped + worker_dropped,
            MAX_OBSERVATION_WALLS * std::mem::size_of::<ArenaWallSegment>()
                + MAX_OBSERVATION_PLAYERS * std::mem::size_of::<ArenaPlayerState>()
        );
        let _ = writeln!(
            out,
            "generation,tick,phase,status,rank_status,abi_version,round,simulation_time_bits,geometry_digest,observation_digest,rank,source_index,tier,opponent_state,territory_state,onward_branches,reachable_cells,distance_steps,complete_total,path,copy_us,worker_us,age_us,score_operations,checksum,allocation_measured,allocations,allocated_bytes,peak_live_bytes"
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
            let count = row.top_count.max(1);
            for rank in 0..count {
                let route = row.top[rank];
                let _ = write!(
                    out,
                    "{},{},{},{},{},{},{},{},{:016x},{:016x},",
                    row.generation,
                    row.tick,
                    row.phase,
                    row.status,
                    row.rank_status.map_or("none", |s| match s {
                        RankStatus::Complete => "complete",
                        RankStatus::PartialEvidence => "partial",
                        RankStatus::IncompleteEvidence => "incomplete",
                    }),
                    row.identity.map_or(0, |id| id.key.abi_version),
                    row.identity.map_or(0, |id| id.key.round_number),
                    row.identity.map_or(0, |id| id.key.simulation_time_bits),
                    row.identity.map_or(0, |id| id.geometry_digest),
                    row.identity.map_or(0, |id| id.observation_digest)
                );
                if let Some(route) = route {
                    let _ = write!(
                        out,
                        "{rank},{},{:?},{:?},{:?},{},{},{},{:?},",
                        route.source_index,
                        route.tier,
                        route.terms.opponent_state,
                        route.terms.territory_state,
                        route.terms.confirmed_onward_branches,
                        route.terms.reachable_cells,
                        route.terms.distance_steps,
                        route.terms.complete_total
                    );
                    for (i, cell) in route.path.cells[..usize::from(route.path.len)]
                        .iter()
                        .enumerate()
                    {
                        if i > 0 {
                            let _ = write!(out, "|");
                        }
                        let _ = write!(out, "{}:{}", cell.x, cell.y);
                    }
                } else {
                    let _ = write!(out, ",,,,,,,,,");
                }
                let _ = writeln!(
                    out,
                    ",{:.3},{:.3},{:.3},{},{:016x},{},{},{},{}",
                    row.copy_us,
                    row.worker_us,
                    row.age_us,
                    row.score_operations,
                    row.checksum,
                    u8::from(row.allocation.is_some()),
                    row.allocation.map_or(0, |s| s.allocations),
                    row.allocation.map_or(0, |s| s.allocated_bytes),
                    row.allocation.map_or(0, |s| s.peak_live_bytes)
                );
            }
        }
        if dropped + worker_dropped > 0 {
            let _ = writeln!(out, "0,0,summary,dropped{}", ",".repeat(25));
        }
        if worker_failed {
            let _ = writeln!(out, "0,0,summary,worker_failure{}", ",".repeat(25));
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
        walls: [ArenaWallSegment; 4],
        players: Vec<ArenaPlayerState>,
        generation: u64,
        tick: u64,
        size: f32,
    }

    impl Fixture {
        fn new() -> Self {
            Self::sized(64., 1)
        }

        fn sized(size: f32, player_count: usize) -> Self {
            let corners = [(0., 0.), (size, 0.), (size, size), (0., size)];
            let walls = std::array::from_fn(|i| ArenaWallSegment {
                start: ArenaCoord {
                    x: corners[i].0,
                    y: corners[i].1,
                },
                end: ArenaCoord {
                    x: corners[(i + 1) % 4].0,
                    y: corners[(i + 1) % 4].1,
                },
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
                position: ArenaCoord {
                    x: size / 2.,
                    y: size / 2.,
                },
                direction: ArenaCoord { x: 1., y: 0. },
                speed: 10.,
                face_index: 0,
                flags: 0xb,
                round_number: 1,
                last_turn_tick: 0,
                reserved: [0.1_f64.to_bits(), 0, 0],
            }];
            for index in 1..player_count {
                players.push(ArenaPlayerState {
                    player_id: index as u32 + 7,
                    team_id: 3,
                    position: ArenaCoord {
                        x: 2. + index as f32 % (size - 4.),
                        y: 3.,
                    },
                    direction: ArenaCoord { x: 1., y: 0. },
                    speed: 0.,
                    face_index: 0,
                    flags: 3,
                    round_number: 1,
                    last_turn_tick: 0,
                    reserved: [0.1_f64.to_bits(), 0, 0],
                });
            }
            Self {
                walls,
                players,
                generation: 1,
                tick: 1,
                size,
            }
        }

        fn obs(&self) -> ArenaObservation {
            ArenaObservation {
                abi_version: ARENA_OBSERVATION_ABI_VERSION,
                generation: self.generation,
                capture_tick: self.tick,
                bounds: ArenaBounds {
                    min: ArenaCoord { x: 0., y: 0. },
                    max: ArenaCoord {
                        x: self.size,
                        y: self.size,
                    },
                },
                game_state: ArenaGameState {
                    round_number: self.generation as u32,
                    round_tick: self.tick,
                    game_mode: 0,
                    alive_players: self.players.len() as u32,
                    total_players: self.players.len() as u32,
                    arena_area: self.size * self.size,
                    reserved: [0; 4],
                },
                walls: self.walls.as_ptr(),
                wall_count: self.walls.len(),
                players: self.players.as_ptr(),
                player_count: self.players.len(),
                reserved: [(self.tick as f64 * 0.1).to_bits(), 0, 0, 0],
            }
        }

        fn snapshot(&self) -> Snapshot {
            let mut snapshot = Snapshot::new().unwrap();
            assert!(unsafe { snapshot.copy(&self.obs()) });
            snapshot
        }
    }

    #[test]
    fn owned_copy_survives_source_mutation_and_is_repeatable() {
        let mut fixture = Fixture::new();
        let snapshot = fixture.snapshot();
        fixture.players[0].position.x = 50.;
        let owned = snapshot.observation();
        assert_eq!(unsafe { owned.players() }.len(), 1);
        assert_eq!(unsafe { *snapshot.observation().players }.position.x, 32.);
        let mut previous = None;
        let mut tracker = OpponentTracker::default();
        let first = process(&snapshot, 1, &mut previous, &mut tracker);
        let second = process(&snapshot, 1, &mut None, &mut OpponentTracker::default());
        assert_eq!(first.status, second.status);
        assert_eq!(first.checksum, second.checksum);
        assert!(first.identity.is_some());
    }

    #[test]
    fn invalid_stale_ambiguous_and_capacity_are_explicit() {
        let mut fixture = Fixture::new();
        let mut session = RouteSession::start(Arc::new(AtomicU64::new(1))).unwrap();
        let mut invalid = fixture.obs();
        invalid.abi_version = 999;
        unsafe { session.submit(&invalid) };
        assert_eq!(session.events.last().unwrap().status, "invalid");
        let mut excess = fixture.obs();
        excess.player_count = MAX_OBSERVATION_PLAYERS + 1;
        unsafe { session.submit(&excess) };
        assert_eq!(session.events.last().unwrap().status, "capacity_exceeded");
        session.available = None;
        unsafe { session.submit(&fixture.obs()) };
        assert_eq!(session.events.last().unwrap().status, "queue_full");
        assert_eq!(session.queue_full, 1);
        let snapshot = fixture.snapshot();
        let stale = process(&snapshot, 2, &mut None, &mut OpponentTracker::default());
        assert_eq!(stale.status, "stale");
        fixture.players.push(fixture.players[0]);
        session.available = Some(Snapshot::new().unwrap());
        unsafe { session.submit(&fixture.obs()) };
        assert_eq!(session.events.last().unwrap().status, "invalid");
        session.finish(None);
    }

    #[test]
    fn chronology_reset_panic_isolation_and_log_limit() {
        let mut fixture = Fixture::new();
        let mut previous = None;
        let mut tracker = OpponentTracker::default();
        let first = process(&fixture.snapshot(), 1, &mut previous, &mut tracker);
        assert!(first.identity.is_some());
        let repeat = process(&fixture.snapshot(), 1, &mut previous, &mut tracker);
        assert_eq!(repeat.status, "stale");
        fixture.generation = 2;
        fixture.tick = 2;
        fixture.players[0].round_number = 2;
        fixture.players[0].reserved[0] = 0.2_f64.to_bits();
        let round = process(&fixture.snapshot(), 2, &mut previous, &mut tracker);
        assert!(round.identity.is_some());
        let panic = guarded(
            &fixture.snapshot(),
            2,
            &mut previous,
            &mut tracker,
            |_, _, _, _| panic!("isolated test panic"),
        );
        assert_eq!(panic.status, "worker_failure");
        assert!(previous.is_none());
        let mut session = RouteSession::start(Arc::new(AtomicU64::new(2))).unwrap();
        for _ in 0..LOG_LIMIT + 3 {
            session.event(&fixture.obs(), "invalid", 0.);
        }
        assert_eq!(session.events.len(), LOG_LIMIT);
        assert_eq!(session.dropped, 3);
        session.finish(None);
    }

    #[test]
    fn csv_is_versioned_and_bounded() {
        let fixture = Fixture::new();
        let root = std::env::temp_dir().join(format!("route-shadow-{}", std::process::id()));
        let path = root.to_str().unwrap();
        let mut session = RouteSession::start(Arc::new(AtomicU64::new(1))).unwrap();
        unsafe { session.submit(&fixture.obs()) };
        session.dropped = 1;
        session.finish(Some(path));
        let csv = format!("{path}.route-v1.csv");
        let contents = std::fs::read_to_string(&csv).unwrap();
        assert!(contents.starts_with("# schema=1 enabled=1"));
        assert!(contents.contains("generation,tick,phase,status,rank_status"));
        assert!(contents.contains("1,1,enqueue,accepted"));
        assert!(contents.lines().count() <= 2 + 2 * LOG_LIMIT * MAX_RANKED);
        let mut lines = contents.lines();
        lines.next();
        let field_count = lines.next().unwrap().split(',').count();
        for row in lines {
            assert_eq!(
                row.split(',').count(),
                field_count,
                "malformed route CSV row: {row}"
            );
        }
        std::fs::remove_file(csv).unwrap();
    }

    #[test]
    fn default_off_explicit_on_and_planner_checksum_is_unchanged() {
        let fixture = Fixture::new();
        let mut checksums = Vec::new();
        for enabled in [false, true] {
            let session = super::super::begin_with_modes(false, false, enabled);
            assert!(!session.is_null());
            unsafe {
                assert_eq!((*session).route.is_some(), enabled);
                (*session).generation.store(1, Ordering::Release);
                if let Some(route) = &mut (*session).route {
                    route.submit(&fixture.obs());
                }
                let job = super::super::Job {
                    obs: crate::ai::tests::observation(),
                    look: crate::ai::ArenaAiLookahead {
                        version: super::super::VERSION,
                        size: 72,
                        horizon_seconds: 0.35,
                        headings: [crate::ArenaCoord { x: 1., y: 0. }; 3],
                        exits: [[20.; 3]; 3],
                    },
                    tick: 1,
                    ready: Instant::now(),
                    conversion: std::time::Duration::ZERO,
                    replay: true,
                };
                (*session)
                    .generation
                    .store(u64::from(job.obs.cycle_generation), Ordering::Release);
                assert!((*session).sender.try_send(job).is_ok());
                let deadline = Instant::now() + std::time::Duration::from_secs(2);
                while (*session).processed.load(Ordering::Acquire) == 0 && Instant::now() < deadline
                {
                    std::thread::yield_now();
                }
                assert_eq!((*session).processed.load(Ordering::Acquire), 1);
                checksums.push((*session).checksum.load(Ordering::Acquire));
                super::super::arena_shadow_finish(session, std::ptr::null());
            }
        }
        assert_eq!(checksums[0], checksums[1]);
    }

    #[test]
    fn ordered_observation_sequence_replays_deterministically() {
        let mut runs = Vec::new();
        for _ in 0..5 {
            let mut fixture = Fixture::new();
            let mut previous = None;
            let mut tracker = OpponentTracker::default();
            let mut sequence = Vec::new();
            for tick in 1..=8 {
                fixture.tick = tick;
                fixture.players[0].reserved[0] = (tick as f64 * 0.1).to_bits();
                let row = process(&fixture.snapshot(), 1, &mut previous, &mut tracker);
                sequence.push((row.status, row.checksum));
            }
            runs.push(sequence);
        }
        assert!(runs.iter().all(|run| *run == runs[0]));
        assert!(runs[0].iter().all(|(status, _)| *status != "stale"));
    }

    #[test]
    fn incomplete_rim_and_repeated_queue_pressure_remain_bounded() {
        let fixture = Fixture::new();
        let mut incomplete = fixture.obs();
        incomplete.wall_count = 3;
        let mut snapshot = Snapshot::new().unwrap();
        assert!(unsafe { snapshot.copy(&incomplete) });
        let row = process(&snapshot, 1, &mut None, &mut OpponentTracker::default());
        assert_eq!(row.status, "partial_evidence");
        let mut session = RouteSession::start(Arc::new(AtomicU64::new(1))).unwrap();
        session.available = None;
        for _ in 0..1_000 {
            unsafe { session.submit(&fixture.obs()) };
        }
        assert_eq!(session.queue_full, 1_000);
        assert_eq!(session.events.len(), LOG_LIMIT);
        assert_eq!(session.dropped, 1_000 - LOG_LIMIT as u64);
        session.finish(None);
    }

    #[test]
    fn versioned_abi_v2_sequence_replays_all_route_outputs_five_times() {
        let mut fixture = Fixture::new();
        let mut records = Vec::new();
        for tick in 1..=8 {
            fixture.tick = tick;
            fixture.players[0].reserved[0] = (tick as f64 * 0.1).to_bits();
            records.push(
                unsafe { crate::route_sequence::OwnedRecord::from_observation(&fixture.obs()) }
                    .unwrap(),
            );
        }
        let mut encoded = Vec::new();
        let file_checksum = crate::route_sequence::write_sequence(&mut encoded, &records).unwrap();
        if let Ok(path) = std::env::var("STAGE7_SEQUENCE_OUTPUT") {
            let mut output = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .unwrap();
            output.write_all(&encoded).unwrap();
        }
        let mut runs = Vec::new();
        for _ in 0..5 {
            let (decoded, decoded_checksum) =
                crate::route_sequence::read_sequence(&mut encoded.as_slice()).unwrap();
            assert_eq!(file_checksum, decoded_checksum);
            let mut previous = None;
            let mut tracker = OpponentTracker::default();
            let mut rows = Vec::new();
            for record in &decoded {
                let mut snapshot = Snapshot::new().unwrap();
                assert!(unsafe { snapshot.copy(&record.observation()) });
                let row = process(
                    &snapshot,
                    record.key().generation,
                    &mut previous,
                    &mut tracker,
                );
                assert_eq!(row.identity.unwrap().key, record.key());
                rows.push((row.status, row.rank_status, row.top, row.checksum));
            }
            runs.push(rows);
        }
        assert!(runs.iter().all(|run| *run == runs[0]));
    }

    #[test]
    #[ignore = "requires canonical recorded planner replay via STAGE6_REPLAY_FILE"]
    fn canonical_planner_replay_unchanged_with_route_worker() {
        let file = std::env::var("STAGE6_REPLAY_FILE").expect("set STAGE6_REPLAY_FILE");
        let jobs = super::super::replay::load_jobs(std::path::Path::new(&file)).unwrap();
        let mut outputs = [Vec::new(), Vec::new()];
        let mut digests = [0_u64; 2];
        for mode in 0..2 {
            let mut route =
                (mode == 1).then(|| RouteSession::start(Arc::new(AtomicU64::new(1))).unwrap());
            for (index, job) in jobs.iter().enumerate() {
                let (turn, margin) =
                    super::super::planner::plan_scored(&job.obs, &job.look).unwrap();
                if let Some(side) = &mut route {
                    let mut fixture = Fixture::new();
                    fixture.tick = index as u64 + 1;
                    fixture.players[0].reserved[0] = (fixture.tick as f64 * 0.1).to_bits();
                    unsafe { side.submit(&fixture.obs()) };
                    let returned = side
                        .returned
                        .recv_timeout(std::time::Duration::from_secs(2))
                        .unwrap();
                    side.available = Some(returned);
                    assert_eq!(side.queue_full, 0);
                }
                outputs[mode].push((turn, margin.to_bits()));
                digests[mode] = digests[mode]
                    .wrapping_mul(0x100000001b3)
                    .wrapping_add(job.tick ^ turn as u64 ^ margin.to_bits());
            }
            if let Some(side) = route {
                side.finish(None);
            }
        }
        assert_eq!(outputs[0], outputs[1]);
        assert_eq!(digests[0], digests[1]);
        println!(
            "route/planner canonical replay records={} checksum={:016x}",
            jobs.len(),
            digests[0]
        );
    }

    #[test]
    #[ignore = "opt-in synthetic route pipeline timing, not live-game performance"]
    fn synthetic_route_pipeline_profile() {
        let fixture = Fixture::new();
        let obs = fixture.obs();
        let mut copy_times = Vec::new();
        let mut worker_times = Vec::new();
        let mut checksums = Vec::new();
        for _ in 0..100 {
            let mut snapshot = Snapshot::new().unwrap();
            let start = Instant::now();
            assert!(unsafe { snapshot.copy(&obs) });
            copy_times.push(start.elapsed().as_secs_f64() * 1e6);
            let start = Instant::now();
            let row = guarded(
                &snapshot,
                1,
                &mut None,
                &mut OpponentTracker::default(),
                process,
            );
            worker_times.push(start.elapsed().as_secs_f64() * 1e6);
            checksums.push(row.checksum);
        }
        assert!(checksums.iter().all(|value| *value == checksums[0]));
        copy_times.sort_by(f64::total_cmp);
        worker_times.sort_by(f64::total_cmp);
        println!(
            "synthetic route copy_us median={:.3} p95={:.3} max={:.3}",
            copy_times[50], copy_times[95], copy_times[99]
        );
        println!(
            "synthetic route worker_us median={:.3} p95={:.3} max={:.3}",
            worker_times[50], worker_times[95], worker_times[99]
        );
        println!(
            "route_row_bytes={} log_capacity_bytes={} snapshot_payload_bytes={}",
            std::mem::size_of::<Row>(),
            2 * LOG_LIMIT * std::mem::size_of::<Row>(),
            MAX_OBSERVATION_WALLS * std::mem::size_of::<ArenaWallSegment>()
                + MAX_OBSERVATION_PLAYERS * std::mem::size_of::<ArenaPlayerState>()
        );
    }

    #[test]
    #[ignore = "opt-in synthetic Stage 7 release profile; writes no game controls"]
    fn stage7_fixture_profile() {
        for (label, size, players) in [("small", 256., 1), ("medium", 512., 16), ("max", 1024., 64)]
        {
            let fixture = Fixture::sized(size, players);
            let obs = fixture.obs();
            let mut construction = Vec::new();
            let mut copy = Vec::new();
            let mut pipeline = Vec::new();
            let mut stage_only = Vec::new();
            let mut rank_csv = Vec::new();
            let mut allocations = 0_u64;
            let mut allocated_bytes = 0_u64;
            let mut peak_bytes = 0_u64;
            let mut status = "";
            for _ in 0..200 {
                let start = Instant::now();
                let mut snapshot = Snapshot::new().unwrap();
                construction.push(start.elapsed().as_secs_f64() * 1e6);
                let start = Instant::now();
                assert!(unsafe { snapshot.copy(&obs) });
                copy.push(start.elapsed().as_secs_f64() * 1e6);
                let start = Instant::now();
                let row = guarded(
                    &snapshot,
                    1,
                    &mut None,
                    &mut OpponentTracker::default(),
                    process,
                );
                let elapsed = start.elapsed().as_secs_f64() * 1e6;
                pipeline.push(elapsed);
                stage_only.push((elapsed - row.rank_csv_us).max(0.));
                rank_csv.push(row.rank_csv_us);
                status = row.status;
                if let Some(stats) = row.allocation {
                    allocations += stats.allocations;
                    allocated_bytes += stats.allocated_bytes;
                    peak_bytes = peak_bytes.max(stats.peak_live_bytes);
                }
            }
            construction.sort_by(f64::total_cmp);
            copy.sort_by(f64::total_cmp);
            pipeline.sort_by(f64::total_cmp);
            stage_only.sort_by(f64::total_cmp);
            rank_csv.sort_by(f64::total_cmp);
            let path =
                std::env::temp_dir().join(format!("route-stage7-{}-{label}", std::process::id()));
            let mut session = RouteSession::start(Arc::new(AtomicU64::new(1))).unwrap();
            let mut submit = Vec::new();
            for tick in 1..=200 {
                let mut f = Fixture::sized(size, players);
                f.tick = tick;
                for player in &mut f.players {
                    player.reserved[0] = (tick as f64 * 0.1).to_bits();
                }
                let start = Instant::now();
                unsafe { session.submit(&f.obs()) };
                submit.push(start.elapsed().as_secs_f64() * 1e6);
                let returned = session
                    .returned
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .unwrap();
                session.available = Some(returned);
            }
            assert_eq!(session.queue_full, 0);
            let queue_drops = session.queue_full;
            submit.sort_by(f64::total_cmp);
            let start = Instant::now();
            session.finish(Some(path.to_str().unwrap()));
            let csv_us = start.elapsed().as_secs_f64() * 1e6;
            let csv = format!("{}.route-v1.csv", path.display());
            let output_bytes = std::fs::metadata(&csv).unwrap().len();
            let contents = std::fs::read_to_string(&csv).unwrap();
            let mut seen_ticks = std::collections::HashSet::new();
            let mut worker_times: Vec<f64> = contents
                .lines()
                .skip(2)
                .filter_map(|line| {
                    let fields: Vec<_> = line.split(',').collect();
                    (fields.get(2) == Some(&"analysis")
                        && seen_ticks.insert(fields.get(1)?.parse::<u64>().ok()?))
                    .then(|| fields.get(21)?.parse::<f64>().ok())
                    .flatten()
                })
                .collect();
            worker_times.sort_by(f64::total_cmp);
            assert_eq!(worker_times.len(), 200);
            std::fs::remove_file(csv).unwrap();
            let fields = [
                label.to_string(),
                players.to_string(),
                status.to_string(),
                format!("{:.3}", construction[100]),
                format!("{:.3}", construction[190]),
                format!("{:.3}", copy[100]),
                format!("{:.3}", copy[190]),
                format!("{:.3}", stage_only[100]),
                format!("{:.3}", stage_only[190]),
                format!("{:.3}", stage_only[198]),
                format!("{:.3}", stage_only[199]),
                format!("{:.3}", pipeline[100]),
                format!("{:.3}", rank_csv[100]),
                format!("{:.3}", worker_times[100]),
                format!("{:.3}", worker_times[190]),
                format!("{:.3}", worker_times[198]),
                format!("{:.3}", worker_times[199]),
                format!("{:.3}", submit[100]),
                format!("{:.3}", submit[199]),
                queue_drops.to_string(),
                (allocations / 200).to_string(),
                (allocated_bytes / 200).to_string(),
                peak_bytes.to_string(),
                format!("{csv_us:.3}"),
                output_bytes.to_string(),
            ];
            println!("PROFILE,{}", fields.join(","));
        }
    }

    #[cfg(all(feature = "route-tail-profile", windows))]
    #[test]
    #[ignore = "opt-in bounded offline per-sample route trace"]
    fn stage6_tail_trace() {
        #[repr(C)]
        #[derive(Default)]
        struct FileTime {
            low: u32,
            high: u32,
        }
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
        fn thread_cycles() -> u64 {
            let mut cycles = 0;
            assert_ne!(
                unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) },
                0
            );
            cycles
        }
        fn thread_cpu_ns() -> u64 {
            let (mut created, mut exited, mut kernel, mut user) = (
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
            );
            let result = unsafe {
                GetThreadTimes(
                    GetCurrentThread(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
            };
            assert_ne!(result, 0);
            (u64::from(kernel.high) << 32 | u64::from(kernel.low))
                .saturating_add(u64::from(user.high) << 32 | u64::from(user.low))
                .saturating_mul(100)
        }
        const SAMPLES: usize = 2_000;
        let fixture = Fixture::sized(1024., 64);
        let obs = fixture.obs();
        let mut rows = Vec::with_capacity(SAMPLES);
        for index in 0..SAMPLES {
            let started = Instant::now();
            let mut snapshot = Snapshot::new().unwrap();
            let construct_ns = started.elapsed().as_nanos() as u64;
            let started = Instant::now();
            assert!(unsafe { snapshot.copy(&obs) });
            let copy_ns = started.elapsed().as_nanos() as u64;
            crate::route_trace::start();
            let cpu_start = thread_cpu_ns();
            let cycles_start = thread_cycles();
            let started = Instant::now();
            let row = guarded(
                &snapshot,
                1,
                &mut None,
                &mut OpponentTracker::default(),
                process,
            );
            let total_ns = started.elapsed().as_nanos() as u64;
            let cpu_ns = thread_cpu_ns().saturating_sub(cpu_start);
            let cycles = thread_cycles().saturating_sub(cycles_start);
            let trace = crate::route_trace::finish();
            assert_eq!(row.status, "skipped_work");
            rows.push((
                index,
                construct_ns,
                copy_ns,
                total_ns,
                cpu_ns,
                cycles,
                row.checksum,
                row.allocation,
                trace,
            ));
        }
        let mut totals: Vec<_> = rows.iter().map(|row| row.3).collect();
        totals.sort_unstable();
        let first_checksum = rows[0].6;
        assert!(rows.iter().all(|row| row.6 == first_checksum));
        println!(
            "# trace=route-tail-v4 target={} samples={} stage_unit=ns nested_stage_values_are_inclusive",
            std::env::consts::ARCH,
            SAMPLES
        );
        println!(
            "# p50_ns={} p95_ns={} p99_ns={} max_ns={} checksum={first_checksum:016x}",
            totals[1_000], totals[1_900], totals[1_980], totals[1_999]
        );
        println!(
            "# row_bytes={} two_log_capacity_bytes={} snapshot_payload_bytes={} profiler_rows_bytes={}",
            std::mem::size_of::<Row>(),
            2 * LOG_LIMIT * std::mem::size_of::<Row>(),
            MAX_OBSERVATION_WALLS * std::mem::size_of::<ArenaWallSegment>()
                + MAX_OBSERVATION_PLAYERS * std::mem::size_of::<ArenaPlayerState>(),
            SAMPLES * std::mem::size_of_val(&rows[0])
        );
        print!(
            "index,construct_ns,copy_ns,total_ns,thread_cpu_ns,thread_cycles,checksum,alloc_calls,allocated_bytes,peak_live_bytes"
        );
        for name in crate::route_trace::NAMES {
            print!(",{name}_ns,{name}_calls");
        }
        print!(
            ",free_space_max_wall_ns,free_space_max_cpu_ns,free_space_max_cycles,reachability_max_wall_ns,reachability_max_cpu_ns,reachability_max_cycles"
        );
        println!();
        for (index, construct, copy, total, cpu, cycles, checksum, alloc, trace) in rows {
            print!(
                "{index},{construct},{copy},{total},{cpu},{cycles},{checksum:016x},{},{},{}",
                alloc.map_or(0, |a| a.allocations),
                alloc.map_or(0, |a| a.allocated_bytes),
                alloc.map_or(0, |a| a.peak_live_bytes)
            );
            for i in 0..crate::route_trace::COUNT {
                print!(",{},{}", trace.elapsed_ns[i], trace.calls[i]);
            }
            for stage in [TraceStage::FreeSpace, TraceStage::Reachability] {
                let i = stage as usize;
                print!(
                    ",{},{},{}",
                    trace.max_wall_ns[i], trace.max_cpu_ns[i], trace.max_cycles[i]
                );
            }
            println!();
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opt-in offline process-private route memory probe"]
    fn route_owned_memory_probe() {
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
            private_usage: usize,
        }
        #[link(name = "psapi")]
        unsafe extern "system" {
            fn GetProcessMemoryInfo(
                process: *mut std::ffi::c_void,
                counters: *mut Counters,
                size: u32,
            ) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
        }
        fn private_bytes() -> usize {
            let mut c = Counters {
                cb: std::mem::size_of::<Counters>() as u32,
                ..Counters::default()
            };
            assert_ne!(
                unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) },
                0
            );
            c.private_usage
        }
        let baseline = private_bytes();
        let mut session = RouteSession::start(Arc::new(AtomicU64::new(1))).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        let started = private_bytes();
        for tick in 1..=200 {
            let mut f = Fixture::sized(1024., 64);
            f.tick = tick;
            for player in &mut f.players {
                player.reserved[0] = (tick as f64 * 0.1).to_bits();
            }
            unsafe { session.submit(&f.obs()) };
            let returned = session
                .returned
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap();
            session.available = Some(returned);
        }
        assert_eq!(session.queue_full, 0);
        let populated = private_bytes();
        let log_bytes = 2 * LOG_LIMIT * std::mem::size_of::<Row>();
        let snapshot_payload_bytes = MAX_OBSERVATION_WALLS
            * std::mem::size_of::<ArenaWallSegment>()
            + MAX_OBSERVATION_PLAYERS * std::mem::size_of::<ArenaPlayerState>();
        let path = std::env::temp_dir().join(format!("route-memory-{}", std::process::id()));
        let writing = private_bytes();
        session.finish(Some(path.to_str().unwrap()));
        let finished = private_bytes();
        let csv = format!("{}.route-v1.csv", path.display());
        let output_bytes = std::fs::metadata(&csv).unwrap().len();
        std::fs::remove_file(csv).unwrap();
        println!(
            "MEMORY,arch={},baseline_private={},started_private={},populated_private={},prewrite_private={},finished_private={},row_log_capacity={},snapshot_payload={},session_struct={},csv_output_bytes={}",
            std::env::consts::ARCH,
            baseline,
            started,
            populated,
            writing,
            finished,
            log_bytes,
            snapshot_payload_bytes,
            std::mem::size_of::<RouteSession>(),
            output_bytes
        );
    }

    #[cfg(all(windows, feature = "spatial-allocation-profile"))]
    #[test]
    #[ignore = "opt-in isolated route-owned heap high-water probe"]
    fn route_owned_heap_probe() {
        let mut fixture = Fixture::sized(1024., 64);
        let mut walls = Vec::with_capacity(MAX_OBSERVATION_WALLS);
        walls.extend_from_slice(&fixture.walls);
        for index in walls.len()..MAX_OBSERVATION_WALLS {
            let x = 1.0 + (index % 63) as f32;
            let y = 1.0 + (index / 63) as f32;
            walls.push(ArenaWallSegment {
                start: ArenaCoord { x, y },
                end: ArenaCoord { x: x + 0.125, y },
                height: 1.0,
                obstacle: 1,
                owner_id: 0,
                team_id: 0,
                creation_tick: 0,
                segment_id: index as u64 + 1,
            });
        }
        if std::env::var_os("RETROCYCLES_ROUTE_HEAP_OPEN_RIM").is_some() {
            walls.truncate(4);
        } else {
            assert_eq!(walls.len(), MAX_OBSERVATION_WALLS);
        }
        let generation = Arc::new(AtomicU64::new(1));
        let path = std::env::temp_dir().join(format!("route-owned-heap-{}", std::process::id()));
        let (_, peak, live, calls, bytes, stack_reserve, stack_committed, stack_failures) =
            crate::spatial_alloc::route_heap(|| {
                let mut session = RouteSession::start(generation).unwrap();
                for tick in 1..=200 {
                    fixture.tick = tick;
                    for player in &mut fixture.players {
                        player.reserved[0] = (tick as f64 * 0.1).to_bits();
                    }
                    let mut obs = fixture.obs();
                    obs.walls = walls.as_ptr();
                    obs.wall_count = walls.len();
                    unsafe { session.submit(&obs) };
                    let returned = session
                        .returned
                        .recv_timeout(std::time::Duration::from_secs(2))
                        .unwrap();
                    session.available = Some(returned);
                }
                assert_eq!(session.queue_full, 0);
                session.finish(Some(path.to_str().unwrap()));
            });
        let csv = format!("{}.route-v1.csv", path.display());
        let output_bytes = std::fs::metadata(&csv).unwrap().len();
        let output = std::fs::read_to_string(&csv).unwrap();
        let analysis_rows = output
            .lines()
            .filter(|line| line.contains(",analysis,"))
            .count();
        std::fs::remove_file(csv).unwrap();
        println!(
            "ROUTE_HEAP,arch={},wall_count={},player_count={},submissions=200,analysis_rows={analysis_rows},peak_live_bytes={peak},end_live_bytes={live},allocation_calls={calls},allocated_bytes={bytes},worker_stack_reserve_bytes={stack_reserve},worker_stack_committed_peak_bytes={stack_committed},stack_sample_failures={stack_failures},measured_upper_bound_bytes={},csv_output_bytes={output_bytes}",
            std::env::consts::ARCH,
            walls.len(),
            fixture.players.len(),
            peak.saturating_add(stack_committed)
        );
        assert!(peak > 0);
        assert!(stack_committed > 0);
        assert_eq!(stack_failures, 0);
        assert!(analysis_rows > 0);
    }
}
