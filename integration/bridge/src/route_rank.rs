//! Phase 6 Stage 5: ordered geometric diagnostics only. Never gameplay actions.

use crate::{
    route_candidates::{Candidate, CandidateSet, MAX_CANDIDATES, MAX_STEPS, MAX_VISITS},
    route_escape::{EscapeReport, ExitConclusion, MAX_EVIDENCE_VISITS},
    route_input::EvidenceIdentity,
    route_score::{MAX_SCORE_OPERATIONS, ScoreReport, ScoreTerms, TermState},
};
use std::{
    cmp::Ordering,
    io::{self, Write},
};

pub const RANK_SCHEMA_VERSION: u32 = 1;
pub const MAX_RANKED: usize = 8;
pub const MAX_DIAGNOSTIC_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceTier {
    Complete,
    PartialKnown,
    Incomplete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankStatus {
    Complete,
    PartialEvidence,
    IncompleteEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankError {
    NoConfirmedRoute,
    IncompleteEvidence,
    Capacity,
    EvidenceMismatch,
    DuplicatePath,
    MalformedEvidence,
    AllocationFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankedRoute {
    pub source_index: u8,
    pub tier: EvidenceTier,
    pub path: Candidate,
    pub terms: ScoreTerms,
}

#[derive(Debug)]
pub struct RankReport {
    pub version: u32,
    pub identity: EvidenceIdentity,
    pub status: RankStatus,
    pub input_count: usize,
    pub omitted_count: usize,
    pub top: Vec<RankedRoute>,
}

fn tier(term: &ScoreTerms) -> EvidenceTier {
    if term.complete_total.is_some() {
        EvidenceTier::Complete
    } else if term.territory_state == TermState::Known && term.opponent_state == TermState::Known {
        EvidenceTier::PartialKnown
    } else {
        EvidenceTier::Incomplete
    }
}

fn path_cmp(a: &Candidate, b: &Candidate) -> Ordering {
    a.first_branch
        .cmp(&b.first_branch)
        .then_with(|| a.cells[..usize::from(a.len)].cmp(&b.cells[..usize::from(b.len)]))
}

fn state_rank(state: TermState) -> u8 {
    match state {
        TermState::Known => 0,
        TermState::Uncertain => 1,
        TermState::Missing => 2,
        TermState::SkippedBudget => 3,
    }
}

fn tier_rank(tier: EvidenceTier) -> u8 {
    match tier {
        EvidenceTier::Complete => 0,
        EvidenceTier::PartialKnown => 1,
        EvidenceTier::Incomplete => 2,
    }
}

fn compare(a: &RankedRoute, b: &RankedRoute) -> Ordering {
    tier_rank(a.tier)
        .cmp(&tier_rank(b.tier))
        .then_with(|| state_rank(a.terms.opponent_state).cmp(&state_rank(b.terms.opponent_state)))
        .then_with(|| b.terms.opponent_threat.cmp(&a.terms.opponent_threat))
        .then_with(|| state_rank(a.terms.territory_state).cmp(&state_rank(b.terms.territory_state)))
        .then_with(|| {
            b.terms
                .territory_influence
                .cmp(&a.terms.territory_influence)
        })
        .then_with(|| {
            b.terms
                .confirmed_onward_branches
                .cmp(&a.terms.confirmed_onward_branches)
        })
        .then_with(|| b.terms.reachable_cells.cmp(&a.terms.reachable_cells))
        .then_with(|| a.terms.distance_steps.cmp(&b.terms.distance_steps))
        .then_with(|| path_cmp(&a.path, &b.path))
        .then_with(|| a.source_index.cmp(&b.source_index))
}

fn validate_row(
    path: &Candidate,
    term: &ScoreTerms,
    exit: &crate::route_escape::EscapeEvidence,
    index: usize,
    territory_skipped: bool,
) -> Result<(), RankError> {
    let len = usize::from(path.len);
    let valid_step = |from: crate::route_candidates::Cell, to: crate::route_candidates::Cell| {
        usize::from(from.x.abs_diff(to.x)) + usize::from(from.y.abs_diff(to.y)) == 1
    };
    if !(2..=MAX_STEPS + 1).contains(&len)
        || path.first_branch > 3
        || usize::from(term.candidate_index) != index
        || usize::from(exit.candidate_index) != index
        || term.distance_steps != path.len - 1
        || term.route_distance != i32::from(term.distance_steps)
        || term.confirmed_onward_branches != exit.onward_branches
        || term.escape_options != i32::from(exit.onward_branches)
        || usize::from(term.reachable_cells) != exit.region_cells
        || term.reachable_coverage != i32::from(term.reachable_cells)
        || exit.unresolved_neighbors > 4
        || exit.onward_branches > 4
        || territory_skipped && term.territory_state != TermState::SkippedBudget
        || !path.cells[..len]
            .windows(2)
            .all(|pair| valid_step(pair[0], pair[1]))
        || path.cells[..len]
            .iter()
            .enumerate()
            .any(|(i, cell)| path.cells[..i].contains(cell))
        || match path.first_branch {
            0 => {
                path.cells[1].x != path.cells[0].x
                    || path.cells[1].y.checked_add(1) != Some(path.cells[0].y)
            }
            1 => {
                path.cells[1].x != path.cells[0].x.saturating_add(1)
                    || path.cells[1].y != path.cells[0].y
            }
            2 => {
                path.cells[1].x != path.cells[0].x
                    || path.cells[1].y != path.cells[0].y.saturating_add(1)
            }
            3 => {
                path.cells[1].x.checked_add(1) != Some(path.cells[0].x)
                    || path.cells[1].y != path.cells[0].y
            }
            _ => true,
        }
    {
        return Err(RankError::MalformedEvidence);
    }
    if term.territory_influence.is_some() != (term.territory_state == TermState::Known)
        || term.opponent_threat.is_some() != (term.opponent_state == TermState::Known)
        || term
            .territory_influence
            .is_some_and(|value| !(-1..=1).contains(&value))
        || term
            .opponent_threat
            .is_some_and(|value| !(-320..=0).contains(&value))
    {
        return Err(RankError::MalformedEvidence);
    }
    let expected = if exit.conclusion != ExitConclusion::InsufficientEvidence
        && exit.unresolved_neighbors == 0
    {
        term.territory_influence
            .zip(term.opponent_threat)
            .and_then(|(territory, threat)| {
                [
                    term.route_distance,
                    term.escape_options,
                    term.reachable_coverage,
                    territory,
                    threat,
                ]
                .into_iter()
                .try_fold(0_i64, |sum, value| sum.checked_add(i64::from(value)))
            })
    } else {
        None
    };
    if term.complete_total != expected {
        return Err(RankError::MalformedEvidence);
    }
    Ok(())
}

/// Stable total ordering. Output is evidence only; no winner is applied to gameplay.
pub fn rank(
    candidates: &CandidateSet,
    escape: &EscapeReport,
    score: &ScoreReport,
) -> Result<RankReport, RankError> {
    let count = candidates.candidates.len();
    if count == 0 {
        return Err(RankError::NoConfirmedRoute);
    }
    if count > MAX_CANDIDATES
        || escape.candidates.len() > MAX_CANDIDATES
        || score.rows.len() > MAX_CANDIDATES
    {
        return Err(RankError::Capacity);
    }
    if candidates.evidence != escape.evidence || candidates.evidence != score.identity {
        return Err(RankError::EvidenceMismatch);
    }
    if escape.candidates.len() != count || score.rows.len() != count {
        return Err(RankError::IncompleteEvidence);
    }
    if candidates.visits > MAX_VISITS
        || escape.visits > MAX_EVIDENCE_VISITS
        || score.operation_count > MAX_SCORE_OPERATIONS
    {
        return Err(RankError::Capacity);
    }
    let mut ordered = Vec::new();
    ordered
        .try_reserve_exact(count)
        .map_err(|_| RankError::AllocationFailed)?;
    for (index, ((path, term), exit)) in candidates
        .candidates
        .iter()
        .zip(&score.rows)
        .zip(&escape.candidates)
        .enumerate()
    {
        validate_row(path, term, exit, index, score.territory_skipped)?;
        if candidates.candidates[..index].iter().any(|prior| {
            prior.first_branch == path.first_branch
                && prior.cells[..usize::from(prior.len)] == path.cells[..usize::from(path.len)]
        }) {
            return Err(RankError::DuplicatePath);
        }
        ordered.push(RankedRoute {
            source_index: index as u8,
            tier: tier(term),
            path: *path,
            terms: *term,
        });
    }
    ordered.sort_by(compare);
    let status = if ordered
        .iter()
        .all(|route| route.tier == EvidenceTier::Complete)
    {
        RankStatus::Complete
    } else if ordered
        .iter()
        .any(|route| route.tier == EvidenceTier::Complete)
    {
        RankStatus::PartialEvidence
    } else {
        RankStatus::IncompleteEvidence
    };
    ordered.truncate(MAX_RANKED);
    Ok(RankReport {
        version: RANK_SCHEMA_VERSION,
        identity: score.identity,
        status,
        input_count: count,
        omitted_count: count - ordered.len(),
        top: ordered,
    })
}

struct BoundedBytes {
    bytes: Vec<u8>,
}
impl BoundedBytes {
    fn new() -> Result<Self, RankError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(MAX_DIAGNOSTIC_BYTES)
            .map_err(|_| RankError::AllocationFailed)?;
        Ok(Self { bytes })
    }
}
impl Write for BoundedBytes {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self
            .bytes
            .len()
            .checked_add(buf.len())
            .is_none_or(|n| n > MAX_DIAGNOSTIC_BYTES)
        {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "route rank diagnostic limit",
            ));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RankReport {
    /// Versioned, bounded UTF-8 CSV with explicit missing/uncertain fields.
    pub fn to_csv(&self) -> Result<Vec<u8>, RankError> {
        if self.version != RANK_SCHEMA_VERSION
            || self.top.len() > MAX_RANKED
            || self.input_count > MAX_CANDIDATES
            || self.omitted_count + self.top.len() != self.input_count
        {
            return Err(RankError::MalformedEvidence);
        }
        let mut output = BoundedBytes::new()?;
        writeln!(output, "schema,route-rank-v1").map_err(|_| RankError::Capacity)?;
        writeln!(output,"abi_version,generation,round,tick,simulation_time_bits,geometry_digest,observation_digest,grid_cell_size_bits,grid_width,grid_height,grid_references,status,input_count,omitted_count")
            .map_err(|_| RankError::Capacity)?;
        writeln!(
            output,
            "{},{},{},{},{},{:016x},{:016x},{},{},{},{},{:?},{},{}",
            self.identity.key.abi_version,
            self.identity.key.generation,
            self.identity.key.round_number,
            self.identity.key.capture_tick,
            self.identity.key.simulation_time_bits,
            self.identity.geometry_digest,
            self.identity.observation_digest,
            self.identity.grid_cell_size_bits,
            self.identity.grid_width,
            self.identity.grid_height,
            self.identity.grid_references,
            self.status,
            self.input_count,
            self.omitted_count
        )
        .map_err(|_| RankError::Capacity)?;
        writeln!(output,"rank,source_index,tier,opponent_state,opponent_term,territory_state,territory_term,onward_branches,reachable_cells,distance_steps,total,path")
            .map_err(|_| RankError::Capacity)?;
        for (rank, route) in self.top.iter().enumerate() {
            let term = route.terms;
            write!(
                output,
                "{rank},{},{:?},{:?},{:?},{:?},{:?},{},{},{},{:?},",
                route.source_index,
                route.tier,
                term.opponent_state,
                term.opponent_threat,
                term.territory_state,
                term.territory_influence,
                term.confirmed_onward_branches,
                term.reachable_cells,
                term.distance_steps,
                term.complete_total
            )
            .map_err(|_| RankError::Capacity)?;
            for (i, cell) in route.path.cells[..usize::from(route.path.len)]
                .iter()
                .enumerate()
            {
                if i > 0 {
                    write!(output, "|").map_err(|_| RankError::Capacity)?;
                }
                write!(output, "{}:{}", cell.x, cell.y).map_err(|_| RankError::Capacity)?;
            }
            writeln!(output).map_err(|_| RankError::Capacity)?;
        }
        Ok(output.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        route_candidates::{CandidateStatus, Cell},
        route_escape::{BottleneckEvidence, EscapeEvidence},
        route_input::RouteEvidenceKey,
    };

    fn identity() -> EvidenceIdentity {
        EvidenceIdentity {
            key: RouteEvidenceKey {
                abi_version: 2,
                generation: 3,
                round_number: 3,
                capture_tick: 9,
                simulation_time_bits: 1_f64.to_bits(),
            },
            geometry_digest: 0x1111,
            observation_digest: 0x2222,
            grid_cell_size_bits: 16_f32.to_bits(),
            grid_width: 20,
            grid_height: 20,
            grid_references: 40,
        }
    }

    fn fixture() -> (CandidateSet, EscapeReport, ScoreReport) {
        let routes: [&[(u16, u16)]; 10] = [
            &[(10, 10), (10, 9), (10, 8)],
            &[(10, 10), (10, 9), (9, 9)],
            &[(10, 10), (10, 9), (11, 9)],
            &[(10, 10), (11, 10), (12, 10)],
            &[(10, 10), (11, 10), (11, 9)],
            &[(10, 10), (11, 10), (11, 11)],
            &[(10, 10), (10, 11), (10, 12)],
            &[(10, 10), (10, 11), (9, 11)],
            &[(10, 10), (10, 11), (11, 11)],
            &[(10, 10), (9, 10), (8, 10)],
        ];
        let branches = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3];
        let mut paths = Vec::new();
        let mut exits = Vec::new();
        let mut rows = Vec::new();
        for (i, route) in routes.iter().enumerate() {
            let mut path = Candidate {
                cells: [Cell::default(); MAX_STEPS + 1],
                len: route.len() as u8,
                first_branch: branches[i],
            };
            for (slot, &(x, y)) in route.iter().enumerate() {
                path.cells[slot] = Cell { x, y };
            }
            paths.push(path);
            exits.push(EscapeEvidence {
                candidate_index: i as u8,
                region_id: 0,
                region_cells: 100,
                confirmed_free_exits: 3,
                onward_branches: 2,
                unresolved_neighbors: 0,
                conclusion: ExitConclusion::ConfirmedFreeBranches,
                bottleneck: BottleneckEvidence::NoneObserved,
                observed_dead_end_cells: 0,
            });
            let distance_steps = path.len - 1;
            rows.push(ScoreTerms {
                candidate_index: i as u8,
                distance_steps,
                confirmed_onward_branches: 2,
                reachable_cells: 100,
                route_distance: i32::from(distance_steps),
                escape_options: 2,
                reachable_coverage: 100,
                territory_influence: Some(1),
                territory_state: TermState::Known,
                opponent_threat: Some(-1),
                opponent_state: TermState::Known,
                complete_total: Some(i64::from(distance_steps) + 2 + 100 + 1 - 1),
            });
        }
        let id = identity();
        (
            CandidateSet {
                evidence: id,
                status: CandidateStatus::Complete,
                visits: 100,
                candidates: paths,
            },
            EscapeReport {
                evidence: id,
                visits: 120,
                regions: 1,
                candidates: exits,
            },
            ScoreReport {
                identity: id,
                operation_count: 1000,
                territory_skipped: false,
                rows,
            },
        )
    }

    #[test]
    fn top_eight_and_canonical_ties_are_deterministic() {
        let (candidates, escape, score) = fixture();
        let first = rank(&candidates, &escape, &score).unwrap();
        assert_eq!(first.version, RANK_SCHEMA_VERSION);
        assert_eq!(first.top.len(), MAX_RANKED);
        assert_eq!(first.omitted_count, 2);
        assert_eq!(first.status, RankStatus::Complete);
        assert_eq!(first.top[0].source_index, 1);
        assert_eq!(first.top[1].source_index, 0);
        for _ in 0..5 {
            let next = rank(&candidates, &escape, &score).unwrap();
            assert_eq!(next.top, first.top);
            assert_eq!(next.to_csv().unwrap(), first.to_csv().unwrap());
        }
        let csv = first.to_csv().unwrap();
        assert!(csv.len() <= MAX_DIAGNOSTIC_BYTES);
        let text = std::str::from_utf8(&csv).unwrap();
        assert!(text.starts_with("schema,route-rank-v1\n"));
        assert!(text.contains("opponent_state"));
        assert!(text.contains("10:10|10:9"));
    }

    #[test]
    fn threat_and_escape_order_precede_coverage_and_distance() {
        let (candidates, mut escape, mut score) = fixture();
        score.rows[0].opponent_threat = Some(-5);
        score.rows[0].complete_total = Some(100);
        let result = rank(&candidates, &escape, &score).unwrap();
        assert_ne!(result.top[0].source_index, 0);
        score.rows[0].complete_total = Some(100); // 2+2+100+1-5
        score.rows[1].confirmed_onward_branches = 1;
        score.rows[1].escape_options = 1;
        score.rows[1].complete_total = Some(103);
        escape.candidates[1].onward_branches = 1;
        let result = rank(&candidates, &escape, &score).unwrap();
        assert_eq!(result.top[0].source_index, 2);
    }

    #[test]
    fn incomplete_or_unknown_threat_never_behaves_as_zero() {
        let (candidates, escape, mut score) = fixture();
        score.rows[0].opponent_state = TermState::Missing;
        score.rows[0].opponent_threat = None;
        score.rows[0].complete_total = None;
        score.rows[1].opponent_state = TermState::Uncertain;
        score.rows[1].opponent_threat = None;
        score.rows[1].complete_total = None;
        let result = rank(&candidates, &escape, &score).unwrap();
        assert_eq!(result.status, RankStatus::PartialEvidence);
        assert!(
            result
                .top
                .iter()
                .take(8)
                .all(|r| r.tier == EvidenceTier::Complete)
        );
        for row in &mut score.rows {
            row.opponent_state = TermState::Missing;
            row.opponent_threat = None;
            row.complete_total = None;
        }
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap().status,
            RankStatus::IncompleteEvidence
        );
        assert!(
            rank(&candidates, &escape, &score)
                .unwrap()
                .to_csv()
                .unwrap()
                .len()
                <= MAX_DIAGNOSTIC_BYTES
        );
    }

    #[test]
    fn known_terms_with_unresolved_exit_form_a_partial_tier() {
        let (candidates, mut escape, mut score) = fixture();
        for (exit, term) in escape.candidates.iter_mut().zip(&mut score.rows) {
            exit.unresolved_neighbors = 1;
            exit.conclusion = ExitConclusion::InsufficientEvidence;
            term.complete_total = None;
        }
        let result = rank(&candidates, &escape, &score).unwrap();
        assert_eq!(result.status, RankStatus::IncompleteEvidence);
        assert!(
            result
                .top
                .iter()
                .all(|route| route.tier == EvidenceTier::PartialKnown)
        );
        assert!(
            result
                .top
                .iter()
                .all(|route| route.terms.complete_total.is_none())
        );
    }

    #[test]
    fn duplicates_malformed_rows_and_identity_mismatch_fail() {
        let (mut candidates, mut escape, mut score) = fixture();
        candidates.candidates[1] = candidates.candidates[0];
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap_err(),
            RankError::DuplicatePath
        );
        (candidates, escape, score) = fixture();
        score.rows[0].complete_total = Some(i64::MAX);
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap_err(),
            RankError::MalformedEvidence
        );
        score.rows[0].complete_total = Some(104);
        score.identity.geometry_digest ^= 1;
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap_err(),
            RankError::EvidenceMismatch
        );
        score.identity = candidates.evidence;
        escape.candidates[0].candidate_index = 3;
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap_err(),
            RankError::MalformedEvidence
        );
    }

    #[test]
    fn empty_missing_and_capacity_are_distinct() {
        let (mut candidates, mut escape, mut score) = fixture();
        candidates.candidates.clear();
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap_err(),
            RankError::NoConfirmedRoute
        );
        (candidates, escape, score) = fixture();
        score.rows.pop();
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap_err(),
            RankError::IncompleteEvidence
        );
        score.rows = fixture().2.rows;
        candidates.candidates.push(candidates.candidates[0]);
        for _ in 11..=MAX_CANDIDATES {
            candidates.candidates.push(candidates.candidates[0]);
        }
        assert_eq!(
            rank(&candidates, &escape, &score).unwrap_err(),
            RankError::Capacity
        );
    }

    #[test]
    fn diagnostic_size_and_version_reject_mutation() {
        let (candidates, escape, score) = fixture();
        let mut report = rank(&candidates, &escape, &score).unwrap();
        report.version = 2;
        assert_eq!(report.to_csv().unwrap_err(), RankError::MalformedEvidence);
        report.version = RANK_SCHEMA_VERSION;
        report.omitted_count = 100;
        assert_eq!(report.to_csv().unwrap_err(), RankError::MalformedEvidence);
    }

    #[test]
    #[ignore = "synthetic host benchmark, not live-game or Win32 frame timing"]
    fn synthetic_rank_profile() {
        let (candidates, escape, score) = fixture();
        let started = std::time::Instant::now();
        for _ in 0..100_000 {
            let report = rank(&candidates, &escape, &score).unwrap();
            std::hint::black_box(report.top[0].source_index);
        }
        eprintln!(
            "synthetic_rank_10_candidates_us_per_pass={:.3}",
            started.elapsed().as_secs_f64() * 10.
        );
    }
}
