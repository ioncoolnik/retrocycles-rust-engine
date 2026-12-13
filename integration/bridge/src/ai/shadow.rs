//! Shadow-only adapter. The worker receives values, never game pointers.
use super::*;
use crate::observation::{ArenaObservation, ArenaPlayerState};
use std::{
    ffi::{CStr, c_char},
    io::{BufWriter, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const AGE_LIMIT: Duration = Duration::from_millis(100);
const BUDGET: Duration = Duration::from_millis(2);
const LOG_LIMIT: usize = 4096;
mod opponent_shadow;
pub(super) mod replay;
mod route_shadow;
mod spatial_shadow;

const _: () = assert!(size_of::<ShadowProbes>() == 104);

#[repr(C)]
pub struct ShadowProbes {
    look: ArenaAiLookahead,
    sensors: [ArenaAiSensor; 3],
    next_turn: [f32; 2],
}

#[derive(Clone)]
struct Job {
    obs: ArenaAiObservation,
    look: ArenaAiLookahead,
    tick: u64,
    ready: Instant,
    conversion: Duration,
    replay: bool,
}

pub struct Session {
    sender: SyncSender<Job>,
    worker: JoinHandle<Vec<Row>>,
    generation: Arc<AtomicU64>,
    started: Instant,
    dropped: u64,
    invalid: u64,
    replay_jobs: Vec<Job>,
    replay_cursor: usize,
    recording: bool,
    processed: Arc<AtomicU64>,
    checksum: Arc<AtomicU64>,
    spatial: Option<spatial_shadow::SpatialSession>,
    opponent: Option<opponent_shadow::OpponentSession>,
    route: Option<route_shadow::RouteSession>,
    #[cfg(feature = "recording-cpu-profile")]
    profile: Arc<WorkerProfile>,
}

#[cfg(feature = "recording-cpu-profile")]
#[derive(Default)]
struct WorkerProfile {
    plan_ns: AtomicU64,
    store_ns: AtomicU64,
    bookkeeping_ns: AtomicU64,
    completed: AtomicU64,
}

#[cfg(feature = "recording-cpu-profile")]
#[derive(Debug, Clone, Copy)]
pub struct WorkerProfileSnapshot {
    pub plan_ns: u64,
    pub store_ns: u64,
    pub bookkeeping_ns: u64,
    pub completed: u64,
}

#[cfg(feature = "recording-cpu-profile")]
/// Read diagnostic stage durations from a live replay session.
///
/// # Safety
/// `session` must be null or a live pointer returned by `arena_shadow_begin_replay`.
pub unsafe fn replay_worker_profile(session: *const Session) -> Option<WorkerProfileSnapshot> {
    let session = unsafe { session.as_ref() }?;
    let profile = &session.profile;
    Some(WorkerProfileSnapshot {
        plan_ns: profile.plan_ns.load(Ordering::Relaxed),
        store_ns: profile.store_ns.load(Ordering::Relaxed),
        bookkeeping_ns: profile.bookkeeping_ns.load(Ordering::Relaxed),
        completed: profile.completed.load(Ordering::Acquire),
    })
}

struct Row {
    input: Job,
    job_tick: u64,
    generation: u32,
    status: &'static str,
    turn: Option<i32>,
    margin: f64,
    duration: Duration,
    conversion: Duration,
    age: Duration,
    clearances: [f32; 3],
    legal_mask: u32,
}

fn player(p: &ArenaPlayerState) -> ArenaAiPlayer {
    ArenaAiPlayer {
        player_id: p.player_id,
        team_id: p.team_id,
        position: ArenaCoord {
            x: p.position.x,
            y: p.position.y,
        },
        direction: ArenaCoord {
            x: p.direction.x,
            y: p.direction.y,
        },
        speed: p.speed,
        snapshot_time: f64::from_bits(p.reserved[0]) as f32,
    }
}

fn adapt(
    obs: &ArenaObservation,
    players: &[ArenaPlayerState],
    probes: &ShadowProbes,
    ready: Instant,
) -> Option<Job> {
    let local = players.iter().find(|p| p.is_alive() && p.is_local())?;
    let own = player(local);
    let mut nearby = [own; MAX_NEARBY];
    let mut distances = [f64::INFINITY; MAX_NEARBY];
    let mut count = 0;
    for p in players
        .iter()
        .filter(|p| p.is_alive() && p.player_id != own.player_id)
    {
        let dx = f64::from(p.position.x) - f64::from(own.position.x);
        let dy = f64::from(p.position.y) - f64::from(own.position.y);
        let distance = dx * dx + dy * dy;
        let index = distances.partition_point(|&d| d <= distance);
        if index == MAX_NEARBY {
            continue;
        }
        distances.copy_within(index..MAX_NEARBY - 1, index + 1);
        nearby.copy_within(index..MAX_NEARBY - 1, index + 1);
        distances[index] = distance;
        nearby[index] = player(p);
        count = (count + 1).min(MAX_NEARBY);
    }
    let input = ArenaAiObservation {
        version: VERSION,
        size: size_of::<ArenaAiObservation>() as u32,
        cycle_generation: u32::try_from(obs.generation).ok()?,
        nearby_count: count as u32,
        simulation_time: own.snapshot_time,
        legal_turns: (local.flags >> 4) & 3,
        next_left_time: probes.next_turn[0],
        next_right_time: probes.next_turn[1],
        self_player: own,
        sensors: probes.sensors,
        nearby,
    };
    let look = ArenaAiLookahead {
        version: probes.look.version,
        size: probes.look.size,
        horizon_seconds: probes.look.horizon_seconds,
        headings: probes.look.headings,
        exits: probes.look.exits,
    };
    Some(Job {
        obs: input,
        look,
        tick: obs.capture_tick,
        ready,
        conversion: ready.elapsed(),
        replay: false,
    })
}

fn run(job: Job, epoch: &AtomicU64, budget: Duration, age_limit: Duration) -> Row {
    let start = Instant::now();
    let stale = || {
        job.ready.elapsed() >= age_limit
            || (!job.replay && epoch.load(Ordering::Acquire) != u64::from(job.obs.cycle_generation))
    };
    let result = if stale() {
        None
    } else {
        Some(catch_unwind(|| planner::plan_scored(&job.obs, &job.look)))
    };
    let duration = start.elapsed();
    let (status, turn, margin) = match result {
        None => ("stale", None, -1.),
        Some(_) if duration >= budget => ("timeout", None, -1.),
        Some(_) if stale() => ("stale", None, -1.),
        Some(Ok(Ok((turn, margin)))) if valid_turn(turn, job.obs.legal_turns) => {
            ("ok", Some(turn), margin)
        }
        Some(Ok(Ok(_))) => ("invalid_action", None, -1.),
        Some(Ok(Err(DECLINE))) => ("decline", None, -1.),
        _ => ("error", None, -1.),
    };
    Row {
        input: job.clone(),
        job_tick: job.tick,
        generation: job.obs.cycle_generation,
        status,
        turn,
        margin,
        duration,
        conversion: job.conversion,
        age: job.ready.elapsed(),
        clearances: job.obs.sensors.map(|sensor| sensor.distance),
        legal_mask: job.obs.legal_turns,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn arena_shadow_begin() -> *mut Session {
    begin_with_recording(std::env::var("RETROCYCLES_ARENA_RECORD").as_deref() != Ok("0"))
}

fn begin_with_recording(recording: bool) -> *mut Session {
    let opponent = std::env::var("RETROCYCLES_ARENA_OPPONENT_SHADOW").as_deref() == Ok("1");
    if std::env::var("RETROCYCLES_ARENA_ROUTE_SHADOW").as_deref() == Ok("1") {
        begin_with_modes(recording, opponent, true)
    } else {
        begin_with_options(recording, opponent)
    }
}

fn begin_with_options(recording: bool, opponent_enabled: bool) -> *mut Session {
    begin_with_modes(recording, opponent_enabled, false)
}

fn begin_with_modes(recording: bool, opponent_enabled: bool, route_enabled: bool) -> *mut Session {
    let (sender, receiver) = mpsc::sync_channel(1);
    let epoch = Arc::new(AtomicU64::new(0));
    let generation = Arc::clone(&epoch);
    let processed = Arc::new(AtomicU64::new(0));
    let processed_worker = Arc::clone(&processed);
    let checksum = Arc::new(AtomicU64::new(0));
    let checksum_worker = Arc::clone(&checksum);
    let spatial = (std::env::var("RETROCYCLES_ARENA_SPATIAL_SHADOW").as_deref() == Ok("1"))
        .then(|| {
            spatial_shadow::SpatialSession::start(
                Arc::clone(&generation),
                std::env::var("RETROCYCLES_ARENA_SPATIAL_TERRITORY").as_deref() == Ok("1"),
            )
            .ok()
        })
        .flatten();
    let opponent = opponent_enabled
        .then(|| opponent_shadow::OpponentSession::start(Arc::clone(&generation)).ok())
        .flatten();
    let route = route_enabled
        .then(|| route_shadow::RouteSession::start(Arc::clone(&generation)).ok())
        .flatten();
    #[cfg(feature = "recording-cpu-profile")]
    let profile = Arc::new(WorkerProfile::default());
    #[cfg(feature = "recording-cpu-profile")]
    let worker_profile = Arc::clone(&profile);
    let Ok(worker) = thread::Builder::new()
        .name("arena-shadow".into())
        .spawn(move || {
            let mut rows = Vec::with_capacity(if recording { LOG_LIMIT } else { 0 });
            let mut digest = 0_u64;
            for job in receiver {
                if processed_worker.load(Ordering::Relaxed) == LOG_LIMIT as u64 {
                    break;
                }
                #[cfg(feature = "recording-cpu-profile")]
                let plan_start = Instant::now();
                let row = run(job, &epoch, BUDGET, AGE_LIMIT);
                #[cfg(feature = "recording-cpu-profile")]
                worker_profile
                    .plan_ns
                    .fetch_add(plan_start.elapsed().as_nanos() as u64, Ordering::Relaxed);
                #[cfg(feature = "recording-cpu-profile")]
                let bookkeeping_start = Instant::now();
                digest = digest.wrapping_mul(0x100000001b3).wrapping_add(
                    row.job_tick ^ row.turn.unwrap_or(i32::MIN) as u64 ^ row.margin.to_bits(),
                );
                checksum_worker.store(digest, Ordering::Relaxed);
                processed_worker.fetch_add(1, Ordering::Release);
                #[cfg(feature = "recording-cpu-profile")]
                worker_profile.bookkeeping_ns.fetch_add(
                    bookkeeping_start.elapsed().as_nanos() as u64,
                    Ordering::Relaxed,
                );
                #[cfg(feature = "recording-cpu-profile")]
                let store_start = Instant::now();
                if recording {
                    rows.push(row);
                }
                #[cfg(feature = "recording-cpu-profile")]
                {
                    worker_profile
                        .store_ns
                        .fetch_add(store_start.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    worker_profile.completed.fetch_add(1, Ordering::Release);
                }
            }
            rows
        })
    else {
        return std::ptr::null_mut();
    };
    Box::into_raw(Box::new(Session {
        sender,
        worker,
        generation,
        started: Instant::now(),
        dropped: 0,
        invalid: 0,
        replay_jobs: Vec::new(),
        replay_cursor: 0,
        recording,
        processed,
        checksum,
        spatial,
        opponent,
        route,
        #[cfg(feature = "recording-cpu-profile")]
        profile,
    }))
}

#[unsafe(no_mangle)]
/// Start a shadow session using validated recorded inputs.
///
/// # Safety
/// `path` must point to a valid, null-terminated UTF-8 string for this call.
pub unsafe extern "C" fn arena_shadow_begin_replay(path: *const c_char) -> *mut Session {
    if path.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(path) = unsafe { CStr::from_ptr(path) }.to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(jobs) = replay::load_jobs(std::path::Path::new(path)) else {
        return std::ptr::null_mut();
    };
    let session = arena_shadow_begin();
    if let Some(session) = unsafe { session.as_mut() } {
        session.replay_jobs = jobs;
    }
    session
}

#[unsafe(no_mangle)]
/// Queue the next recorded input if one remains.
///
/// # Safety
/// `session` must be null or a live pointer returned by `arena_shadow_begin_replay`.
pub unsafe extern "C" fn arena_shadow_submit_replay(session: *mut Session) {
    let Some(session) = (unsafe { session.as_mut() }) else {
        return;
    };
    if let Some(source) = session.replay_jobs.get(session.replay_cursor) {
        let mut job = source.clone();
        session.replay_cursor += 1;
        job.ready = Instant::now();
        session
            .generation
            .store(u64::from(job.obs.cycle_generation), Ordering::Release);
        if session.sender.try_send(job).is_err() {
            session.dropped += 1;
        }
    }
}

/// Read-only progress for the standalone recording benchmark.
///
/// # Safety
/// `session` must be null or a live pointer returned by `arena_shadow_begin_replay`.
pub unsafe fn replay_processed_count(session: *const Session) -> u64 {
    if let Some(session) = unsafe { session.as_ref() } {
        session.processed.load(Ordering::Acquire)
    } else {
        0
    }
}

/// CPU cycles used by the shadow worker so far, including planner work.
///
/// # Safety
/// `session` must point to a live replay session. Call after all expected
/// decisions are processed and before `arena_shadow_finish` consumes it.
#[cfg(windows)]
pub unsafe fn replay_worker_cycles(session: *const Session) -> std::io::Result<u64> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: *mut c_void, cycles: *mut u64) -> i32;
    }
    let Some(session) = (unsafe { session.as_ref() }) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "null session",
        ));
    };
    let mut cycles = 0;
    let ok = unsafe { QueryThreadCycleTime(session.worker.as_raw_handle().cast(), &mut cycles) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(cycles)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_shadow_round(session: *mut Session, generation: u64) {
    if let Some(session) = unsafe { session.as_mut() } {
        session.generation.store(generation, Ordering::Release);
    }
}

// Called by the game thread only, immediately after v2 validation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_shadow_submit(
    session: *mut Session,
    obs: *const ArenaObservation,
    probes: *const ShadowProbes,
) {
    if session.is_null()
        || obs.is_null()
        || probes.is_null()
        || !session.is_aligned()
        || !obs.is_aligned()
        || !probes.is_aligned()
    {
        return;
    }
    let ready = Instant::now();
    // SAFETY: Arrays were validated synchronously, and no foreign memory is retained.
    let (session, obs, probes) = unsafe { (&mut *session, &*obs, &*probes) };
    if let Some(job) = adapt(obs, unsafe { obs.players() }, probes, ready) {
        if session.sender.try_send(job).is_err() {
            session.dropped += 1;
        }
    } else {
        session.invalid += 1;
    }
    if let Some(spatial) = &mut session.spatial {
        // SAFETY: C++ keeps the validated arrays readable for this call.
        unsafe { spatial.submit(obs) };
    }
    if let Some(opponent) = &mut session.opponent {
        // SAFETY: The original ABI v2 arrays remain live through this call.
        unsafe { opponent.submit(obs) };
    }
    if let Some(route) = &mut session.route {
        // SAFETY: The original ABI v2 arrays remain live through this call.
        unsafe { route.submit(obs) };
    }
}

