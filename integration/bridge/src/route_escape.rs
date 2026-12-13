//! Phase 6 Stage 3: observed cell-graph escape evidence, never native safety.

use crate::{
    free_space::{FreeSpace, SpaceClass, SpaceError},
    opponent_input::LocalState,
    reachability::{Reachability, ReachabilityConfig, ReachabilityError},
    route_candidates::{Candidate, CandidateSet, Cell, MAX_CANDIDATES, MAX_CELLS, MAX_STEPS},
    route_input::{EvidenceIdentity, RouteFrame},
    spatial_index::{IndexConfig, IndexError, SpatialIndex},
};

pub const MAX_EVIDENCE_VISITS: usize = 32_768;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitConclusion {
    ConfirmedFreeBranches,
    NoConfirmedFreeBranch,
    InsufficientEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottleneckEvidence {
    NoneObserved,
    NarrowConfirmedFreeGraph,
    NarrowWithUnknownAdjacency,
    UnknownAdjacent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EscapeEvidence {
    pub candidate_index: u8,
    pub region_id: usize,
    pub region_cells: usize,
    /// Four-neighbor count at endpoint, including the arrival cell.
    pub confirmed_free_exits: u8,
    /// Confirmed-free endpoint neighbors excluding every cell already on this path.
    pub onward_branches: u8,
    /// Unknown, occupied, or outside neighbors are unresolved for native escape.
    pub unresolved_neighbors: u8,
    pub conclusion: ExitConclusion,
    pub bottleneck: BottleneckEvidence,
    /// Graph degree <=1 along this path is a dead-end proxy only.
    pub observed_dead_end_cells: u8,
}

#[derive(Debug)]
pub struct EscapeReport {
    pub evidence: EvidenceIdentity,
    pub visits: usize,
    pub regions: usize,
    pub candidates: Vec<EscapeEvidence>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeError {
    EvidenceMismatch,
    IncompleteEvidence,
    InvalidCandidate,
    InvalidGeometry,
    Capacity,
    OperationLimit,
    AllocationFailed,
}

fn neighbors(cell: Cell, width: usize, height: usize) -> [Option<Cell>; 4] {
    let x = usize::from(cell.x);
    let y = usize::from(cell.y);
    [
        (y > 0).then(|| Cell {
            x: cell.x,
            y: cell.y - 1,
        }),
        x.checked_add(1)
            .filter(|&next| next < width)
            .and_then(|next| u16::try_from(next).ok())
            .map(|x| Cell { x, y: cell.y }),
        y.checked_add(1)
            .filter(|&next| next < height)
            .and_then(|next| u16::try_from(next).ok())
            .map(|y| Cell { x: cell.x, y }),
        (x > 0).then(|| Cell {
            x: cell.x - 1,
            y: cell.y,
        }),
    ]
}

fn analyze_grid(
    index: &SpatialIndex<'_>,
    space: &FreeSpace,
    reach: &Reachability,
    candidates: &[Candidate],
    limit: usize,
) -> Result<(Vec<EscapeEvidence>, usize), EscapeError> {
    if !space.matches(index) || !reach.matches(index, space) {
        return Err(EscapeError::EvidenceMismatch);
    }
    let (width, height) = space.dimensions();
    let cells = width.checked_mul(height).ok_or(EscapeError::Capacity)?;
    if cells == 0 || cells > MAX_CELLS || candidates.len() > MAX_CANDIDATES {
        return Err(EscapeError::Capacity);
    }
    let mut rows = Vec::new();
    rows.try_reserve_exact(candidates.len())
        .map_err(|_| EscapeError::AllocationFailed)?;
    let mut visits = 0_usize;
    for (candidate_index, path) in candidates.iter().enumerate() {
        let len = usize::from(path.len);
        if !(2..=MAX_STEPS + 1).contains(&len) || path.first_branch > 3 {
            return Err(EscapeError::InvalidCandidate);
        }
        if neighbors(path.cells[0], width, height)[usize::from(path.first_branch)]
            != Some(path.cells[1])
        {
            return Err(EscapeError::InvalidCandidate);
        }
        let mut dead_ends = 0_u8;
        let mut narrow = false;
        let mut uncertain = false;
        let mut endpoint_free = 0_u8;
        let mut endpoint_onward = 0_u8;
        let mut endpoint_unresolved = 0_u8;
        let mut region_id = None;
        for (step, &cell) in path.cells[..len].iter().enumerate() {
            if usize::from(cell.x) >= width
                || usize::from(cell.y) >= height
                || space.cell(cell.x.into(), cell.y.into()) != Some(SpaceClass::ConfirmedAvailable)
            {
                return Err(EscapeError::InvalidCandidate);
            }
            let region = reach
                .region_at(cell.x.into(), cell.y.into())
                .ok_or(EscapeError::InvalidGeometry)?;
            if region_id.is_some_and(|id| id != region) {
                return Err(EscapeError::InvalidCandidate);
            }
            region_id = Some(region);
            if step > 0 && !neighbors(path.cells[step - 1], width, height).contains(&Some(cell)) {
                return Err(EscapeError::InvalidCandidate);
            }
            if path.cells[..step].contains(&cell) {
                return Err(EscapeError::InvalidCandidate);
            }
            let mut free = 0_u8;
            let mut unresolved = 0_u8;
            for next in neighbors(cell, width, height) {
                visits = visits.checked_add(1).ok_or(EscapeError::OperationLimit)?;
                if visits > limit.min(MAX_EVIDENCE_VISITS) {
                    return Err(EscapeError::OperationLimit);
                }
                match next.and_then(|p| space.cell(p.x.into(), p.y.into())) {
                    Some(SpaceClass::ConfirmedAvailable) => {
                        free += 1;
                        if step + 1 == len && !next.is_some_and(|p| path.cells[..step].contains(&p))
                        {
                            endpoint_onward += 1;
                        }
                    }
                    _ => unresolved += 1,
                }
            }
            if free <= 1 {
                dead_ends += 1;
            }
            if free <= 2 {
                narrow = true;
            }
            uncertain |= unresolved > 0;
            if step + 1 == len {
                endpoint_free = free;
                endpoint_unresolved = unresolved;
            }
        }
        let id = region_id.ok_or(EscapeError::InvalidCandidate)?;
        let region_cells = reach
            .regions
            .get(id)
            .ok_or(EscapeError::InvalidGeometry)?
            .cell_count;
        let conclusion = if endpoint_onward > 0 {
            ExitConclusion::ConfirmedFreeBranches
        } else if endpoint_unresolved > 0 {
            ExitConclusion::InsufficientEvidence
        } else {
            ExitConclusion::NoConfirmedFreeBranch
        };
        let bottleneck = if narrow && uncertain {
            BottleneckEvidence::NarrowWithUnknownAdjacency
        } else if uncertain {
            BottleneckEvidence::UnknownAdjacent
        } else if narrow {
            BottleneckEvidence::NarrowConfirmedFreeGraph
        } else {
            BottleneckEvidence::NoneObserved
        };
        rows.push(EscapeEvidence {
            candidate_index: u8::try_from(candidate_index).map_err(|_| EscapeError::Capacity)?,
            region_id: id,
            region_cells,
            confirmed_free_exits: endpoint_free,
            onward_branches: endpoint_onward,
            unresolved_neighbors: endpoint_unresolved,
            conclusion,
            bottleneck,
            observed_dead_end_cells: dead_ends,
        });
    }
    Ok((rows, visits))
}

/// Reconstructs matching Phase 4 evidence and analyzes Stage 2 paths. No actions are returned.
pub fn analyze(frame: &RouteFrame, candidates: &CandidateSet) -> Result<EscapeReport, EscapeError> {
    use crate::route_trace::{self, Stage as TraceStage};
    if candidates.evidence != frame.identity() {
        return Err(EscapeError::EvidenceMismatch);
    }
    if candidates.candidates.is_empty() {
        return Err(EscapeError::IncompleteEvidence);
    }
    let input = frame.geometry();
    let config = IndexConfig::default();
    let index = route_trace::timed(TraceStage::SpatialIndex, || {
        SpatialIndex::build(input, config)
    })
    .map_err(|error| match error {
        IndexError::TooManyCells | IndexError::TooManyReferences => EscapeError::Capacity,
        IndexError::AllocationFailed => EscapeError::AllocationFailed,
        _ => EscapeError::InvalidGeometry,
    })?;
    let identity = frame.identity();
    if identity.grid_cell_size_bits != config.cell_size.to_bits()
        || (identity.grid_width, identity.grid_height) != index.dimensions()
        || identity.grid_references != index.reference_count()
    {
        return Err(EscapeError::EvidenceMismatch);
    }
    let local_id = match frame.local() {
        LocalState::Present(id) => id,
        _ => return Err(EscapeError::IncompleteEvidence),
    };
    let local = input
        .players
        .iter()
        .find(|p| p.player_id == local_id)
        .ok_or(EscapeError::IncompleteEvidence)?;
    let (seed_x, seed_y) = index
        .cell_at(local.position)
        .ok_or(EscapeError::InvalidGeometry)?;
    if candidates
        .candidates
        .iter()
        .any(|path| path.cells[0].x as usize != seed_x || path.cells[0].y as usize != seed_y)
    {
        return Err(EscapeError::InvalidCandidate);
    }
    let space = route_trace::timed(TraceStage::FreeSpace, || FreeSpace::analyze(input, &index))
        .map_err(|error| match error {
            SpaceError::AllocationFailed => EscapeError::AllocationFailed,
            _ => EscapeError::InvalidGeometry,
        })?;
    if !space.rim_verified {
        return Err(EscapeError::IncompleteEvidence);
    }
    let reach = route_trace::timed(TraceStage::Reachability, || {
        Reachability::analyze(input, &index, &space, &[], ReachabilityConfig::default())
    })
    .map_err(|error| match error {
        ReachabilityError::TooManyCells
        | ReachabilityError::TooManyRegions
        | ReachabilityError::TooManySeeds => EscapeError::Capacity,
        ReachabilityError::AllocationFailed => EscapeError::AllocationFailed,
        _ => EscapeError::InvalidGeometry,
    })?;
    let (rows, visits) = analyze_grid(
        &index,
        &space,
        &reach,
        &candidates.candidates,
        MAX_EVIDENCE_VISITS,
    )?;
    Ok(EscapeReport {
        evidence: identity,
        visits,
        regions: reach.regions.len(),
        candidates: rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{
            ARENA_OBSERVATION_ABI_VERSION, ArenaBounds, ArenaCoord, ArenaGameState,
            ArenaObservation, ArenaPlayerState, ArenaWallSegment,
        },
        route_candidates,
    };

    #[derive(Clone)]
    struct Fixture {
        walls: Vec<ArenaWallSegment>,
        player: ArenaPlayerState,
        side: f32,
    }

    impl Fixture {
        fn new(side: f32, x: f32, y: f32) -> Self {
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
            let player = ArenaPlayerState {
                player_id: 1,
                team_id: 1,
                position: ArenaCoord { x, y },
                direction: ArenaCoord { x: 1., y: 0. },
                speed: 10.,
                face_index: 0,
                flags: 0xb,
                round_number: 2,
                last_turn_tick: 0,
                reserved: [1_f64.to_bits(), 0_f64.to_bits(), 0],
            };
            Self {
                walls,
                player,
                side,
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
        fn frame(&self) -> Result<RouteFrame, crate::route_input::RouteInputError> {
            let obs = ArenaObservation {
                abi_version: ARENA_OBSERVATION_ABI_VERSION,
                generation: 2,
                capture_tick: 5,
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
                    alive_players: 1,
                    total_players: 1,
                    arena_area: self.side * self.side,
                    reserved: [0; 4],
                },
                walls: self.walls.as_ptr(),
                wall_count: self.walls.len(),
                players: &self.player,
                player_count: 1,
                reserved: [1_f64.to_bits(), 0, 0, 0],
            };
            unsafe { RouteFrame::from_live(&obs, 2, 5, None) }
        }
    }

    fn path(cells: &[(u16, u16)]) -> Candidate {
        let mut candidate = Candidate {
            cells: [Cell::default(); MAX_STEPS + 1],
            len: cells.len() as u8,
            first_branch: 0,
        };
        for (i, &(x, y)) in cells.iter().enumerate() {
            candidate.cells[i] = Cell { x, y };
        }
        candidate
    }

    fn report_for(
        fixture: &Fixture,
        candidates: Vec<Candidate>,
    ) -> Result<EscapeReport, EscapeError> {
        let mut fixture = fixture.clone();
        if let Some(first) = candidates.first() {
            fixture.player.position = ArenaCoord {
                x: f32::from(first.cells[0].x) * 16. + 8.,
                y: f32::from(first.cells[0].y) * 16. + 8.,
            };
        }
        let frame = fixture.frame().unwrap();
        analyze(
            &frame,
            &CandidateSet {
                evidence: frame.identity(),
                status: route_candidates::CandidateStatus::Complete,
                visits: 0,
                candidates,
            },
        )
    }

    #[test]
    fn open_region_multiple_exits_and_determinism() {
        let fixture = Fixture::new(160., 80., 80.);
        let frame = fixture.frame().unwrap();
        let candidates = route_candidates::generate(&frame).unwrap();
        let first = analyze(&frame, &candidates).unwrap();
        assert_eq!(first.candidates.len(), candidates.candidates.len());
        assert!(first.regions >= 1);
        assert!(first.visits <= MAX_EVIDENCE_VISITS);
        assert!(first.candidates.iter().any(|row| row.onward_branches >= 2));
        for _ in 0..5 {
            let next = analyze(&frame, &candidates).unwrap();
            assert_eq!(next.candidates, first.candidates);
            assert_eq!(next.visits, first.visits);
        }
    }

    #[test]
    fn unknown_trails_and_narrow_corridor_do_not_imply_safety() {
        let mut fixture = Fixture::new(160., 80., 80.);
        fixture.trail(55., 0., 55., 160.);
        fixture.trail(105., 0., 105., 160.);
        let result = report_for(&fixture, vec![path(&[(5, 5), (5, 4)])]).unwrap();
        let row = result.candidates[0];
        assert!(row.region_cells > 0);
        assert!(row.unresolved_neighbors > 0);
        assert_eq!(row.bottleneck, BottleneckEvidence::UnknownAdjacent);
        assert!(row.onward_branches <= 2);
    }

    #[test]
    fn observed_dead_end_is_graph_proxy_and_ambiguous_when_surrounded() {
        let mut fixture = Fixture::new(80., 40., 40.);
        fixture.trail(20., 20., 20., 30.);
        fixture.trail(55., 20., 55., 30.);
        let result = report_for(&fixture, vec![path(&[(2, 2), (2, 1)])]).unwrap();
        let row = result.candidates[0];
        assert_eq!(row.onward_branches, 0);
        assert!(row.observed_dead_end_cells > 0);
        assert!(row.unresolved_neighbors > 0);
        assert_eq!(row.conclusion, ExitConclusion::InsufficientEvidence);
        assert_eq!(
            row.bottleneck,
            BottleneckEvidence::NarrowWithUnknownAdjacency
        );
    }

    #[test]
    fn disconnected_regions_and_invalid_paths_fail_closed() {
        let mut fixture = Fixture::new(160., 32., 80.);
        fixture.trail(80., 0., 80., 160.);
        let left = report_for(&fixture, vec![path(&[(2, 5), (2, 4)])]).unwrap();
        let right = report_for(&fixture, vec![path(&[(7, 5), (7, 4)])]).unwrap();
        assert_ne!(left.candidates[0].region_id, right.candidates[0].region_id);
        assert_eq!(
            report_for(&fixture, vec![path(&[(2, 5), (7, 5)])]).unwrap_err(),
            EscapeError::InvalidCandidate
        );
        assert_eq!(
            report_for(&fixture, vec![path(&[(2, 5), (3, 5), (2, 5)])]).unwrap_err(),
            EscapeError::InvalidCandidate
        );
    }

    #[test]
    fn incomplete_evidence_mismatch_and_operation_limit() {
        let mut fixture = Fixture::new(160., 80., 80.);
        fixture.walls.pop();
        assert!(matches!(
            fixture.frame(),
            Err(crate::route_input::RouteInputError::IncompleteGeometry)
        ));
        fixture = Fixture::new(160., 80., 80.);
        let frame = fixture.frame().unwrap();
        let empty = CandidateSet {
            evidence: frame.identity(),
            status: route_candidates::CandidateStatus::Complete,
            visits: 0,
            candidates: Vec::new(),
        };
        assert_eq!(
            analyze(&frame, &empty).unwrap_err(),
            EscapeError::IncompleteEvidence
        );
        let mut set = route_candidates::generate(&frame).unwrap();
        set.evidence.observation_digest ^= 1;
        assert_eq!(
            analyze(&frame, &set).unwrap_err(),
            EscapeError::EvidenceMismatch
        );
        let input = frame.geometry();
        let index = SpatialIndex::build(input, IndexConfig::default()).unwrap();
        let space = FreeSpace::analyze(input, &index).unwrap();
        let reach =
            Reachability::analyze(input, &index, &space, &[], ReachabilityConfig::default())
                .unwrap();
        assert_eq!(
            analyze_grid(&index, &space, &reach, &[path(&[(5, 5), (5, 4)])], 1).unwrap_err(),
            EscapeError::OperationLimit
        );
        assert_eq!(
            analyze_grid(
                &index,
                &space,
                &reach,
                &vec![path(&[(5, 5), (5, 4)]); MAX_CANDIDATES + 1],
                MAX_EVIDENCE_VISITS
            )
            .unwrap_err(),
            EscapeError::Capacity
        );
    }

    #[test]
    #[ignore = "synthetic release benchmark, not a live-game frame measurement"]
    fn synthetic_escape_profile() {
        for side in [256., 512., 1024.] {
            let fixture = Fixture::new(side, side / 2., side / 2.);
            let frame = fixture.frame().unwrap();
            let candidates = route_candidates::generate(&frame).unwrap();
            let started = std::time::Instant::now();
            for _ in 0..1000 {
                let _ = analyze(&frame, &candidates).unwrap();
            }
            eprintln!(
                "synthetic_escape_side={side} us_per_pass={:.3}",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
    }
}
