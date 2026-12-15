//! Deterministic C01 preflight steering.
//!
//! Pure decision logic only: the simulator call site applies the returned turn
//! through the native `gCycleMovement::Turn` path, so no C++ state crosses this
//! boundary. Units are the native simulation units and seconds of simulation
//! time; a decision is made at most once per [`DECISION_PERIOD_S`].

/// Turn requested by the controller: `-1` left, `0` straight, `1` right.
pub const TURN_LEFT: i8 = -1;
pub const TURN_STRAIGHT: i8 = 0;
pub const TURN_RIGHT: i8 = 1;

/// Steering decisions are limited to 10 Hz of simulation time.
pub const DECISION_PERIOD_S: f64 = 0.1;
/// Angle error below this is treated as centred; above it a turn is requested.
pub const TURN_DEADBAND_RAD: f64 = 0.12;
/// An existing turn is held until the error falls below this release angle.
pub const TURN_RELEASE_RAD: f64 = 0.25;
/// Cycles at or below this speed cannot steer.
pub const MIN_STEER_SPEED: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Input was non-finite, zero-length or too slow to steer.
    Unavailable = 1,
    /// The decision cadence has not elapsed since the previous decision.
    Cadence = 2,
    /// The centre is effectively at the cycle; travel straight.
    Centred = 3,
    /// Heading is close enough to the centre.
    Deadband = 4,
    /// Heading error is inside the release band; keep the previous turn.
    HysteresisHold = 5,
    TurnLeft = 6,
    TurnRight = 7,
    ReverseLeft = 8,
    ReverseRight = 9,
}

