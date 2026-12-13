//! Phase 6 Stage 4: bounded diagnostic terms; no ranking or action output.

use crate::{
    free_space::{FreeSpace, SpaceError},
    opponent_input::LocalState,
    opponent_threat::{self, ThreatLevel, ThreatUncertainty},
    opponent_tracker::Track,
    reachability::{Reachability, ReachabilityConfig, ReachabilityError},
    route_candidates::{CandidateSet, MAX_CANDIDATES, MAX_STEPS},
    route_escape::{self, EscapeReport, ExitConclusion},
    route_input::{EvidenceIdentity, RouteFrame},
    spatial_index::{IndexConfig, IndexError, SpatialIndex},
    territory::{CellInfluence, TerritoryConfig, TerritoryError, TerritoryEstimate},
};

pub const MAX_SCORE_OPERATIONS: usize = 32_768;
const MAX_CELLS: usize = 4096;
const MAX_PLAYERS: usize = 64;

/// Provenance supplied with the Stage 5 tracking history. The scorer verifies
/// exact snapshot identity and Phase 5 independently checks current samples.
pub struct TrackedEvidence<'a> {
    pub identity: EvidenceIdentity,
    pub tracks: &'a [Track],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermState {
    Known,
    Missing,
    Uncertain,
    SkippedBudget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoreTerms {
    pub candidate_index: u8,
    pub distance_steps: u8,
    pub confirmed_onward_branches: u8,
    pub reachable_cells: u16,
    pub route_distance: i32,
    pub escape_options: i32,
    pub reachable_coverage: i32,
    /// Geometric influence at endpoint, not ownership or safety.
    pub territory_influence: Option<i32>,
    pub territory_state: TermState,
    /// Global sampled opponent evidence, not route-specific risk.
    pub opponent_threat: Option<i32>,
    pub opponent_state: TermState,
    /// None when any required evidence is missing, uncertain or skipped.
    pub complete_total: Option<i64>,
}

