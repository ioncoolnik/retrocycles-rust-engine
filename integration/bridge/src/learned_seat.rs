//! The learned policy on the game's steering decision path.
//!
//! A [`Seat`] is the object a host holds for one cycle it steers: it owns the
//! parsed RCW1 weights, the mode switch, the planner's cadence state and the
//! counters that say how every decision was made. The deterministic planner is
//! the permanent fallback — every failure path below ends in a planner
//! decision, never in a turn taken from a partial learned evaluation.
//!
//! The C surface mirrors `c01_steering`: plain structures, no ownership
//! transfer, one `open`/`close` pair around a run of decisions.

use std::fmt;

use crate::ArenaWallSegment;
use crate::c01_steering::{
    Decision as PlannerDecision, Input as PlannerInput, decide as planner_decide,
};
use crate::learned_observation::{OPPONENT_SLOTS, encode};
use crate::learned_policy::{LearnedPolicy, PolicyError};
use crate::observation::ArenaCoord;
use crate::observation::{ArenaObservation, ArenaPlayerState};

/// Action indices of the exported checkpoint (straight, left, right).
pub const ACTION_STRAIGHT: usize = 0;
pub const ACTION_LEFT: usize = 1;
pub const ACTION_RIGHT: usize = 2;
/// Turns for the exported checkpoint's action indices, matching
/// `arena_env.ACTION_TO_TURN`: straight, left (`TURN_LEFT` = -1), right (+1).
const ACTION_TURNS: [i8; 3] = [0, -1, 1];

const FLAG_LOCAL: u32 = 0x8;

/// How a seat picks its turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Deterministic planner only; the learned policy is never consulted.
    Planner,
    /// Learned policy with planner fallback. Opening without valid weights fails.
    Learned,
    /// Learned policy when valid weights were supplied, planner otherwise.
    Auto,
}

impl Mode {
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Planner),
            1 => Some(Self::Learned),
            2 => Some(Self::Auto),
            _ => None,
        }
    }

    pub fn code(self) -> u32 {
        match self {
            Self::Planner => 0,
            Self::Learned => 1,
            Self::Auto => 2,
        }
    }
}

/// Which code produced a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Planner,
    Learned,
}

impl Source {
    pub fn code(self) -> u32 {
        match self {
            Self::Planner => 1,
            Self::Learned => 2,
        }
    }
}

/// Why a decision was handed from the learned policy to the planner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// No usable weights were supplied to a seat that was asked for them.
    LoadFailed,
    /// The observation carried an ABI version the encoder does not know.
    AbiVersion,
    /// No player carried the local flag, so there is no seat frame.
    NoLocalPlayer,
    /// The seat's direction was zero-length, so its frame is undefined.
    DegenerateHeading,
    /// A wall, player or game field was not finite.
    NonFiniteObservation,
    /// The encoded vector had the wrong width for these weights.
    WrongObservationDim,
    /// The forward pass produced a non-finite logit.
    NonFiniteOutput,
    /// The planner itself found the observation unusable.
    PlannerUnavailable,
}

impl Fallback {
    pub fn code(self) -> u32 {
        match self {
            Self::LoadFailed => 1,
            Self::AbiVersion => 2,
            Self::NoLocalPlayer => 3,
            Self::DegenerateHeading => 4,
            Self::NonFiniteObservation => 5,
            Self::WrongObservationDim => 6,
            Self::NonFiniteOutput => 7,
            Self::PlannerUnavailable => 8,
        }
    }
}

impl fmt::Display for Fallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::LoadFailed => "model unavailable",
            Self::AbiVersion => "observation ABI mismatch",
            Self::NoLocalPlayer => "no local player",
            Self::DegenerateHeading => "degenerate heading",
            Self::NonFiniteObservation => "non-finite observation",
            Self::WrongObservationDim => "wrong observation width",
            Self::NonFiniteOutput => "non-finite forward pass",
            Self::PlannerUnavailable => "planner unavailable",
        };
        f.write_str(text)
    }
}

