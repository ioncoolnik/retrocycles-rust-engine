//! Encoder from an ABI-v2 observation to the learned policy's input vector.
//!
//! This is a byte-for-byte port of `integration/ml/arena_env.encode_observation`
//! (`OBSERVATION_DIM` 97 core values plus `opponent_slots` x 6 opponent
//! features). Every intermediate is computed in `f64` and only the final value
//! is narrowed to `f32`, which is what the Python encoder does: it builds a
//! Python float list and lets numpy cast once at the end. Ordering rules are
//! part of the contract — segments and opponents are sorted by distance with a
//! stable sort, so equal distances keep the observation's own order.
//!
//! Any non-finite input is an error rather than a clipped value: the Python
//! encoder raises the same way, and the caller falls back to the deterministic
//! planner.

use std::{fmt, mem::size_of};

use crate::ArenaWallSegment;
use crate::observation::{ArenaObservation, ArenaPlayerState};

/// Core ABI values, matching `arena_env.OBSERVATION_DIM`.
pub const CORE_DIM: usize = 97;
/// Values appended per opponent slot, matching `arena_env.OPPONENT_FEATURES`.
pub const OPPONENT_FEATURES: usize = 6;
/// Nearest segments kept from the wall array.
pub const NEAREST_SEGMENTS: usize = 16;
/// Opponent slots in the exported checkpoint's 121-value layout.
pub const OPPONENT_SLOTS: usize = 4;
/// Full learned-policy input width for [`OPPONENT_SLOTS`].
pub const FULL_DIM: usize = CORE_DIM + OPPONENT_SLOTS * OPPONENT_FEATURES;

const SEGMENT_FEATURES: usize = 5;
const HEADER_FEATURES: usize = 17;
const POSITION_SCALE: f64 = 200.0;
const SPEED_SCALE: f64 = 30.0;
const HEIGHT_SCALE: f64 = 10.0;
const ROUND_TICK_SCALE: f64 = 10_000.0;

const FLAG_ALIVE: u32 = 0x1;
const FLAG_ACTIVE: u32 = 0x2;
const FLAG_LOCAL: u32 = 0x8;

/// Checked on each target: the encoded layout must stay in step with the
/// dimensions the checkpoint was trained with.
const _: () = {
    assert!(size_of::<ArenaPlayerState>() % size_of::<f32>() == 0);
    assert!(HEADER_FEATURES + NEAREST_SEGMENTS * SEGMENT_FEATURES == CORE_DIM);
    assert!(FULL_DIM == 121);
};

/// Why an observation could not be encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    /// The observation was not ABI v2.
    AbiVersion { got: u32 },
    /// No player carried the local-player flag.
    NoLocalPlayer,
    /// The local player's direction was zero-length, so it has no frame.
    DegenerateHeading,
    /// A field that the encoder divides or compares was not finite.
    NonFinite { field: &'static str },
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AbiVersion { got } => write!(f, "observation ABI version {got} != 2"),
            Self::NoLocalPlayer => write!(f, "observation has no local player"),
            Self::DegenerateHeading => write!(f, "local player direction is degenerate"),
            Self::NonFinite { field } => write!(f, "{field} is not finite"),
        }
    }
}

impl std::error::Error for EncodeError {}

/// `arena_env._clip`: range-check first, then narrow to `f32`.
fn clip(value: f64, field: &'static str) -> Result<f32, EncodeError> {
    if !value.is_finite() {
        return Err(EncodeError::NonFinite { field });
    }
    Ok((value.clamp(-1.0, 1.0)) as f32)
}

fn flag(value: u32, mask: u32) -> f32 {
    if value & mask != 0 { 1.0 } else { 0.0 }
}

