//! Bounded Stage 5 geometric threat evidence, never a native collision result.

use crate::{
    free_space::{FreeSpace, SpaceClass},
    observation::{ArenaCoord, MAX_OBSERVATION_PLAYERS},
    opponent_prediction::{PredictionSet, PredictionStatus, predict},
    opponent_tracker::Track,
    spatial_index::SpatialIndex,
    spatial_input::OwnedSpatialInput,
};

const HORIZONS: [f64; 3] = [0.05, 0.15, 0.3];
const CURRENT_PROXIMITY_UNITS: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreatLevel {
    /// Opponent envelope touches the current local-player vicinity only.
    PotentialProximity,
    /// Two opponent envelopes overlap at a sampled horizon.
    EnvelopeOverlap,
    /// Sampled envelopes are apart; no future safety claim follows.
    SeparatedHypotheses,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreatUncertainty {
    HypothesisOnly,
    MissingLocal,
    MissingPrediction,
    BoundaryInteraction,
    UnknownGeometry,
    OccupiedGeometry,
    StaleEvidence,
    InvalidEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceSource {
    PredictionAndCurrentLocal,
    OpponentEnvelopes,
    ConfirmedAvailableCells,
    Unavailable,
}

/// Qualitative evidence strength, not a calibrated probability of collision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceConfidence {
    ModelBased,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreatEvidence {
    pub player_id: u32,
    pub level: ThreatLevel,
    pub uncertainty: ThreatUncertainty,
    pub source: EvidenceSource,
    pub confidence: EvidenceConfidence,
    pub overlap_horizon_index: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreatError {
    Capacity,
    GeometryMismatch,
    InvalidInput,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreatReport {
    pub generation: u64,
    pub capture_tick: u64,
    pub local_present: bool,
    pub pairs_examined: usize,
    pub opponents: Vec<ThreatEvidence>,
}

fn unknown(player_id: u32, reason: ThreatUncertainty) -> ThreatEvidence {
    ThreatEvidence {
        player_id,
        level: ThreatLevel::Unknown,
        uncertainty: reason,
        source: EvidenceSource::Unavailable,
        confidence: EvidenceConfidence::Unavailable,
        overlap_horizon_index: None,
    }
}

fn geometry_for_prediction(
    prediction: &PredictionSet,
    index: &SpatialIndex<'_>,
    space: &FreeSpace,
) -> Result<(), ThreatUncertainty> {
    if !space.rim_verified {
        return Err(ThreatUncertainty::UnknownGeometry);
    }
    for sample in &prediction.samples {
        if !matches!(
            sample.status,
            PredictionStatus::StraightHypothesis | PredictionStatus::StationaryHypothesis
        ) {
            return Err(match sample.status {
                PredictionStatus::BoundaryInteraction => ThreatUncertainty::BoundaryInteraction,
                PredictionStatus::UnknownGeometry => ThreatUncertainty::UnknownGeometry,
                PredictionStatus::Stale => ThreatUncertainty::StaleEvidence,
                PredictionStatus::Invalid => ThreatUncertainty::InvalidEvidence,
                _ => ThreatUncertainty::MissingPrediction,
            });
        }
        let (Some((x, y)), Some(radius)) = (sample.center, sample.radius) else {
            return Err(ThreatUncertainty::MissingPrediction);
        };
        if !x.is_finite()
            || !y.is_finite()
            || !radius.is_finite()
            || radius < 0.0
            || x.abs() > f64::from(f32::MAX)
            || y.abs() > f64::from(f32::MAX)
        {
            return Err(ThreatUncertainty::InvalidEvidence);
        }
        let Some((cx, cy)) = index.cell_at(ArenaCoord {
            x: x as f32,
            y: y as f32,
        }) else {
            return Err(ThreatUncertainty::UnknownGeometry);
        };
        match space.cell(cx, cy) {
            Some(SpaceClass::ConfirmedOccupied) => return Err(ThreatUncertainty::OccupiedGeometry),
            Some(SpaceClass::Unknown) | None => return Err(ThreatUncertainty::UnknownGeometry),
            Some(SpaceClass::ConfirmedAvailable) => {}
        }
        let Some((lo, hi)) = index.cell_rect(cx, cy) else {
            return Err(ThreatUncertainty::InvalidEvidence);
        };
        // Verify the entire diagnostic disk stays in one confirmed-available
        // cell. Crossing cells is conservatively unknown, even if neighbors
        // might be free; this does not certify the path to that disk.
        if x - radius <= f64::from(lo.x)
            || x + radius >= f64::from(hi.x)
            || y - radius <= f64::from(lo.y)
            || y + radius >= f64::from(hi.y)
        {
            return Err(ThreatUncertainty::UnknownGeometry);
        }
    }
    Ok(())
}

/// Analyze at most 64 opponent tracks and 2,016 pairs at three horizons.
/// Every prediction is recomputed at the input's simulation time. No action
/// or definitive collision/safety result is produced.
pub fn analyze(
    input: &OwnedSpatialInput,
    index: &SpatialIndex<'_>,
    space: &FreeSpace,
    tracks: &[Track],
) -> Result<ThreatReport, ThreatError> {
    if tracks.len() > MAX_OBSERVATION_PLAYERS || input.players.len() > MAX_OBSERVATION_PLAYERS {
        return Err(ThreatError::Capacity);
    }
    if !index.matches(input) || !space.matches(index) {
        return Err(ThreatError::GeometryMismatch);
    }
    if input.generation == 0 || input.capture_tick == 0 || !input.simulation_time.is_finite() {
        return Err(ThreatError::InvalidInput);
    }
    let mut locals = input
        .players
        .iter()
        .filter(|p| p.is_local() && p.is_alive());
    let first_local = locals.next();
    let local = if locals.next().is_none() {
        first_local
    } else {
        None
    };
    let mut predictions: [Option<PredictionSet>; MAX_OBSERVATION_PLAYERS] =
        [None; MAX_OBSERVATION_PLAYERS];
    let mut results = Vec::with_capacity(tracks.len());
    for (i, track) in tracks.iter().enumerate() {
        if track.player_id == 0
            || tracks[..i]
                .iter()
                .any(|other| other.player_id == track.player_id)
        {
            return Err(ThreatError::InvalidInput);
        }
        let latest = track.samples().last();
        let current = input.players.iter().find(|p| {
            p.player_id == track.player_id && p.is_alive() && p.is_active() && !p.is_local()
        });
        if track.is_missing()
            || latest.is_some_and(|last| last.team_id != track.team_id)
            || latest.zip(current).is_none_or(|(last, player)| {
                last.player_id != player.player_id
                    || last.team_id != player.team_id
                    || last.position != player.position
                    || last.sampled_at_seconds.to_bits()
                        != f64::from_bits(player.reserved[0]).to_bits()
            })
        {
            results.push(unknown(track.player_id, ThreatUncertainty::StaleEvidence));
            continue;
        }
        let prediction =
            crate::route_trace::timed(crate::route_trace::Stage::OpponentPrediction, || {
                predict(track, input.simulation_time, Some(input.bounds), HORIZONS)
            })
            .map_err(|_| ThreatError::InvalidInput)?;
        match geometry_for_prediction(&prediction, index, space) {
            Err(reason) => results.push(unknown(track.player_id, reason)),
            Ok(()) => {
                predictions[i] = Some(prediction);
                results.push(ThreatEvidence {
                    player_id: track.player_id,
                    level: ThreatLevel::SeparatedHypotheses,
                    uncertainty: if local.is_some() {
                        ThreatUncertainty::HypothesisOnly
                    } else {
                        ThreatUncertainty::MissingLocal
                    },
                    source: EvidenceSource::ConfirmedAvailableCells,
                    confidence: EvidenceConfidence::ModelBased,
                    overlap_horizon_index: None,
                });
            }
        }
    }
    let mut pairs_examined = 0;
    for i in 0..tracks.len() {
        let Some(a) = predictions[i] else { continue };
        if let Some(local) = local {
            let lx = f64::from(local.position.x);
            let ly = f64::from(local.position.y);
            if !lx.is_finite() || !ly.is_finite() {
                results[i] = unknown(tracks[i].player_id, ThreatUncertainty::InvalidEvidence);
            } else if results[i].level == ThreatLevel::SeparatedHypotheses
                && a.samples.iter().any(|sample| {
                    let (x, y) = sample.center.unwrap();
                    (x - lx).hypot(y - ly) <= sample.radius.unwrap() + CURRENT_PROXIMITY_UNITS
                })
            {
                results[i].level = ThreatLevel::PotentialProximity;
                results[i].source = EvidenceSource::PredictionAndCurrentLocal;
            }
        }
        for (j, prediction) in predictions
            .iter()
            .enumerate()
            .take(tracks.len())
            .skip(i + 1)
        {
            let Some(b) = *prediction else { continue };
            pairs_examined += 1;
            for horizon in 0..HORIZONS.len() {
                let (ax, ay) = a.samples[horizon].center.unwrap();
                let (bx, by) = b.samples[horizon].center.unwrap();
                if (ax - bx).hypot(ay - by)
                    <= a.samples[horizon].radius.unwrap() + b.samples[horizon].radius.unwrap()
                {
                    let (left, right) = results.split_at_mut(j);
                    for result in [&mut left[i], &mut right[0]] {
                        result.level = ThreatLevel::EnvelopeOverlap;
                        result.source = EvidenceSource::OpponentEnvelopes;
                        result.overlap_horizon_index.get_or_insert(horizon as u8);
                    }
                    break;
                }
            }
        }
    }
    Ok(ThreatReport {
        generation: input.generation,
        capture_tick: input.capture_tick,
        local_present: local.is_some(),
        pairs_examined,
        opponents: results,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaBounds, ArenaPlayerState, ArenaWallSegment},
        opponent_input::OpponentInput,
        opponent_tracker::OpponentTracker,
        spatial_index::IndexConfig,
        spatial_input::{CollisionKnowledge, OwnedSpan},
    };

    fn point(x: f32, y: f32) -> ArenaCoord {
        ArenaCoord { x, y }
    }

    fn rim(min: f32, max: f32) -> Vec<OwnedSpan> {
        let corners = [
            point(min, min),
            point(max, min),
            point(max, max),
            point(min, max),
        ];
        (0..4)
            .map(|i| OwnedSpan {
                geometry: ArenaWallSegment {
                    start: corners[i],
                    end: corners[(i + 1) % 4],
                    height: 1.0,
                    obstacle: 1,
                    owner_id: 0,
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: (i + 1) as u64,
                },
                collision: CollisionKnowledge::KnownRim,
            })
            .collect()
    }

    fn fixture(xs: &[f32], local_x: Option<f32>, rim_min: f32) -> (OwnedSpatialInput, Vec<Track>) {
        let mut tracker = OpponentTracker::default();
        let mut current = None;
        for tick in 1..=2 {
            let time = tick as f64 * 0.1;
            let mut players: Vec<_> = xs
                .iter()
                .enumerate()
                .map(|(i, &x)| ArenaPlayerState {
                    player_id: (i + 1) as u32,
                    team_id: 1,
                    position: point(x + tick as f32 - 2.0, 45.0),
                    direction: point(1.0, 0.0),
                    speed: 10.0,
                    face_index: 0,
                    flags: 3,
                    round_number: 1,
                    last_turn_tick: 0,
                    reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
                })
                .collect();
            if let Some(x) = local_x {
                players.push(ArenaPlayerState {
                    player_id: 100,
                    team_id: 2,
                    position: point(x, 45.0),
                    direction: point(1.0, 0.0),
                    speed: 0.0,
                    face_index: 0,
                    flags: 0xb,
                    round_number: 1,
                    last_turn_tick: 0,
                    reserved: [time.to_bits(), 0.0_f64.to_bits(), 0],
                });
            }
            let source = OwnedSpatialInput {
                bounds: ArenaBounds {
                    min: point(0.0, 0.0),
                    max: point(100.0, 100.0),
                },
                generation: 1,
                capture_tick: tick,
                round_number: 1,
                simulation_time: time,
                spans: rim(rim_min, 100.0 - rim_min),
                players,
            };
            let input = OpponentInput::from_owned(&source, tracker.sequence_marker()).unwrap();
            tracker.observe(&input).unwrap();
            current = Some(source);
        }
        (current.unwrap(), tracker.tracks().to_vec())
    }

    fn run(input: &OwnedSpatialInput, tracks: &[Track]) -> ThreatReport {
        let index = SpatialIndex::build(
            input,
            IndexConfig {
                cell_size: 20.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(input, &index).unwrap();
        analyze(input, &index, &space, tracks).unwrap()
    }

    #[test]
    fn proximity_overlap_and_separation_are_hypothesis_only() {
        let (input, tracks) = fixture(&[30.0, 30.5, 50.0], Some(31.0), 0.0);
        let report = run(&input, &tracks);
        assert_eq!(report.pairs_examined, 3);
        assert_eq!(report.opponents[0].level, ThreatLevel::EnvelopeOverlap);
        assert_eq!(
            report.opponents[0].confidence,
            EvidenceConfidence::ModelBased
        );
        assert_eq!(report.opponents[1].level, ThreatLevel::EnvelopeOverlap);
        assert_eq!(report.opponents[2].level, ThreatLevel::SeparatedHypotheses);
        assert_eq!(
            report.opponents[0].uncertainty,
            ThreatUncertainty::HypothesisOnly
        );
        assert_eq!(report, run(&input, &tracks));
        let (input, tracks) = fixture(&[30.0], Some(31.0), 0.0);
        assert_eq!(
            run(&input, &tracks).opponents[0].level,
            ThreatLevel::PotentialProximity
        );
    }

    #[test]
    fn missing_local_does_not_claim_self_proximity() {
        let (input, tracks) = fixture(&[30.0], None, 0.0);
        let report = run(&input, &tracks);
        assert!(!report.local_present);
        assert_eq!(
            report.opponents[0].uncertainty,
            ThreatUncertainty::MissingLocal
        );
    }

    #[test]
    fn unknown_trail_and_incomplete_rim_remain_unknown() {
        let (mut input, tracks) = fixture(&[30.0], Some(31.0), 0.0);
        input.spans.push(OwnedSpan {
            geometry: ArenaWallSegment {
                start: point(31.0, 42.0),
                end: point(31.0, 48.0),
                height: 0.0,
                obstacle: 0,
                owner_id: 1,
                team_id: 1,
                creation_tick: 0,
                segment_id: 5,
            },
            collision: CollisionKnowledge::UnknownTrail,
        });
        assert_eq!(
            run(&input, &tracks).opponents[0].uncertainty,
            ThreatUncertainty::UnknownGeometry
        );
        assert_eq!(
            run(&input, &tracks).opponents[0].confidence,
            EvidenceConfidence::Unavailable
        );
        input.spans.remove(0);
        assert_eq!(
            run(&input, &tracks).opponents[0].uncertainty,
            ThreatUncertainty::UnknownGeometry
        );
    }

    #[test]
    fn occupied_geometry_and_boundary_interaction_are_uncertain() {
        let (input, tracks) = fixture(&[20.5], Some(50.0), 20.0);
        assert_eq!(
            run(&input, &tracks).opponents[0].uncertainty,
            ThreatUncertainty::OccupiedGeometry
        );
        let (input, tracks) = fixture(&[99.0], Some(50.0), 0.0);
        assert_eq!(
            run(&input, &tracks).opponents[0].uncertainty,
            ThreatUncertainty::BoundaryInteraction
        );
    }

    #[test]
    fn stale_track_and_missing_prediction_are_unknown() {
        let (mut input, tracks) = fixture(&[30.0], Some(50.0), 0.0);
        input.simulation_time = 1.0;
        assert_eq!(
            run(&input, &tracks).opponents[0].uncertainty,
            ThreatUncertainty::StaleEvidence
        );
        let (input, mut tracks) = fixture(&[30.0], Some(50.0), 0.0);
        tracks[0].player_id = 999;
        assert_eq!(
            run(&input, &tracks).opponents[0].uncertainty,
            ThreatUncertainty::StaleEvidence
        );
        let (input, tracks) = fixture(&[30.0], Some(50.0), 0.0);
        let mut single = tracks.clone();
        single[0].team_id = 9;
        assert_eq!(
            run(&input, &single).opponents[0].uncertainty,
            ThreatUncertainty::StaleEvidence
        );
    }

    #[test]
    fn maximum_opponents_and_mismatched_geometry_are_bounded() {
        let xs = vec![30.0; MAX_OBSERVATION_PLAYERS];
        let (input, tracks) = fixture(&xs, None, 0.0);
        let report = run(&input, &tracks);
        assert_eq!(report.opponents.len(), 64);
        assert_eq!(report.pairs_examined, 2_016);
        let mut altered = input.clone();
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 20.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        altered.capture_tick += 1;
        assert_eq!(
            analyze(&altered, &index, &space, &tracks),
            Err(ThreatError::GeometryMismatch)
        );
    }

    #[test]
    #[ignore = "synthetic release benchmark, not live timing"]
    fn synthetic_64_opponent_benchmark() {
        let xs = vec![30.0; MAX_OBSERVATION_PLAYERS];
        let (input, tracks) = fixture(&xs, None, 0.0);
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 20.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        let start = std::time::Instant::now();
        for _ in 0..1_000 {
            std::hint::black_box(analyze(&input, &index, &space, &tracks).unwrap());
        }
        let total_us = start.elapsed().as_secs_f64() * 1e6;
        println!(
            "STAGE5_THREAT tracks=64 iterations=1000 pairs=2016 total_us={total_us:.3} mean_us={:.3}",
            total_us / 1_000.0
        );
    }
}