impl From<PolicyError> for Fallback {
    fn from(error: PolicyError) -> Self {
        match error {
            PolicyError::NonFiniteObservation => Self::NonFiniteObservation,
            PolicyError::NonFiniteOutput => Self::NonFiniteOutput,
            PolicyError::WrongObservationDim { .. } => Self::WrongObservationDim,
            _ => Self::LoadFailed,
        }
    }
}

/// Counters a host can read to know how the seat actually decided.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub decisions: u64,
    pub learned: u64,
    pub planner: u64,
    pub encode_failures: u64,
    pub inference_failures: u64,
    pub load_failures: u64,
    pub last_fallback: Option<Fallback>,
}

/// One decision, with the reason it was made and by whom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    pub turn: i8,
    pub source: Source,
    pub action: Option<usize>,
    pub fallback: Option<Fallback>,
    pub next_decision_time: f64,
}

/// A steered cycle: weights, mode, cadence and counters.
pub struct Seat {
    mode: Mode,
    policy: Option<LearnedPolicy>,
    previous_turn: i8,
    last_decision_time: f64,
    stats: Stats,
}

impl Seat {
    /// Builds a seat. `blob` is the serialized RCW1 model, or `None` when the
    /// host has no model file. [`Mode::Learned`] requires usable weights;
    /// [`Mode::Auto`] starts on the planner when they are missing or invalid.
    pub fn open(blob: Option<&[u8]>, mode: Mode) -> Result<Self, Fallback> {
        let mut stats = Stats::default();
        let policy = match blob {
            Some(bytes) => match LearnedPolicy::parse(bytes) {
                Ok(policy) => Some(policy),
                Err(_) => {
                    stats.load_failures = 1;
                    stats.last_fallback = Some(Fallback::LoadFailed);
                    None
                }
            },
            None => {
                stats.load_failures = 1;
                stats.last_fallback = Some(Fallback::LoadFailed);
                None
            }
        };
        if mode == Mode::Learned && policy.is_none() {
            return Err(Fallback::LoadFailed);
        }
        Ok(Self {
            mode,
            policy,
            previous_turn: 0,
            last_decision_time: -1.0,
            stats,
        })
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Switches mode while a game is running. Enabling [`Mode::Learned`]
    /// without weights is refused and leaves the mode untouched, so a host can
    /// flip the switch without risking an unsteered cycle.
    pub fn set_mode(&mut self, mode: Mode) -> Result<(), Fallback> {
        if mode == Mode::Learned && self.policy.is_none() {
            return Err(Fallback::LoadFailed);
        }
        self.mode = mode;
        Ok(())
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// True when this seat currently steers with the learned policy.
    pub fn uses_learned(&self) -> bool {
        self.mode != Mode::Planner && self.policy.is_some()
    }

    fn local(players: &[ArenaPlayerState]) -> Option<&ArenaPlayerState> {
        players.iter().find(|player| player.flags & FLAG_LOCAL != 0)
    }

    /// Decides one turn from an ABI-v2 observation.
    ///
    /// `walls` and `players` are the arrays the observation points at; they are
    /// passed explicitly so this function stays safe.
    pub fn decide(
        &mut self,
        observation: &ArenaObservation,
        walls: &[ArenaWallSegment],
        players: &[ArenaPlayerState],
        simulation_time: f64,
    ) -> Decision {
        self.stats.decisions += 1;
        if self.uses_learned() {
            let policy = self.policy.as_ref().expect("uses_learned checked");
            match encode(observation, walls, players, OPPONENT_SLOTS) {
                Ok(vector) => match policy.decide(&vector) {
                    Ok(action) => {
                        let turn = ACTION_TURNS.get(action).copied().unwrap_or(0);
                        self.previous_turn = turn;
                        self.stats.learned += 1;
                        return Decision {
                            turn,
                            source: Source::Learned,
                            action: Some(action),
                            fallback: None,
                            next_decision_time: simulation_time,
                        };
                    }
                    Err(error) => {
                        self.stats.inference_failures += 1;
                        return self.fallback(observation, players, simulation_time, error.into());
                    }
                },
                Err(error) => {
                    self.stats.encode_failures += 1;
                    return self.fallback(
                        observation,
                        players,
                        simulation_time,
                        match error {
                            crate::learned_observation::EncodeError::AbiVersion { .. } => {
                                Fallback::AbiVersion
                            }
                            crate::learned_observation::EncodeError::NoLocalPlayer => {
                                Fallback::NoLocalPlayer
                            }
                            crate::learned_observation::EncodeError::DegenerateHeading => {
                                Fallback::DegenerateHeading
                            }
                            crate::learned_observation::EncodeError::NonFinite { .. } => {
                                Fallback::NonFiniteObservation
                            }
                        },
                    );
                }
            }
        }
        if self.mode == Mode::Planner {
            return self.planned(observation, players, simulation_time);
        }
        self.fallback(observation, players, simulation_time, Fallback::LoadFailed)
    }

    fn fallback(
        &mut self,
        observation: &ArenaObservation,
        players: &[ArenaPlayerState],
        simulation_time: f64,
        reason: Fallback,
    ) -> Decision {
        self.stats.planner += 1;
        self.stats.last_fallback = Some(reason);
        self.planner_decision(observation, players, simulation_time, Some(reason))
    }

    /// Planner mode chosen by configuration: it is the policy, not a fallback,
    /// so it counts in `planner` but leaves `last_fallback` alone.
    fn planned(
        &mut self,
        observation: &ArenaObservation,
        players: &[ArenaPlayerState],
        simulation_time: f64,
    ) -> Decision {
        self.stats.planner += 1;
        self.planner_decision(observation, players, simulation_time, None)
    }

    fn planner_decision(
        &mut self,
        observation: &ArenaObservation,
        players: &[ArenaPlayerState],
        simulation_time: f64,
        reason: Option<Fallback>,
    ) -> Decision {
        let Some(local) = Self::local(players) else {
            self.previous_turn = 0;
            return Decision {
                turn: 0,
                source: Source::Planner,
                action: None,
                fallback: Some(Fallback::NoLocalPlayer),
                next_decision_time: simulation_time,
            };
        };
        let bounds = observation.bounds;
        let input = PlannerInput {
            position: [f64::from(local.position.x), f64::from(local.position.y)],
            direction: [f64::from(local.direction.x), f64::from(local.direction.y)],
            centre: [
                0.5 * (f64::from(bounds.min.x) + f64::from(bounds.max.x)),
                0.5 * (f64::from(bounds.min.y) + f64::from(bounds.max.y)),
            ],
            speed: f64::from(local.speed),
            previous_turn: self.previous_turn,
            simulation_time,
            last_decision_time: self.last_decision_time,
        };
        let decision: PlannerDecision = planner_decide(&input);
        self.previous_turn = decision.turn;
        self.last_decision_time = decision.next_decision_time;
        Decision {
            turn: decision.turn,
            source: Source::Planner,
            action: None,
            fallback: reason,
            next_decision_time: decision.next_decision_time,
        }
    }
}

/// Configuration for [`arena_learned_seat_open`]; `version` must be 1.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArenaLearnedSeatConfig {
    pub version: u32,
    pub size: u32,
    pub mode: u32,
    pub reserved: u32,
}

/// One decision across the C ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArenaLearnedDecision {
    pub turn: i8,
    pub source: u8,
    pub action: u8,
    pub has_action: u8,
    pub reason: u32,
    pub next_decision_time: f64,
}