/// Encodes `observation` (its walls supplied separately, as the ABI hands the
/// wall array out through a second call) into
/// `CORE_DIM + opponent_slots * OPPONENT_FEATURES` values.
pub fn encode(
    observation: &ArenaObservation,
    walls: &[ArenaWallSegment],
    player_states: &[ArenaPlayerState],
    opponent_slots: usize,
) -> Result<Vec<f32>, EncodeError> {
    if !observation.is_compatible() {
        return Err(EncodeError::AbiVersion {
            got: observation.abi_version,
        });
    }

    let local_index = player_states
        .iter()
        .position(|player| player.flags & FLAG_LOCAL != 0)
        .ok_or(EncodeError::NoLocalPlayer)?;
    let local = &player_states[local_index];

    let px = f64::from(local.position.x);
    let py = f64::from(local.position.y);
    let (mut dx, mut dy) = (f64::from(local.direction.x), f64::from(local.direction.y));
    let heading = dx.hypot(dy);
    if heading <= 0.0 {
        return Err(EncodeError::DegenerateHeading);
    }
    dx /= heading;
    dy /= heading;

    let bounds = observation.bounds;
    let game = observation.game_state;
    let mut features: Vec<f32> = Vec::with_capacity(CORE_DIM + opponent_slots * OPPONENT_FEATURES);
    features.extend([
        clip(f64::from(bounds.min.x) / POSITION_SCALE, "bounds.min.x")?,
        clip(f64::from(bounds.min.y) / POSITION_SCALE, "bounds.min.y")?,
        clip(f64::from(bounds.max.x) / POSITION_SCALE, "bounds.max.x")?,
        clip(f64::from(bounds.max.y) / POSITION_SCALE, "bounds.max.y")?,
        clip(px / POSITION_SCALE, "local.x")?,
        clip(py / POSITION_SCALE, "local.y")?,
        clip(dx, "local.direction.x")?,
        clip(dy, "local.direction.y")?,
        clip(f64::from(local.speed) / SPEED_SCALE, "local.speed")?,
        flag(local.flags, FLAG_ALIVE),
        flag(local.flags, FLAG_ACTIVE),
        clip(f64::from(game.round_number) / 100.0, "round_number")?,
        clip(game.round_tick as f64 / ROUND_TICK_SCALE, "round_tick")?,
        clip(f64::from(game.game_mode) / 10.0, "game_mode")?,
        clip(f64::from(game.alive_players) / 64.0, "alive_players")?,
        clip(f64::from(game.total_players) / 64.0, "total_players")?,
        clip(
            f64::from(game.arena_area) / (POSITION_SCALE * POSITION_SCALE),
            "arena_area",
        )?,
    ]);

    let mut segments: Vec<(f64, f64, f64, f64, f32)> = Vec::with_capacity(walls.len());
    for wall in walls {
        let sx = f64::from(wall.start.x);
        let sy = f64::from(wall.start.y);
        let ex = f64::from(wall.end.x);
        let ey = f64::from(wall.end.y);
        let cx = 0.5 * (sx + ex) - px;
        let cy = 0.5 * (sy + ey) - py;
        let distance = cx.hypot(cy);
        let forward = cx * dx + cy * dy;
        let lateral = cx * -dy + cy * dx;
        let norm = if distance > 0.0 { distance } else { 1.0 };
        segments.push((
            distance,
            lateral / norm,
            forward / norm,
            f64::from(wall.height),
            flag(wall.owner_id, u32::MAX),
        ));
    }
    segments.sort_by(|a, b| a.0.total_cmp(&b.0));
    let kept = segments.len().min(NEAREST_SEGMENTS);
    for (distance, lateral, forward, height, is_trail) in &segments[..kept] {
        features.extend([
            clip(*distance / POSITION_SCALE, "segment.distance")?,
            clip(*lateral, "segment.lateral")?,
            clip(*forward, "segment.forward")?,
            clip(*height / HEIGHT_SCALE, "segment.height")?,
            *is_trail,
        ]);
    }
    features.resize(
        features.len() + (NEAREST_SEGMENTS - kept) * SEGMENT_FEATURES,
        0.0,
    );

    if opponent_slots > 0 {
        let mut others: Vec<(f64, f64, f64, f64, f64, f64)> = Vec::new();
        for (index, player) in player_states.iter().enumerate() {
            if index == local_index || player.flags & FLAG_LOCAL != 0 {
                continue;
            }
            let odx = f64::from(player.direction.x);
            let ody = f64::from(player.direction.y);
            let oheading = odx.hypot(ody);
            if player.flags & FLAG_ALIVE == 0 || oheading <= 0.0 {
                others.push((f64::INFINITY, 0.0, 0.0, 0.0, 0.0, 0.0));
                continue;
            }
            let rx = f64::from(player.position.x) - px;
            let ry = f64::from(player.position.y) - py;
            let distance = rx.hypot(ry);
            let norm = if distance > 0.0 { distance } else { 1.0 };
            others.push((
                distance,
                rx * dx / norm + ry * dy / norm,
                rx * -dy / norm + ry * dx / norm,
                odx / oheading,
                ody / oheading,
                f64::from(player.speed) / SPEED_SCALE,
            ));
        }
        others.sort_by(|a, b| a.0.total_cmp(&b.0));
        for slot in 0..opponent_slots {
            match others.get(slot) {
                Some((distance, forward, lateral, odx, ody, speed)) => {
                    let distance = if distance.is_finite() {
                        distance / POSITION_SCALE
                    } else {
                        1.0
                    };
                    features.extend([
                        clip(distance, "opponent.distance")?,
                        clip(*forward, "opponent.forward")?,
                        clip(*lateral, "opponent.lateral")?,
                        clip(*odx, "opponent.direction.x")?,
                        clip(*ody, "opponent.direction.y")?,
                        clip(*speed, "opponent.speed")?,
                    ]);
                }
                None => features.resize(features.len() + OPPONENT_FEATURES, 0.0),
            }
        }
    }

    debug_assert_eq!(
        features.len(),
        CORE_DIM + opponent_slots * OPPONENT_FEATURES
    );
    Ok(features)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{ArenaBounds, ArenaCoord, ArenaGameState};

    const FIXTURE: &str = include_str!("learned_policy_fixtures/encoding-seed101.txt");

    fn bits(value: &str) -> f32 {
        f32::from_bits(u32::from_str_radix(value, 16).expect("hex bits"))
    }

    struct Case {
        observation: ArenaObservation,
        players: Vec<ArenaPlayerState>,
        walls: Vec<ArenaWallSegment>,
        expected: Vec<f32>,
    }

    fn cases() -> Vec<Case> {
        let mut cases: Vec<Case> = Vec::new();
        let mut current: Option<Case> = None;
        for line in FIXTURE.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields[0] {
                "CASE" => {
                    if let Some(case) = current.take() {
                        cases.push(case);
                    }
                    current = Some(Case {
                        observation: ArenaObservation {
                            abi_version: 2,
                            generation: 0,
                            capture_tick: 0,
                            bounds: ArenaBounds {
                                min: ArenaCoord { x: 0.0, y: 0.0 },
                                max: ArenaCoord { x: 0.0, y: 0.0 },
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
                            walls: std::ptr::null(),
                            wall_count: 0,
                            players: std::ptr::null(),
                            player_count: 0,
                            reserved: [0; 4],
                        },
                        players: Vec::new(),
                        walls: Vec::new(),
                        expected: Vec::new(),
                    });
                }
                "bounds" => {
                    let case = current.as_mut().expect("CASE before bounds");
                    case.observation.bounds = ArenaBounds {
                        min: ArenaCoord {
                            x: bits(fields[1]),
                            y: bits(fields[2]),
                        },
                        max: ArenaCoord {
                            x: bits(fields[3]),
                            y: bits(fields[4]),
                        },
                    };
                }
                "game" => {
                    let case = current.as_mut().expect("CASE before game");
                    case.observation.game_state = ArenaGameState {
                        round_number: fields[1].parse().unwrap(),
                        round_tick: fields[2].parse().unwrap(),
                        game_mode: fields[3].parse().unwrap(),
                        alive_players: fields[4].parse().unwrap(),
                        total_players: fields[5].parse().unwrap(),
                        arena_area: bits(fields[6]),
                        reserved: [0; 4],
                    };
                }
                "player" => {
                    let case = current.as_mut().expect("CASE before player");
                    case.players.push(ArenaPlayerState {
                        player_id: fields[1].parse().unwrap(),
                        team_id: fields[2].parse().unwrap(),
                        position: ArenaCoord {
                            x: bits(fields[3]),
                            y: bits(fields[4]),
                        },
                        direction: ArenaCoord {
                            x: bits(fields[5]),
                            y: bits(fields[6]),
                        },
                        speed: bits(fields[7]),
                        face_index: 0,
                        flags: fields[8].parse().unwrap(),
                        round_number: 0,
                        last_turn_tick: 0,
                        reserved: [0; 3],
                    });
                }
                "wall" => {
                    let case = current.as_mut().expect("CASE before wall");
                    case.walls.push(ArenaWallSegment {
                        start: ArenaCoord {
                            x: bits(fields[1]),
                            y: bits(fields[2]),
                        },
                        end: ArenaCoord {
                            x: bits(fields[3]),
                            y: bits(fields[4]),
                        },
                        height: bits(fields[5]),
                        obstacle: 1,
                        owner_id: fields[6].parse().unwrap(),
                        team_id: 0,
                        creation_tick: 0,
                        segment_id: 0,
                    });
                }
                "expect" => {
                    let case = current.as_mut().expect("CASE before expect");
                    case.expected = fields[1..].iter().map(|value| bits(value)).collect();
                }
                other => panic!("unknown fixture record {other}"),
            }
        }
        if let Some(case) = current.take() {
            cases.push(case);
        }
        cases
    }

    fn encode_case(case: &Case, slots: usize) -> Vec<f32> {
        encode(&case.observation, &case.walls, &case.players, slots).expect("fixture must encode")
    }

    #[test]
    fn replays_encoded_vectors_from_real_native_frames() {
        let cases = cases();
        assert!(cases.len() >= 8, "fixture must carry real frames");
        for (index, case) in cases.iter().enumerate() {
            let got = encode_case(case, OPPONENT_SLOTS);
            assert_eq!(got.len(), case.expected.len(), "case {index} length");
            for (position, (got, want)) in got.iter().zip(&case.expected).enumerate() {
                assert_eq!(
                    got.to_bits(),
                    want.to_bits(),
                    "case {index} value {position}: {got} != {want}"
                );
            }
        }
    }

    #[test]
    fn core_prefix_is_independent_of_opponent_slots() {
        for case in cases() {
            let core = encode_case(&case, 0);
            assert_eq!(core.len(), CORE_DIM);
            let full = encode_case(&case, OPPONENT_SLOTS);
            assert_eq!(&full[..CORE_DIM], &core[..]);
        }
    }

    #[test]
    fn rejects_observations_the_python_encoder_refuses() {
        let mut case = cases().remove(0);
        case.observation.abi_version = 1;
        assert_eq!(
            encode(&case.observation, &case.walls, &case.players, 4),
            Err(EncodeError::AbiVersion { got: 1 })
        );

        let mut case = cases().remove(0);
        for player in &mut case.players {
            player.flags &= !FLAG_LOCAL;
        }
        assert_eq!(
            encode(&case.observation, &case.walls, &case.players, 4),
            Err(EncodeError::NoLocalPlayer)
        );

        let mut case = cases().remove(0);
        let local = case
            .players
            .iter_mut()
            .find(|player| player.flags & FLAG_LOCAL != 0)
            .unwrap();
        local.direction = ArenaCoord { x: 0.0, y: 0.0 };
        assert_eq!(
            encode(&case.observation, &case.walls, &case.players, 4),
            Err(EncodeError::DegenerateHeading)
        );

        let mut case = cases().remove(0);
        case.walls.push(ArenaWallSegment {
            start: ArenaCoord {
                x: f32::NAN,
                y: 0.0,
            },
            end: ArenaCoord { x: 1.0, y: 1.0 },
            height: 0.0,
            obstacle: 1,
            owner_id: 0,
            team_id: 0,
            creation_tick: 0,
            segment_id: 0,
        });
        assert_eq!(
            encode(&case.observation, &case.walls, &case.players, 4),
            Err(EncodeError::NonFinite {
                field: "segment.distance"
            })
        );
    }

    #[test]
    fn dead_opponents_keep_their_slot_with_a_full_distance() {
        let mut case = cases().remove(0);
        let local = case
            .players
            .iter()
            .position(|player| player.flags & FLAG_LOCAL != 0)
            .unwrap();
        // Exactly one live opponent and one dead one closer to the seat.
        for player in &mut case.players {
            player.flags &= !(FLAG_LOCAL | FLAG_ALIVE);
        }
        case.players[local].flags = FLAG_LOCAL | FLAG_ALIVE;
        case.players[local].position = ArenaCoord { x: 0.0, y: 0.0 };
        case.players[local].direction = ArenaCoord { x: 1.0, y: 0.0 };
        let mut other = case.players[local];
        other.player_id = 99;
        other.flags = FLAG_ALIVE;
        other.position = ArenaCoord { x: 10.0, y: 10.0 };
        other.direction = ArenaCoord { x: 1.0, y: 0.0 };
        let mut dead = other;
        dead.player_id = 100;
        dead.flags = 0;
        dead.position = ArenaCoord { x: 1.0, y: 1.0 };
        case.players = vec![case.players[local], other, dead];

        let encoded = encode(&case.observation, &[], &case.players, 2).expect("encodes");
        let tail = &encoded[CORE_DIM..];
        // Dead seats sort last: the live opponent takes slot 0 at 14.14 units
        // straight ahead on the seat's own axis.
        let diagonal = f64::from(10f32).hypot(f64::from(10f32));
        assert!((f64::from(tail[0]) - diagonal / POSITION_SCALE).abs() < 1e-6);
        assert!((f64::from(tail[1]) - 10.0 / diagonal).abs() < 1e-6);
        assert!((f64::from(tail[2]) - 10.0 / diagonal).abs() < 1e-6);
        // The dead seat survives as a full-distance, zero-heading slot.
        assert_eq!(tail[OPPONENT_FEATURES], 1.0);
        assert_eq!(
            &tail[OPPONENT_FEATURES + 1..OPPONENT_FEATURES + 6],
            &[0.0; 5]
        );
    }
}
