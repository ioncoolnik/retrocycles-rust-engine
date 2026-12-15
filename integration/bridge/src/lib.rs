//! Stable C ABI entry points used by the pinned Retrocycles source integration.
//!
//! The ABI deliberately transfers plain values rather than exposing Rust or C++
//! object layouts. New entry points must preserve that boundary and document
//! pointer ownership explicitly.

use arena_engine::coord::Coord;
use arena_engine::legacy_edges::{
    checked_half_edge_intersection, unchecked_half_edge_intersection,
};

mod ai;
pub mod c01_steering;
pub mod capture_attestation;
pub mod dataset;
pub mod event_identity;
pub mod free_space;
pub mod learned_observation;
pub mod learned_policy;
pub mod learned_seat;
pub mod native_event_stream;
pub mod observation;
pub mod opponent_input;
pub mod opponent_motion;
pub mod opponent_prediction;
pub mod opponent_threat;
pub mod opponent_tracker;
pub mod outcome_queue;
pub mod outcome_record;
pub mod outcome_recorder;
pub mod reachability;
pub mod route_candidates;
pub mod route_escape;
pub mod route_input;
pub(crate) mod route_provenance;
pub mod route_rank;
pub mod route_reconcile;
mod route_record;
pub mod route_recovery;
pub mod route_score;
pub mod route_sequence;
mod route_trace;
mod spatial_alloc;
pub mod spatial_index;
pub mod spatial_input;
pub mod territory;
pub mod transition_link_queue;
pub mod transition_link_record;
pub mod transition_link_recorder;
pub mod transition_queue;
pub mod transition_record;
pub mod transition_recorder;
pub use ai::benchmark_shadow_replay;
pub use ai::replay_processed_count;
#[cfg(windows)]
pub use ai::replay_worker_cycles;
pub use ai::verify_shadow_replay;
#[cfg(feature = "recording-cpu-profile")]
pub use ai::{WorkerProfileSnapshot, replay_worker_profile};
pub use ai::{arena_shadow_begin_replay, arena_shadow_finish, arena_shadow_submit_replay};

/// Transition link session ID (16 raw bytes) - accessible from C++ via accessor functions.
pub static mut G_TRANSITION_LINK_SESSION_ID: [u8; 16] = [0u8; 16];

/// Returns a pointer to the transition link session ID for C++ access.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_session_id() -> *const u8 {
    std::ptr::addr_of!(G_TRANSITION_LINK_SESSION_ID).cast()
}

/// A coordinate transferred by value across the C ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaCoord {
    pub x: f32,
    pub y: f32,
}

impl From<ArenaCoord> for Coord {
    fn from(value: ArenaCoord) -> Self {
        Self::new(value.x, value.y)
    }
}

impl From<Coord> for ArenaCoord {
    fn from(value: Coord) -> Self {
        Self {
            x: value.x,
            y: value.y,
        }
    }
}

/// Calculates a checked half-edge intersection.
///
/// Returns `1` and writes the intersection on a hit. Returns `0` if the
/// segments do not intersect or `output` is null; in either case the output is
/// left untouched.
///
/// # Safety
///
/// A non-null `output` must be aligned and writable for one [`ArenaCoord`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_checked_half_edge_intersection(
    start: ArenaCoord,
    end: ArenaCoord,
    other_start: ArenaCoord,
    other_end: ArenaCoord,
    output: *mut ArenaCoord,
) -> u32 {
    if output.is_null() {
        return 0;
    }

    let Some(hit) = checked_half_edge_intersection(
        start.into(),
        end.into(),
        other_start.into(),
        other_end.into(),
    ) else {
        return 0;
    };

    // SAFETY: The caller guarantees writable storage and null was rejected.
    unsafe { output.write(hit.into()) };
    1
}

/// Calculates the original unchecked infinite-line intersection or its
/// near-parallel fallback.
///
/// A null output pointer is accepted and ignored.
///
/// # Safety
///
/// A non-null `output` must be aligned and writable for one [`ArenaCoord`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_unchecked_half_edge_intersection(
    start: ArenaCoord,
    end: ArenaCoord,
    other_start: ArenaCoord,
    other_end: ArenaCoord,
    output: *mut ArenaCoord,
) {
    if output.is_null() {
        return;
    }

    let hit = unchecked_half_edge_intersection(
        start.into(),
        end.into(),
        other_start.into(),
        other_end.into(),
    );

    // SAFETY: The caller guarantees writable storage and null was rejected.
    unsafe { output.write(hit.into()) };
}

/// Returns the arena observation ABI version.
#[unsafe(no_mangle)]
pub extern "C" fn arena_observation_version() -> u32 {
    observation::ARENA_OBSERVATION_ABI_VERSION
}

/// Re-export observation types for convenience.
pub use observation::{
    ArenaBounds, ArenaCaptureSummary, ArenaCoord as ObservationCoord, ArenaGameState,
    ArenaObservation, ArenaPlayerState, ArenaWallSegment,
};

pub use outcome_record::OutcomeEvent;
pub use outcome_recorder::{OutcomeRecorder, OutcomeRecorderStats};
pub use transition_link_record::TransitionLinkRecord;
pub use transition_link_recorder::{
    TransitionLinkRecorder, TransitionLinkRecorderStats, offline_linkage,
};
pub use transition_record::{ActionSource, TransitionRecord};
pub use transition_recorder::{TransitionRecorder, TransitionRecorderStats};