/// Counters across the C ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArenaLearnedSeatStats {
    pub decisions: u64,
    pub learned: u64,
    pub planner: u64,
    pub encode_failures: u64,
    pub inference_failures: u64,
    pub load_failures: u64,
    pub last_fallback: u32,
    pub mode: u32,
}

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<ArenaLearnedSeatConfig>() == 16);
    assert!(size_of::<ArenaLearnedDecision>() == 16);
    assert!(offset_of!(ArenaLearnedDecision, reason) == 4);
    assert!(offset_of!(ArenaLearnedDecision, next_decision_time) == 8);
    assert!(size_of::<ArenaLearnedSeatStats>() == 56);
};

/// ABI status values.
pub const ARENA_LEARNED_OK: u32 = 0;
/// A pointer was null or misaligned.
pub const ARENA_LEARNED_BAD_ARGUMENT: u32 = 1;
/// The seat configuration was rejected (version, size or mode).
pub const ARENA_LEARNED_BAD_CONFIG: u32 = 2;
/// The model could not be loaded for the requested mode.
pub const ARENA_LEARNED_NO_MODEL: u32 = 3;

/// Opens a steering seat bound to `blob` under `config.mode`.
///
/// Returns [`ARENA_LEARNED_OK`] with a non-null `*out` seat, or a status with
/// `*out` untouched.
///
/// # Safety
///
/// `config` and `out` must be readable/writable; `blob` must be readable for
/// `len` bytes and outlive the call. The returned seat must be released with
/// [`arena_learned_seat_close`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_learned_seat_open(
    blob: *const u8,
    len: usize,
    config: *const ArenaLearnedSeatConfig,
    out: *mut *mut Seat,
) -> u32 {
    if config.is_null() || out.is_null() {
        return ARENA_LEARNED_BAD_ARGUMENT;
    }
    let config = unsafe { &*config };
    if config.version != 1 || config.size as usize != std::mem::size_of::<ArenaLearnedSeatConfig>()
    {
        return ARENA_LEARNED_BAD_CONFIG;
    }
    let Some(mode) = Mode::from_code(config.mode) else {
        return ARENA_LEARNED_BAD_CONFIG;
    };
    let bytes = if blob.is_null() || len == 0 {
        None
    } else {
        Some(unsafe { std::slice::from_raw_parts(blob, len) })
    };
    match Seat::open(bytes, mode) {
        Ok(seat) => {
            unsafe { out.write(Box::into_raw(Box::new(seat))) };
            ARENA_LEARNED_OK
        }
        Err(_) => ARENA_LEARNED_NO_MODEL,
    }
}

