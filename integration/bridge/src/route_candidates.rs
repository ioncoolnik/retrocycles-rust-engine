//! Bounded geometric cell-path hypotheses. They are not native-steerable routes.

use crate::{
    free_space::{FreeSpace, SpaceClass, SpaceError},
    opponent_input::LocalState,
    route_input::{EvidenceIdentity, RouteFrame},
    spatial_index::{IndexConfig, IndexError, SpatialIndex},
};

pub const MAX_CELLS: usize = 4096;
pub const MAX_CANDIDATES: usize = 64;
pub const MAX_STEPS: usize = 12;
pub const MAX_VISITS: usize = 32_768;
const BRANCHES: usize = 4;
const PER_BRANCH: usize = MAX_CANDIDATES / BRANCHES;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cell {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Includes the seed cell, so `len - 1` is the number of grid steps.
    pub cells: [Cell; MAX_STEPS + 1],
    pub len: u8,
    /// Canonical direction index: north, east, south, west.
    pub first_branch: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateStatus {
    Complete,
    CandidateLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateError {
    MissingLocal,
    AmbiguousLocal,
    InvalidGeometry,
    IncompleteEvidence,
    BlockedSeed,
    UnknownSeed,
    NoConfirmedRoute,
    Capacity,
    VisitLimit,
    AllocationFailed,
    GridMismatch,
}

#[derive(Debug)]
pub struct CandidateSet {
    pub evidence: EvidenceIdentity,
    pub status: CandidateStatus,
    pub visits: usize,
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Copy)]
struct Node {
    cell: Cell,
    parent: usize,
    depth: u8,
    branch: u8,
}

fn neighbour(cell: Cell, branch: usize, width: usize, height: usize) -> Option<Cell> {
    let (x, y) = (usize::from(cell.x), usize::from(cell.y));
    let (x, y) = match branch {
        0 if y > 0 => (x, y - 1),
        1 if x.checked_add(1)? < width => (x + 1, y),
        2 if y.checked_add(1)? < height => (x, y + 1),
        3 if x > 0 => (x - 1, y),
        _ => return None,
    };
    Some(Cell {
        x: u16::try_from(x).ok()?,
        y: u16::try_from(y).ok()?,
    })
}

fn search(
    index: &SpatialIndex<'_>,
    space: &FreeSpace,
    seed: Cell,
) -> Result<(Vec<Candidate>, usize, CandidateStatus), CandidateError> {
    search_limited(index, space, seed, MAX_VISITS)
}

fn search_limited(
    index: &SpatialIndex<'_>,
    space: &FreeSpace,
    seed: Cell,
    visit_limit: usize,
) -> Result<(Vec<Candidate>, usize, CandidateStatus), CandidateError> {
    if !space.matches(index) {
        return Err(CandidateError::GridMismatch);
    }
    let (width, height) = index.dimensions();
    let cells = width.checked_mul(height).ok_or(CandidateError::Capacity)?;
    if cells == 0 || cells > MAX_CELLS || width > u16::MAX as usize || height > u16::MAX as usize {
        return Err(CandidateError::Capacity);
    }
    if usize::from(seed.x) >= width || usize::from(seed.y) >= height {
        return Err(CandidateError::InvalidGeometry);
    }
    match space.cell(usize::from(seed.x), usize::from(seed.y)) {
        Some(SpaceClass::ConfirmedAvailable) => {}
        Some(SpaceClass::ConfirmedOccupied) => return Err(CandidateError::BlockedSeed),
        Some(SpaceClass::Unknown) => return Err(CandidateError::UnknownSeed),
        None => return Err(CandidateError::InvalidGeometry),
    }
    let seen_len = cells
        .checked_mul(BRANCHES)
        .ok_or(CandidateError::Capacity)?;
    let mut seen = Vec::new();
    seen.try_reserve_exact(seen_len)
        .map_err(|_| CandidateError::AllocationFailed)?;
    seen.resize(seen_len, false);
    let seed_index = usize::from(seed.y) * width + usize::from(seed.x);
    for branch in 0..BRANCHES {
        seen[branch * cells + seed_index] = true;
    }
    let mut nodes = Vec::new();
    nodes
        .try_reserve_exact(MAX_VISITS + 1)
        .map_err(|_| CandidateError::AllocationFailed)?;
    nodes.push(Node {
        cell: seed,
        parent: 0,
        depth: 0,
        branch: 0,
    });
    let mut candidates = Vec::new();
    candidates
        .try_reserve_exact(MAX_CANDIDATES)
        .map_err(|_| CandidateError::AllocationFailed)?;
    let mut per_branch = [0_usize; BRANCHES];
    let mut visits = 0_usize;
    let mut cursor = 0;
    while cursor < nodes.len() {
        let node = nodes[cursor];
        if usize::from(node.depth) < MAX_STEPS {
            for direction in 0..BRANCHES {
                visits = visits.checked_add(1).ok_or(CandidateError::VisitLimit)?;
                if visits > visit_limit.min(MAX_VISITS) {
                    return Err(CandidateError::VisitLimit);
                }
                let Some(next) = neighbour(node.cell, direction, width, height) else {
                    continue;
                };
                if space.cell(usize::from(next.x), usize::from(next.y))
                    != Some(SpaceClass::ConfirmedAvailable)
                {
                    continue;
                }
                let first = if node.depth == 0 {
                    direction
                } else {
                    usize::from(node.branch)
                };
                if per_branch[first] >= PER_BRANCH {
                    continue;
                }
                let id = first
                    .checked_mul(cells)
                    .and_then(|v| v.checked_add(usize::from(next.y) * width + usize::from(next.x)))
                    .ok_or(CandidateError::Capacity)?;
                if seen[id] {
                    continue;
                }
                seen[id] = true;
                if nodes.len() > MAX_VISITS {
                    return Err(CandidateError::VisitLimit);
                }
                let next_node = Node {
                    cell: next,
                    parent: cursor,
                    depth: node.depth + 1,
                    branch: first as u8,
                };
                nodes.push(next_node);
                let mut path = Candidate {
                    cells: [Cell::default(); MAX_STEPS + 1],
                    len: next_node.depth + 1,
                    first_branch: first as u8,
                };
                let mut at = nodes.len() - 1;
                for slot in (0..usize::from(path.len)).rev() {
                    path.cells[slot] = nodes[at].cell;
                    at = nodes[at].parent;
                }
                candidates.push(path);
                per_branch[first] += 1;
                if candidates.len() == MAX_CANDIDATES {
                    return Ok((candidates, visits, CandidateStatus::CandidateLimit));
                }
            }
        }
        cursor += 1;
    }
    if candidates.is_empty() {
        Err(CandidateError::NoConfirmedRoute)
    } else {
        Ok((candidates, visits, CandidateStatus::Complete))
    }
}

/// Computes only geometric hypotheses from the Stage 1 owned frame.
pub fn generate(frame: &RouteFrame) -> Result<CandidateSet, CandidateError> {
    use crate::route_trace::{self, Stage as TraceStage};
    let local_id = match frame.local() {
        LocalState::Present(id) => id,
        LocalState::Missing => return Err(CandidateError::MissingLocal),
        LocalState::Ambiguous => return Err(CandidateError::AmbiguousLocal),
    };
    let input = frame.geometry();
    let local = input
        .players
        .iter()
        .find(|player| player.player_id == local_id)
        .ok_or(CandidateError::MissingLocal)?;
    let config = IndexConfig::default();
    let index = route_trace::timed(TraceStage::SpatialIndex, || {
        SpatialIndex::build(input, config)
    })
    .map_err(|error| match error {
        IndexError::TooManyCells | IndexError::TooManyReferences => CandidateError::Capacity,
        IndexError::AllocationFailed => CandidateError::AllocationFailed,
        _ => CandidateError::InvalidGeometry,
    })?;
    let (width, height) = index.dimensions();
    if frame.identity().grid_cell_size_bits != config.cell_size.to_bits()
        || frame.identity().grid_width != width
        || frame.identity().grid_height != height
        || frame.identity().grid_references != index.reference_count()
    {
        return Err(CandidateError::GridMismatch);
    }
    let space = route_trace::timed(TraceStage::FreeSpace, || FreeSpace::analyze(input, &index))
        .map_err(|error| match error {
            SpaceError::AllocationFailed => CandidateError::AllocationFailed,
            _ => CandidateError::InvalidGeometry,
        })?;
    if !space.rim_verified {
        return Err(CandidateError::IncompleteEvidence);
    }
    let (x, y) = index
        .cell_at(local.position)
        .ok_or(CandidateError::InvalidGeometry)?;
    let seed = Cell {
        x: u16::try_from(x).map_err(|_| CandidateError::Capacity)?,
        y: u16::try_from(y).map_err(|_| CandidateError::Capacity)?,
    };
    let (candidates, visits, status) = search(&index, &space, seed)?;
    Ok(CandidateSet {
        evidence: frame.identity(),
        status,
        visits,
        candidates,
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
        spatial_input::OwnedSpatialInput,
    };

    struct Fixture {
        walls: Vec<ArenaWallSegment>,
        players: Vec<ArenaPlayerState>,
        side: f32,
    }

    impl Fixture {
        fn square(side: f32) -> Self {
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
            let players = vec![ArenaPlayerState {
                player_id: 1,
                team_id: 1,
                position: ArenaCoord {
                    x: side / 2.,
                    y: side / 2.,
                },
                direction: ArenaCoord { x: 1., y: 0. },
                speed: 10.,
                face_index: 0,
                flags: 0xb,
                round_number: 2,
                last_turn_tick: 0,
                reserved: [1_f64.to_bits(), 0_f64.to_bits(), 0],
            }];
            Self {
                walls,
                players,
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

        fn obs(&self) -> ArenaObservation {
            ArenaObservation {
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
                players: self.players.as_ptr(),
                player_count: self.players.len(),
                reserved: [1_f64.to_bits(), 0, 0, 0],
            }
        }

        fn frame(&self) -> RouteFrame {
            let obs = self.obs();
            unsafe { RouteFrame::from_live(&obs, 2, 5, None) }.unwrap()
        }

        fn grid(&self) -> (OwnedSpatialInput, Cell) {
            let obs = self.obs();
            let owned = unsafe { OwnedSpatialInput::from_live(&obs, 2, 5) }.unwrap();
            let local = self.players[0].position;
            let index = SpatialIndex::build(&owned, IndexConfig::default()).unwrap();
            let (x, y) = index.cell_at(local).unwrap();
            (
                owned,
                Cell {
                    x: x as u16,
                    y: y as u16,
                },
            )
        }
    }

    #[test]
    fn open_arena_diverse_deterministic_and_bounded() {
        let frame = Fixture::square(320.).frame();
        let first = generate(&frame).unwrap();
        assert_eq!(first.status, CandidateStatus::CandidateLimit);
        assert_eq!(first.candidates.len(), MAX_CANDIDATES);
        assert!(first.visits <= MAX_VISITS);
        let branches: std::collections::BTreeSet<_> =
            first.candidates.iter().map(|p| p.first_branch).collect();
        assert_eq!(branches.len(), 4);
        let mut distinct = std::collections::BTreeSet::new();
        for path in &first.candidates {
            assert!(usize::from(path.len) <= MAX_STEPS + 1);
            assert_eq!(path.cells[0], first.candidates[0].cells[0]);
            assert!(distinct.insert((path.first_branch, path.cells[usize::from(path.len) - 1])));
        }
        for _ in 0..5 {
            assert_eq!(generate(&frame).unwrap().candidates, first.candidates);
        }
    }

    #[test]
    fn blocked_unknown_and_no_confirmed_route_are_distinct() {
        let mut fixture = Fixture::square(80.);
        fixture.players[0].position = ArenaCoord { x: 0., y: 0. };
        assert_eq!(
            generate(&fixture.frame()).unwrap_err(),
            CandidateError::BlockedSeed
        );
        fixture.players[0].position = ArenaCoord { x: 40., y: 40. };
        fixture.trail(35., 30., 35., 50.);
        assert_eq!(
            generate(&fixture.frame()).unwrap_err(),
            CandidateError::UnknownSeed
        );
        fixture = Fixture::square(48.);
        fixture.players[0].position = ArenaCoord { x: 24., y: 24. };
        assert_eq!(
            generate(&fixture.frame()).unwrap_err(),
            CandidateError::NoConfirmedRoute
        );
    }

    #[test]
    fn unknown_trail_disconnection_and_irregular_rim_do_not_create_paths() {
        let mut fixture = Fixture::square(160.);
        fixture.players[0].position = ArenaCoord { x: 32., y: 80. };
        fixture.trail(80., 0., 80., 160.);
        let frame = fixture.frame();
        let result = generate(&frame).unwrap();
        let (input, _) = fixture.grid();
        let index = SpatialIndex::build(&input, IndexConfig::default()).unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        for path in &result.candidates {
            for cell in &path.cells[..usize::from(path.len)] {
                assert_eq!(
                    space.cell(cell.x.into(), cell.y.into()),
                    Some(SpaceClass::ConfirmedAvailable)
                );
                assert!(cell.x < 5); // Cannot cross the unknown central trail.
            }
        }
        fixture = Fixture::square(160.);
        fixture.walls.pop();
        assert!(matches!(
            unsafe { RouteFrame::from_live(&fixture.obs(), 2, 5, None) },
            Err(crate::route_input::RouteInputError::IncompleteGeometry)
        ));
    }

    #[test]
    fn narrow_corridor_and_closed_irregular_boundary_stay_conservative() {
        let mut corridor = Fixture::square(160.);
        corridor.players[0].position = ArenaCoord { x: 80., y: 80. };
        corridor.trail(55., 0., 55., 160.);
        corridor.trail(105., 0., 105., 160.);
        let routes = generate(&corridor.frame()).unwrap();
        assert!(!routes.candidates.is_empty());
        assert!(routes.candidates.iter().all(|route| {
            route.cells[..usize::from(route.len)]
                .iter()
                .all(|cell| (4..=6).contains(&cell.x))
        }));

        let mut irregular = Fixture::square(160.);
        let points = [(0., 0.), (160., 0.), (160., 80.), (80., 160.), (0., 160.)];
        irregular.walls = (0..points.len())
            .map(|i| {
                let (x, y) = points[i];
                let (xx, yy) = points[(i + 1) % points.len()];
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
        irregular.players[0].position = ArenaCoord { x: 32., y: 32. };
        let frame = irregular.frame();
        let routes = generate(&frame).unwrap();
        let (input, _) = irregular.grid();
        let index = SpatialIndex::build(&input, IndexConfig::default()).unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        for route in routes.candidates {
            for cell in &route.cells[..usize::from(route.len)] {
                assert_eq!(
                    space.cell(cell.x.into(), cell.y.into()),
                    Some(SpaceClass::ConfirmedAvailable)
                );
            }
        }
    }

    #[test]
    fn capacity_and_visit_limits_are_explicit() {
        let fixture = Fixture::square(320.);
        let (input, seed) = fixture.grid();
        let index = SpatialIndex::build(&input, IndexConfig::default()).unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        assert!(matches!(
            search_limited(&index, &space, seed, 1),
            Err(CandidateError::VisitLimit)
        ));
        assert_eq!(generate(&fixture.frame()).unwrap().candidates.len(), 64);
        let huge = Fixture::square(2_000.);
        assert!(matches!(
            unsafe { RouteFrame::from_live(&huge.obs(), 2, 5, None) },
            Err(crate::route_input::RouteInputError::Capacity)
        ));
    }

    #[test]
    #[ignore = "synthetic release benchmark; no live gameplay or display measurements"]
    fn synthetic_route_candidate_sizes() {
        for side in [256., 512., 1024.] {
            let frame = Fixture::square(side).frame();
            let started = std::time::Instant::now();
            for _ in 0..1000 {
                let _ = generate(&frame).unwrap();
            }
            eprintln!(
                "synthetic_route_candidates_side={side} us_per_pass={:.3}",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
    }
}