#[unsafe(no_mangle)]
/// Finish a shadow session and write its logs.
///
/// # Safety
/// `session` must be a live pointer returned by a shadow begin function and
/// must be finished exactly once. `path` must be null or a valid UTF-8 C string.
pub unsafe extern "C" fn arena_shadow_finish(session: *mut Session, path: *const c_char) {
    if session.is_null() {
        return;
    }
    // SAFETY: The match owner calls finish once for the handle returned by begin.
    let Session {
        sender,
        worker,
        started,
        dropped,
        invalid,
        recording,
        processed,
        checksum,
        spatial,
        opponent,
        route,
        ..
    } = *unsafe { Box::from_raw(session) };
    drop(sender);
    let rows = worker.join();
    let spatial_path = (!path.is_null())
        .then(|| unsafe { CStr::from_ptr(path) }.to_str().ok())
        .flatten();
    if let Some(spatial) = spatial {
        spatial.finish(spatial_path);
    }
    if let Some(opponent) = opponent {
        opponent.finish(spatial_path);
    }
    if let Some(route) = route {
        route.finish(spatial_path);
    }
    let Ok(rows) = rows else { return };
    if path.is_null() {
        return;
    }
    let Ok(path) = unsafe { CStr::from_ptr(path) }.to_str() else {
        return;
    };
    let Ok(file) = std::fs::File::create(path) else {
        return;
    };
    let record_count = rows.len();
    let mut replay_file = recording
        .then(|| {
            std::fs::File::create(format!("{path}.replay"))
                .ok()
                .map(BufWriter::new)
        })
        .flatten();
    if let Some(output) = &mut replay_file {
        let _ = replay::write_header(output, record_count);
    }
    let mut file = BufWriter::new(file);
    let _ = writeln!(
        file,
        "# duration_s={} dropped={dropped} adapter_failures={invalid} fixed_bytes={} recording={} processed={} decision_checksum={:016x}",
        started.elapsed().as_secs_f64(),
        (if recording {
            LOG_LIMIT * size_of::<Row>()
        } else {
            0
        }) + 2 * size_of::<Job>(),
        u8::from(recording),
        processed.load(Ordering::Acquire),
        checksum.load(Ordering::Acquire)
    );
    let _ = writeln!(
        file,
        "tick,generation,status,turn,score_margin,plan_us,conversion_us,age_us,front,left,right,legal_mask"
    );
    for r in rows {
        if let Some(output) = &mut replay_file {
            let _ = replay::write_record(output, &r.input, r.status, r.turn, r.margin);
        }
        let _ = writeln!(
            file,
            "{},{},{},{},{},{:.3},{:.3},{:.3},{},{},{},{}",
            r.job_tick,
            r.generation,
            r.status,
            r.turn.map_or(String::new(), |turn| turn.to_string()),
            r.margin,
            r.duration.as_secs_f64() * 1e6,
            r.conversion.as_secs_f64() * 1e6,
            r.age.as_secs_f64() * 1e6,
            r.clearances[0],
            r.clearances[1],
            r.clearances[2],
            r.legal_mask
        );
    }
    let _ = file.flush();
    if let Some(output) = &mut replay_file {
        let _ = output.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::ArenaCoord as C;

    #[cfg(feature = "recording-cpu-profile")]
    #[test]
    fn profile_is_opt_in_and_completes_in_both_recording_modes() {
        for recording in [false, true] {
            let session = begin_with_recording(recording);
            assert!(!session.is_null());
            let obs = crate::ai::tests::observation();
            let job = Job {
                obs,
                look: ArenaAiLookahead {
                    version: VERSION,
                    size: 72,
                    horizon_seconds: 0.35,
                    headings: [ArenaCoord { x: 1., y: 0. }; 3],
                    exits: [[20.; 3]; 3],
                },
                tick: 1,
                ready: Instant::now(),
                conversion: Duration::ZERO,
                replay: true,
            };
            unsafe {
                assert!((*session).sender.try_send(job).is_ok());
                let deadline = Instant::now() + Duration::from_secs(1);
                while replay_worker_profile(session).unwrap().completed == 0
                    && Instant::now() < deadline
                {
                    std::thread::yield_now();
                }
                let profile = replay_worker_profile(session).unwrap();
                assert_eq!(profile.completed, 1);
                assert!(profile.plan_ns > 0);
                // A single store can be below the clock's resolution.
                arena_shadow_finish(session, std::ptr::null());
            }
        }
        assert!(unsafe { replay_worker_profile(std::ptr::null()) }.is_none());
    }

    #[test]
    fn replay_mode_uses_recorded_inputs_without_native_probes() {
        let obs = crate::ai::tests::observation();
        let look = ArenaAiLookahead {
            version: VERSION,
            size: 72,
            horizon_seconds: 0.35,
            headings: [
                ArenaCoord { x: 1., y: 0. },
                ArenaCoord { x: 0., y: 1. },
                ArenaCoord { x: 0., y: -1. },
            ],
            exits: [[20.; 3]; 3],
        };
        let job = Job {
            obs,
            look,
            tick: 4,
            ready: Instant::now(),
            conversion: Duration::ZERO,
            replay: false,
        };
        let no_record = begin_with_recording(false);
        assert!(!no_record.is_null());
        let processed = unsafe { Arc::clone(&(*no_record).processed) };
        unsafe {
            (*no_record)
                .generation
                .store(u64::from(job.obs.cycle_generation), Ordering::Release);
            assert!((*no_record).sender.try_send(job.clone()).is_ok());
            let deadline = Instant::now() + Duration::from_secs(1);
            while replay_processed_count(no_record) == 0 && Instant::now() < deadline {
                std::thread::yield_now();
            }
            assert_eq!(replay_processed_count(no_record), 1);
            #[cfg(windows)]
            assert!(replay_worker_cycles(no_record).unwrap() > 0);
            arena_shadow_finish(no_record, std::ptr::null());
        }
        assert_eq!(processed.load(Ordering::Acquire), 1);
        let (turn, margin) = planner::plan_scored(&job.obs, &job.look).unwrap();
        let path = std::env::temp_dir().join(format!("arena-bench-{}.replay", std::process::id()));
        let mut bytes = Vec::new();
        replay::write_header(&mut bytes, 1).unwrap();
        replay::write_record(&mut bytes, &job, "ok", Some(turn), margin).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        let session = unsafe { arena_shadow_begin_replay(name.as_ptr()) };
        assert!(!session.is_null());
        unsafe {
            arena_shadow_submit_replay(session);
            assert_eq!((*session).replay_cursor, 1);
            arena_shadow_finish(session, std::ptr::null());
        }
        assert_eq!(unsafe { replay_processed_count(std::ptr::null()) }, 0);
        std::fs::remove_file(path).unwrap();
        assert!(unsafe { arena_shadow_begin_replay(std::ptr::null()) }.is_null());
    }

    #[test]
    fn adapter_player_state_reaches_planner_and_falls_back_on_stale_or_timeout() {
        // All fields are integers, floats, or raw pointers. Zero is valid for them.
        let mut obs: ArenaObservation = unsafe { std::mem::zeroed() };
        obs.generation = 2;
        obs.capture_tick = 42;
        let own = ArenaPlayerState {
            player_id: 27,
            team_id: 0,
            position: C { x: 2., y: 4. },
            direction: C { x: 1., y: 0. },
            speed: 20.,
            face_index: 0,
            flags: 1 | 8 | 16,
            round_number: 2,
            last_turn_tick: 0,
            reserved: [1_f64.to_bits(), 0, 0],
        };
        let mut probes = ShadowProbes {
            look: ArenaAiLookahead {
                version: VERSION,
                size: 72,
                horizon_seconds: 0.35,
                headings: [
                    ArenaCoord { x: 1., y: 0. },
                    ArenaCoord { x: 0., y: 1. },
                    ArenaCoord { x: 0., y: -1. },
                ],
                exits: [[0.; 3], [20.; 3], [0.; 3]],
            },
            sensors: [
                ArenaAiSensor {
                    distance: 1.,
                    hit: 1,
                },
                ArenaAiSensor {
                    distance: 20.,
                    hit: 0,
                },
                ArenaAiSensor {
                    distance: 20.,
                    hit: 0,
                },
            ],
            next_turn: [1., 2.],
        };
        let epoch = AtomicU64::new(2);
        assert!(adapt(&obs, &[], &probes, Instant::now()).is_none());
        let job = || adapt(&obs, &[own], &probes, Instant::now()).unwrap();
        assert_eq!(job().obs.self_player.player_id, 27);
        assert_eq!(run(job(), &epoch, BUDGET, AGE_LIMIT).turn, Some(-1));
        assert_eq!(
            run(job(), &epoch, Duration::ZERO, AGE_LIMIT).status,
            "timeout"
        );
        assert_eq!(run(job(), &epoch, BUDGET, Duration::ZERO).status, "stale");
        epoch.store(3, Ordering::Release);
        assert_eq!(run(job(), &epoch, BUDGET, AGE_LIMIT).status, "stale");
        epoch.store(2, Ordering::Release);
        probes.look.headings[1].x = f32::NAN;
        let bad = adapt(&obs, &[own], &probes, Instant::now()).unwrap();
        assert_eq!(run(bad, &epoch, BUDGET, AGE_LIMIT).status, "error");
    }
}