// Independent compile-time Rust sentinels for the C/C++ ABI matrix. Keep these
// beside the public re-exports so every bridge build checks every shared field.
macro_rules! assert_abi_layout {
    ($ty:ty, $size:expr, {$($field:ident = $offset:expr),* $(,)?}) => {
        const _: () = {
            assert!(std::mem::size_of::<$ty>() == $size);
            $(assert!(std::mem::offset_of!($ty, $field) == $offset);)*
        };
    };
}
assert_abi_layout!(ArenaCoord, 8, { x=0, y=4 });
assert_abi_layout!(ObservationCoord, 8, { x=0, y=4 });
assert_abi_layout!(ArenaWallSegment, 48, { start=0, end=8, height=16, obstacle=20, owner_id=24, team_id=28, creation_tick=32, segment_id=40 });
assert_abi_layout!(ArenaPlayerState, 72, { player_id=0, team_id=4, position=8, direction=16, speed=24, face_index=28, flags=32, round_number=36, last_turn_tick=40, reserved=48 });
assert_abi_layout!(ArenaBounds, 16, { min=0, max=8 });
assert_abi_layout!(ArenaGameState, 64, { round_number=0, round_tick=8, game_mode=16, alive_players=20, total_players=24, arena_area=28, reserved=32 });
assert_abi_layout!(ArenaObservation, 136 + 4 * std::mem::size_of::<usize>(), { abi_version=0, generation=8, capture_tick=16, bounds=24, game_state=40, walls=104, wall_count=104 + std::mem::size_of::<*const ArenaWallSegment>(), players=104 + 2 * std::mem::size_of::<usize>(), player_count=104 + 3 * std::mem::size_of::<usize>(), reserved=104 + 4 * std::mem::size_of::<usize>() });
assert_abi_layout!(ArenaCaptureSummary, 32, { walls=0, trails=4, players=8, alive=12, player_x_sum=16, player_y_sum=24 });
assert_abi_layout!(TransitionRecord, 112, { schema_version=0, record_size=4, session_id=8, episode_id=24, round_number=32, capture_tick=36, player_id=44, action_source=48, _pad_49_51=49, executed_turn=52, proposed_turn=56, legal_turns=60, pre_action_tick=64, post_action_tick=72, pre_obs_digest=80, post_obs_digest=88, collision=96, elimination=97, round_complete=98, round_outcome=99, terminal=100, truncated=101, padding=102, reserved=104 });
assert_abi_layout!(OutcomeEvent, 92, { schema_version=0, record_size=4, session_id=8, episode_id=24, round_number=32, capture_tick=36, player_id=44, event_type=48, event_source=49, opponent_id=50, opponent_team_id=54, killer_team_id=58, death_position_x=62, death_position_y=66, wall_type=70, validity_flags=71, reserved1=72, reserved2=73, reserved3=76, reserved4=84 });
assert_abi_layout!(TransitionLinkRecord, 96, { schema_version=0, record_size=4, session_id=8, episode_id=24, round_number=32, capture_tick=36, player_id=44, executed_turn=48, pre_action_tick=52, post_action_tick=60, pre_obs_digest=68, post_obs_digest=76, outcome_digest=84, terminal=92, truncated=93, verified=94, has_outcome=95 });
assert_abi_layout!(TransitionRecorderStats, 64, { version=0, size=4, accepted=8, pushed=16, dropped=24, capacity_drops=32, written=40, chunks=48, write_errors=56 });
assert_abi_layout!(OutcomeRecorderStats, 64, { version=0, size=4, accepted=8, pushed=16, dropped=24, capacity_drops=32, written=40, chunks=48, write_errors=56 });
assert_abi_layout!(TransitionLinkRecorderStats, 64, { version=0, size=4, accepted=8, pushed=16, dropped=24, capacity_drops=32, written=40, chunks=48, write_errors=56 });
assert_abi_layout!(native_event_stream::NativeEventInput, 88, { kind=0, relation=4, generation=8, round=16, player_id=20, other_player_id=24, callback_tick=32, action_sequence=40, related_event_sequence=48, source_observation_tick=56, source_observation_generation=64, value=72, action_source=76, attribution_state=80 });
assert_abi_layout!(native_event_stream::NativeEventStats, 40, { version=0, size=4, accepted=8, persisted=16, dropped=24, write_errors=32 });

/// Starts the additive native event stream. Recording remains gated by the
/// existing RETROCYCLES_ARENA_ROUTE_RECORD opt-in and shares its session ID.
/// A null result means disabled or startup failure.
///
/// # Safety
/// `path` is a readable NUL-terminated UTF-8 path and `session_id` points to
/// 16 readable bytes for the duration of this call. A non-null `status` points
/// to an aligned writable `i32` for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_native_event_begin(
    path: *const std::os::raw::c_char,
    session_id: *const u8,
    status: *mut i32,
) -> *mut native_event_stream::NativeEventRecorder {
    let enabled = crate::route_record::opt_in(
        std::env::var("RETROCYCLES_ARENA_ROUTE_RECORD")
            .ok()
            .as_deref(),
    );
    if !status.is_null() && status.is_aligned() {
        unsafe { status.write(if enabled { -1 } else { 0 }) };
    }
    if !enabled {
        return std::ptr::null_mut();
    }
    if path.is_null() || session_id.is_null() {
        if !status.is_null() && status.is_aligned() {
            unsafe { status.write(-2) };
        }
        return std::ptr::null_mut();
    }
    let Ok(path) = (unsafe { std::ffi::CStr::from_ptr(path) }).to_str() else {
        if !status.is_null() && status.is_aligned() {
            unsafe { status.write(-2) };
        }
        return std::ptr::null_mut();
    };
    let session = unsafe { std::slice::from_raw_parts(session_id, 16) };
    let Ok(session) = <[u8; 16]>::try_from(session) else {
        if !status.is_null() && status.is_aligned() {
            unsafe { status.write(-2) };
        }
        return std::ptr::null_mut();
    };
    match native_event_stream::NativeEventRecorder::start(std::path::PathBuf::from(path), session) {
        Ok(recorder) => {
            if !status.is_null() {
                unsafe { status.write(1) };
            }
            Box::into_raw(Box::new(recorder))
        }
        Err(_) => {
            if !status.is_null() && status.is_aligned() {
                unsafe { status.write(-3) };
            }
            std::ptr::null_mut()
        }
    }
}

