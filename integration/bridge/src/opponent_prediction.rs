//! Stage 4 bounded position hypotheses. No collision or safety classification.

use crate::{
    observation::ArenaBounds,
    opponent_motion::{MotionStatus, estimate},
    opponent_tracker::Track,
};

pub const MAX_PREDICTIONS: usize = 3;
pub const MAX_HORIZON_SECONDS: f64 = 0.5;
const MIN_HORIZON_SECONDS: f64 = 0.001;
const BASE_RADIUS: f64 = 0.05;
const AGE_LIMIT_SECONDS: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredictionStatus {
    /// Bounded straight-line center and growing envelope; geometry is bounds-only.
    StraightHypothesis,
    StationaryHypothesis,
    UnknownMotion,
    Missing,
    Stale,
    Invalid,
    UnknownGeometry,
    BoundaryInteraction,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PredictionSample {
    pub horizon_seconds: f64,
    pub status: PredictionStatus,
    /// None when a numeric hypothesis is unsupported.
    pub center: Option<(f64, f64)>,
    /// A conservative diagnostic envelope, not a calibrated coverage bound.
    pub radius: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredictionError {
    InvalidHorizons,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PredictionSet {
    pub player_id: u32,
    pub samples: [PredictionSample; MAX_PREDICTIONS],
}

fn valid_bounds(bounds: ArenaBounds) -> bool {
    [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
        .into_iter()
        .all(f32::is_finite)
        && bounds.min.x < bounds.max.x
        && bounds.min.y < bounds.max.y
}

/// Returns exactly three deterministic short-horizon hypotheses. `bounds`
/// are only a coarse outer rectangle; unknown rim/trail geometry remains unknown.
pub fn predict(
    track: &Track,
    now_seconds: f64,
    bounds: Option<ArenaBounds>,
    horizons: [f64; MAX_PREDICTIONS],
) -> Result<PredictionSet, PredictionError> {
    if horizons
        .iter()
        .any(|&h| !h.is_finite() || !(MIN_HORIZON_SECONDS..=MAX_HORIZON_SECONDS).contains(&h))
        || !horizons.windows(2).all(|pair| pair[0] < pair[1])
    {
        return Err(PredictionError::InvalidHorizons);
    }
    let motion = crate::route_trace::timed(crate::route_trace::Stage::OpponentMotion, || {
        estimate(track, now_seconds)
    });
    let latest = track.samples().last();
    let base = match motion.status {
        MotionStatus::Observed => PredictionStatus::StraightHypothesis,
        MotionStatus::Stationary => PredictionStatus::StationaryHypothesis,
        MotionStatus::Missing => PredictionStatus::Missing,
        MotionStatus::Stale => PredictionStatus::Stale,
        MotionStatus::Invalid => PredictionStatus::Invalid,
        MotionStatus::Uncertain | MotionStatus::Insufficient => PredictionStatus::UnknownMotion,
    };
    let samples = horizons.map(|horizon_seconds| {
        let mut sample = PredictionSample {
            horizon_seconds,
            status: base,
            center: None,
            radius: None,
        };
        if !matches!(
            base,
            PredictionStatus::StraightHypothesis | PredictionStatus::StationaryHypothesis
        ) {
            return sample;
        }
        let Some(bounds) = bounds.filter(|&b| valid_bounds(b)) else {
            sample.status = PredictionStatus::UnknownGeometry;
            return sample;
        };
        let Some(latest) = latest else {
            sample.status = PredictionStatus::Invalid;
            return sample;
        };
        if track.is_missing()
            || !now_seconds.is_finite()
            || !latest.sampled_at_seconds.is_finite()
            || !latest.position.x.is_finite()
            || !latest.position.y.is_finite()
            || !latest.speed.is_finite()
            || latest.speed < 0.0
        {
            sample.status = PredictionStatus::Invalid;
            return sample;
        }
        let age = now_seconds - latest.sampled_at_seconds;
        if !age.is_finite() || age < -1e-6 || age > AGE_LIMIT_SECONDS {
            sample.status = PredictionStatus::Stale;
            return sample;
        }
        let Some((vx, vy)) = motion.velocity else {
            sample.status = PredictionStatus::Invalid;
            return sample;
        };
        let speed = vx.hypot(vy);
        if !vx.is_finite() || !vy.is_finite() || !speed.is_finite() {
            sample.status = PredictionStatus::Invalid;
            return sample;
        }
        // This is a finite, capped straight-line hypothesis, not an assertion
        // that the opponent will actually continue straight or remain still.
        let elapsed = horizon_seconds + age.max(0.0);
        let x = f64::from(latest.position.x) + vx * elapsed;
        let y = f64::from(latest.position.y) + vy * elapsed;
        let radius =
            BASE_RADIUS * (1.0 + elapsed) + (speed + f64::from(latest.speed)) * elapsed * 0.5;
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0.0 {
            sample.status = PredictionStatus::Invalid;
            return sample;
        }
        if x - radius <= f64::from(bounds.min.x)
            || x + radius >= f64::from(bounds.max.x)
            || y - radius <= f64::from(bounds.min.y)
            || y + radius >= f64::from(bounds.max.y)
        {
            sample.status = PredictionStatus::BoundaryInteraction;
            return sample;
        }
        sample.center = Some((x, y));
        sample.radius = Some(radius);
        sample
    });
    Ok(PredictionSet {
        player_id: track.player_id,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaCoord, ArenaPlayerState},
        opponent_input::OpponentInput,
        opponent_tracker::OpponentTracker,
        spatial_input::OwnedSpatialInput,
    };

    fn bounds() -> ArenaBounds {
        ArenaBounds {
            min: ArenaCoord { x: 0.0, y: 0.0 },
            max: ArenaCoord { x: 100.0, y: 100.0 },
        }
    }

    fn observe(tracker: &mut OpponentTracker, tick: u64, generation: u64, x: f32, speed: f32) {
        let time = tick as f64 * 0.1;
        let source = OwnedSpatialInput {
            bounds: bounds(),
            generation,
            capture_tick: tick,
            round_number: generation as u32,
            simulation_time: time,
            spans: vec![],
            players: vec![ArenaPlayerState {
                player_id: 7,
                team_id: 2,
                position: ArenaCoord { x, y: 50.0 },
                direction: ArenaCoord { x: 1.0, y: 0.0 },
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

    fn forecast(tracker: &OpponentTracker, now: f64, arena: Option<ArenaBounds>) -> PredictionSet {
        let track = &tracker.tracks()[0];
        predict(track, now, arena, [0.05, 0.15, 0.3]).unwrap()
    }

    #[test]
    fn straight_envelopes_grow_without_claiming_safety() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, 40.0, 10.0);
        observe(&mut tracker, 2, 1, 41.0, 10.0);
        let result = forecast(&tracker, 0.2, Some(bounds()));
        assert!(
            result
                .samples
                .iter()
                .all(|s| s.status == PredictionStatus::StraightHypothesis)
        );
        assert!(result.samples[0].center.unwrap().0 < result.samples[1].center.unwrap().0);
        assert!(result.samples[0].radius.unwrap() < result.samples[1].radius.unwrap());
        assert_eq!(result, forecast(&tracker, 0.2, Some(bounds())));
    }

    #[test]
    fn stationary_is_hypothesis_with_nonzero_uncertainty() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, 40.0, 0.0);
        observe(&mut tracker, 2, 1, 40.0, 0.0);
        let result = forecast(&tracker, 0.2, Some(bounds()));
        assert_eq!(
            result.samples[0].status,
            PredictionStatus::StationaryHypothesis
        );
        assert!(result.samples[0].radius.unwrap() > 0.0);
    }

    #[test]
    fn boundary_and_unknown_geometry_never_return_clipped_center() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, 98.0, 10.0);
        observe(&mut tracker, 2, 1, 99.0, 10.0);
        let result = forecast(&tracker, 0.2, Some(bounds()));
        assert_eq!(
            result.samples[0].status,
            PredictionStatus::BoundaryInteraction
        );
        assert_eq!(result.samples[0].center, None);
        let unknown = forecast(&tracker, 0.2, None);
        assert_eq!(unknown.samples[0].status, PredictionStatus::UnknownGeometry);
        assert_eq!(unknown.samples[0].center, None);
    }

    #[test]
    fn uncertain_insufficient_stale_missing_and_reset_are_explicit() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, 40.0, 10.0);
        assert_eq!(
            forecast(&tracker, 0.1, Some(bounds())).samples[0].status,
            PredictionStatus::UnknownMotion
        );
        observe(&mut tracker, 2, 1, 41.0, 100.0);
        assert_eq!(
            forecast(&tracker, 0.2, Some(bounds())).samples[0].status,
            PredictionStatus::UnknownMotion
        );
        assert_eq!(
            forecast(&tracker, 0.5, Some(bounds())).samples[0].status,
            PredictionStatus::Stale
        );
        observe(&mut tracker, 1, 2, 40.0, 10.0);
        assert_eq!(
            forecast(&tracker, 0.1, Some(bounds())).samples[0].status,
            PredictionStatus::UnknownMotion
        );
        let missing = OwnedSpatialInput {
            bounds: bounds(),
            generation: 2,
            capture_tick: 2,
            round_number: 2,
            simulation_time: 0.2,
            spans: vec![],
            players: vec![],
        };
        let input = OpponentInput::from_owned(&missing, tracker.sequence_marker()).unwrap();
        tracker.observe(&input).unwrap();
        assert_eq!(
            forecast(&tracker, 0.2, Some(bounds())).samples[0].status,
            PredictionStatus::Missing
        );
    }

    #[test]
    fn invalid_horizons_and_numerical_inputs_are_rejected() {
        let mut tracker = OpponentTracker::default();
        observe(&mut tracker, 1, 1, 40.0, 10.0);
        observe(&mut tracker, 2, 1, 41.0, 10.0);
        let track = &tracker.tracks()[0];
        assert_eq!(
            predict(track, 0.2, Some(bounds()), [0.1, 0.1, 0.2]),
            Err(PredictionError::InvalidHorizons)
        );
        assert_eq!(
            predict(track, 0.2, Some(bounds()), [0.1, 0.2, 1.0]),
            Err(PredictionError::InvalidHorizons)
        );
        assert_eq!(
            predict(track, 0.2, Some(bounds()), [0.1, f64::NAN, 0.3]),
            Err(PredictionError::InvalidHorizons)
        );
        let invalid = predict(track, f64::INFINITY, Some(bounds()), [0.05, 0.15, 0.3]).unwrap();
        assert_eq!(invalid.samples[0].status, PredictionStatus::Invalid);
    }

    #[test]
    #[ignore = "synthetic release benchmark, not live timing"]
    fn synthetic_64_prediction_benchmark() {
        let mut tracker = OpponentTracker::default();
        for tick in 1..=2 {
            let time = tick as f64 * 0.1;
            let source = OwnedSpatialInput {
                bounds: bounds(),
                generation: 1,
                capture_tick: tick,
                round_number: 1,
                simulation_time: time,
                spans: vec![],
                players: (1..=64)
                    .map(|id| ArenaPlayerState {
                        player_id: id,
                        team_id: 1,
                        position: ArenaCoord {
                            x: 20.0 + tick as f32,
                            y: 50.0,
                        },
                        direction: ArenaCoord { x: 1.0, y: 0.0 },
                        speed: 10.0,
                        face_index: 0,
                        flags: 3,
                        round_number: 1,
                        last_turn_tick: 0,
                        reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
                    })
                    .collect(),
            };
            let input = OpponentInput::from_owned(&source, tracker.sequence_marker()).unwrap();
            tracker.observe(&input).unwrap();
        }
        let start = std::time::Instant::now();
        let mut count = 0;
        for _ in 0..10_000 {
            for track in tracker.tracks() {
                let result = predict(track, 0.2, Some(bounds()), [0.05, 0.15, 0.3]).unwrap();
                count += usize::from(std::hint::black_box(result.samples[0].center.is_some()));
            }
        }
        assert_eq!(count, 640_000);
        let total_us = start.elapsed().as_secs_f64() * 1e6;
        println!(
            "STAGE5_PREDICTION tracks=64 iterations=10000 total_us={total_us:.3} mean_batch_us={:.3}",
            total_us / 10_000.0
        );
    }
}
