use super::ArenaCoord;
use std::{mem::size_of, panic::catch_unwind};

#[cfg(feature = "recording-cpu-profile")]
pub use shadow::{WorkerProfileSnapshot, replay_worker_profile};

const VERSION: u32 = 1;
const MAX_NEARBY: usize = 8;
const OK: u32 = 0;
const DECLINE: u32 = 1;
const ERROR: u32 = 2;
const LEFT: u32 = 1;
const RIGHT: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ArenaAiPlayer {
    player_id: u32,
    team_id: u32,
    position: ArenaCoord,
    direction: ArenaCoord,
    speed: f32,
    snapshot_time: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ArenaAiSensor {
    distance: f32,
    hit: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ArenaAiObservation {
    version: u32,
    size: u32,
    cycle_generation: u32,
    nearby_count: u32,
    simulation_time: f32,
    legal_turns: u32,
    next_left_time: f32,
    next_right_time: f32,
    self_player: ArenaAiPlayer,
    sensors: [ArenaAiSensor; 3],
    nearby: [ArenaAiPlayer; MAX_NEARBY],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaAiAction {
    version: u32,
    size: u32,
    cycle_generation: u32,
    turn: i32,
}

// Checked on each target, including the Win32 GNU static library build.
const _: () = {
    use std::mem::{align_of, offset_of};
    macro_rules! layout {
        ($ty:ty, $size:expr, $($field:ident: $offset:expr),+) => {
            assert!(size_of::<$ty>() == $size && align_of::<$ty>() == 4);
            $(assert!(offset_of!($ty, $field) == $offset);)+
        };
    }
    layout!(ArenaCoord, 8, x: 0, y: 4);
    layout!(ArenaAiPlayer, 32, player_id: 0, team_id: 4, position: 8,
            direction: 16, speed: 24, snapshot_time: 28);
    layout!(ArenaAiSensor, 8, distance: 0, hit: 4);
    layout!(ArenaAiObservation, 344, version: 0, size: 4, cycle_generation: 8,
            nearby_count: 12, simulation_time: 16, legal_turns: 20,
            next_left_time: 24, next_right_time: 28, self_player: 32, sensors: 64, nearby: 88);
    layout!(ArenaAiAction, 16, version: 0, size: 4, cycle_generation: 8, turn: 12);
};

fn valid_player(player: &ArenaAiPlayer) -> bool {
    player.player_id != 0
        && [
            player.position.x,
            player.position.y,
            player.direction.x,
            player.direction.y,
            player.speed,
            player.snapshot_time,
        ]
        .into_iter()
        .all(f32::is_finite)
        && (player.direction.x != 0.0 || player.direction.y != 0.0)
        && player.speed >= 0.0
}

fn valid_turn(turn: i32, mask: u32) -> bool {
    match turn {
        -1 => mask & LEFT != 0,
        0 => true,
        1 => mask & RIGHT != 0,
        _ => false,
    }
}

fn validate(obs: &ArenaAiObservation) -> Result<&[ArenaAiPlayer], u32> {
    if obs.version != VERSION
        || obs.size != size_of::<ArenaAiObservation>() as u32
        || obs.cycle_generation == 0
        || obs.legal_turns & !(LEFT | RIGHT) != 0
        || ![obs.simulation_time, obs.next_left_time, obs.next_right_time]
            .into_iter()
            .all(f32::is_finite)
        || !valid_player(&obs.self_player)
        || obs.self_player.snapshot_time != obs.simulation_time
        || (obs.legal_turns & LEFT != 0 && obs.next_left_time > obs.simulation_time)
        || (obs.legal_turns & RIGHT != 0 && obs.next_right_time > obs.simulation_time)
        || obs
            .sensors
            .iter()
            .any(|s| !s.distance.is_finite() || s.distance < 0.0 || s.hit > 1)
    {
        return Err(ERROR);
    }
    let nearby = obs.nearby.get(..obs.nearby_count as usize).ok_or(ERROR)?;
    for (index, player) in nearby.iter().enumerate() {
        if !valid_player(player)
            || player.player_id == obs.self_player.player_id
            || nearby[..index]
                .iter()
                .any(|p| p.player_id == player.player_id)
        {
            return Err(ERROR);
        }
    }

    Ok(nearby)
}

fn decide(obs: &ArenaAiObservation) -> Result<i32, u32> {
    validate(obs)?;
    let [front, left, right] = obs.sensors;
    let clearance = obs.self_player.speed * 0.25;
    if front.distance > clearance {
        return Ok(0);
    }
    let mut best = None;
    for (turn, sensor) in [(-1, left), (1, right)] {
        if valid_turn(turn, obs.legal_turns)
            && sensor.distance > clearance
            && best.is_none_or(|(_, distance)| sensor.distance > distance)
        {
            best = Some((turn, sensor.distance));
        }
    }
    best.map(|(turn, _)| turn).ok_or(DECLINE)
}

/// Evaluate a bounded snapshot. Output is unchanged on DECLINE or ERROR.
///
/// # Safety
/// Non-null, aligned input must be readable for the first two u32 fields and,
/// if those match the ABI, the entire observation. Output must be writable
/// for one aligned action. The input and output must not overlap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_ai_decide(
    observation: *const ArenaAiObservation,
    output: *mut ArenaAiAction,
) -> u32 {
    // SAFETY: Forwarded caller contract.
    unsafe { evaluate_ffi(observation, output, decide) }
}

unsafe fn evaluate_ffi(
    observation: *const ArenaAiObservation,
    output: *mut ArenaAiAction,
    policy: impl FnOnce(&ArenaAiObservation) -> Result<i32, u32> + std::panic::UnwindSafe,
) -> u32 {
    if observation.is_null()
        || output.is_null()
        || !observation.is_aligned()
        || !output.is_aligned()
    {
        return ERROR;
    }
    let header = observation.cast::<[u32; 2]>();
    // SAFETY: The documented caller contract guarantees the aligned header.
    if unsafe { header.read() } != [VERSION, size_of::<ArenaAiObservation>() as u32] {
        return ERROR;
    }
    // SAFETY: A matching header requires the caller to provide the full struct.
    let obs = unsafe { &*observation };
    match catch_unwind(|| policy(obs)) {
        Ok(Ok(turn)) if valid_turn(turn, obs.legal_turns) => {
            // SAFETY: The caller guarantees aligned, nonoverlapping output.
            unsafe {
                output.write(ArenaAiAction {
                    version: VERSION,
                    size: size_of::<ArenaAiAction>() as u32,
                    cycle_generation: obs.cycle_generation,
                    turn,
                });
            }
            OK
        }
        Ok(Err(status)) => status,
        _ => ERROR,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ArenaAiLookahead {
    version: u32,
    size: u32,
    horizon_seconds: f32,
    headings: [ArenaCoord; 3],
    exits: [[f32; 3]; 3],
}

const _: () = {
    use std::mem::{align_of, offset_of};
    assert!(size_of::<ArenaAiLookahead>() == 72 && align_of::<ArenaAiLookahead>() == 4);
    assert!(offset_of!(ArenaAiLookahead, size) == 4);
    assert!(offset_of!(ArenaAiLookahead, horizon_seconds) == 8);
    assert!(offset_of!(ArenaAiLookahead, headings) == 12);
    assert!(offset_of!(ArenaAiLookahead, exits) == 36);
};

mod planner;
mod shadow;
pub use shadow::replay::benchmark as benchmark_shadow_replay;
pub use shadow::replay::verify as verify_shadow_replay;
pub use shadow::replay_processed_count;
#[cfg(windows)]
pub use shadow::replay_worker_cycles;
pub use shadow::{arena_shadow_begin_replay, arena_shadow_finish, arena_shadow_submit_replay};

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn observation() -> ArenaAiObservation {
        let player = ArenaAiPlayer {
            player_id: 1,
            team_id: 0,
            position: ArenaCoord { x: 0.0, y: 1.0 },
            direction: ArenaCoord { x: 1.0, y: 0.0 },
            speed: 20.0,
            snapshot_time: 2.0,
        };
        ArenaAiObservation {
            version: VERSION,
            size: 344,
            cycle_generation: 1,
            nearby_count: 1,
            simulation_time: 2.0,
            legal_turns: LEFT | RIGHT,
            next_left_time: 2.0,
            next_right_time: 2.0,
            self_player: player,
            sensors: [
                ArenaAiSensor {
                    distance: 1.0,
                    hit: 1,
                },
                ArenaAiSensor {
                    distance: 11.0,
                    hit: 0,
                },
                ArenaAiSensor {
                    distance: 9.0,
                    hit: 0,
                },
            ],
            nearby: [ArenaAiPlayer {
                player_id: 2,
                ..player
            }; MAX_NEARBY],
        }
    }

    const SENTINEL: ArenaAiAction = ArenaAiAction {
        version: 0,
        size: 0,
        cycle_generation: 0,
        turn: 99,
    };

    fn call(obs: &ArenaAiObservation) -> (u32, ArenaAiAction) {
        let mut action = SENTINEL;
        // SAFETY: Both are distinct aligned values.
        (unsafe { arena_ai_decide(obs, &mut action) }, action)
    }

    #[test]
    fn matching_layout_version_and_generations() {
        let mut obs = observation();
        let (status, action) = call(&obs);
        assert_eq!(status, OK);
        assert_eq!(
            action,
            ArenaAiAction {
                version: 1,
                size: 16,
                cycle_generation: 1,
                turn: -1
            }
        );
        for _ in 0..16 {
            assert_eq!(call(&obs), (OK, action));
        }
        // New cycle in a new round. Time may restart below zero.
        obs.cycle_generation = 2;
        obs.simulation_time = -1.0;
        obs.self_player.snapshot_time = -1.0;
        obs.next_left_time = -1.0;
        obs.next_right_time = -1.0;
        assert_eq!(
            call(&obs),
            (
                OK,
                ArenaAiAction {
                    cycle_generation: 2,
                    ..action
                }
            )
        );
    }

    #[test]
    fn rejects_invalid_observations_without_writing() {
        let valid = observation();
        let mut wrong_player = valid;
        wrong_player.nearby[0].player_id = valid.self_player.player_id;
        let mut wrong_sensor = valid;
        wrong_sensor.sensors[1].hit = 2;
        let mut wrong_pose = valid;
        wrong_pose.self_player.direction = ArenaCoord { x: 0.0, y: 0.0 };
        let mut wrong_speed = valid;
        wrong_speed.nearby[0].speed = -1.0;
        for invalid in [
            ArenaAiObservation {
                version: 2,
                ..valid
            },
            ArenaAiObservation { size: 8, ..valid },
            ArenaAiObservation {
                nearby_count: 9,
                ..valid
            },
            ArenaAiObservation {
                nearby_count: 2,
                ..valid
            },
            ArenaAiObservation {
                simulation_time: f32::NAN,
                ..valid
            },
            ArenaAiObservation {
                next_left_time: f32::INFINITY,
                ..valid
            },
            ArenaAiObservation {
                next_left_time: 3.0,
                ..valid
            },
            ArenaAiObservation {
                legal_turns: 4,
                ..valid
            },
            ArenaAiObservation {
                cycle_generation: 0,
                ..valid
            },
            wrong_player,
            wrong_sensor,
            wrong_pose,
            wrong_speed,
        ] {
            assert_eq!(call(&invalid), (ERROR, SENTINEL));
        }
        let mut out = SENTINEL;
        // SAFETY: Null input is explicitly rejected.
        assert_eq!(
            unsafe { arena_ai_decide(std::ptr::null(), &mut out) },
            ERROR
        );
        assert_eq!(out, SENTINEL);
    }

    #[test]
    fn only_legal_turns_or_decline() {
        let mut obs = observation();
        obs.legal_turns = RIGHT;
        assert_eq!(call(&obs).1.turn, 1);
        obs.legal_turns = 0;
        assert_eq!(call(&obs), (DECLINE, SENTINEL));
        obs.sensors[0].distance = 50.0;
        assert_eq!(call(&obs).1.turn, 0);
        assert!(!valid_turn(-2, LEFT | RIGHT));
        assert!(!valid_turn(2, LEFT | RIGHT));
    }
}