/// Copies one fixed-size native action/event record into the bounded sidecar buffer.
/// Returns its session-scoped sequence, or zero on disabled/invalid/full input.
///
/// # Safety
/// `recorder` is a live handle and `input` points to one readable input record.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_native_event_emit(
    recorder: *mut native_event_stream::NativeEventRecorder,
    input: *const native_event_stream::NativeEventInput,
) -> u64 {
    if recorder.is_null() || !recorder.is_aligned() || input.is_null() || !input.is_aligned() {
        return 0;
    }
    unsafe { (&mut *recorder).emit(*input) }
}

/// Finalizes and consumes the native event recorder. All file I/O occurs here,
/// outside the simulation callbacks. A repeated call with a consumed handle is
/// invalid by the same ownership rule as the other recorder finish functions.
///
/// # Safety
/// `recorder` is null or a live handle consumed once; `stats` is writable if non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_native_event_finish(
    recorder: *mut native_event_stream::NativeEventRecorder,
    stats: *mut native_event_stream::NativeEventStats,
) {
    let result = if recorder.is_null() || !recorder.is_aligned() {
        native_event_stream::NativeEventStats {
            version: 1,
            size: std::mem::size_of::<native_event_stream::NativeEventStats>() as u32,
            ..Default::default()
        }
    } else {
        let mut recorder = unsafe { Box::from_raw(recorder) };
        recorder.finish()
    };
    if !stats.is_null() && stats.is_aligned() {
        unsafe { stats.write(result) };
    }
}

/// Starts a transition capture session for the given output directory.
///
/// Returns a non-null handle on success, or null if capture is disabled
/// (via `RETROCYCLES_ARENA_ROUTE_RECORD` opt-in) or the path is invalid.
/// A non-null `status` is -1 when disabled, 0 for invalid arguments/path or
/// startup failure, and 1 only after the recorder starts successfully.
///
/// # Safety
/// `path` must be a valid NUL-terminated UTF-8 directory path. `status`
/// is writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_begin(
    path: *const std::os::raw::c_char,
    status: *mut i32,
) -> *mut TransitionRecorder {
    let setting = std::env::var("RETROCYCLES_ARENA_ROUTE_RECORD").ok();
    let enabled = crate::route_record::opt_in(setting.as_deref());
    if !status.is_null() {
        unsafe { status.write(if enabled { 0 } else { -1 }) };
    }
    if !enabled || path.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(path) = (unsafe { std::ffi::CStr::from_ptr(path) }).to_str() else {
        return std::ptr::null_mut();
    };
    match TransitionRecorder::start(std::path::PathBuf::from(path)) {
        Ok(recorder) => {
            if !status.is_null() {
                unsafe { status.write(1) };
            }
            Box::into_raw(Box::new(recorder))
        }
        Err(_) => std::ptr::null_mut(),
    }
}

/// Pushes a transition record into the bounded queue.
///
/// Returns `1` on success, `0` if dropped due to queue overflow,
/// or `-1` if the session is null or finished.
///
/// # Safety
/// `session` must be a non-null handle from `arena_transition_begin`.
/// `record` must be a valid pointer to a `TransitionRecord` for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_push(
    session: *mut TransitionRecorder,
    record: *const TransitionRecord,
) -> i32 {
    if session.is_null() || record.is_null() {
        return -1;
    }
    let recorder = unsafe { &mut *session };
    let r = unsafe { &*record };
    recorder.push(r)
}

/// Finishes a transition session, draining the queue and persisting records.
///
/// # Safety
/// `session` is null or a live recorder pointer consumed exactly once.
/// `output` is writable if non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_finish(
    session: *mut TransitionRecorder,
    output: *mut TransitionRecorderStats,
) {
    let stats = if session.is_null() {
        TransitionRecorderStats::new()
    } else {
        let mut recorder = unsafe { Box::from_raw(session) };
        recorder.finish()
    };
    if !output.is_null() && output.is_aligned() {
        unsafe { output.write(stats) };
    }
}

/// Destroys a transition session handle (performs finish first if needed).
///
/// # Safety
/// `session` is null or a live recorder pointer owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_destroy(session: *mut TransitionRecorder) {
    if !session.is_null() && session.is_aligned() {
        let mut recorder = unsafe { Box::from_raw(session) };
        let _ = recorder.finish();
    }
}

/// Starts an outcome capture session for the given output directory.
///
/// Returns a non-null handle on success, or null if capture is disabled
/// (via `RETROCYCLES_ARENA_ROUTE_RECORD` opt-in) or the path is invalid.
/// A non-null `status` is -1 when disabled, 0 for invalid arguments/path or
/// startup failure, and 1 only after the recorder starts successfully.
///
/// # Safety
/// `path` must be a valid NUL-terminated UTF-8 directory path. `status`
/// is writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_outcome_begin(
    path: *const std::os::raw::c_char,
    status: *mut i32,
) -> *mut OutcomeRecorder {
    let setting = std::env::var("RETROCYCLES_ARENA_ROUTE_RECORD").ok();
    let enabled = crate::route_record::opt_in(setting.as_deref());
    if !status.is_null() {
        unsafe { status.write(if enabled { 0 } else { -1 }) };
    }
    if !enabled || path.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(path) = (unsafe { std::ffi::CStr::from_ptr(path) }).to_str() else {
        return std::ptr::null_mut();
    };
    match OutcomeRecorder::start(std::path::PathBuf::from(path)) {
        Ok(recorder) => {
            if !status.is_null() {
                unsafe { status.write(1) };
            }
            Box::into_raw(Box::new(recorder))
        }
        Err(_) => std::ptr::null_mut(),
    }
}