#[derive(Debug)]
pub struct ScoreReport {
    pub identity: EvidenceIdentity,
    pub operation_count: usize,
    pub territory_skipped: bool,
    pub rows: Vec<ScoreTerms>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreError {
    EvidenceMismatch,
    InvalidCandidate,
    InvalidEvidence,
    IncompleteGeometry,
    Capacity,
    OperationLimit,
    AllocationFailed,
}

fn reserve(used: &mut usize, amount: usize, limit: usize) -> Result<(), ScoreError> {
    *used = used.checked_add(amount).ok_or(ScoreError::OperationLimit)?;
    if *used > limit.min(MAX_SCORE_OPERATIONS) {
        return Err(ScoreError::OperationLimit);
    }
    Ok(())
}

fn opponent_term(
    frame: &RouteFrame,
    evidence: Option<&TrackedEvidence<'_>>,
    index: &SpatialIndex<'_>,
    space: &FreeSpace,
    used: &mut usize,
    limit: usize,
) -> Result<(Option<i32>, TermState), ScoreError> {
    let Some(evidence) = evidence else {
        return Ok((None, TermState::Missing));
    };
    if evidence.identity != frame.identity() {
        return Err(ScoreError::EvidenceMismatch);
    }
    if evidence.tracks.len() > MAX_PLAYERS {
        return Err(ScoreError::Capacity);
    }
    let input = frame.geometry();
    let mut active = [0_u32; MAX_PLAYERS];
    let mut active_count = 0;
    for player in input
        .players
        .iter()
        .filter(|p| p.is_alive() && p.is_active() && !p.is_local())
    {
        active[active_count] = player.player_id;
        active_count += 1;
    }
    if active_count != evidence.tracks.len() {
        return Ok((None, TermState::Missing));
    }
    if active[..active_count]
        .iter()
        .any(|id| !evidence.tracks.iter().any(|track| track.player_id == *id))
    {
        return Ok((None, TermState::Missing));
    }
    let pairs = evidence
        .tracks
        .len()
        .checked_mul(evidence.tracks.len().saturating_sub(1))
        .and_then(|n| n.checked_div(2))
        .and_then(|n| n.checked_mul(3))
        .ok_or(ScoreError::Capacity)?;
    let work = pairs
        .checked_add(
            evidence
                .tracks
                .len()
                .checked_mul(3)
                .ok_or(ScoreError::Capacity)?,
        )
        .ok_or(ScoreError::Capacity)?;
    reserve(used, work, limit)?;
    let report = crate::route_trace::timed(crate::route_trace::Stage::OpponentThreat, || {
        opponent_threat::analyze(input, index, space, evidence.tracks)
    })
    .map_err(|error| match error {
        opponent_threat::ThreatError::Capacity => ScoreError::Capacity,
        _ => ScoreError::InvalidEvidence,
    })?;
    if report.generation != frame.identity().key.generation
        || report.capture_tick != frame.identity().key.capture_tick
        || !report.local_present
        || report.opponents.len() != active_count
    {
        return Err(ScoreError::EvidenceMismatch);
    }
    if report.opponents.is_empty() {
        return Ok((Some(0), TermState::Known));
    }
    let mut penalty = 0_i32;
    for threat in report.opponents {
        if threat.uncertainty != ThreatUncertainty::HypothesisOnly
            || threat.level == ThreatLevel::Unknown
        {
            return Ok((None, TermState::Uncertain));
        }
        let cost = match threat.level {
            ThreatLevel::SeparatedHypotheses => -1,
            ThreatLevel::PotentialProximity => -3,
            ThreatLevel::EnvelopeOverlap => -5,
            ThreatLevel::Unknown => unreachable!(),
        };
        penalty = penalty.checked_add(cost).ok_or(ScoreError::Capacity)?;
    }
    Ok((Some(penalty), TermState::Known))
}

fn territory_term(
    estimate: Option<&TerritoryEstimate>,
    endpoint: (usize, usize),
    local_id: u32,
) -> (Option<i32>, TermState) {
    let Some(estimate) = estimate else {
        return (None, TermState::SkippedBudget);
    };
    match estimate.cell(endpoint.0, endpoint.1) {
        Some(CellInfluence::Player(id)) if id == local_id => (Some(1), TermState::Known),
        Some(CellInfluence::Player(_)) => (Some(-1), TermState::Known),
        Some(CellInfluence::Contested) => (Some(0), TermState::Known),
        Some(CellInfluence::Unknown | CellInfluence::Occupied | CellInfluence::Unassigned)
        | None => (None, TermState::Uncertain),
    }
}

fn score_with_limit(
    frame: &RouteFrame,
    candidates: &CandidateSet,
    escape: &EscapeReport,
    tracked: Option<&TrackedEvidence<'_>>,
    limit: usize,
) -> Result<ScoreReport, ScoreError> {
    let identity = frame.identity();
    if candidates.evidence != identity || escape.evidence != identity {
        return Err(ScoreError::EvidenceMismatch);
    }
    if tracked.is_some_and(|evidence| evidence.identity != identity) {
        return Err(ScoreError::EvidenceMismatch);
    }
    let verified = crate::route_trace::timed(crate::route_trace::Stage::EscapeRevalidation, || {
        route_escape::analyze(frame, candidates)
    })
    .map_err(|error| match error {
        route_escape::EscapeError::Capacity | route_escape::EscapeError::OperationLimit => {
            ScoreError::Capacity
        }
        route_escape::EscapeError::AllocationFailed => ScoreError::AllocationFailed,
        route_escape::EscapeError::EvidenceMismatch => ScoreError::EvidenceMismatch,
        _ => ScoreError::InvalidEvidence,
    })?;
    if escape.visits != verified.visits
        || escape.regions != verified.regions
        || escape.candidates != verified.candidates
    {
        return Err(ScoreError::EvidenceMismatch);
    }
    let count = candidates.candidates.len();
    if count == 0 || count != escape.candidates.len() {
        return Err(ScoreError::InvalidEvidence);
    }
    if count > MAX_CANDIDATES || frame.geometry().players.len() > MAX_PLAYERS {
        return Err(ScoreError::Capacity);
    }
    let local_id = match frame.local() {
        LocalState::Present(id) => id,
        _ => return Err(ScoreError::InvalidEvidence),
    };
    let input = frame.geometry();
    let config = IndexConfig::default();
    let index = crate::route_trace::timed(crate::route_trace::Stage::SpatialIndex, || {
        SpatialIndex::build(input, config)
    })
    .map_err(|error| match error {
        IndexError::TooManyCells | IndexError::TooManyReferences => ScoreError::Capacity,
        IndexError::AllocationFailed => ScoreError::AllocationFailed,
        _ => ScoreError::InvalidEvidence,
    })?;
    let (width, height) = index.dimensions();
    let cells = width.checked_mul(height).ok_or(ScoreError::Capacity)?;
    if cells == 0 || cells > MAX_CELLS {
        return Err(ScoreError::Capacity);
    }
    if identity.grid_cell_size_bits != config.cell_size.to_bits()
        || identity.grid_width != width
        || identity.grid_height != height
        || identity.grid_references != index.reference_count()
    {
        return Err(ScoreError::EvidenceMismatch);
    }
    let space = crate::route_trace::timed(crate::route_trace::Stage::FreeSpace, || {
        FreeSpace::analyze(input, &index)
    })
    .map_err(|error| match error {
        SpaceError::AllocationFailed => ScoreError::AllocationFailed,
        _ => ScoreError::InvalidEvidence,
    })?;
    if !space.rim_verified {
        return Err(ScoreError::IncompleteGeometry);
    }
    let reach = crate::route_trace::timed(crate::route_trace::Stage::Reachability, || {
        Reachability::analyze(input, &index, &space, &[], ReachabilityConfig::default())
    })
    .map_err(|error| match error {
        ReachabilityError::AllocationFailed => ScoreError::AllocationFailed,
        ReachabilityError::TooManyCells
        | ReachabilityError::TooManyRegions
        | ReachabilityError::TooManySeeds => ScoreError::Capacity,
        _ => ScoreError::InvalidEvidence,
    })?;
    let mut used = 0_usize;
    // Reserve a deterministic upper bound for per-candidate term work.
    reserve(
        &mut used,
        count
            .checked_mul(MAX_STEPS + 1)
            .ok_or(ScoreError::Capacity)?,
        limit,
    )?;
    let territory_work = cells
        .checked_mul(input.players.len())
        .ok_or(ScoreError::Capacity)?;
    let territory_skipped = territory_work > limit.min(MAX_SCORE_OPERATIONS).saturating_sub(used);
    let territory = if territory_skipped {
        None
    } else {
        let estimate = crate::route_trace::timed(crate::route_trace::Stage::Territory, || {
            TerritoryEstimate::analyze(
                input,
                &index,
                &space,
                &reach,
                TerritoryConfig {
                    max_cells: MAX_CELLS,
                    max_players: MAX_PLAYERS,
                    max_cell_visits: territory_work.max(1),
                },
            )
        })
        .map_err(|error| match error {
            TerritoryError::AllocationFailed => ScoreError::AllocationFailed,
            TerritoryError::TooManyCells | TerritoryError::TooManyPlayers => ScoreError::Capacity,
            TerritoryError::TooMuchWork => ScoreError::OperationLimit,
            _ => ScoreError::InvalidEvidence,
        })?;
        reserve(&mut used, estimate.cell_visits, limit)?;
        Some(estimate)
    };
    let (threat, opponent_state) = opponent_term(frame, tracked, &index, &space, &mut used, limit)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(count)
        .map_err(|_| ScoreError::AllocationFailed)?;
    for (i, (candidate, exit)) in candidates
        .candidates
        .iter()
        .zip(&escape.candidates)
        .enumerate()
    {
        if usize::from(exit.candidate_index) != i
            || candidate.len < 2
            || usize::from(candidate.len) > MAX_STEPS + 1
            || exit.region_cells == 0
            || exit.region_cells > cells
            || exit.onward_branches > 4
            || exit.unresolved_neighbors > 4
        {
            return Err(ScoreError::InvalidEvidence);
        }
        let endpoint = candidate.cells[usize::from(candidate.len) - 1];
        if usize::from(endpoint.x) >= width
            || usize::from(endpoint.y) >= height
            || space.cell(endpoint.x.into(), endpoint.y.into())
                != Some(crate::free_space::SpaceClass::ConfirmedAvailable)
            || reach.region_at(endpoint.x.into(), endpoint.y.into()) != Some(exit.region_id)
            || reach
                .regions
                .get(exit.region_id)
                .is_none_or(|region| region.cell_count != exit.region_cells)
        {
            return Err(ScoreError::InvalidEvidence);
        }
        let (territory_influence, territory_state) = territory_term(
            territory.as_ref(),
            (endpoint.x.into(), endpoint.y.into()),
            local_id,
        );
        let distance_steps = candidate.len - 1;
        let route_distance = i32::from(distance_steps);
        let escape_options = i32::from(exit.onward_branches);
        let reachable_cells = u16::try_from(exit.region_cells).map_err(|_| ScoreError::Capacity)?;
        let reachable_coverage = i32::from(reachable_cells);
        let complete_total = if exit.conclusion == ExitConclusion::InsufficientEvidence
            || exit.unresolved_neighbors != 0
        {
            None
        } else if let (Some(territory), Some(threat)) = (territory_influence, threat) {
            [
                route_distance,
                escape_options,
                reachable_coverage,
                territory,
                threat,
            ]
            .into_iter()
            .try_fold(0_i64, |sum, term| sum.checked_add(i64::from(term)))
        } else {
            None
        };
        rows.push(ScoreTerms {
            candidate_index: i as u8,
            distance_steps,
            confirmed_onward_branches: exit.onward_branches,
            reachable_cells,
            route_distance,
            escape_options,
            reachable_coverage,
            territory_influence,
            territory_state,
            opponent_threat: threat,
            opponent_state,
            complete_total,
        });
    }
    Ok(ScoreReport {
        identity,
        operation_count: used,
        territory_skipped,
        rows,
    })
}

/// Diagnostic terms in Stage 2 order. No winner, ranking, or gameplay action.
pub fn score(
    frame: &RouteFrame,
    candidates: &CandidateSet,
    escape: &EscapeReport,
    tracked: Option<&TrackedEvidence<'_>>,
) -> Result<ScoreReport, ScoreError> {
    score_with_limit(frame, candidates, escape, tracked, MAX_SCORE_OPERATIONS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{
            ARENA_OBSERVATION_ABI_VERSION, ArenaBounds, ArenaCoord, ArenaGameState,
            ArenaObservation, ArenaPlayerState, ArenaWallSegment,
        },
        opponent_input::OpponentInput,
        opponent_tracker::OpponentTracker,
        route_candidates,
    };

    struct Fixture {
        walls: Vec<ArenaWallSegment>,
        players: Vec<ArenaPlayerState>,
        side: f32,
        tick: u64,
    }

    impl Fixture {
        fn new(side: f32) -> Self {
            let points = [(0., 0.), (side, 0.), (side, side), (0., side)];
            let walls = (0..4)
                .map(|i| {
                    let (x, y) = points[i];
                    let (xx, yy) = points[(i + 1) % 4];
                    ArenaWallSegment {
                        start: ArenaCoord { x, y },
                        end: ArenaCoord { x: xx, y: yy },
                        height: 1.,
                        obstacle: 1,
                        owner_id: 0,
                        team_id: 0,
                        creation_tick: 0,
                        segment_id: i as u64 + 1,
                    }
                })
                .collect();
            let players = vec![Self::player(1, 0xb, side / 2.)];
            Self {
                walls,
                players,
                side,
                tick: 5,
            }
        }
        fn player(id: u32, flags: u32, x: f32) -> ArenaPlayerState {
            ArenaPlayerState {
                player_id: id,
                team_id: 1,
                position: ArenaCoord { x, y: x },
                direction: ArenaCoord { x: 1., y: 0. },
                speed: 10.,
                face_index: 0,
                flags,
                round_number: 2,
                last_turn_tick: 0,
                reserved: [1_f64.to_bits(), 0_f64.to_bits(), 0],
            }
        }
        fn trail(&mut self, x: f32, y: f32, xx: f32, yy: f32) {
            self.walls.push(ArenaWallSegment {
                start: ArenaCoord { x, y },
                end: ArenaCoord { x: xx, y: yy },
                height: 0.,
                obstacle: 1,
                owner_id: 2,
                team_id: 1,
                creation_tick: 1,
                segment_id: self.walls.len() as u64 + 1,
            });
        }
        fn frame(&self) -> RouteFrame {
            let obs = ArenaObservation {
                abi_version: ARENA_OBSERVATION_ABI_VERSION,
                generation: 2,
                capture_tick: self.tick,
                bounds: ArenaBounds {
                    min: ArenaCoord { x: 0., y: 0. },
                    max: ArenaCoord {
                        x: self.side,
                        y: self.side,
                    },
                },
                game_state: ArenaGameState {
                    round_number: 2,
                    round_tick: 1,
                    game_mode: 0,
                    alive_players: self.players.len() as u32,
                    total_players: self.players.len() as u32,
                    arena_area: self.side * self.side,
                    reserved: [0; 4],
                },
                walls: self.walls.as_ptr(),
                wall_count: self.walls.len(),
                players: self.players.as_ptr(),
                player_count: self.players.len(),
                reserved: [1_f64.to_bits(), 0, 0, 0],
            };
            unsafe { RouteFrame::from_live(&obs, 2, self.tick, None) }.unwrap()
        }
    }

    fn pipeline(frame: &RouteFrame) -> (CandidateSet, EscapeReport) {
        let candidates = route_candidates::generate(frame).unwrap();
        let escape = route_escape::analyze(frame, &candidates).unwrap();
        (candidates, escape)
    }

    #[test]
    fn missing_opponents_are_not_zero_threat_and_terms_are_inspectable() {
        let frame = Fixture::new(160.).frame();
        let (candidates, escape) = pipeline(&frame);
        let report = score(&frame, &candidates, &escape, None).unwrap();
        assert_eq!(report.rows.len(), candidates.candidates.len());
        assert!(
            report
                .rows
                .iter()
                .all(|row| row.opponent_state == TermState::Missing
                    && row.opponent_threat.is_none()
                    && row.complete_total.is_none())
        );
        assert!(
            report
                .rows
                .iter()
                .all(|row| row.route_distance == i32::from(row.distance_steps)
                    && row.escape_options == i32::from(row.confirmed_onward_branches)
                    && row.reachable_coverage == i32::from(row.reachable_cells))
        );
        let tracked = TrackedEvidence {
            identity: frame.identity(),
            tracks: &[],
        };
        let with_absence = score(&frame, &candidates, &escape, Some(&tracked)).unwrap();
        assert!(with_absence.rows.iter().all(|row| row.opponent_state==TermState::Known
            && row.opponent_threat==Some(0)));
        assert!(
            with_absence
                .rows
                .iter()
                .any(|row| row.complete_total.is_some())
        );
        for _ in 0..5 {
            assert_eq!(
                score(&frame, &candidates, &escape, Some(&tracked))
                    .unwrap()
                    .rows,
                with_absence.rows
            );
        }
    }

    #[test]
    fn exact_identity_and_recomputed_escape_reject_mutation() {
        let frame = Fixture::new(160.).frame();
        let (mut candidates, mut escape) = pipeline(&frame);
        candidates.evidence.key.capture_tick += 1;
        assert_eq!(
            score(&frame, &candidates, &escape, None).unwrap_err(),
            ScoreError::EvidenceMismatch
        );
        candidates.evidence = frame.identity();
        escape.candidates[0].onward_branches = 4;
        assert_eq!(
            score(&frame, &candidates, &escape, None).unwrap_err(),
            ScoreError::EvidenceMismatch
        );
        escape = route_escape::analyze(&frame, &candidates).unwrap();
        let mut wrong = frame.identity();
        wrong.grid_cell_size_bits ^= 1;
        let tracked = TrackedEvidence {
            identity: wrong,
            tracks: &[],
        };
        assert_eq!(
            score(&frame, &candidates, &escape, Some(&tracked)).unwrap_err(),
            ScoreError::EvidenceMismatch
        );
        let mut newer = Fixture::new(160.);
        newer.tick = 6;
        let new_frame = newer.frame();
        assert_eq!(
            score(&new_frame, &candidates, &escape, None).unwrap_err(),
            ScoreError::EvidenceMismatch
        );
    }

    #[test]
    fn uncertain_threat_and_missing_track_are_not_favourable() {
        let mut fixture = Fixture::new(160.);
        fixture.players.push(Fixture::player(2, 3, 48.));
        let frame = fixture.frame();
        let (candidates, escape) = pipeline(&frame);
        let missing = TrackedEvidence {
            identity: frame.identity(),
            tracks: &[],
        };
        let report = score(&frame, &candidates, &escape, Some(&missing)).unwrap();
        assert!(report.rows.iter().all(|row| row.opponent_state==TermState::Missing
            && row.complete_total.is_none()));
        let input = OpponentInput::from_owned(frame.geometry(), None).unwrap();
        let mut tracker = OpponentTracker::default();
        tracker.observe(&input).unwrap();
        let tracked = TrackedEvidence {
            identity: frame.identity(),
            tracks: tracker.tracks(),
        };
        let report = score(&frame, &candidates, &escape, Some(&tracked)).unwrap();
        assert!(
            report
                .rows
                .iter()
                .all(|row| row.opponent_state == TermState::Uncertain
                    && row.opponent_threat.is_none()
                    && row.complete_total.is_none())
        );
        fixture.players[1].position.x += 1.;
        let changed = fixture.frame();
        let (changed_candidates, changed_escape) = pipeline(&changed);
        let stale = TrackedEvidence {
            identity: changed.identity(),
            tracks: tracker.tracks(),
        };
        let stale_report =
            score(&changed, &changed_candidates, &changed_escape, Some(&stale)).unwrap();
        assert!(
            stale_report
                .rows
                .iter()
                .all(|row| row.opponent_state == TermState::Uncertain
                    && row.opponent_threat.is_none())
        );
    }

    #[test]
    fn unknown_cells_and_partial_territory_are_explicit() {
        let mut fixture = Fixture::new(160.);
        fixture.trail(32., 32., 32., 128.);
        let frame = fixture.frame();
        assert!(frame.cell_coverage().1 > 0);
        let (candidates, escape) = pipeline(&frame);
        let tracked = TrackedEvidence {
            identity: frame.identity(),
            tracks: &[],
        };
        let report = score_with_limit(
            &frame,
            &candidates,
            &escape,
            Some(&tracked),
            MAX_SCORE_OPERATIONS,
        )
        .unwrap();
        assert!(
            report
                .rows
                .iter()
                .all(|row| row.territory_state != TermState::Missing)
        );
        let limited = score_with_limit(
            &frame,
            &candidates,
            &escape,
            Some(&tracked),
            candidates.candidates.len() * (MAX_STEPS + 1),
        )
        .unwrap();
        assert!(limited.territory_skipped);
        assert!(
            limited
                .rows
                .iter()
                .all(|row| row.territory_state == TermState::SkippedBudget
                    && row.complete_total.is_none())
        );
    }

    #[test]
    fn fixed_budget_capacity_and_ties_are_deterministic() {
        let frame = Fixture::new(160.).frame();
        let (candidates, escape) = pipeline(&frame);
        assert_eq!(
            score_with_limit(&frame, &candidates, &escape, None, 1).unwrap_err(),
            ScoreError::OperationLimit
        );
        let tracked = TrackedEvidence {
            identity: frame.identity(),
            tracks: &[],
        };
        let report = score(&frame, &candidates, &escape, Some(&tracked)).unwrap();
        assert!(report.operation_count <= MAX_SCORE_OPERATIONS);
        assert!(
            report
                .rows
                .windows(2)
                .any(|pair| pair[0].complete_total.is_some()
                    && pair[0].complete_total == pair[1].complete_total)
        );
        let mut excess = CandidateSet {
            evidence: frame.identity(),
            status: candidates.status,
            visits: 0,
            candidates: vec![candidates.candidates[0]; MAX_CANDIDATES + 1],
        };
        assert_eq!(
            score(&frame, &excess, &escape, None).unwrap_err(),
            ScoreError::Capacity
        );
        excess.candidates.clear();
        assert!(score(&frame, &excess, &escape, None).is_err());
    }

    #[test]
    fn maximum_players_skip_territory_without_a_favourable_value() {
        let mut fixture = Fixture::new(1024.);
        for id in 2..=64 {
            fixture
                .players
                .push(Fixture::player(id, 3, 100. + id as f32));
        }
        let frame = fixture.frame();
        let (candidates, escape) = pipeline(&frame);
        let report = score(&frame, &candidates, &escape, None).unwrap();
        assert!(report.territory_skipped);
        assert!(
            report
                .rows
                .iter()
                .all(|row| row.territory_state == TermState::SkippedBudget
                    && row.territory_influence.is_none()
                    && row.complete_total.is_none())
        );
        assert!(report.operation_count <= MAX_SCORE_OPERATIONS);
    }

    #[test]
    #[ignore = "synthetic Stage 4 host benchmark, not live-game timing"]
    fn synthetic_route_score_profile() {
        for side in [256., 512., 1024.] {
            let frame = Fixture::new(side).frame();
            let (candidates, escape) = pipeline(&frame);
            let tracked = TrackedEvidence {
                identity: frame.identity(),
                tracks: &[],
            };
            let started = std::time::Instant::now();
            for _ in 0..1000 {
                let _ = score(&frame, &candidates, &escape, Some(&tracked)).unwrap();
            }
            eprintln!(
                "synthetic_route_score_side={side} us_per_pass={:.3}",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
    }
}