/// Decides one turn for `seat`, falling back to the planner on any failure.
///
/// # Safety
///
/// `seat` must come from [`arena_learned_seat_open`] and not be closed;
/// `observation` must be a valid ABI-v2 observation whose `walls`/`players`
/// arrays outlive the call; `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_learned_seat_decide(
    seat: *mut Seat,
    observation: *const ArenaObservation,
    simulation_time: f64,
    out: *mut ArenaLearnedDecision,
) -> u32 {
    if seat.is_null() || observation.is_null() || out.is_null() {
        return ARENA_LEARNED_BAD_ARGUMENT;
    }
    let seat = unsafe { &mut *seat };
    let observation = unsafe { &*observation };
    if !observation.is_compatible() {
        // An ABI mismatch is a caller bug, not a decision: report it so the
        // host can stop, instead of silently steering with the planner forever.
        return ARENA_LEARNED_BAD_ARGUMENT;
    }
    let (walls, players) = unsafe { (observation.walls(), observation.players()) };
    let decision = seat.decide(observation, walls, players, simulation_time);
    let mut action = 0u8;
    let mut has_action = 0u8;
    if let Some(index) = decision.action {
        action = index as u8;
        has_action = 1;
    }
    unsafe {
        out.write(ArenaLearnedDecision {
            turn: decision.turn,
            source: decision.source.code() as u8,
            action,
            has_action,
            reason: decision.fallback.map(Fallback::code).unwrap_or(0),
            next_decision_time: decision.next_decision_time,
        })
    };
    ARENA_LEARNED_OK
}