/// Pushes an outcome event into the bounded queue.
///
/// Returns `1` on success, `0` if dropped due to queue overflow
/// or mutex contention, or `-1` if the session is null or finished.
///
/// # Safety
/// `session` must be a non-null handle from `arena_outcome_begin`.
/// `record` must be a valid pointer to an `OutcomeEvent` for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_outcome_push(
    session: *mut OutcomeRecorder,
    record: *const OutcomeEvent,
) -> i32 {
    if session.is_null() || record.is_null() {
        return -1;
    }
    let recorder = unsafe { &mut *session };
    let r = unsafe { &*record };
    recorder.push(r)
}

/// Submits one native outcome to both recorders. A nonpositive result means
/// the capture is incomplete and must not be promoted to verified data.
///
/// # Safety
/// All pointers must be live and the event readable. Call without concurrent
/// mutation of either recorder handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_capture_outcome_push(
    outcome: *mut OutcomeRecorder,
    link: *mut TransitionLinkRecorder,
    event: *const OutcomeEvent,
) -> i32 {
    if outcome.is_null() || link.is_null() || event.is_null() {
        return -1;
    }
    let (outcome, link, event) = unsafe { (&mut *outcome, &mut *link, &*event) };
    let expected = link.capture_start().session_id().as_bytes();
    let valid_session = event.session_id.iter().enumerate().all(|(index, byte)| {
        std::str::from_utf8(&expected[2 * index..2 * index + 2])
            .ok()
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            == Some(*byte)
    });
    if !valid_session || link.outcome_event_count() >= crate::outcome_queue::QUEUE_CAPACITY {
        return 0;
    }
    if outcome.push(event) != 1 {
        return 0;
    }
    i32::from(link.add_outcome_event(*event))
}

/// Finishes an outcome session, draining the queue and persisting records.
///
/// # Safety
/// `session` is null or a live recorder pointer consumed exactly once.
/// `output` is writable if non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_outcome_finish(
    session: *mut OutcomeRecorder,
    output: *mut OutcomeRecorderStats,
) {
    let stats = if session.is_null() {
        OutcomeRecorderStats::new()
    } else {
        let mut recorder = unsafe { Box::from_raw(session) };
        recorder.finish()
    };
    if !output.is_null() && output.is_aligned() {
        unsafe { output.write(stats) };
    }
}

/// Destroys an outcome session handle (performs finish first if needed).
///
/// # Safety
/// `session` is null or a live recorder pointer owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_outcome_destroy(session: *mut OutcomeRecorder) {
    if !session.is_null() && session.is_aligned() {
        let mut recorder = unsafe { Box::from_raw(session) };
        let _ = recorder.finish();
    }
}

/// Starts a transition-link capture session for the given output directory.
///
/// Returns a non-null handle on success, or null if capture is disabled
/// (via `RETROCYCLES_ARENA_ROUTE_RECORD` opt-in) or the path is invalid.
/// A non-null `status` is -1 when disabled, 0 for invalid arguments/path or
/// startup failure, and 1 only after the recorder starts successfully.
///
/// # Safety
/// `path` must be a valid NUL-terminated UTF-8 directory path. `status`
/// is writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_begin(
    path: *const std::os::raw::c_char,
    status: *mut i32,
) -> *mut TransitionLinkRecorder {
    let setting = std::env::var("RETROCYCLES_ARENA_ROUTE_RECORD").ok();
    let enabled = crate::route_record::opt_in(setting.as_deref());
    if !status.is_null() {
        unsafe { status.write(if enabled { 0 } else { -1 }) };
    }
    if !enabled || path.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(path) = (unsafe { std::ffi::CStr::from_ptr(path) }).to_str() else {
        return std::ptr::null_mut();
    };
    match TransitionLinkRecorder::start(std::path::PathBuf::from(path)) {
        Ok(recorder) => {
            if !status.is_null() {
                unsafe { status.write(1) };
            }
            Box::into_raw(Box::new(recorder))
        }
        Err(_) => std::ptr::null_mut(),
    }
}

/// Binds four newly started native recorders to the transition-link recorder's
/// measured capture identity. Call before any submissions. A failure must abort
/// the native capture; no record is relabelled after it has been accepted.
///
/// # Safety
/// All pointers must be live, distinct recorder handles returned by their
/// respective begin functions, owned by the caller, and used without a
/// concurrent producer during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_capture_bind_recorders(
    route: *mut route_record::Recorder,
    transition: *mut TransitionRecorder,
    outcome: *mut OutcomeRecorder,
    link: *mut TransitionLinkRecorder,
) -> u32 {
    if route.is_null() || transition.is_null() || outcome.is_null() || link.is_null() {
        return 0;
    }
    let (route, transition, outcome, link) =
        unsafe { (&mut *route, &mut *transition, &mut *outcome, &mut *link) };
    let start = link.capture_start().clone();
    if !route.bind_capture_start(start.clone())
        || !transition.bind_capture_start(start.clone())
        || !outcome.bind_capture_start(start.clone())
        || !link.bind_route_directory(route.directory().to_path_buf())
        || !link.bind_outcome_directory(outcome.directory().to_path_buf())
    {
        return 0;
    }
    let hex = start.session_id().as_bytes();
    // SAFETY: CaptureStart creates a 32-byte ASCII hex session ID owned for
    // this call. The setter accepts a length-delimited buffer and reads only
    // those 32 bytes.
    unsafe { arena_transition_link_set_session_id(hex.as_ptr().cast(), hex.len() as u32) as u32 }
}

/// Pushes a transition-link record into the bounded queue.
///
/// Returns `1` on success, `0` if dropped due to queue overflow
/// or mutex contention, or `-1` if the session is null or finished.
///
/// # Safety
/// `session` must be a non-null handle from `arena_transition_link_begin`.
/// `record` must be a valid pointer to a `TransitionLinkRecord` for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_push(
    session: *mut TransitionLinkRecorder,
    record: *const TransitionLinkRecord,
) -> i32 {
    if session.is_null() || record.is_null() {
        return -1;
    }
    let recorder = unsafe { &mut *session };
    let r = unsafe { &*record };
    recorder.push(r)
}

