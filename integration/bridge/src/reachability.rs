//! Deterministic four-neighbor connectivity through confirmed-available cells.
//! Unknown and occupied cells are never traversed. This does not predict
//! native collisions or future safety.

use crate::{
    free_space::{FreeSpace, SpaceClass},
    observation::ArenaCoord,
    spatial_index::{GridIdentity, SpatialIndex},
    spatial_input::OwnedSpatialInput,
};

const UNASSIGNED: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
pub struct ReachabilityConfig {
    pub max_cells: usize,
    pub max_regions: usize,
    pub max_seeds: usize,
}

impl Default for ReachabilityConfig {
    fn default() -> Self {
        Self {
            max_cells: 4096,
            max_regions: 4096,
            max_seeds: 64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReachabilityError {
    InvalidConfig,
    InvalidGeometry,
    GridMismatch,
    TooManyCells,
    TooManyRegions,
    TooManySeeds,
    AllocationFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedReachability {
    KnownRegion {
        region: usize,
        reachable_cells: usize,
    },
    Occupied,
    Unknown,
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub id: usize,
    pub cell_count: usize,
    pub min_cell: (usize, usize),
    pub max_cell: (usize, usize),
}

pub struct Reachability {
    identity: GridIdentity,
    width: usize,
    height: usize,
    labels: Vec<usize>,
    pub regions: Vec<Region>,
    pub seeds: Vec<SeedReachability>,
    pub unknown_cells: usize,
    pub occupied_cells: usize,
}

impl Reachability {
    pub fn analyze(
        input: &OwnedSpatialInput,
        index: &SpatialIndex<'_>,
        space: &FreeSpace,
        seed_positions: &[ArenaCoord],
        config: ReachabilityConfig,
    ) -> Result<Self, ReachabilityError> {
        if config.max_cells == 0 || config.max_regions == 0 || config.max_seeds == 0 {
            return Err(ReachabilityError::InvalidConfig);
        }
        if !index.matches(input) || !space.matches(index) {
            return Err(ReachabilityError::GridMismatch);
        }
        let (width, height) = space.dimensions();
        let count = width
            .checked_mul(height)
            .filter(|&n| n == index.cell_count() && n > 0)
            .ok_or(ReachabilityError::InvalidGeometry)?;
        if count > config.max_cells {
            return Err(ReachabilityError::TooManyCells);
        }
        if seed_positions.len() > config.max_seeds {
            return Err(ReachabilityError::TooManySeeds);
        }
        if seed_positions
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        {
            return Err(ReachabilityError::InvalidGeometry);
        }

        let mut labels = Vec::new();
        labels
            .try_reserve_exact(count)
            .map_err(|_| ReachabilityError::AllocationFailed)?;
        labels.resize(count, UNASSIGNED);
        let mut queue = Vec::new();
        queue
            .try_reserve_exact(count)
            .map_err(|_| ReachabilityError::AllocationFailed)?;
        let mut regions = Vec::new();
        regions
            .try_reserve_exact(count.min(config.max_regions))
            .map_err(|_| ReachabilityError::AllocationFailed)?;
        let mut unknown_cells = 0;
        let mut occupied_cells = 0;

        // Row-major starts and fixed neighbor order yield stable region IDs.
        for start in 0..count {
            let x = start % width;
            let y = start / width;
            match space.cell(x, y).ok_or(ReachabilityError::InvalidGeometry)? {
                SpaceClass::Unknown => unknown_cells += 1,
                SpaceClass::ConfirmedOccupied => occupied_cells += 1,
                SpaceClass::ConfirmedAvailable if labels[start] == UNASSIGNED => {
                    if regions.len() == config.max_regions {
                        return Err(ReachabilityError::TooManyRegions);
                    }
                    let id = regions.len();
                    let mut region = Region {
                        id,
                        cell_count: 0,
                        min_cell: (x, y),
                        max_cell: (x, y),
                    };
                    queue.clear();
                    queue.push(start);
                    labels[start] = id;
                    let mut head = 0;
                    while head < queue.len() {
                        let cell = queue[head];
                        head += 1;
                        let cx = cell % width;
                        let cy = cell / width;
                        region.cell_count += 1;
                        region.min_cell.0 = region.min_cell.0.min(cx);
                        region.min_cell.1 = region.min_cell.1.min(cy);
                        region.max_cell.0 = region.max_cell.0.max(cx);
                        region.max_cell.1 = region.max_cell.1.max(cy);
                        let neighbors = [
                            (cx > 0).then(|| cell - 1),
                            (cx + 1 < width).then(|| cell + 1),
                            (cy > 0).then(|| cell - width),
                            (cy + 1 < height).then(|| cell + width),
                        ];
                        for next in neighbors.into_iter().flatten() {
                            if labels[next] != UNASSIGNED {
                                continue;
                            }
                            let nx = next % width;
                            let ny = next / width;
                            if space.cell(nx, ny) == Some(SpaceClass::ConfirmedAvailable) {
                                labels[next] = id;
                                queue.push(next);
                            }
                        }
                    }
                    regions.push(region);
                }
                SpaceClass::ConfirmedAvailable => {}
            }
        }

        let mut seeds = Vec::new();
        seeds
            .try_reserve_exact(seed_positions.len())
            .map_err(|_| ReachabilityError::AllocationFailed)?;
        for &position in seed_positions {
            let result = if let Some((x, y)) = index.cell_at(position) {
                match space.cell(x, y).ok_or(ReachabilityError::InvalidGeometry)? {
                    SpaceClass::ConfirmedAvailable => {
                        let id = labels[y * width + x];
                        let region = regions.get(id).ok_or(ReachabilityError::InvalidGeometry)?;
                        SeedReachability::KnownRegion {
                            region: id,
                            reachable_cells: region.cell_count,
                        }
                    }
                    SpaceClass::ConfirmedOccupied => SeedReachability::Occupied,
                    SpaceClass::Unknown => SeedReachability::Unknown,
                }
            } else {
                SeedReachability::Outside
            };
            seeds.push(result);
        }
        Ok(Self {
            identity: space.identity(),
            width,
            height,
            labels,
            regions,
            seeds,
            unknown_cells,
            occupied_cells,
        })
    }

    pub fn region_at(&self, x: usize, y: usize) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let label = self.labels[y * self.width + x];
        (label != UNASSIGNED).then_some(label)
    }

    pub fn known_reachable_cells(&self) -> usize {
        self.regions.iter().map(|region| region.cell_count).sum()
    }

    pub fn matches(&self, index: &SpatialIndex<'_>, space: &FreeSpace) -> bool {
        self.identity == index.identity()
            && space.matches(index)
            && self.width == space.dimensions().0
            && self.height == space.dimensions().1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaBounds, ArenaWallSegment},
        spatial_index::IndexConfig,
        spatial_input::{CollisionKnowledge, OwnedSpan},
    };

    fn point(x: f32, y: f32) -> ArenaCoord {
        ArenaCoord { x, y }
    }

    fn square(size: f32) -> OwnedSpatialInput {
        let corners = [
            point(0.0, 0.0),
            point(size, 0.0),
            point(size, size),
            point(0.0, size),
        ];
        let spans = (0..4)
            .map(|i| OwnedSpan {
                geometry: ArenaWallSegment {
                    start: corners[i],
                    end: corners[(i + 1) % 4],
                    height: 1.0,
                    obstacle: 1,
                    owner_id: 0,
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: i as u64 + 1,
                },
                collision: CollisionKnowledge::KnownRim,
            })
            .collect();
        OwnedSpatialInput {
            bounds: ArenaBounds {
                min: corners[0],
                max: corners[2],
            },
            generation: 1,
            capture_tick: 1,
            round_number: 1,
            simulation_time: 0.0,
            spans,
            players: vec![],
        }
    }

    fn trail(input: &mut OwnedSpatialInput, top: f32) {
        input.spans.push(OwnedSpan {
            geometry: ArenaWallSegment {
                start: point(4.0, 1.0),
                end: point(4.0, top),
                height: 0.0,
                obstacle: 0,
                owner_id: 7,
                team_id: 1,
                creation_tick: 0,
                segment_id: input.spans.len() as u64 + 1,
            },
            collision: CollisionKnowledge::UnknownTrail,
        });
    }

    #[test]
    fn disconnected_regions_and_unknown_occupied_outside_seeds() {
        let mut input = square(8.0);
        trail(&mut input, 7.0);
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 1.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        let seeds = [
            point(2.5, 2.5),
            point(5.5, 2.5),
            point(4.0, 2.5),
            point(0.5, 0.5),
            point(-1.0, 2.0),
        ];
        let result = Reachability::analyze(
            &input,
            &index,
            &space,
            &seeds,
            ReachabilityConfig::default(),
        )
        .unwrap();
        assert_eq!(result.regions.len(), 2);
        assert_eq!(result.regions[0].cell_count, 12);
        assert_eq!(result.regions[1].cell_count, 12);
        assert_eq!(result.known_reachable_cells(), 24);
        assert!(result.unknown_cells > 0);
        assert_eq!(
            result.seeds[0],
            SeedReachability::KnownRegion {
                region: 0,
                reachable_cells: 12
            }
        );
        assert_eq!(
            result.seeds[1],
            SeedReachability::KnownRegion {
                region: 1,
                reachable_cells: 12
            }
        );
        assert_eq!(result.seeds[2], SeedReachability::Unknown);
        assert_eq!(result.seeds[3], SeedReachability::Occupied);
        assert_eq!(result.seeds[4], SeedReachability::Outside);
        assert_eq!(result.region_at(2, 2), Some(0));
        assert_eq!(result.region_at(4, 2), None);
        assert_eq!(result.region_at(8, 2), None);
        let again = Reachability::analyze(
            &input,
            &index,
            &space,
            &seeds,
            ReachabilityConfig::default(),
        )
        .unwrap();
        assert_eq!(result.regions, again.regions);
        assert_eq!(result.seeds, again.seeds);
    }

    #[test]
    fn narrow_passage_connects_known_cells_without_crossing_unknown() {
        let mut input = square(8.0);
        trail(&mut input, 4.5);
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 1.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        let seeds = [point(2.5, 2.5), point(5.5, 2.5)];
        let result = Reachability::analyze(
            &input,
            &index,
            &space,
            &seeds,
            ReachabilityConfig::default(),
        )
        .unwrap();
        assert_eq!(result.regions.len(), 1);
        assert_eq!(result.region_at(3, 2), None);
        assert_eq!(result.region_at(3, 5), Some(0));
        assert_eq!(result.seeds[0], result.seeds[1]);
    }

    #[test]
    fn open_rim_reports_unknown_instead_of_reachable() {
        let mut input = square(8.0);
        input.spans.pop();
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 1.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        let result = Reachability::analyze(
            &input,
            &index,
            &space,
            &[point(2.5, 2.5)],
            ReachabilityConfig::default(),
        )
        .unwrap();
        assert!(result.regions.is_empty());
        assert_eq!(result.known_reachable_cells(), 0);
        assert_eq!(result.seeds, [SeedReachability::Unknown]);
    }

    #[test]
    fn invalid_geometry_grid_mismatch_and_capacity_fail_explicitly() {
        let mut input = square(8.0);
        trail(&mut input, 7.0);
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 1.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        let seeds = [point(2.5, 2.5), point(5.5, 2.5)];
        let run = |config, points: &[ArenaCoord]| {
            Reachability::analyze(&input, &index, &space, points, config)
        };
        assert!(matches!(
            run(
                ReachabilityConfig {
                    max_cells: 8,
                    ..ReachabilityConfig::default()
                },
                &seeds
            ),
            Err(ReachabilityError::TooManyCells)
        ));
        assert!(matches!(
            run(
                ReachabilityConfig {
                    max_regions: 1,
                    ..ReachabilityConfig::default()
                },
                &seeds
            ),
            Err(ReachabilityError::TooManyRegions)
        ));
        assert!(matches!(
            run(
                ReachabilityConfig {
                    max_seeds: 1,
                    ..ReachabilityConfig::default()
                },
                &seeds
            ),
            Err(ReachabilityError::TooManySeeds)
        ));
        assert!(matches!(
            run(ReachabilityConfig::default(), &[point(f32::NAN, 2.0)]),
            Err(ReachabilityError::InvalidGeometry)
        ));
        assert!(matches!(
            run(
                ReachabilityConfig {
                    max_cells: 0,
                    ..ReachabilityConfig::default()
                },
                &seeds
            ),
            Err(ReachabilityError::InvalidConfig)
        ));
        let other = square(8.0);
        let other_index = SpatialIndex::build(
            &other,
            IndexConfig {
                cell_size: 2.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let other_space = FreeSpace::analyze(&other, &other_index).unwrap();
        assert!(matches!(
            Reachability::analyze(
                &input,
                &index,
                &other_space,
                &seeds,
                ReachabilityConfig::default()
            ),
            Err(ReachabilityError::GridMismatch)
        ));
    }

    #[test]
    #[ignore = "opt-in synthetic release benchmark; not a live frame result"]
    fn synthetic_multi_size_baseline() {
        for (size, cell_size) in [(8.0, 1.0), (64.0, 2.0), (256.0, 4.0)] {
            let input = square(size);
            let index = SpatialIndex::build(
                &input,
                IndexConfig {
                    cell_size,
                    ..IndexConfig::default()
                },
            )
            .unwrap();
            let space = FreeSpace::analyze(&input, &index).unwrap();
            let seed = [point(size / 2.0, size / 2.0)];
            let start = std::time::Instant::now();
            for _ in 0..100 {
                std::hint::black_box(
                    Reachability::analyze(
                        &input,
                        &index,
                        &space,
                        &seed,
                        ReachabilityConfig::default(),
                    )
                    .unwrap(),
                );
            }
            println!(
                "size={size} cells={} 100 reachability passes={:?}",
                index.cell_count(),
                start.elapsed()
            );
        }
    }
}