/// Copies the seat's counters into `out`.
///
/// # Safety
///
/// `seat` must be open and `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_learned_seat_stats(
    seat: *const Seat,
    out: *mut ArenaLearnedSeatStats,
) -> u32 {
    if seat.is_null() || out.is_null() {
        return ARENA_LEARNED_BAD_ARGUMENT;
    }
    let seat = unsafe { &*seat };
    let stats = seat.stats();
    unsafe {
        out.write(ArenaLearnedSeatStats {
            decisions: stats.decisions,
            learned: stats.learned,
            planner: stats.planner,
            encode_failures: stats.encode_failures,
            inference_failures: stats.inference_failures,
            load_failures: stats.load_failures,
            last_fallback: stats.last_fallback.map(Fallback::code).unwrap_or(0),
            mode: seat.mode().code(),
        })
    };
    ARENA_LEARNED_OK
}

/// Switches a live seat between planner, learned and auto mode.
///
/// # Safety
///
/// `seat` must be open.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_learned_seat_set_mode(seat: *mut Seat, mode: u32) -> u32 {
    if seat.is_null() {
        return ARENA_LEARNED_BAD_ARGUMENT;
    }
    let Some(mode) = Mode::from_code(mode) else {
        return ARENA_LEARNED_BAD_CONFIG;
    };
    match unsafe { &mut *seat }.set_mode(mode) {
        Ok(()) => ARENA_LEARNED_OK,
        Err(_) => ARENA_LEARNED_NO_MODEL,
    }
}