/// Finishes a transition-link session, draining the queue and persisting records.
///
/// # Safety
/// `session` is null or a live recorder pointer consumed exactly once.
/// `output` is writable if non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_finish(
    session: *mut TransitionLinkRecorder,
    output: *mut TransitionLinkRecorderStats,
) {
    let stats = if session.is_null() {
        TransitionLinkRecorderStats::new()
    } else {
        let mut recorder = unsafe { Box::from_raw(session) };
        recorder.finish()
    };
    if !output.is_null() && output.is_aligned() {
        unsafe { output.write(stats) };
    }
}

/// Destroys a transition-link session handle (performs finish first if needed).
///
/// # Safety
/// `session` is null or a live recorder pointer owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_destroy(session: *mut TransitionLinkRecorder) {
    if !session.is_null() && session.is_aligned() {
        let mut recorder = unsafe { Box::from_raw(session) };
        let _ = recorder.finish();
    }
}

/// Stores outcome events for the recorder's independent outcome stream.
///
/// TRANSL01 v1 has no native outcome-event identity or causal-reference field,
/// so finalization deliberately does not associate events with actions by tick
/// proximity, player, or round membership. Link outcomes remain unknown until
/// a versioned explicit causal-reference format is available.
///
/// # Safety
/// `session` must be a valid handle from `arena_transition_link_begin`.
/// `outcome_events` must be a valid pointer to an array of `OutcomeEvent` of length `count`.
/// The caller must ensure the outcome events remain valid for the duration of the call.
///
/// Returns 1 on success, 0 on failure (null session, null outcome_events with count > 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_offline_linkage(
    session: *mut TransitionLinkRecorder,
    outcome_events: *const crate::outcome_record::OutcomeEvent,
    count: u32,
) -> i32 {
    if session.is_null() {
        return 0;
    }
    if outcome_events.is_null() && count > 0 {
        return 0;
    }
    let recorder = unsafe { &mut *session };
    let outcome_events = if count == 0 {
        Vec::new()
    } else {
        let slice = unsafe { std::slice::from_raw_parts(outcome_events, count as usize) };
        slice.to_vec()
    };
    recorder.set_outcome_events(outcome_events);
    1
}

