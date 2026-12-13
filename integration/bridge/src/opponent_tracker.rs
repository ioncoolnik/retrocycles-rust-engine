//! Bounded, deterministic shadow-only observation history. No motion estimate.

use crate::{
    observation::MAX_OBSERVATION_PLAYERS,
    opponent_input::{OpponentInput, OpponentSample, SequenceKey},
};

const HISTORY: usize = 4;
// An absent 64-track set can be marked missing, evicted, and replaced in one
// update: at most three lifecycle events per player slot.
const MAX_EVENTS: usize = MAX_OBSERVATION_PLAYERS * 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackEventKind {
    New,
    Continued,
    Missing,
    Removed,
    ReappearedReset,
    IdentityReset,
    GapReset,
    RoundReset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackEvent {
    pub player_id: u32,
    pub kind: TrackEventKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub player_id: u32,
    pub team_id: u32,
    samples: [Option<OpponentSample>; HISTORY],
    len: usize,
    missing: bool,
}

impl Track {
    fn new(sample: OpponentSample) -> Self {
        let mut samples = [None; HISTORY];
        samples[0] = Some(sample);
        Self {
            player_id: sample.player_id,
            team_id: sample.team_id,
            samples,
            len: 1,
            missing: false,
        }
    }

    pub fn samples(&self) -> impl Iterator<Item = &OpponentSample> {
        self.samples[..self.len].iter().flatten()
    }

    pub fn is_missing(&self) -> bool {
        self.missing
    }

    fn push(&mut self, sample: OpponentSample) {
        if self.len == HISTORY {
            self.samples.copy_within(1..HISTORY, 0);
            self.samples[HISTORY - 1] = Some(sample);
        } else {
            self.samples[self.len] = Some(sample);
            self.len += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackError {
    InvalidInput,
    DuplicateIdentity,
    Stale,
    OutOfOrder,
    Capacity,
}

#[derive(Default)]
pub struct OpponentTracker {
    tracks: Vec<Track>,
    retired: Vec<u32>,
    last: Option<(SequenceKey, f64)>,
}

impl OpponentTracker {
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn sequence_marker(&self) -> Option<(SequenceKey, f64)> {
        self.last
    }

    /// Rejects malformed input before any state change. Events are ordered by
    /// prior track ID, then current input order; both collections are capped.
    pub fn observe(&mut self, input: &OpponentInput) -> Result<Vec<TrackEvent>, TrackError> {
        let samples: Vec<_> = input.opponents().copied().collect();
        if samples.len() > MAX_OBSERVATION_PLAYERS || input.opponent_count() != samples.len() {
            return Err(TrackError::Capacity);
        }
        if input.key.generation == 0
            || input.key.capture_tick == 0
            || !input.simulation_time_seconds.is_finite()
            || input.simulation_time_seconds < 0.0
        {
            return Err(TrackError::InvalidInput);
        }
        for (index, sample) in samples.iter().enumerate() {
            if sample.player_id == 0
                || !sample.position.x.is_finite()
                || !sample.position.y.is_finite()
                || !sample.direction.x.is_finite()
                || !sample.direction.y.is_finite()
                || (sample.direction.x == 0.0 && sample.direction.y == 0.0)
                || !sample.speed.is_finite()
                || sample.speed < 0.0
                || !sample.sampled_at_seconds.is_finite()
            {
                return Err(TrackError::InvalidInput);
            }
            if samples[..index]
                .iter()
                .any(|other| other.player_id == sample.player_id)
            {
                return Err(TrackError::DuplicateIdentity);
            }
            if (input.simulation_time_seconds - sample.sampled_at_seconds).abs() > 0.25 {
                return Err(TrackError::Stale);
            }
        }
        let reset = match self.last {
            None => true,
            Some((old, _)) if input.key.generation < old.generation => {
                return Err(TrackError::OutOfOrder);
            }
            Some((old, _)) if input.key.generation > old.generation => {
                if input.key.round_number == old.round_number {
                    return Err(TrackError::InvalidInput);
                }
                true
            }
            Some((old, old_time)) => {
                if input.key.round_number != old.round_number {
                    return Err(TrackError::InvalidInput);
                }
                if input.key.capture_tick <= old.capture_tick
                    || input.simulation_time_seconds <= old_time
                {
                    return Err(TrackError::OutOfOrder);
                }
                false
            }
        };
        let gap = self.last.is_some_and(|(old, _)| {
            !reset && old.capture_tick.checked_add(1) != Some(input.key.capture_tick)
        });

        let mut next = Vec::with_capacity(MAX_OBSERVATION_PLAYERS);
        let mut events = Vec::with_capacity(MAX_EVENTS);
        let mut retired = if reset {
            Vec::new()
        } else {
            self.retired.clone()
        };
        if reset || gap {
            for track in &self.tracks {
                events.push(TrackEvent {
                    player_id: track.player_id,
                    kind: TrackEventKind::Removed,
                });
                remember_retired(&mut retired, track.player_id);
            }
        } else {
            for track in &self.tracks {
                match samples.iter().find(|s| s.player_id == track.player_id) {
                    Some(sample) if track.missing => {
                        next.push(Track::new(*sample));
                        events.push(TrackEvent {
                            player_id: track.player_id,
                            kind: TrackEventKind::ReappearedReset,
                        });
                    }
                    Some(sample)
                        if sample.team_id != track.team_id
                            || sample.sampled_at_seconds
                                <= track.samples[track.len - 1].unwrap().sampled_at_seconds =>
                    {
                        next.push(Track::new(*sample));
                        events.push(TrackEvent {
                            player_id: track.player_id,
                            kind: TrackEventKind::IdentityReset,
                        });
                    }
                    Some(sample) => {
                        let mut continued = *track;
                        continued.push(*sample);
                        next.push(continued);
                        events.push(TrackEvent {
                            player_id: track.player_id,
                            kind: TrackEventKind::Continued,
                        });
                    }
                    None if track.missing => {
                        events.push(TrackEvent {
                            player_id: track.player_id,
                            kind: TrackEventKind::Removed,
                        });
                        remember_retired(&mut retired, track.player_id);
                    }
                    None => {
                        let mut missing = *track;
                        missing.missing = true;
                        next.push(missing);
                        events.push(TrackEvent {
                            player_id: track.player_id,
                            kind: TrackEventKind::Missing,
                        });
                    }
                }
            }
        }
        for sample in &samples {
            if next.iter().any(|track| track.player_id == sample.player_id) {
                continue;
            }
            if next.len() == MAX_OBSERVATION_PLAYERS {
                // Make room for a current observation, never preserve a missing
                // track at the expense of observed evidence.
                let Some(index) = next.iter().position(|track| track.missing) else {
                    return Err(TrackError::Capacity);
                };
                let removed = next.remove(index);
                remember_retired(&mut retired, removed.player_id);
                events.push(TrackEvent {
                    player_id: removed.player_id,
                    kind: TrackEventKind::Removed,
                });
            }
            next.push(Track::new(*sample));
            events.push(TrackEvent {
                player_id: sample.player_id,
                kind: if gap {
                    TrackEventKind::GapReset
                } else if reset && self.last.is_some() {
                    TrackEventKind::RoundReset
                } else if retired.contains(&sample.player_id) {
                    TrackEventKind::ReappearedReset
                } else {
                    TrackEventKind::New
                },
            });
            retired.retain(|&id| id != sample.player_id);
        }
        if events.len() > MAX_EVENTS {
            return Err(TrackError::Capacity);
        }
        self.tracks = next;
        self.retired = retired;
        self.last = Some((input.key, input.simulation_time_seconds));
        Ok(events)
    }
}

fn remember_retired(retired: &mut Vec<u32>, id: u32) {
    if retired.contains(&id) {
        return;
    }
    if retired.len() == MAX_OBSERVATION_PLAYERS {
        retired.remove(0);
    }
    retired.push(id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaBounds, ArenaCoord, ArenaPlayerState},
        spatial_input::OwnedSpatialInput,
    };

    fn source(ids: &[u32], tick: u64, generation: u64) -> OwnedSpatialInput {
        let time = tick as f64 * 0.1;
        OwnedSpatialInput {
            bounds: ArenaBounds {
                min: ArenaCoord { x: 0.0, y: 0.0 },
                max: ArenaCoord { x: 100.0, y: 100.0 },
            },
            generation,
            capture_tick: tick,
            round_number: generation as u32,
            simulation_time: time,
            spans: vec![],
            players: ids
                .iter()
                .map(|&id| ArenaPlayerState {
                    player_id: id,
                    team_id: 1,
                    position: ArenaCoord {
                        x: id as f32,
                        y: 1.0,
                    },
                    direction: ArenaCoord { x: 1.0, y: 0.0 },
                    speed: 10.0,
                    face_index: 0,
                    flags: 3,
                    round_number: generation as u32,
                    last_turn_tick: 0,
                    reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
                })
                .collect(),
        }
    }

    fn step(
        tracker: &mut OpponentTracker,
        ids: &[u32],
        tick: u64,
        generation: u64,
    ) -> Vec<TrackEvent> {
        let input =
            OpponentInput::from_owned(&source(ids, tick, generation), tracker.sequence_marker())
                .unwrap();
        tracker.observe(&input).unwrap()
    }

    fn kinds(events: &[TrackEvent]) -> Vec<(u32, TrackEventKind)> {
        events
            .iter()
            .map(|event| (event.player_id, event.kind))
            .collect()
    }

    #[test]
    fn continuity_missing_removal_and_reappearance_reset() {
        let mut tracker = OpponentTracker::default();
        assert_eq!(
            kinds(&step(&mut tracker, &[2], 1, 1)),
            vec![(2, TrackEventKind::New)]
        );
        assert_eq!(
            kinds(&step(&mut tracker, &[2, 3], 2, 1)),
            vec![(2, TrackEventKind::Continued), (3, TrackEventKind::New)]
        );
        assert_eq!(tracker.tracks()[0].samples().count(), 2);
        assert_eq!(
            kinds(&step(&mut tracker, &[3], 3, 1)),
            vec![(2, TrackEventKind::Missing), (3, TrackEventKind::Continued)]
        );
        assert!(tracker.tracks()[0].is_missing());
        assert_eq!(
            kinds(&step(&mut tracker, &[2, 3], 4, 1)),
            vec![
                (2, TrackEventKind::ReappearedReset),
                (3, TrackEventKind::Continued)
            ]
        );
        assert_eq!(tracker.tracks()[0].samples().count(), 1);
        step(&mut tracker, &[3], 5, 1);
        assert_eq!(
            kinds(&step(&mut tracker, &[3], 6, 1)),
            vec![(2, TrackEventKind::Removed), (3, TrackEventKind::Continued)]
        );
        assert_eq!(
            kinds(&step(&mut tracker, &[2, 3], 7, 1)),
            vec![
                (3, TrackEventKind::Continued),
                (2, TrackEventKind::ReappearedReset)
            ]
        );
    }

    #[test]
    fn gap_round_and_team_change_never_join_history() {
        let mut tracker = OpponentTracker::default();
        step(&mut tracker, &[1], 1, 1);
        assert_eq!(
            kinds(&step(&mut tracker, &[1], 3, 1)),
            vec![(1, TrackEventKind::Removed), (1, TrackEventKind::GapReset)]
        );
        assert_eq!(tracker.tracks()[0].samples().count(), 1);
        assert_eq!(
            kinds(&step(&mut tracker, &[1], 1, 2)),
            vec![
                (1, TrackEventKind::Removed),
                (1, TrackEventKind::RoundReset)
            ]
        );
        let mut changed = source(&[1], 2, 2);
        changed.players[0].team_id = 9;
        let input = OpponentInput::from_owned(&changed, tracker.sequence_marker()).unwrap();
        assert_eq!(
            kinds(&tracker.observe(&input).unwrap()),
            vec![(1, TrackEventKind::IdentityReset)]
        );
        assert_eq!(tracker.tracks()[0].samples().count(), 1);
    }

    #[test]
    fn bad_input_and_out_of_order_leave_state_unchanged() {
        let mut tracker = OpponentTracker::default();
        step(&mut tracker, &[1], 1, 1);
        let stale = OpponentInput::from_owned(&source(&[1], 1, 1), None).unwrap();
        assert_eq!(tracker.observe(&stale), Err(TrackError::OutOfOrder));
        assert_eq!(tracker.sequence_marker().unwrap().0.capture_tick, 1);
        let mut invalid = OpponentInput::from_owned(&source(&[1], 2, 1), None).unwrap();
        invalid.simulation_time_seconds = f64::NAN;
        assert_eq!(tracker.observe(&invalid), Err(TrackError::InvalidInput));
        assert_eq!(tracker.tracks()[0].samples().count(), 1);
    }

    #[test]
    fn max_capacity_replacement_is_bounded_and_deterministic() {
        let old: Vec<_> = (1..=64).collect();
        let new: Vec<_> = (65..=128).collect();
        let mut tracker = OpponentTracker::default();
        step(&mut tracker, &old, 1, 1);
        step(&mut tracker, &[], 2, 1);
        let events = step(&mut tracker, &new, 3, 1);
        assert_eq!(events.len(), 128);
        assert_eq!(tracker.tracks().len(), 64);
        assert_eq!(tracker.tracks()[0].player_id, 65);
        let mut second = OpponentTracker::default();
        step(&mut second, &old, 1, 1);
        step(&mut second, &[], 2, 1);
        assert_eq!(events, step(&mut second, &new, 3, 1));
    }

    #[test]
    fn full_live_set_replacement_evicts_missing_without_overflow() {
        let old: Vec<_> = (1..=64).collect();
        let new: Vec<_> = (65..=128).collect();
        let mut tracker = OpponentTracker::default();
        step(&mut tracker, &old, 1, 1);
        let events = step(&mut tracker, &new, 2, 1);
        assert_eq!(events.len(), MAX_EVENTS);
        assert_eq!(tracker.tracks().len(), 64);
        assert!(tracker.tracks().iter().all(|track| !track.is_missing()));
    }

    #[test]
    #[ignore = "synthetic release benchmark, not live timing"]
    fn synthetic_max_players_benchmark() {
        let ids: Vec<_> = (1..=64).collect();
        let mut tracker = OpponentTracker::default();
        let start = std::time::Instant::now();
        for tick in 1..=10_000 {
            let input =
                OpponentInput::from_owned(&source(&ids, tick, 1), tracker.sequence_marker())
                    .unwrap();
            std::hint::black_box(tracker.observe(&input).unwrap());
        }
        let us = start.elapsed().as_secs_f64() * 1e6;
        println!(
            "STAGE5_TRACKER max_players=64 iterations=10000 total_us={us:.3} mean_us={:.3}",
            us / 10_000.0
        );
    }
}
