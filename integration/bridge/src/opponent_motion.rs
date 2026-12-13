//! Read-only Stage 3 motion estimates from a single bounded opponent track.
//! These observations are not predictions, collision results, or controls.

use crate::opponent_tracker::Track;

const MAX_SAMPLE_AGE_SECONDS: f64 = 0.25;
const MIN_DELTA_SECONDS: f64 = 1e-6;
const STATIONARY_DISTANCE: f64 = 1e-6;
const DIRECTION_CHANGE_COS: f64 = 0.984_807_753; // About 10 degrees.
const DIRECTION_AGREEMENT_COS: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionStatus {
    Observed,
    Stationary,
    Uncertain,
    Insufficient,
    Missing,
    Stale,
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UncertaintyReason {
    None,
    HeadingChanged,
    ReportedMotionDisagrees,
    TooFewSamples,
    MissingObservation,
    StaleObservation,
    InvalidHistory,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionEstimate {
    pub player_id: u32,
    pub status: MotionStatus,
    pub reason: UncertaintyReason,
    /// Observed displacement divided by elapsed sample seconds, not a forecast.
    pub velocity: Option<(f64, f64)>,
    /// Latest reported direction normalized from the observed sample.
    pub heading: Option<(f64, f64)>,
    pub sample_count: usize,
}

impl MotionEstimate {
    fn no_estimate(track: &Track, status: MotionStatus, reason: UncertaintyReason) -> Self {
        Self {
            player_id: track.player_id,
            status,
            reason,
            velocity: None,
            heading: None,
            sample_count: track.samples().count(),
        }
    }
}

fn unit(x: f64, y: f64) -> Option<(f64, f64)> {
    let length = x.hypot(y);
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    Some((x / length, y / length))
}

/// Inspect one track at a validated simulation time. No state is changed.
pub fn estimate(track: &Track, now_seconds: f64) -> MotionEstimate {
    if track.is_missing() {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Missing,
            UncertaintyReason::MissingObservation,
        );
    }
    let mut samples = [None; 4];
    let mut count = 0;
    for sample in track.samples() {
        if count == samples.len() {
            return MotionEstimate::no_estimate(
                track,
                MotionStatus::Invalid,
                UncertaintyReason::InvalidHistory,
            );
        }
        samples[count] = Some(sample);
        count += 1;
    }
    if !now_seconds.is_finite() || now_seconds < 0.0 {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Invalid,
            UncertaintyReason::InvalidHistory,
        );
    }
    let Some(latest) = count.checked_sub(1).and_then(|index| samples[index]) else {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Insufficient,
            UncertaintyReason::TooFewSamples,
        );
    };
    if !latest.sampled_at_seconds.is_finite()
        || !latest.position.x.is_finite()
        || !latest.position.y.is_finite()
        || !latest.speed.is_finite()
        || latest.speed < 0.0
        || unit(f64::from(latest.direction.x), f64::from(latest.direction.y)).is_none()
    {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Invalid,
            UncertaintyReason::InvalidHistory,
        );
    }
    let age = now_seconds - latest.sampled_at_seconds;
    if !age.is_finite() || age < -MIN_DELTA_SECONDS || age > MAX_SAMPLE_AGE_SECONDS {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Stale,
            UncertaintyReason::StaleObservation,
        );
    }
    if count < 2 {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Insufficient,
            UncertaintyReason::TooFewSamples,
        );
    }
    let prior = samples[count - 2].unwrap();
    let dt = latest.sampled_at_seconds - prior.sampled_at_seconds;
    let dx = f64::from(latest.position.x) - f64::from(prior.position.x);
    let dy = f64::from(latest.position.y) - f64::from(prior.position.y);
    let prior_heading = unit(f64::from(prior.direction.x), f64::from(prior.direction.y));
    let heading = unit(f64::from(latest.direction.x), f64::from(latest.direction.y));
    if !prior.sampled_at_seconds.is_finite()
        || !prior.position.x.is_finite()
        || !prior.position.y.is_finite()
        || !prior.speed.is_finite()
        || prior.speed < 0.0
        || prior_heading.is_none()
        || heading.is_none()
        || !dt.is_finite()
        || dt <= MIN_DELTA_SECONDS
    {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Invalid,
            UncertaintyReason::InvalidHistory,
        );
    }
    let velocity = (dx / dt, dy / dt);
    let speed = velocity.0.hypot(velocity.1);
    if !speed.is_finite() || !velocity.0.is_finite() || !velocity.1.is_finite() {
        return MotionEstimate::no_estimate(
            track,
            MotionStatus::Invalid,
            UncertaintyReason::InvalidHistory,
        );
    }
    let heading = heading.unwrap();
    let prior_heading = prior_heading.unwrap();
    let changed = prior_heading.0 * heading.0 + prior_heading.1 * heading.1 < DIRECTION_CHANGE_COS;
    let disagrees = (speed - f64::from(latest.speed)).abs()
        > (f64::from(latest.speed) * 0.25).max(1.0)
        || (speed > STATIONARY_DISTANCE
            && (velocity.0 * heading.0 + velocity.1 * heading.1) / speed < DIRECTION_AGREEMENT_COS);
    let (status, reason) = if changed {
        (MotionStatus::Uncertain, UncertaintyReason::HeadingChanged)
    } else if disagrees {
        (
            MotionStatus::Uncertain,
            UncertaintyReason::ReportedMotionDisagrees,
        )
    } else if dx.hypot(dy) <= STATIONARY_DISTANCE {
        (MotionStatus::Stationary, UncertaintyReason::None)
    } else {
        (MotionStatus::Observed, UncertaintyReason::None)
    };
    MotionEstimate {
        player_id: track.player_id,
        status,
        reason,
        velocity: Some(velocity),
        heading: Some(heading),
        sample_count: count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaBounds, ArenaCoord, ArenaPlayerState},
        opponent_input::OpponentInput,
        opponent_tracker::OpponentTracker,
        spatial_input::OwnedSpatialInput,
    };

    fn observe(
        tracker: &mut OpponentTracker,
        tick: u64,
        generation: u64,
        position: (f32, f32),
        direction: (f32, f32),
        speed: f32,
    ) {
        let time = tick as f64 * 0.1;
        let source = OwnedSpatialInput {
            bounds: ArenaBounds {
                min: ArenaCoord { x: 0.0, y: 0.0 },
                max: ArenaCoord { x: 100.0, y: 100.0 },
            },
            generation,
            capture_tick: tick,
            round_number: generation as u32,
            simulation_time: time,
            spans: vec![],
            players: vec![ArenaPlayerState {
                player_id: 7,
                team_id: 2,
                position: ArenaCoord {
                    x: position.0,
                    y: position.1,
                },
                direction: ArenaCoord {
                    x: direction.0,
                    y: direction.1,
                },
                speed,
                face_index: 0,
                flags: 3,
                round_number: generation as u32,
                last_turn_tick: 0,
                reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
            }],
        };
        let input = OpponentInput::from_owned(&source, tracker.sequence_marker()).unwrap();
        tracker.observe(&input).unwrap();
    }

    #[test]
    fn normal_motion_is_observed_and_deterministic() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, (1.0, 1.0), (1.0, 0.0), 10.0);
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.1).status,
            MotionStatus::Insufficient
        );
        observe(&mut tracker, 2, 1, (2.0, 1.0), (1.0, 0.0), 10.0);
        let first = estimate(&tracker.tracks()[0], 0.2);
        assert_eq!(first.status, MotionStatus::Observed);
        assert!((first.velocity.unwrap().0 - 10.0).abs() < 1e-5);
        assert_eq!(first.heading, Some((1.0, 0.0)));
        assert_eq!(first, estimate(&tracker.tracks()[0], 0.2));
    }

    #[test]
    fn stationary_and_reported_speed_disagreement_are_distinct() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, (1.0, 1.0), (1.0, 0.0), 0.0);
        observe(&mut tracker, 2, 1, (1.0, 1.0), (1.0, 0.0), 0.0);
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.2).status,
            MotionStatus::Stationary
        );
        observe(&mut tracker, 3, 1, (1.0, 1.0), (1.0, 0.0), 10.0);
        let result = estimate(&tracker.tracks()[0], 0.3);
        assert_eq!(result.status, MotionStatus::Uncertain);
        assert_eq!(result.reason, UncertaintyReason::ReportedMotionDisagrees);
    }

    #[test]
    fn abrupt_heading_change_is_uncertain() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, (1.0, 1.0), (1.0, 0.0), 10.0);
        observe(&mut tracker, 2, 1, (2.0, 1.0), (0.0, 1.0), 10.0);
        let result = estimate(&tracker.tracks()[0], 0.2);
        assert_eq!(result.status, MotionStatus::Uncertain);
        assert_eq!(result.reason, UncertaintyReason::HeadingChanged);
    }

    #[test]
    fn missing_gap_and_new_round_have_no_cross_boundary_velocity() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, (1.0, 1.0), (1.0, 0.0), 10.0);
        observe(&mut tracker, 2, 1, (2.0, 1.0), (1.0, 0.0), 10.0);
        let empty = OwnedSpatialInput {
            players: vec![],
            capture_tick: 3,
            simulation_time: 0.3,
            ..source_for_empty()
        };
        let input = OpponentInput::from_owned(&empty, tracker.sequence_marker()).unwrap();
        tracker.observe(&input).unwrap();
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.3).status,
            MotionStatus::Missing
        );
        observe(&mut tracker, 4, 1, (4.0, 1.0), (1.0, 0.0), 10.0);
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.4).status,
            MotionStatus::Insufficient
        );
        observe(&mut tracker, 6, 1, (6.0, 1.0), (1.0, 0.0), 10.0);
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.6).status,
            MotionStatus::Insufficient
        );
        observe(&mut tracker, 1, 2, (1.0, 1.0), (1.0, 0.0), 10.0);
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.1).status,
            MotionStatus::Insufficient
        );
    }

    fn source_for_empty() -> OwnedSpatialInput {
        OwnedSpatialInput {
            bounds: ArenaBounds {
                min: ArenaCoord { x: 0.0, y: 0.0 },
                max: ArenaCoord { x: 100.0, y: 100.0 },
            },
            generation: 1,
            capture_tick: 1,
            round_number: 1,
            simulation_time: 0.1,
            spans: vec![],
            players: vec![],
        }
    }

    #[test]
    fn stale_and_invalid_time_produce_no_estimate() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, (1.0, 1.0), (1.0, 0.0), 10.0);
        observe(&mut tracker, 2, 1, (2.0, 1.0), (1.0, 0.0), 10.0);
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.5).status,
            MotionStatus::Stale
        );
        assert_eq!(
            estimate(&tracker.tracks()[0], f64::NAN).status,
            MotionStatus::Invalid
        );
        assert_eq!(estimate(&tracker.tracks()[0], f64::INFINITY).velocity, None);
    }

    #[test]
    fn team_identity_reset_discards_prior_motion() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, (1.0, 1.0), (1.0, 0.0), 10.0);
        observe(&mut tracker, 2, 1, (2.0, 1.0), (1.0, 0.0), 10.0);
        let mut source = source_for_empty();
        source.capture_tick = 3;
        source.simulation_time = 0.3;
        source.players = vec![ArenaPlayerState {
            player_id: 7,
            team_id: 9,
            position: ArenaCoord { x: 3.0, y: 1.0 },
            direction: ArenaCoord { x: 1.0, y: 0.0 },
            speed: 10.0,
            face_index: 0,
            flags: 3,
            round_number: 1,
            last_turn_tick: 0,
            reserved: [0.3_f64.to_bits(), 0.0_f64.to_bits(), 0],
        }];
        let input = OpponentInput::from_owned(&source, tracker.sequence_marker()).unwrap();
        tracker.observe(&input).unwrap();
        assert_eq!(
            estimate(&tracker.tracks()[0], 0.3).status,
            MotionStatus::Insufficient
        );
        source.players[0].position.x = f32::NAN;
        assert!(OpponentInput::from_owned(&source, tracker.sequence_marker()).is_err());
    }

    #[test]
    #[ignore = "synthetic release benchmark, not live timing"]
    fn synthetic_64_track_benchmark() {
        let mut tracker = OpponentTracker::default();
        for tick in 1..=2 {
            let time = tick as f64 * 0.1;
            let mut source = source_for_empty();
            source.capture_tick = tick;
            source.simulation_time = time;
            source.players = (1..=64)
                .map(|id| ArenaPlayerState {
                    player_id: id,
                    team_id: 1,
                    position: ArenaCoord {
                        x: id as f32 + tick as f32,
                        y: 1.0,
                    },
                    direction: ArenaCoord { x: 1.0, y: 0.0 },
                    speed: 10.0,
                    face_index: 0,
                    flags: 3,
                    round_number: 1,
                    last_turn_tick: 0,
                    reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
                })
                .collect();
            let input = OpponentInput::from_owned(&source, tracker.sequence_marker()).unwrap();
            tracker.observe(&input).unwrap();
        }
        let start = std::time::Instant::now();
        let mut seen = 0;
        for _ in 0..10_000 {
            for track in tracker.tracks() {
                seen += usize::from(std::hint::black_box(
                    estimate(track, 0.2).velocity.is_some(),
                ));
            }
        }
        assert_eq!(seen, 640_000);
        let total_us = start.elapsed().as_secs_f64() * 1e6;
        println!(
            "STAGE5_MOTION tracks=64 iterations=10000 total_us={total_us:.3} mean_batch_us={:.3}",
            total_us / 10_000.0
        );
    }
}