/// Sets the session ID for the transition-link recorder.
///
/// The session ID is a 32-character hexadecimal string generated by the Rust side.
/// This function decodes it to 16 raw bytes and stores it in a C++ global for
/// access by native capture hooks.
///
/// # Safety
/// When `len` is 32, `session_id_hex` must point to 32 initialized, readable
/// bytes for the duration of the call. The buffer is length-delimited and does
/// not need a trailing NUL. When `len` is not 32, the pointer may be null and
/// is not read.
///
/// Returns 1 on success, 0 on failure (null pointer, wrong length, invalid hex).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_set_session_id(
    session_id_hex: *const std::os::raw::c_char,
    len: u32,
) -> i32 {
    if session_id_hex.is_null() || len != 32 {
        return 0;
    }
    // The length check above proves that slice construction is bounded to the
    // documented 32-byte input. The caller's readability guarantee is part of
    // this unsafe C ABI function's contract.
    let input = unsafe { std::slice::from_raw_parts(session_id_hex.cast::<u8>(), 32) };
    let Some(decoded) = (|| {
        let mut bytes = [0u8; 16];
        for (index, output) in bytes.iter_mut().enumerate() {
            let high = hex_nibble(input[index * 2])?;
            let low = hex_nibble(input[index * 2 + 1])?;
            *output = (high << 4) | low;
        }
        Some(bytes)
    })() else {
        return 0;
    };
    // Commit only after validating all 32 bytes. Invalid input leaves the
    // currently installed session unchanged, matching the prior behavior.
    unsafe {
        G_TRANSITION_LINK_SESSION_ID = decoded;
    }
    1
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{align_of, size_of};
    use std::ptr;
    use std::sync::Mutex;

    use super::*;

    const SENTINEL: ArenaCoord = ArenaCoord { x: 91.0, y: -17.0 };
    pub(crate) static SESSION_ID_TEST_LOCK: Mutex<()> = Mutex::new(());

    type SessionIdSetter = unsafe extern "C" fn(*const std::os::raw::c_char, u32) -> i32;

    fn call_session_id_setter(input: &[u8]) -> i32 {
        let setter: SessionIdSetter = arena_transition_link_set_session_id;
        // SAFETY: The FFI setter checks the length before reading. `input`
        // remains alive and readable for the duration of this call.
        unsafe {
            setter(
                input.as_ptr().cast(),
                u32::try_from(input.len()).expect("test input length fits u32"),
            )
        }
    }

    fn read_session_id() -> [u8; 16] {
        // SAFETY: The exported accessor returns the address of the fixed-size
        // session global, which remains allocated for the process lifetime.
        let pointer = unsafe { arena_transition_link_session_id() };
        let mut bytes = [0u8; 16];
        let length = bytes.len();
        // SAFETY: The accessor guarantees at least 16 readable bytes.
        unsafe { bytes.copy_from_slice(std::slice::from_raw_parts(pointer, length)) };
        bytes
    }

    #[test]
    fn recorder_begin_status_matches_header_contract_and_stats_abi() {
        let _guard = SESSION_ID_TEST_LOCK.lock().unwrap();
        let previous = std::env::var_os("RETROCYCLES_ARENA_ROUTE_RECORD");
        struct RestoreOptIn(Option<std::ffi::OsString>);
        impl Drop for RestoreOptIn {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(value) => unsafe {
                        std::env::set_var("RETROCYCLES_ARENA_ROUTE_RECORD", value)
                    },
                    None => unsafe { std::env::remove_var("RETROCYCLES_ARENA_ROUTE_RECORD") },
                }
            }
        }
        let _restore = RestoreOptIn(previous);
        let root = tempfile::tempdir().unwrap();
        let path_for =
            |name: &str| std::ffi::CString::new(root.path().join(name).to_str().unwrap()).unwrap();
        macro_rules! assert_begin_status {
            ($begin:ident, $path:expr, $expected:expr) => {{
                let mut status = 99;
                let handle = unsafe { $begin($path, &mut status) };
                assert!(handle.is_null());
                assert_eq!(status, $expected);
            }};
        }

        unsafe { std::env::remove_var("RETROCYCLES_ARENA_ROUTE_RECORD") };
        let disabled_path = path_for("disabled");
        assert_begin_status!(arena_transition_begin, disabled_path.as_ptr(), -1);
        assert_begin_status!(arena_outcome_begin, disabled_path.as_ptr(), -1);
        assert_begin_status!(arena_transition_link_begin, disabled_path.as_ptr(), -1);

        unsafe { std::env::set_var("RETROCYCLES_ARENA_ROUTE_RECORD", "1") };
        let mut file_parent = root.path().join("not-a-directory");
        std::fs::write(&file_parent, b"file").unwrap();
        file_parent.push("child");
        let startup_failure = std::ffi::CString::new(file_parent.to_str().unwrap()).unwrap();
        let invalid_utf8 = [0xffu8, 0];
        for path in [
            std::ptr::null(),
            startup_failure.as_ptr(),
            invalid_utf8.as_ptr().cast(),
        ] {
            assert_begin_status!(arena_transition_begin, path, 0);
            assert_begin_status!(arena_outcome_begin, path, 0);
            assert_begin_status!(arena_transition_link_begin, path, 0);
        }

        let transition_path = path_for("transition");
        let outcome_path = path_for("outcome");
        let link_path = path_for("link");
        let mut status = 99;
        let transition = unsafe { arena_transition_begin(transition_path.as_ptr(), &mut status) };
        assert!(!transition.is_null());
        assert_eq!(status, 1);
        let mut transition_stats = TransitionRecorderStats::default();
        unsafe { arena_transition_finish(transition, &mut transition_stats) };
        assert_eq!(
            transition_stats.size as usize,
            size_of::<TransitionRecorderStats>()
        );

        let mut status = 99;
        let outcome = unsafe { arena_outcome_begin(outcome_path.as_ptr(), &mut status) };
        assert!(!outcome.is_null());
        assert_eq!(status, 1);
        let current_outcome_stats = unsafe { &*outcome }.current_stats();
        assert_eq!(
            current_outcome_stats.size as usize,
            size_of::<OutcomeRecorderStats>()
        );
        let mut outcome_stats = OutcomeRecorderStats::default();
        unsafe { arena_outcome_finish(outcome, &mut outcome_stats) };
        assert_eq!(
            outcome_stats.size as usize,
            size_of::<OutcomeRecorderStats>()
        );

        let mut status = 99;
        let link = unsafe { arena_transition_link_begin(link_path.as_ptr(), &mut status) };
        assert!(!link.is_null());
        assert_eq!(status, 1);
        let mut link_stats = TransitionLinkRecorderStats::default();
        unsafe { arena_transition_link_finish(link, &mut link_stats) };
        assert_eq!(
            link_stats.size as usize,
            size_of::<TransitionLinkRecorderStats>()
        );

        type SessionSetter = unsafe extern "C" fn(*const std::os::raw::c_char, u32) -> i32;
        type OfflineLinkage =
            unsafe extern "C" fn(*mut TransitionLinkRecorder, *const OutcomeEvent, u32) -> i32;
        let _: SessionSetter = arena_transition_link_set_session_id;
        let _: OfflineLinkage = arena_transition_link_offline_linkage;
    }

    #[test]
    fn session_id_setter_validates_length_and_commits_atomically() {
        let _guard = SESSION_ID_TEST_LOCK.lock().unwrap();
        let reset = b"00000000000000000000000000000000";
        assert_eq!(call_session_id_setter(reset), 1);
        assert_eq!(read_session_id(), [0; 16]);

        let valid = b"0123456789abcdef0123456789abcdef";
        assert_eq!(call_session_id_setter(valid), 1);
        let expected = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab,
            0xcd, 0xef,
        ];
        assert_eq!(read_session_id(), expected);

        // Repeated initialization replaces the full session value.
        let uppercase = b"FEDCBA9876543210FEDCBA9876543210";
        assert_eq!(call_session_id_setter(uppercase), 1);
        assert_eq!(
            read_session_id(),
            [
                0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
                0x32, 0x10
            ]
        );

        let previous = read_session_id();
        assert_eq!(call_session_id_setter(b""), 0);
        assert_eq!(
            call_session_id_setter(b"0123456789abcdef0123456789abcde"),
            0
        );
        assert_eq!(
            call_session_id_setter(b"0123456789abcdef0123456789abcdef0"),
            0
        );
        assert_eq!(
            call_session_id_setter(b"0123456789abcdef0123456789abcde\0"),
            0
        );
        assert_eq!(
            call_session_id_setter(b"0123456789abcdef0123456789abcdeg"),
            0
        );
        // Invalid attempts leave the last valid ID unchanged.
        assert_eq!(read_session_id(), previous);

        let setter: SessionIdSetter = arena_transition_link_set_session_id;
        // Null is rejected before any input access and does not mutate state.
        assert_eq!(unsafe { setter(std::ptr::null(), 32) }, 0);
        assert_eq!(read_session_id(), previous);

        // A valid 32-byte all-zero input is the existing explicit reset value.
        assert_eq!(call_session_id_setter(reset), 1);
        assert_eq!(read_session_id(), [0; 16]);
    }

    #[cfg(windows)]
    #[test]
    fn session_id_setter_does_not_read_past_guard_page_boundary() {
        use std::ffi::c_void;

        const MEM_COMMIT: u32 = 0x1000;
        const MEM_RESERVE: u32 = 0x2000;
        const MEM_RELEASE: u32 = 0x8000;
        const PAGE_READWRITE: u32 = 0x04;
        const PAGE_NOACCESS: u32 = 0x01;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetSystemInfo(info: *mut c_void);
            fn VirtualAlloc(
                address: *mut c_void,
                size: usize,
                allocation_type: u32,
                protect: u32,
            ) -> *mut c_void;
            fn VirtualProtect(
                address: *mut c_void,
                size: usize,
                new_protect: u32,
                old_protect: *mut u32,
            ) -> i32;
        }

        let _guard = SESSION_ID_TEST_LOCK.lock().unwrap();
        let mut system_info = [0u64; 8];
        // SAFETY: The aligned 64-byte buffer is larger than Windows SYSTEM_INFO.
        unsafe { GetSystemInfo(system_info.as_mut_ptr().cast()) };
        // SYSTEM_INFO stores dwPageSize at byte offset 4 on both Win32 and Win64.
        let page_size = unsafe {
            system_info
                .as_ptr()
                .cast::<u8>()
                .add(4)
                .cast::<u32>()
                .read_unaligned() as usize
        };
        assert!(page_size >= 32);
        // SAFETY: Requests two committed pages for this isolated test allocation.
        let allocation = unsafe {
            VirtualAlloc(
                std::ptr::null_mut(),
                page_size * 2,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        assert!(!allocation.is_null());

        struct Allocation(*mut c_void);
        impl Drop for Allocation {
            fn drop(&mut self) {
                #[link(name = "kernel32")]
                unsafe extern "system" {
                    fn VirtualFree(address: *mut c_void, size: usize, free_type: u32) -> i32;
                }
                // SAFETY: This owns the VirtualAlloc result and releases it once.
                unsafe { VirtualFree(self.0, 0, MEM_RELEASE) };
            }
        }
        let _allocation = Allocation(allocation);
        let guard_page = unsafe { allocation.cast::<u8>().add(page_size).cast::<c_void>() };
        let mut old_protect = 0;
        // SAFETY: The second allocated page is page-aligned and one page long.
        assert_ne!(
            unsafe { VirtualProtect(guard_page, page_size, PAGE_NOACCESS, &mut old_protect) },
            0
        );

        let input = b"0123456789abcdef0123456789abcdef";
        let boundary = unsafe { allocation.cast::<u8>().add(page_size - input.len()) };
        // SAFETY: The exact 32-byte buffer ends at the inaccessible next page.
        unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), boundary, input.len()) };
        // SAFETY: This directly calls the exported C ABI with exactly 32 readable
        // bytes and no NUL terminator; any overread crosses into PAGE_NOACCESS.
        let result =
            unsafe { arena_transition_link_set_session_id(boundary.cast(), input.len() as u32) };
        assert_eq!(result, 1);
        assert_eq!(
            read_session_id(),
            [
                0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab,
                0xcd, 0xef
            ]
        );
    }

    fn point(x: f32, y: f32) -> ArenaCoord {
        ArenaCoord { x, y }
    }

    #[test]
    fn coordinate_has_the_expected_c_layout_size() {
        assert_eq!(size_of::<ArenaCoord>(), 2 * size_of::<f32>());
        assert_eq!(align_of::<ArenaCoord>(), align_of::<f32>());
    }

    #[test]
    fn checked_intersection_writes_a_crossing() {
        let mut output = SENTINEL;
        // SAFETY: `output` is aligned, initialized, and writable.
        let result = unsafe {
            arena_checked_half_edge_intersection(
                point(0.0, 0.0),
                point(2.0, 2.0),
                point(0.0, 2.0),
                point(2.0, 0.0),
                &mut output,
            )
        };

        assert_eq!(result, 1);
        assert_eq!(output, point(1.0, 1.0));
    }

    #[test]
    fn checked_miss_leaves_output_untouched() {
        let mut output = SENTINEL;
        // SAFETY: `output` is aligned, initialized, and writable.
        let result = unsafe {
            arena_checked_half_edge_intersection(
                point(0.0, 0.0),
                point(1.0, 0.0),
                point(2.0, 1.0),
                point(2.0, -1.0),
                &mut output,
            )
        };

        assert_eq!(result, 0);
        assert_eq!(output, SENTINEL);
    }

    #[test]
    fn null_outputs_are_rejected_without_dereferencing() {
        // SAFETY: Null is an explicitly supported input for both functions.
        unsafe {
            assert_eq!(
                arena_checked_half_edge_intersection(
                    point(0.0, 0.0),
                    point(2.0, 2.0),
                    point(0.0, 2.0),
                    point(2.0, 0.0),
                    ptr::null_mut(),
                ),
                0
            );
            arena_unchecked_half_edge_intersection(
                point(0.0, 0.0),
                point(2.0, 2.0),
                point(0.0, 2.0),
                point(2.0, 0.0),
                ptr::null_mut(),
            );
        }
    }

    #[test]
    fn observation_version_matches_constant() {
        assert_eq!(
            arena_observation_version(),
            observation::ARENA_OBSERVATION_ABI_VERSION
        );
        assert_eq!(arena_observation_version(), 2);
    }
}