impl Reason {
    pub fn code(self) -> u32 {
        self as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    pub position: [f64; 2],
    pub direction: [f64; 2],
    pub centre: [f64; 2],
    pub speed: f64,
    /// Turn applied by the previous decision, used for hysteresis.
    pub previous_turn: i8,
    pub simulation_time: f64,
    /// Simulation time of the previous decision; negative if none yet.
    pub last_decision_time: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    pub turn: i8,
    pub reason: Reason,
    pub next_decision_time: f64,
}

/// Decides the next turn toward `input.centre`.
///
/// The function is pure: equal inputs produce equal outputs, no state is kept
/// between calls and a failed decision never requests a turn.
pub fn decide(input: &Input) -> Decision {
    let next = input.simulation_time + DECISION_PERIOD_S;
    let unavailable = |reason: Reason| Decision {
        turn: TURN_STRAIGHT,
        reason,
        next_decision_time: next,
    };
    if !input.simulation_time.is_finite()
        || !input.speed.is_finite()
        || input.speed <= MIN_STEER_SPEED
        || input.previous_turn < TURN_LEFT
        || input.previous_turn > TURN_RIGHT
        || !input.position.iter().all(|v| v.is_finite())
        || !input.direction.iter().all(|v| v.is_finite())
        || !input.centre.iter().all(|v| v.is_finite())
    {
        return unavailable(Reason::Unavailable);
    }
    let heading = [input.direction[0], input.direction[1]];
    let heading_len = heading[0].hypot(heading[1]);
    if heading_len <= 0. {
        return unavailable(Reason::Unavailable);
    }
    let heading = [heading[0] / heading_len, heading[1] / heading_len];
    let target = [
        input.centre[0] - input.position[0],
        input.centre[1] - input.position[1],
    ];
    let distance = target[0].hypot(target[1]);
    if !distance.is_finite() {
        return unavailable(Reason::Unavailable);
    }
    let last = input.last_decision_time;
    if last >= 0.
        && input.simulation_time >= last
        && input.simulation_time - last < DECISION_PERIOD_S
    {
        return Decision {
            turn: TURN_STRAIGHT,
            reason: Reason::Cadence,
            next_decision_time: last + DECISION_PERIOD_S,
        };
    }
    if distance <= MIN_STEER_SPEED {
        return Decision {
            turn: TURN_STRAIGHT,
            reason: Reason::Centred,
            next_decision_time: next,
        };
    }
    let target = [target[0] / distance, target[1] / distance];
    let forward = heading[0] * target[0] + heading[1] * target[1];
    let lateral = heading[0] * target[1] - heading[1] * target[0];
    let error = lateral.atan2(forward);
    // Heading away from the centre: keep circling in one direction until the
    // centre is ahead again instead of alternating sides.
    if forward < 0. {
        let turn = if input.previous_turn != TURN_STRAIGHT {
            input.previous_turn
        } else if error >= 0. {
            TURN_LEFT
        } else {
            TURN_RIGHT
        };
        return Decision {
            turn,
            reason: if turn == TURN_LEFT {
                Reason::ReverseLeft
            } else {
                Reason::ReverseRight
            },
            next_decision_time: next,
        };
    }
    let magnitude = error.abs();
    if magnitude <= TURN_DEADBAND_RAD {
        return Decision {
            turn: TURN_STRAIGHT,
            reason: Reason::Deadband,
            next_decision_time: next,
        };
    }
    if magnitude <= TURN_RELEASE_RAD && input.previous_turn != TURN_STRAIGHT {
        return Decision {
            turn: input.previous_turn,
            reason: Reason::HysteresisHold,
            next_decision_time: next,
        };
    }
    let turn = if error > 0. { TURN_LEFT } else { TURN_RIGHT };
    Decision {
        turn,
        reason: if turn == TURN_LEFT {
            Reason::TurnLeft
        } else {
            Reason::TurnRight
        },
        next_decision_time: next,
    }
}

/// C ABI view of [`Input`]: 80 bytes, natural alignment 8, matching the C
/// `ArenaSteeringInput` in `integration/include/arena_engine_bridge.h`.
#[repr(C)]
pub struct ArenaSteeringInput {
    pub position: [f64; 2],
    pub direction: [f64; 2],
    pub centre: [f64; 2],
    pub speed: f64,
    pub previous_turn: i8,
    pub simulation_time: f64,
    pub last_decision_time: f64,
}

/// C ABI view of [`Decision`]: 16 bytes, natural alignment 8, matching the C
/// `ArenaSteeringDecision` in `integration/include/arena_engine_bridge.h`.
#[repr(C)]
pub struct ArenaSteeringDecision {
    pub turn: i8,
    /// [`Reason::code`] of the decision; see the header for the numbering.
    pub reason: u32,
    pub next_decision_time: f64,
}

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<ArenaSteeringInput>() == 80);
    assert!(offset_of!(ArenaSteeringInput, previous_turn) == 56);
    assert!(offset_of!(ArenaSteeringInput, simulation_time) == 64);
    assert!(offset_of!(ArenaSteeringInput, last_decision_time) == 72);
    assert!(size_of::<ArenaSteeringDecision>() == 16);
    assert!(offset_of!(ArenaSteeringDecision, turn) == 0);
    assert!(offset_of!(ArenaSteeringDecision, reason) == 4);
    assert!(offset_of!(ArenaSteeringDecision, next_decision_time) == 8);
};

impl From<&Input> for ArenaSteeringInput {
    fn from(input: &Input) -> Self {
        Self {
            position: input.position,
            direction: input.direction,
            centre: input.centre,
            speed: input.speed,
            previous_turn: input.previous_turn,
            simulation_time: input.simulation_time,
            last_decision_time: input.last_decision_time,
        }
    }
}

impl From<Decision> for ArenaSteeringDecision {
    fn from(decision: Decision) -> Self {
        Self {
            turn: decision.turn,
            reason: decision.reason.code(),
            next_decision_time: decision.next_decision_time,
        }
    }
}

