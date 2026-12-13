//! Bounded, owned ABI v2 player input for future shadow-only tracking.
//! No history, prediction, planner output, or gameplay action exists here.

use crate::{
    observation::{ArenaCoord, MAX_OBSERVATION_PLAYERS},
    spatial_input::OwnedSpatialInput,
};

const MAX_LIVE_SAMPLE_AGE_SECONDS: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpponentSample {
    pub player_id: u32,
    pub team_id: u32,
    pub position: ArenaCoord,
    pub direction: ArenaCoord,
    pub speed: f32,
    pub sampled_at_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalState {
    Present(u32),
    Missing,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequenceKey {
    pub generation: u64,
    pub round_number: u32,
    pub capture_tick: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SequenceState {
    First,
    Consecutive,
    Gap,
    NewRound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputError {
    Invalid,
    Stale,
    DuplicateIdentity,
    Capacity,
    SequenceMismatch,
    OutOfOrder,
}

#[derive(Clone, Debug)]
pub struct OpponentInput {
    pub key: SequenceKey,
    pub simulation_time_seconds: f64,
    pub sequence: SequenceState,
    pub local: LocalState,
    opponents: [Option<OpponentSample>; MAX_OBSERVATION_PLAYERS],
    count: usize,
}

impl OpponentInput {
    pub fn opponents(&self) -> impl Iterator<Item = &OpponentSample> {
        self.opponents[..self.count].iter().flatten()
    }

    pub fn opponent_count(&self) -> usize {
        self.count
    }

    /// Constructs a fixed-capacity, pointer-free snapshot. `previous` is only
    /// a chronology marker; Stage 1 retains no history or inferred motion.
    pub fn from_owned(
        input: &OwnedSpatialInput,
        previous: Option<(SequenceKey, f64)>,
    ) -> Result<Self, InputError> {
        if input.players.len() > MAX_OBSERVATION_PLAYERS {
            return Err(InputError::Capacity);
        }
        let key = SequenceKey {
            generation: input.generation,
            round_number: input.round_number,
            capture_tick: input.capture_tick,
        };
        let now = input.simulation_time;
        if key.generation == 0 || key.capture_tick == 0 || !now.is_finite() || now < 0.0 {
            return Err(InputError::Invalid);
        }
        let sequence = match previous {
            None => SequenceState::First,
            Some((_, old_time)) if !old_time.is_finite() => return Err(InputError::Invalid),
            Some((old, _)) if key.generation < old.generation => {
                return Err(InputError::OutOfOrder);
            }
            Some((old, _)) if key.generation > old.generation => {
                if key.round_number == old.round_number {
                    return Err(InputError::SequenceMismatch);
                }
                SequenceState::NewRound
            }
            Some((old, _)) if key.round_number != old.round_number => {
                return Err(InputError::SequenceMismatch);
            }
            Some((old, old_time)) => {
                if key.capture_tick <= old.capture_tick || now <= old_time {
                    return Err(InputError::OutOfOrder);
                }
                if old.capture_tick.checked_add(1) == Some(key.capture_tick) {
                    SequenceState::Consecutive
                } else {
                    SequenceState::Gap
                }
            }
        };
        let mut opponents = [None; MAX_OBSERVATION_PLAYERS];
        let mut count = 0;
        let mut local = LocalState::Missing;
        let mut seen = [0_u32; MAX_OBSERVATION_PLAYERS];
        for (seen_count, player) in input.players.iter().enumerate() {
            let sampled = f64::from_bits(player.reserved[0]);
            if player.player_id == 0
                || player.round_number != key.round_number
                || player.flags & !0x3f != 0
                || !player.position.x.is_finite()
                || !player.position.y.is_finite()
                || !player.direction.x.is_finite()
                || !player.direction.y.is_finite()
                || (player.direction.x == 0.0 && player.direction.y == 0.0)
                || !player.speed.is_finite()
                || player.speed < 0.0
                || !sampled.is_finite()
            {
                return Err(InputError::Invalid);
            }
            if seen[..seen_count].contains(&player.player_id) {
                return Err(InputError::DuplicateIdentity);
            }
            seen[seen_count] = player.player_id;
            if player.is_alive() && (now - sampled).abs() > MAX_LIVE_SAMPLE_AGE_SECONDS {
                return Err(InputError::Stale);
            }
            if player.is_local() {
                local = match local {
                    LocalState::Missing => LocalState::Present(player.player_id),
                    _ => LocalState::Ambiguous,
                };
            } else if player.is_alive() && player.is_active() {
                opponents[count] = Some(OpponentSample {
                    player_id: player.player_id,
                    team_id: player.team_id,
                    position: player.position,
                    direction: player.direction,
                    speed: player.speed,
                    sampled_at_seconds: sampled,
                });
                count += 1;
            }
        }
        Ok(Self {
            key,
            simulation_time_seconds: now,
            sequence,
            local,
            opponents,
            count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{ArenaBounds, ArenaPlayerState};

    fn player(id: u32, flags: u32) -> ArenaPlayerState {
        ArenaPlayerState {
            player_id: id,
            team_id: 7,
            position: ArenaCoord {
                x: id as f32,
                y: 2.0,
            },
            direction: ArenaCoord { x: 1.0, y: 0.0 },
            speed: 10.0,
            face_index: 0,
            flags,
            round_number: 2,
            last_turn_tick: 0,
            reserved: [1.0_f64.to_bits(), 0.0_f64.to_bits(), 0],
        }
    }

    fn input(players: Vec<ArenaPlayerState>) -> OwnedSpatialInput {
        OwnedSpatialInput {
            bounds: ArenaBounds {
                min: ArenaCoord { x: 0.0, y: 0.0 },
                max: ArenaCoord { x: 100.0, y: 100.0 },
            },
            generation: 2,
            capture_tick: 5,
            round_number: 2,
            simulation_time: 1.0,
            spans: vec![],
            players,
        }
    }

    #[test]
    fn owns_ordered_observations_without_turn_inference() {
        let mut source = input(vec![player(1, 0xb), player(3, 3), player(2, 3)]);
        let snapshot = OpponentInput::from_owned(&source, None).unwrap();
        source.players[1].position.x = 90.0;
        assert_eq!(snapshot.local, LocalState::Present(1));
        assert_eq!(
            snapshot
                .opponents()
                .map(|p| p.player_id)
                .collect::<Vec<_>>(),
            vec![3, 2]
        );
        assert_eq!(snapshot.opponents().next().unwrap().position.x, 3.0);
        assert_eq!(snapshot.key.capture_tick, 5);
    }

    #[test]
    fn missing_ambiguous_and_empty_local_are_explicit() {
        let absent = OpponentInput::from_owned(&input(vec![player(2, 3)]), None).unwrap();
        assert_eq!(absent.local, LocalState::Missing);
        assert_eq!(absent.opponent_count(), 1);
        let multiple =
            OpponentInput::from_owned(&input(vec![player(1, 0xb), player(2, 0xb)]), None).unwrap();
        assert_eq!(multiple.local, LocalState::Ambiguous);
        let empty = OpponentInput::from_owned(&input(vec![]), None).unwrap();
        assert_eq!(empty.local, LocalState::Missing);
        assert_eq!(empty.opponent_count(), 0);
    }

    #[test]
    fn duplicate_invalid_stale_and_capacity_fail() {
        assert_eq!(
            OpponentInput::from_owned(&input(vec![player(1, 8), player(1, 3)]), None).unwrap_err(),
            InputError::DuplicateIdentity
        );
        let mut invalid = input(vec![player(1, 3)]);
        invalid.players[0].speed = f32::NAN;
        assert_eq!(
            OpponentInput::from_owned(&invalid, None).unwrap_err(),
            InputError::Invalid
        );
        invalid.players[0] = player(1, 3);
        invalid.players[0].reserved[0] = 0.0_f64.to_bits();
        assert_eq!(
            OpponentInput::from_owned(&invalid, None).unwrap_err(),
            InputError::Stale
        );
        let max = input((1..=64).map(|id| player(id, 3)).collect());
        assert_eq!(
            OpponentInput::from_owned(&max, None)
                .unwrap()
                .opponent_count(),
            64
        );
        let excess = input((1..=65).map(|id| player(id, 3)).collect());
        assert_eq!(
            OpponentInput::from_owned(&excess, None).unwrap_err(),
            InputError::Capacity
        );
    }

    #[test]
    fn sequence_gap_round_and_reorder_are_distinct() {
        let mut source = input(vec![player(1, 3)]);
        let old = SequenceKey {
            generation: 2,
            round_number: 2,
            capture_tick: 5,
        };
        source.capture_tick = 6;
        source.simulation_time = 1.1;
        assert_eq!(
            OpponentInput::from_owned(&source, Some((old, 1.0)))
                .unwrap()
                .sequence,
            SequenceState::Consecutive
        );
        source.capture_tick = 9;
        assert_eq!(
            OpponentInput::from_owned(&source, Some((old, 1.0)))
                .unwrap()
                .sequence,
            SequenceState::Gap
        );
        source.capture_tick = 5;
        assert_eq!(
            OpponentInput::from_owned(&source, Some((old, 1.0))).unwrap_err(),
            InputError::OutOfOrder
        );
        source.generation = 3;
        source.round_number = 3;
        source.players[0].round_number = 3;
        assert_eq!(
            OpponentInput::from_owned(&source, Some((old, 1.0)))
                .unwrap()
                .sequence,
            SequenceState::NewRound
        );
        source.round_number = 2;
        assert_eq!(
            OpponentInput::from_owned(&source, Some((old, 1.0))).unwrap_err(),
            InputError::SequenceMismatch
        );
    }

    #[test]
    fn dead_players_are_not_opponents_but_still_checked_for_duplicates() {
        let source = input(vec![player(1, 0), player(2, 3)]);
        assert_eq!(
            OpponentInput::from_owned(&source, None)
                .unwrap()
                .opponents()
                .map(|p| p.player_id)
                .collect::<Vec<_>>(),
            vec![2]
        );
        let duplicate = input(vec![player(1, 0), player(1, 3)]);
        assert_eq!(
            OpponentInput::from_owned(&duplicate, None).unwrap_err(),
            InputError::DuplicateIdentity
        );
    }

    #[test]
    #[ignore = "synthetic release benchmark, not a live measurement"]
    fn synthetic_max_players_benchmark() {
        let source = input((1..=64).map(|id| player(id, 3)).collect());
        let start = std::time::Instant::now();
        let mut count = 0;
        for _ in 0..10_000 {
            count += std::hint::black_box(
                OpponentInput::from_owned(&source, None)
                    .unwrap()
                    .opponent_count(),
            );
        }
        assert_eq!(count, 640_000);
        let total_us = start.elapsed().as_secs_f64() * 1e6;
        println!(
            "STAGE5_INPUT max_players=64 iterations=10000 total_us={total_us:.3} mean_us={:.3}",
            total_us / 10_000.0
        );
    }
}
