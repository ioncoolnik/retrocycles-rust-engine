//! Bounded geometric influence over confirmed-available cells only.
//! Influence is not native ownership, collision safety, or a prediction.

use crate::{
    free_space::{FreeSpace, SpaceClass},
    observation::{ArenaPlayerState, MAX_OBSERVATION_PLAYERS},
    reachability::Reachability,
    spatial_index::SpatialIndex,
    spatial_input::OwnedSpatialInput,
};

const UNSEEN: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
pub struct TerritoryConfig {
    pub max_cells: usize,
    pub max_players: usize,
    pub max_cell_visits: usize,
}

impl Default for TerritoryConfig {
    fn default() -> Self {
        Self {
            max_cells: 4096,
            max_players: 64,
            max_cell_visits: 4096 * 64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerritoryError {
    InvalidConfig,
    InvalidInput,
    InvalidPlayer,
    GridMismatch,
    TooManyCells,
    TooManyPlayers,
    TooMuchWork,
    AllocationFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellInfluence {
    Occupied,
    Unknown,
    Unassigned,
    Contested,
    Player(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerSeed {
    Inactive,
    Occupied,
    Unknown,
    Outside,
    KnownRegion(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerEstimate {
    pub player_id: u32,
    pub team_id: u32,
    pub seed: PlayerSeed,
    pub influenced_cells: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionEstimate {
    pub region: usize,
    pub available_cells: usize,
    pub influenced_cells: usize,
    pub contested_cells: usize,
    pub unassigned_cells: usize,
    /// Present only if one player has geometric influence over every cell.
    pub exclusively_influenced_by: Option<u32>,
}

pub struct TerritoryEstimate {
    width: usize,
    height: usize,
    cells: Vec<CellInfluence>,
    pub players: Vec<PlayerEstimate>,
    pub regions: Vec<RegionEstimate>,
    pub confirmed_available_cells: usize,
    pub confirmed_occupied_cells: usize,
    pub unknown_cells: usize,
    pub influenced_cells: usize,
    pub contested_cells: usize,
    pub unassigned_cells: usize,
    pub cell_visits: usize,
}

impl TerritoryEstimate {
    pub fn analyze(
        input: &OwnedSpatialInput,
        index: &SpatialIndex<'_>,
        space: &FreeSpace,
        reach: &Reachability,
        config: TerritoryConfig,
    ) -> Result<Self, TerritoryError> {
        if config.max_cells == 0 || config.max_players == 0 || config.max_cell_visits == 0 {
            return Err(TerritoryError::InvalidConfig);
        }
        if !index.matches(input) || !space.matches(index) || !reach.matches(index, space) {
            return Err(TerritoryError::GridMismatch);
        }
        if input.generation == 0 || input.capture_tick == 0 || !input.simulation_time.is_finite() {
            return Err(TerritoryError::InvalidInput);
        }
        let (width, height) = space.dimensions();
        let count = width
            .checked_mul(height)
            .filter(|&n| n == index.cell_count() && n > 0)
            .ok_or(TerritoryError::GridMismatch)?;
        if count > config.max_cells {
            return Err(TerritoryError::TooManyCells);
        }
        if input.players.len() > config.max_players || input.players.len() > MAX_OBSERVATION_PLAYERS
        {
            return Err(TerritoryError::TooManyPlayers);
        }

        let mut ordered: Vec<&ArenaPlayerState> = Vec::new();
        ordered
            .try_reserve_exact(input.players.len())
            .map_err(|_| TerritoryError::AllocationFailed)?;
        ordered.extend(input.players.iter());
        ordered.sort_unstable_by_key(|player| player.player_id);
        if ordered
            .iter()
            .any(|player| !valid_player(player, input.round_number, input.simulation_time))
            || ordered
                .windows(2)
                .any(|pair| pair[0].player_id == pair[1].player_id)
        {
            return Err(TerritoryError::InvalidPlayer);
        }

        let mut cells = Vec::new();
        cells
            .try_reserve_exact(count)
            .map_err(|_| TerritoryError::AllocationFailed)?;
        for y in 0..height {
            for x in 0..width {
                cells.push(
                    match space.cell(x, y).ok_or(TerritoryError::GridMismatch)? {
                        SpaceClass::ConfirmedOccupied => CellInfluence::Occupied,
                        SpaceClass::ConfirmedAvailable => CellInfluence::Unassigned,
                        SpaceClass::Unknown => CellInfluence::Unknown,
                    },
                );
            }
        }
        let mut best = fallible_filled(count, UNSEEN)?;
        let mut distance = fallible_filled(count, UNSEEN)?;
        let mut queue = Vec::new();
        queue
            .try_reserve_exact(count)
            .map_err(|_| TerritoryError::AllocationFailed)?;
        let mut players = Vec::new();
        players
            .try_reserve_exact(ordered.len())
            .map_err(|_| TerritoryError::AllocationFailed)?;
        let mut cell_visits = 0;

        for player in ordered {
            let seed = classify_seed(player, index, space, reach);
            players.push(PlayerEstimate {
                player_id: player.player_id,
                team_id: player.team_id,
                seed,
                influenced_cells: 0,
            });
            let PlayerSeed::KnownRegion(region) = seed else {
                continue;
            };
            let (sx, sy) = index
                .cell_at(player.position)
                .ok_or(TerritoryError::GridMismatch)?;
            let start = sy * width + sx;
            distance.fill(UNSEEN);
            queue.clear();
            queue.push(start);
            distance[start] = 0;
            let mut head = 0;
            while head < queue.len() {
                if cell_visits == config.max_cell_visits {
                    return Err(TerritoryError::TooMuchWork);
                }
                let cell = queue[head];
                head += 1;
                cell_visits += 1;
                let steps = distance[cell];
                if steps < best[cell] {
                    best[cell] = steps;
                    cells[cell] = CellInfluence::Player(player.player_id);
                } else if steps == best[cell]
                    && cells[cell] != CellInfluence::Player(player.player_id)
                {
                    cells[cell] = CellInfluence::Contested;
                }
                let x = cell % width;
                let y = cell / width;
                let neighbors = [
                    (x > 0).then(|| cell - 1),
                    (x + 1 < width).then(|| cell + 1),
                    (y > 0).then(|| cell - width),
                    (y + 1 < height).then(|| cell + width),
                ];
                for next in neighbors.into_iter().flatten() {
                    if distance[next] != UNSEEN {
                        continue;
                    }
                    if reach.region_at(next % width, next / width) == Some(region) {
                        distance[next] = steps + 1;
                        queue.push(next);
                    }
                }
            }
        }

        let mut regions = Vec::new();
        regions
            .try_reserve_exact(reach.regions.len())
            .map_err(|_| TerritoryError::AllocationFailed)?;
        for region in &reach.regions {
            regions.push(RegionEstimate {
                region: region.id,
                available_cells: region.cell_count,
                influenced_cells: 0,
                contested_cells: 0,
                unassigned_cells: 0,
                exclusively_influenced_by: None,
            });
        }
        let mut influenced_cells = 0;
        let mut contested_cells = 0;
        let mut unassigned_cells = 0;
        let mut candidate_owner = fallible_filled(regions.len(), 0_u32)?;
        let mut mixed = fallible_filled(regions.len(), false)?;
        for (cell, assignment) in cells.iter().enumerate() {
            let Some(region) = reach.region_at(cell % width, cell / width) else {
                continue;
            };
            let estimate = regions
                .get_mut(region)
                .ok_or(TerritoryError::GridMismatch)?;
            match assignment {
                CellInfluence::Player(id) => {
                    influenced_cells += 1;
                    estimate.influenced_cells += 1;
                    if candidate_owner[region] == 0 {
                        candidate_owner[region] = *id;
                    } else if candidate_owner[region] != *id {
                        mixed[region] = true;
                    }
                    let player = players
                        .binary_search_by_key(id, |p| p.player_id)
                        .map_err(|_| TerritoryError::GridMismatch)?;
                    players[player].influenced_cells += 1;
                }
                CellInfluence::Contested => {
                    contested_cells += 1;
                    estimate.contested_cells += 1;
                }
                CellInfluence::Unassigned => {
                    unassigned_cells += 1;
                    estimate.unassigned_cells += 1;
                }
                CellInfluence::Occupied | CellInfluence::Unknown => {
                    return Err(TerritoryError::GridMismatch);
                }
            }
        }
        for (id, estimate) in regions.iter_mut().enumerate() {
            if !mixed[id] && estimate.influenced_cells == estimate.available_cells {
                estimate.exclusively_influenced_by = Some(candidate_owner[id]);
            }
        }
        let [
            confirmed_occupied_cells,
            confirmed_available_cells,
            unknown_cells,
        ] = space.counts();
        if influenced_cells + contested_cells + unassigned_cells != confirmed_available_cells {
            return Err(TerritoryError::GridMismatch);
        }
        Ok(Self {
            width,
            height,
            cells,
            players,
            regions,
            confirmed_available_cells,
            confirmed_occupied_cells,
            unknown_cells,
            influenced_cells,
            contested_cells,
            unassigned_cells,
            cell_visits,
        })
    }

    pub fn cell(&self, x: usize, y: usize) -> Option<CellInfluence> {
        (x < self.width && y < self.height).then(|| self.cells[y * self.width + x])
    }

    /// Fraction with known geometric classification, not a success probability.
    pub fn classification_coverage(&self) -> f64 {
        let total = self.width * self.height;
        (self.confirmed_available_cells + self.confirmed_occupied_cells) as f64 / total as f64
    }

    /// Fraction of available cells reached by at least one eligible seed.
    pub fn influence_coverage(&self) -> Option<f64> {
        (self.confirmed_available_cells > 0).then(|| {
            (self.influenced_cells + self.contested_cells) as f64
                / self.confirmed_available_cells as f64
        })
    }

    /// Fraction with unknown captured geometry, not prediction confidence.
    pub fn unknown_coverage(&self) -> f64 {
        self.unknown_cells as f64 / (self.width * self.height) as f64
    }
}

fn fallible_filled<T: Clone>(count: usize, value: T) -> Result<Vec<T>, TerritoryError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| TerritoryError::AllocationFailed)?;
    values.resize(count, value);
    Ok(values)
}

fn valid_player(player: &ArenaPlayerState, round: u32, now: f64) -> bool {
    player.player_id != 0
        && player.round_number == round
        && player.flags & !0x3f == 0
        && player.position.x.is_finite()
        && player.position.y.is_finite()
        && player.direction.x.is_finite()
        && player.direction.y.is_finite()
        && (player.direction.x != 0.0 || player.direction.y != 0.0)
        && player.speed.is_finite()
        && player.speed >= 0.0
        && f64::from_bits(player.reserved[0]).is_finite()
        && f64::from_bits(player.reserved[1]).is_finite()
        && (!player.is_alive() || (now - f64::from_bits(player.reserved[0])).abs() <= 0.25)
}

fn classify_seed(
    player: &ArenaPlayerState,
    index: &SpatialIndex<'_>,
    space: &FreeSpace,
    reach: &Reachability,
) -> PlayerSeed {
    if !player.is_alive() || !player.is_active() {
        return PlayerSeed::Inactive;
    }
    let Some((x, y)) = index.cell_at(player.position) else {
        return PlayerSeed::Outside;
    };
    match space.cell(x, y) {
        Some(SpaceClass::ConfirmedOccupied) => PlayerSeed::Occupied,
        Some(SpaceClass::Unknown) => PlayerSeed::Unknown,
        Some(SpaceClass::ConfirmedAvailable) => reach
            .region_at(x, y)
            .map(PlayerSeed::KnownRegion)
            .unwrap_or(PlayerSeed::Unknown),
        None => PlayerSeed::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaBounds, ArenaCoord, ArenaWallSegment},
        reachability::ReachabilityConfig,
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

    fn player(id: u32, x: f32, y: f32) -> ArenaPlayerState {
        ArenaPlayerState {
            player_id: id,
            team_id: id,
            position: point(x, y),
            direction: point(1.0, 0.0),
            speed: 10.0,
            face_index: 0,
            flags: 3,
            round_number: 1,
            last_turn_tick: 0,
            reserved: [0; 3],
        }
    }

    fn trail(input: &mut OwnedSpatialInput) {
        let id = input.spans.len() as u64 + 1;
        input.spans.push(OwnedSpan {
            geometry: ArenaWallSegment {
                start: point(4.0, 1.0),
                end: point(4.0, 7.0),
                height: 0.0,
                obstacle: 0,
                owner_id: 7,
                team_id: 1,
                creation_tick: 0,
                segment_id: id,
            },
            collision: CollisionKnowledge::UnknownTrail,
        });
    }

    fn analyze(
        input: &OwnedSpatialInput,
        cell_size: f32,
        config: TerritoryConfig,
    ) -> Result<TerritoryEstimate, TerritoryError> {
        let index = SpatialIndex::build(
            input,
            IndexConfig {
                cell_size,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(input, &index).unwrap();
        let reach =
            Reachability::analyze(input, &index, &space, &[], ReachabilityConfig::default())
                .unwrap();
        TerritoryEstimate::analyze(input, &index, &space, &reach, config)
    }

    #[test]
    fn disconnected_regions_have_separate_geometric_influence() {
        let mut input = square(8.0);
        trail(&mut input);
        input.players = vec![player(20, 5.5, 2.5), player(10, 2.5, 2.5)];
        let result = analyze(&input, 1.0, TerritoryConfig::default()).unwrap();
        assert_eq!(result.regions.len(), 2);
        assert_eq!(result.regions[0].exclusively_influenced_by, Some(10));
        assert_eq!(result.regions[1].exclusively_influenced_by, Some(20));
        assert_eq!(result.players[0].player_id, 10);
        assert_eq!(result.players[0].influenced_cells, 12);
        assert_eq!(result.players[1].influenced_cells, 12);
        assert_eq!(result.confirmed_available_cells, 24);
        assert_eq!(result.unknown_cells, 12);
        assert_eq!(result.contested_cells, 0);
        assert_eq!(result.unassigned_cells, 0);
        assert_eq!(result.cell(3, 2), Some(CellInfluence::Unknown));
        assert_eq!(result.cell(0, 0), Some(CellInfluence::Occupied));
        assert!(result.classification_coverage() < 1.0);
        assert_eq!(result.influence_coverage(), Some(1.0));
    }

    #[test]
    fn equal_distance_and_overlapping_seeds_are_contested() {
        let mut input = square(8.0);
        input.players = vec![player(9, 4.5, 3.5), player(2, 2.5, 3.5)];
        let result = analyze(&input, 1.0, TerritoryConfig::default()).unwrap();
        assert_eq!(result.cell(3, 3), Some(CellInfluence::Contested));
        assert_eq!(result.cell(1, 3), Some(CellInfluence::Player(2)));
        assert_eq!(result.cell(5, 3), Some(CellInfluence::Player(9)));
        assert_eq!(result.regions[0].exclusively_influenced_by, None);
        let again = analyze(&input, 1.0, TerritoryConfig::default()).unwrap();
        assert_eq!(result.players, again.players);
        assert_eq!(result.contested_cells, again.contested_cells);
        input.players[1].position = input.players[0].position;
        let overlap = analyze(&input, 1.0, TerritoryConfig::default()).unwrap();
        assert_eq!(overlap.influenced_cells, 0);
        assert_eq!(overlap.contested_cells, overlap.confirmed_available_cells);
    }

    #[test]
    fn unknown_trails_and_unseeded_regions_are_not_assigned() {
        let mut input = square(8.0);
        trail(&mut input);
        trail(&mut input);
        input.players = vec![player(1, 4.0, 2.5), player(2, 0.0, 0.0)];
        let result = analyze(&input, 1.0, TerritoryConfig::default()).unwrap();
        assert_eq!(result.players[0].seed, PlayerSeed::Unknown);
        assert_eq!(result.players[1].seed, PlayerSeed::Occupied);
        assert_eq!(result.influenced_cells, 0);
        assert_eq!(result.unassigned_cells, result.confirmed_available_cells);
        assert_eq!(result.cell(4, 2), Some(CellInfluence::Unknown));
        input.players[0].flags = 0;
        let inactive = analyze(&input, 1.0, TerritoryConfig::default()).unwrap();
        assert_eq!(inactive.players[0].seed, PlayerSeed::Inactive);
    }

    #[test]
    fn incomplete_rim_and_outside_seed_cannot_claim_territory() {
        let mut input = square(8.0);
        input.spans.pop();
        input.players = vec![player(1, 2.5, 2.5), player(2, -1.0, 2.5)];
        let result = analyze(&input, 1.0, TerritoryConfig::default()).unwrap();
        assert_eq!(result.confirmed_available_cells, 0);
        assert_eq!(result.influenced_cells, 0);
        assert!(result.unknown_cells > 0);
        assert_eq!(result.players[0].seed, PlayerSeed::Unknown);
        assert_eq!(result.players[1].seed, PlayerSeed::Outside);
        assert_eq!(result.influence_coverage(), None);
    }

    #[test]
    fn invalid_players_mismatch_and_limits_fail_explicitly() {
        let mut input = square(8.0);
        input.players = vec![player(1, 2.5, 2.5), player(2, 5.5, 2.5)];
        assert!(matches!(
            analyze(
                &input,
                1.0,
                TerritoryConfig {
                    max_cells: 8,
                    ..TerritoryConfig::default()
                }
            ),
            Err(TerritoryError::TooManyCells)
        ));
        assert!(matches!(
            analyze(
                &input,
                1.0,
                TerritoryConfig {
                    max_players: 1,
                    ..TerritoryConfig::default()
                }
            ),
            Err(TerritoryError::TooManyPlayers)
        ));
        assert!(matches!(
            analyze(
                &input,
                1.0,
                TerritoryConfig {
                    max_cell_visits: 1,
                    ..TerritoryConfig::default()
                }
            ),
            Err(TerritoryError::TooMuchWork)
        ));
        assert!(matches!(
            analyze(
                &input,
                1.0,
                TerritoryConfig {
                    max_cells: 0,
                    ..TerritoryConfig::default()
                }
            ),
            Err(TerritoryError::InvalidConfig)
        ));
        input.players[0].position.x = f32::NAN;
        assert!(matches!(
            analyze(&input, 1.0, TerritoryConfig::default()),
            Err(TerritoryError::InvalidPlayer)
        ));
        input.players[0].position.x = 2.5;
        input.players[1].player_id = 1;
        assert!(matches!(
            analyze(&input, 1.0, TerritoryConfig::default()),
            Err(TerritoryError::InvalidPlayer)
        ));
        input.players[1].player_id = 2;
        input.simulation_time = 1.0;
        assert!(matches!(
            analyze(&input, 1.0, TerritoryConfig::default()),
            Err(TerritoryError::InvalidPlayer)
        ));
        input.simulation_time = 0.0;
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 1.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        let reach =
            Reachability::analyze(&input, &index, &space, &[], ReachabilityConfig::default())
                .unwrap();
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
            TerritoryEstimate::analyze(
                &input,
                &index,
                &other_space,
                &reach,
                TerritoryConfig::default()
            ),
            Err(TerritoryError::GridMismatch)
        ));
    }

    #[test]
    #[ignore = "opt-in synthetic release benchmark; not a live frame result"]
    fn synthetic_multi_size_baseline() {
        for (size, cell_size) in [(8.0, 1.0), (64.0, 2.0), (256.0, 4.0)] {
            let mut input = square(size);
            input.players = vec![
                player(1, cell_size * 2.5, cell_size * 2.5),
                player(2, size - cell_size * 2.5, size - cell_size * 2.5),
            ];
            let index = SpatialIndex::build(
                &input,
                IndexConfig {
                    cell_size,
                    ..IndexConfig::default()
                },
            )
            .unwrap();
            let space = FreeSpace::analyze(&input, &index).unwrap();
            let reach =
                Reachability::analyze(&input, &index, &space, &[], ReachabilityConfig::default())
                    .unwrap();
            let start = std::time::Instant::now();
            for _ in 0..100 {
                std::hint::black_box(
                    TerritoryEstimate::analyze(
                        &input,
                        &index,
                        &space,
                        &reach,
                        TerritoryConfig::default(),
                    )
                    .unwrap(),
                );
            }
            println!(
                "size={size} cells={} players=2 100 territory passes={:?}",
                index.cell_count(),
                start.elapsed()
            );
        }
        let mut input = square(256.0);
        input.players = (0..64)
            .map(|i| {
                player(
                    i + 1,
                    10.0 + (i % 8) as f32 * 28.0,
                    10.0 + (i / 8) as f32 * 28.0,
                )
            })
            .collect();
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 4.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let space = FreeSpace::analyze(&input, &index).unwrap();
        let reach =
            Reachability::analyze(&input, &index, &space, &[], ReachabilityConfig::default())
                .unwrap();
        let start = std::time::Instant::now();
        for _ in 0..10 {
            std::hint::black_box(
                TerritoryEstimate::analyze(
                    &input,
                    &index,
                    &space,
                    &reach,
                    TerritoryConfig::default(),
                )
                .unwrap(),
            );
        }
        println!(
            "size=256 cells=4096 players=64 10 territory passes={:?}",
            start.elapsed()
        );
    }
}