#[cfg(test)]
mod observation_tests {
    use crate::observation::*;
    use crate::{
        OutcomeEvent, OutcomeRecorder, TransitionLinkRecorder, TransitionRecorder,
        arena_capture_bind_recorders, arena_capture_outcome_push,
    };

    #[test]
    fn test_arena_coord_size_and_alignment() {
        assert_eq!(size_of::<ArenaCoord>(), 2 * size_of::<f32>());
        assert_eq!(align_of::<ArenaCoord>(), align_of::<f32>());
    }

    #[test]
    fn test_arena_wall_segment_size_and_alignment() {
        assert_eq!(size_of::<ArenaWallSegment>(), 8 + 8 + 4 + 4 + 4 + 4 + 8 + 8);
        assert_eq!(
            align_of::<ArenaWallSegment>(),
            align_of::<f32>().max(align_of::<u64>())
        );
    }

    #[test]
    fn test_arena_player_state_size_and_alignment() {
        assert_eq!(
            size_of::<ArenaPlayerState>(),
            4 + 4 + 8 + 8 + 4 + 4 + 4 + 4 + 8 + 24
        );
        assert_eq!(align_of::<ArenaPlayerState>(), align_of::<u64>());
    }

    #[test]
    fn test_arena_observation_size_and_alignment() {
        // Actual layout: abi_version(4) + gen(8) + tick(8) + bounds(16) + game_state(64) + walls(8) + wall_count(8) + players(8) + player_count(8) + reserved(32) = 168
        assert_eq!(size_of::<ArenaObservation>(), 136 + 4 * size_of::<usize>());
        assert_eq!(align_of::<ArenaObservation>(), align_of::<u64>());
    }