/// Releases a seat and its weights.
///
/// # Safety
///
/// `seat` must come from [`arena_learned_seat_open`] and not be used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_learned_seat_close(seat: *mut Seat) {
    if !seat.is_null() {
        drop(unsafe { Box::from_raw(seat) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learned_observation::FULL_DIM;
    use crate::observation::{ArenaBounds, ArenaGameState};

    const BLOB: &[u8] = include_bytes!("learned_policy_fixtures/policy-seed101-rcw1.bin");

    fn frame() -> (
        ArenaObservation,
        Vec<ArenaWallSegment>,
        Vec<ArenaPlayerState>,
    ) {
        // Real frame: the same fixture the encoder parity test replays.
        let mut observation = ArenaObservation {
            abi_version: 2,
            generation: 0,
            capture_tick: 0,
            bounds: ArenaBounds {
                min: ArenaCoord {
                    x: -100.0,
                    y: -100.0,
                },
                max: ArenaCoord { x: 100.0, y: 100.0 },
            },
            game_state: ArenaGameState {
                round_number: 1,
                round_tick: 1200,
                game_mode: 0,
                alive_players: 2,
                total_players: 2,
                arena_area: 200.0 * 200.0,
                reserved: [0; 4],
            },
            walls: std::ptr::null(),
            wall_count: 0,
            players: std::ptr::null(),
            player_count: 0,
            reserved: [0; 4],
        };
        let players = vec![
            ArenaPlayerState {
                player_id: 0,
                team_id: 0,
                position: ArenaCoord { x: 0.0, y: 0.0 },
                direction: ArenaCoord { x: 1.0, y: 0.0 },
                speed: 30.0,
                face_index: 0,
                flags: 0x8 | 0x1 | 0x2,
                round_number: 1,
                last_turn_tick: 0,
                reserved: [0; 3],
            },
            ArenaPlayerState {
                player_id: 1,
                team_id: 0,
                position: ArenaCoord { x: 40.0, y: 20.0 },
                direction: ArenaCoord { x: 0.0, y: 1.0 },
                speed: 30.0,
                face_index: 0,
                flags: 0x1 | 0x2,
                round_number: 1,
                last_turn_tick: 0,
                reserved: [0; 3],
            },
        ];
        let walls = vec![ArenaWallSegment {
            start: ArenaCoord {
                x: -100.0,
                y: -100.0,
            },
            end: ArenaCoord {
                x: 100.0,
                y: -100.0,
            },
            height: 0.0,
            obstacle: 1,
            owner_id: 0,
            team_id: 0,
            creation_tick: 0,
            segment_id: 0,
        }];
        observation.wall_count = walls.len();
        observation.player_count = players.len();
        (observation, walls, players)
    }

    #[test]
    fn learned_mode_steers_with_the_model_on_a_real_frame() {
        let mut seat = Seat::open(Some(BLOB), Mode::Learned).expect("model loads");
        let (observation, walls, players) = frame();
        let decision = seat.decide(&observation, &walls, &players, 0.5);
        assert_eq!(decision.source, Source::Learned);
        assert_eq!(decision.fallback, None);
        let action = decision.action.expect("learned decision carries an action");
        assert!(action < 3);
        assert_eq!(decision.turn, ACTION_TURNS[action]);
        let stats = seat.stats();
        assert_eq!((stats.decisions, stats.learned, stats.planner), (1, 1, 0));
    }

    #[test]
    fn planner_mode_never_consults_the_model() {
        let mut with_model = Seat::open(Some(BLOB), Mode::Planner).expect("opens");
        let mut without = Seat::open(None, Mode::Planner).expect("opens without a model");
        let (observation, walls, players) = frame();
        let first = with_model.decide(&observation, &walls, &players, 0.5);
        let second = without.decide(&observation, &walls, &players, 0.5);
        assert_eq!(first.source, Source::Planner);
        assert_eq!(first, second, "planner mode must not depend on the blob");
        assert_eq!(with_model.stats().learned, 0);
    }

    #[test]
    fn missing_or_malformed_models_are_refused_or_downgraded() {
        assert_eq!(
            Seat::open(None, Mode::Learned).err(),
            Some(Fallback::LoadFailed)
        );
        let mut corrupt = BLOB.to_vec();
        corrupt[0] ^= 0xff;
        assert_eq!(
            Seat::open(Some(&corrupt), Mode::Learned).err(),
            Some(Fallback::LoadFailed)
        );
        let truncated = &BLOB[..BLOB.len() - 4];
        assert_eq!(
            Seat::open(Some(truncated), Mode::Learned).err(),
            Some(Fallback::LoadFailed)
        );

        // Auto mode has to survive a host whose model file is not there yet.
        let mut seat = Seat::open(Some(truncated), Mode::Auto).expect("auto tolerates a bad model");
        assert!(!seat.uses_learned());
        let (observation, walls, players) = frame();
        let decision = seat.decide(&observation, &walls, &players, 0.5);
        assert_eq!(decision.source, Source::Planner);
        assert_eq!(decision.fallback, Some(Fallback::LoadFailed));
        assert_eq!(seat.stats().load_failures, 1);
    }

    #[test]
    fn non_finite_observations_fall_back_without_requesting_a_turn_from_the_model() {
        let mut seat = Seat::open(Some(BLOB), Mode::Learned).expect("model loads");
        let (observation, mut walls, players) = frame();
        walls[0].start.x = f32::NAN;
        let decision = seat.decide(&observation, &walls, &players, 0.5);
        assert_eq!(decision.source, Source::Planner);
        assert_eq!(decision.fallback, Some(Fallback::NonFiniteObservation));
        assert_eq!(decision.action, None);
        assert_eq!(seat.stats().encode_failures, 1);
        assert_eq!(seat.stats().learned, 0);

        // ... and the seat keeps working on the next good frame.
        let decision = seat.decide(&observation, &frame().1, &players, 1.0);
        assert_eq!(decision.source, Source::Learned);
    }

    #[test]
    fn a_diverging_forward_pass_falls_back_instead_of_reading_as_action_zero() {
        // Legal but enormous output-layer weights: parse accepts them, the
        // forward pass overflows to infinity, and action 0 must not be taken.
        let mut blob = BLOB.to_vec();
        let obs = FULL_DIM;
        let hidden = 64;
        let actions = 3;
        let w3_offset = 20 + 4 * (obs * hidden + hidden + hidden * hidden + hidden);
        for index in 0..hidden * actions {
            let at = w3_offset + index * 4;
            blob[at..at + 4].copy_from_slice(&f32::MAX.to_le_bytes());
        }
        let mut seat = Seat::open(Some(&blob), Mode::Learned).expect("huge weights still parse");
        let (observation, walls, players) = frame();
        let decision = seat.decide(&observation, &walls, &players, 0.5);
        assert_eq!(decision.source, Source::Planner);
        assert_eq!(decision.fallback, Some(Fallback::NonFiniteOutput));
        assert_eq!(seat.stats().inference_failures, 1);
    }

    #[test]
    fn the_mode_switch_turns_the_model_on_and_off_mid_game() {
        let mut seat = Seat::open(Some(BLOB), Mode::Planner).expect("opens");
        let (observation, walls, players) = frame();
        assert_eq!(
            seat.decide(&observation, &walls, &players, 0.5).source,
            Source::Planner
        );
        seat.set_mode(Mode::Learned).expect("weights are loaded");
        assert_eq!(
            seat.decide(&observation, &walls, &players, 1.0).source,
            Source::Learned
        );
        seat.set_mode(Mode::Planner).expect("always allowed");
        assert_eq!(
            seat.decide(&observation, &walls, &players, 1.5).source,
            Source::Planner
        );

        // A seat opened on the planner has no weights: enabling learned is refused
        // and the seat keeps steering.
        let mut hostless = Seat::open(None, Mode::Auto).expect("opens");
        assert_eq!(hostless.set_mode(Mode::Learned), Err(Fallback::LoadFailed));
        assert_eq!(hostless.mode(), Mode::Auto);
        assert_eq!(
            hostless.decide(&observation, &walls, &players, 0.5).source,
            Source::Planner
        );
    }

    #[test]
    fn planner_mode_is_the_policy_not_a_fallback() {
        // Deliberate planner mode must not report a failed downgrade: an operator
        // reading the stats should see "planner by configuration, nothing failed".
        let mut seat = Seat::open(Some(BLOB), Mode::Planner).expect("opens");
        let (observation, walls, players) = frame();
        for step in 0..3 {
            let decision = seat.decide(&observation, &walls, &players, 0.5 + f64::from(step));
            assert_eq!(decision.source, Source::Planner);
            assert_eq!(decision.fallback, None);
        }
        let stats = seat.stats();
        assert_eq!(stats.planner, 3);
        assert_eq!(stats.learned, 0);
        assert_eq!(stats.last_fallback, None);
        assert_eq!(stats.load_failures, 0);

        // Auto mode with no usable weights is a real fallback and still says so.
        let mut hostless = Seat::open(None, Mode::Auto).expect("opens");
        let decision = hostless.decide(&observation, &walls, &players, 0.5);
        assert_eq!(decision.source, Source::Planner);
        assert_eq!(decision.fallback, Some(Fallback::LoadFailed));
        assert_eq!(hostless.stats().last_fallback, Some(Fallback::LoadFailed));
    }

    #[test]
    fn the_c_surface_reports_failures_and_keeps_the_planner_in_charge() {
        let config = ArenaLearnedSeatConfig {
            version: 1,
            size: std::mem::size_of::<ArenaLearnedSeatConfig>() as u32,
            mode: Mode::Learned.code(),
            reserved: 0,
        };
        let mut seat: *mut Seat = std::ptr::null_mut();
        let status =
            unsafe { arena_learned_seat_open(BLOB.as_ptr(), BLOB.len(), &config, &mut seat) };
        assert_eq!(status, ARENA_LEARNED_OK);
        assert!(!seat.is_null());

        let (mut observation, walls, mut players) = frame();
        observation.walls = walls.as_ptr();
        observation.players = players.as_ptr();
        let mut decision = ArenaLearnedDecision {
            turn: 0,
            source: 0,
            action: 0,
            has_action: 0,
            reason: 0,
            next_decision_time: 0.0,
        };
        let status = unsafe { arena_learned_seat_decide(seat, &observation, 0.25, &mut decision) };
        assert_eq!(status, ARENA_LEARNED_OK);
        assert_eq!(decision.source, Source::Learned.code() as u8);
        assert_eq!(decision.has_action, 1);

        // Dead local player: the encoder cannot build a frame, planner decides.
        players[0].flags = 0;
        let status = unsafe { arena_learned_seat_decide(seat, &observation, 0.5, &mut decision) };
        assert_eq!(status, ARENA_LEARNED_OK);
        assert_eq!(decision.source, Source::Planner.code() as u8);
        assert_eq!(decision.reason, Fallback::NoLocalPlayer.code());

        let mut stats = ArenaLearnedSeatStats {
            decisions: 0,
            learned: 0,
            planner: 0,
            encode_failures: 0,
            inference_failures: 0,
            load_failures: 0,
            last_fallback: 0,
            mode: 0,
        };
        assert_eq!(
            unsafe { arena_learned_seat_stats(seat, &mut stats) },
            ARENA_LEARNED_OK
        );
        assert_eq!(stats.decisions, 2);
        assert_eq!(stats.learned, 1);
        assert_eq!(stats.planner, 1);
        assert_eq!(stats.mode, Mode::Learned.code());

        // An ABI mismatch is refused rather than steered.
        observation.abi_version = 1;
        assert_eq!(
            unsafe { arena_learned_seat_decide(seat, &observation, 1.0, &mut decision) },
            ARENA_LEARNED_BAD_ARGUMENT
        );

        assert_eq!(
            unsafe { arena_learned_seat_set_mode(seat, 7) },
            ARENA_LEARNED_BAD_CONFIG
        );
        unsafe { arena_learned_seat_close(seat) };

        // Refusals on the open path.
        let mut fresh: *mut Seat = std::ptr::null_mut();
        let mut bad = config;
        bad.version = 2;
        assert_eq!(
            unsafe { arena_learned_seat_open(BLOB.as_ptr(), BLOB.len(), &bad, &mut fresh) },
            ARENA_LEARNED_BAD_CONFIG
        );
        assert!(fresh.is_null());
        assert_eq!(
            unsafe { arena_learned_seat_open(std::ptr::null(), 0, &config, &mut fresh) },
            ARENA_LEARNED_NO_MODEL
        );
        assert!(fresh.is_null());
    }

    #[test]
    fn decision_cost_is_small_enough_for_a_live_cycle() {
        // Reported by `cargo test -- --nocapture`; the bound guards a
        // pathological regression only, the measurement is the point. The wall
        // block is a deterministic lattice sized to a real mid-episode frame
        // (the native capture set peaks at ~136 segments); the players are the
        // real frame above.
        let mut seat = Seat::open(Some(BLOB), Mode::Learned).expect("model loads");
        let (observation, _frame_walls, players) = frame();
        let mut walls = Vec::new();
        for column in 0..12u32 {
            for row in 0..11u32 {
                let x = -100.0 + 16.0 * column as f32;
                let y = -100.0 + 18.0 * row as f32;
                walls.push(ArenaWallSegment {
                    start: ArenaCoord { x, y },
                    end: ArenaCoord { x: x + 15.0, y },
                    height: 0.0,
                    obstacle: 1,
                    owner_id: if (column + row) % 3 == 0 { 7 } else { 0 },
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: 0,
                });
            }
        }
        assert_eq!(walls.len(), 132);
        for _ in 0..64 {
            seat.decide(&observation, &walls, &players, 0.5);
        }
        let rounds = 5_000;
        let start = std::time::Instant::now();
        for step in 0..rounds {
            seat.decide(&observation, &walls, &players, step as f64 * 0.01);
        }
        let per_decision = start.elapsed().as_secs_f64() / rounds as f64;
        println!(
            "learned decision: {:.2} us/decode ({} build, {} walls, {} players)",
            per_decision * 1e6,
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            walls.len(),
            players.len()
        );
        assert!(per_decision < 2e-3, "decision cost {per_decision} s");
    }
}