/// Decides the next turn toward `input.centre` across the C ABI.
///
/// Returns `0` and writes `*decision` on success; returns `1` and writes
/// nothing when either pointer is null or misaligned. The decision is the same
/// pure function as [`decide`]: no state is kept and a failed decision never
/// requests a turn.
///
/// # Safety
///
/// `input` must point to a readable `ArenaSteeringInput` and `decision` to a
/// writable `ArenaSteeringDecision` for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_c01_steering_decide(
    input: *const ArenaSteeringInput,
    decision: *mut ArenaSteeringDecision,
) -> u32 {
    if input.is_null() || decision.is_null() || !input.is_aligned() || !decision.is_aligned() {
        return 1;
    }
    let raw = unsafe { &*input };
    let native = Input {
        position: raw.position,
        direction: raw.direction,
        centre: raw.centre,
        speed: raw.speed,
        previous_turn: raw.previous_turn,
        simulation_time: raw.simulation_time,
        last_decision_time: raw.last_decision_time,
    };
    unsafe { decision.write(ArenaSteeringDecision::from(decide(&native))) };
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(position: [f64; 2], direction: [f64; 2], centre: [f64; 2]) -> Input {
        Input {
            position,
            direction,
            centre,
            speed: 30.,
            previous_turn: TURN_STRAIGHT,
            simulation_time: 1.,
            last_decision_time: -1.,
        }
    }

    #[test]
    fn turns_left_when_the_centre_is_to_the_left() {
        let decision = decide(&input([0., 0.], [1., 0.], [0., 50.]));
        assert_eq!(decision.turn, TURN_LEFT);
        assert_eq!(decision.reason, Reason::TurnLeft);
    }

    #[test]
    fn turns_right_when_the_centre_is_to_the_right() {
        let decision = decide(&input([0., 0.], [1., 0.], [0., -50.]));
        assert_eq!(decision.turn, TURN_RIGHT);
        assert_eq!(decision.reason, Reason::TurnRight);
    }

    #[test]
    fn keeps_the_previous_turn_inside_the_release_band() {
        let mut i = input([0., 0.], [1., 0.], [0., 50.]);
        i.previous_turn = TURN_LEFT;
        i.centre = [50. * 0.18_f64.cos(), 50. * 0.18_f64.sin()];
        let decision = decide(&i);
        assert_eq!(decision.turn, TURN_LEFT);
        assert_eq!(decision.reason, Reason::HysteresisHold);
    }

    #[test]
    fn goes_straight_inside_the_deadband() {
        let mut i = input([0., 0.], [1., 0.], [0., 50.]);
        i.centre = [50. * 0.05_f64.cos(), 50. * 0.05_f64.sin()];
        let decision = decide(&i);
        assert_eq!(decision.turn, TURN_STRAIGHT);
        assert_eq!(decision.reason, Reason::Deadband);
    }

    #[test]
    fn reverses_consistently_when_heading_away() {
        let mut i = input([0., 0.], [1., 0.], [-50., 0.]);
        let first = decide(&i);
        assert_eq!(first.turn, TURN_LEFT);
        assert_eq!(first.reason, Reason::ReverseLeft);
        i.previous_turn = first.turn;
        let second = decide(&i);
        assert_eq!(second.turn, TURN_LEFT);
    }

    #[test]
    fn decisions_are_limited_to_ten_hertz() {
        let mut i = input([0., 0.], [1., 0.], [0., 50.]);
        i.last_decision_time = 1.;
        i.simulation_time = 1.05;
        let skipped = decide(&i);
        assert_eq!(skipped.turn, TURN_STRAIGHT);
        assert_eq!(skipped.reason, Reason::Cadence);
        i.simulation_time = 1.1;
        let decided = decide(&i);
        assert_eq!(decided.turn, TURN_LEFT);
        assert!((decided.next_decision_time - 1.2).abs() < 1e-12);
    }

    #[test]
    fn unavailable_inputs_never_turn() {
        for speed in [0., -1., f64::NAN] {
            let mut i = input([0., 0.], [1., 0.], [0., 50.]);
            i.speed = speed;
            let decision = decide(&i);
            assert_eq!(decision.turn, TURN_STRAIGHT);
            assert_eq!(decision.reason, Reason::Unavailable);
        }
        let mut i = input([0., 0.], [0., 0.], [0., 50.]);
        i.direction = [0., 0.];
        assert_eq!(decide(&i).turn, TURN_STRAIGHT);
        i = input([f64::NAN, 0.], [1., 0.], [0., 50.]);
        assert_eq!(decide(&i).turn, TURN_STRAIGHT);
    }

    #[test]
    fn centred_or_stationary_at_the_centre_goes_straight() {
        let decision = decide(&input([5., 5.], [1., 0.], [5., 5.]));
        assert_eq!(decision.turn, TURN_STRAIGHT);
        assert_eq!(decision.reason, Reason::Centred);
    }

    #[test]
    fn decisions_are_deterministic() {
        let i = input([3., -7.], [0.6, 0.8], [12., 4.]);
        assert_eq!(decide(&i), decide(&i));
        assert_eq!(format!("{:?}", decide(&i).reason), "Deadband");
    }

    #[test]
    fn reason_codes_are_stable_for_the_c_abi() {
        for (reason, code) in [
            (Reason::Unavailable, 1),
            (Reason::Cadence, 2),
            (Reason::Centred, 3),
            (Reason::Deadband, 4),
            (Reason::HysteresisHold, 5),
            (Reason::TurnLeft, 6),
            (Reason::TurnRight, 7),
            (Reason::ReverseLeft, 8),
            (Reason::ReverseRight, 9),
        ] {
            assert_eq!(reason.code(), code);
        }
    }

    #[test]
    fn ffi_decides_like_the_pure_function() {
        let cases = [
            (
                [0., 0.],
                [1., 0.],
                [0., 50.],
                TURN_LEFT,
                Reason::TurnLeft as u32,
            ),
            (
                [0., 0.],
                [1., 0.],
                [0., -50.],
                TURN_RIGHT,
                Reason::TurnRight as u32,
            ),
            (
                [0., 0.],
                [1., 0.],
                [0., 0.],
                TURN_STRAIGHT,
                Reason::Centred as u32,
            ),
            (
                [0., 0.],
                [0., 0.],
                [0., 50.],
                TURN_STRAIGHT,
                Reason::Unavailable as u32,
            ),
        ];
        for (position, direction, centre, turn, reason) in cases {
            let native = Input {
                position,
                direction,
                centre,
                speed: 30.,
                previous_turn: TURN_STRAIGHT,
                simulation_time: 1.,
                last_decision_time: -1.,
            };
            let raw = ArenaSteeringInput::from(&native);
            let mut out = ArenaSteeringDecision {
                turn: 127,
                reason: 0,
                next_decision_time: 0.,
            };
            let status = unsafe { arena_c01_steering_decide(&raw, &mut out) };
            assert_eq!(status, 0);
            assert_eq!(out.turn, turn);
            assert_eq!(out.reason, reason);
            let expected = ArenaSteeringDecision::from(decide(&native));
            assert_eq!(out.reason, expected.reason);
            assert!((out.next_decision_time - expected.next_decision_time).abs() < 1e-12);
        }
    }

    #[test]
    fn ffi_rejects_null_pointers_without_writing() {
        let raw = ArenaSteeringInput::from(&input([0., 0.], [1., 0.], [0., 50.]));
        let mut out = ArenaSteeringDecision {
            turn: 127,
            reason: 0,
            next_decision_time: 0.,
        };
        unsafe {
            assert_eq!(arena_c01_steering_decide(std::ptr::null(), &mut out), 1);
            assert_eq!(arena_c01_steering_decide(&raw, std::ptr::null_mut()), 1);
        }
        assert_eq!(out.turn, 127);
        assert_eq!(out.reason, 0);
    }
}