    #[test]
    fn test_arena_coord_conversion() {
        let rust_coord = arena_engine::coord::Coord::new(1.5, -2.5);
        let arena_coord: ArenaCoord = rust_coord.into();
        assert_eq!(arena_coord.x, 1.5);
        assert_eq!(arena_coord.y, -2.5);

        let back: arena_engine::coord::Coord = arena_coord.into();
        assert_eq!(back.x, 1.5);
        assert_eq!(back.y, -2.5);
    }

    #[test]
    fn test_arena_bounds_operations() {
        let bounds = ArenaBounds {
            min: ArenaCoord { x: -10.0, y: -5.0 },
            max: ArenaCoord { x: 10.0, y: 5.0 },
        };

        assert_eq!(bounds.width(), 20.0);
        assert_eq!(bounds.height(), 10.0);
        assert_eq!(bounds.area(), 200.0);

        assert!(bounds.contains(ArenaCoord { x: 0.0, y: 0.0 }));
        assert!(bounds.contains(ArenaCoord { x: -10.0, y: -5.0 }));
        assert!(bounds.contains(ArenaCoord { x: 10.0, y: 5.0 }));
        assert!(!bounds.contains(ArenaCoord { x: -11.0, y: 0.0 }));
        assert!(!bounds.contains(ArenaCoord { x: 0.0, y: 6.0 }));
    }

    #[test]
    fn test_wall_segment_properties() {
        let boundary = ArenaWallSegment {
            start: ArenaCoord { x: 0.0, y: 0.0 },
            end: ArenaCoord { x: 10.0, y: 0.0 },
            height: 0.0,
            obstacle: 1,
            owner_id: 0,
            team_id: 0,
            creation_tick: 0,
            segment_id: 1,
        };

        assert!(boundary.is_boundary());
        assert!(!boundary.is_trail());
        assert_eq!(boundary.length(), 10.0);

        let trail = ArenaWallSegment {
            start: ArenaCoord { x: 5.0, y: 5.0 },
            end: ArenaCoord { x: 5.0, y: 10.0 },
            height: 0.0,
            obstacle: 1,
            owner_id: 42,
            team_id: 1,
            creation_tick: 1000,
            segment_id: 2,
        };

        assert!(!trail.is_boundary());
        assert!(trail.is_trail());
        assert_eq!(trail.length(), 5.0);
    }

    #[test]
    fn test_player_state_flags() {
        let mut player = ArenaPlayerState {
            player_id: 1,
            team_id: 0,
            position: ArenaCoord { x: 0.0, y: 0.0 },
            direction: ArenaCoord { x: 1.0, y: 0.0 },
            speed: 20.0,
            face_index: 0,
            flags: 0,
            round_number: 1,
            last_turn_tick: 0,
            reserved: [0; 3],
        };

        assert!(!player.is_alive());
        assert!(!player.is_active());
        assert!(!player.is_human());
        assert!(!player.is_local());

        player.flags = 0x1 | 0x2 | 0x8;
        assert!(player.is_alive());
        assert!(player.is_active());
        assert!(!player.is_human());
        assert!(player.is_local());

        player.flags = 0x1 | 0x4;
        assert!(player.is_alive());
        assert!(!player.is_active());
        assert!(player.is_human());
        assert!(!player.is_local());
    }

    #[test]
    fn native_recorders_bind_one_session_and_reject_mismatched_outcome() {
        let _session_guard = crate::tests::SESSION_ID_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!(
            "retrocycles-native-bind-{}-{}",
            std::process::id(),
            crate::route_provenance::CaptureStart::now().session_id
        ));
        std::fs::create_dir(&root).unwrap();
        let mut route = crate::route_record::Recorder::start(root.join("route")).unwrap();
        let mut transition = TransitionRecorder::start(root.join("transition")).unwrap();
        let mut outcome = OutcomeRecorder::start(root.join("outcome")).unwrap();
        let mut link = TransitionLinkRecorder::start(root.join("link")).unwrap();
        assert_eq!(
            unsafe {
                arena_capture_bind_recorders(&mut route, &mut transition, &mut outcome, &mut link)
            },
            1
        );
        let session = link.session_id().to_owned();
        assert_eq!(transition.session_id(), session);
        assert_eq!(outcome.session_id(), session);
        let mut event = OutcomeEvent {
            session_id: [0; 16],
            capture_tick: 5,
            player_id: 2,
            ..OutcomeEvent::default()
        };
        assert_eq!(
            unsafe { arena_capture_outcome_push(&mut outcome, &mut link, &event) },
            0
        );
        assert_eq!(link.outcome_event_count(), 0);
        for (index, byte) in event.session_id.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&session[index * 2..index * 2 + 2], 16).unwrap();
        }
        assert_eq!(
            unsafe { arena_capture_outcome_push(&mut outcome, &mut link, &event) },
            1
        );
        assert_eq!(link.outcome_event_count(), 1);
        assert_eq!(
            unsafe {
                arena_capture_bind_recorders(&mut route, &mut transition, &mut outcome, &mut link)
            },
            0
        );
        let _ = outcome.finish();
        let _ = link.finish();
        let _ = transition.finish();
        drop(route);
        std::fs::remove_dir_all(root).unwrap();
    }
}
