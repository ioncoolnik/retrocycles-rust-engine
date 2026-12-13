//! Arena Intelligence - Dynamic spatial representation for Retrocycles AI.
//!
//! This module constructs a dynamic representation of the playable arena from
//! authoritative observations. It provides spatial indexing, occupancy queries,
//! reachability analysis, territory estimation, and escape-route detection.

use crate::coord::Coord;

/// Current ABI version this crate was compiled against.
pub const ARENA_OBSERVATION_ABI_VERSION: u32 = 1;

/// A coordinate transferred by value across the C ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaCoord {
    pub x: f32,
    pub y: f32,
}

impl From<ArenaCoord> for Coord {
    fn from(value: ArenaCoord) -> Self {
        Self::new(value.x, value.y)
    }
}

impl From<Coord> for ArenaCoord {
    fn from(value: Coord) -> Self {
        Self {
            x: value.x,
            y: value.y,
        }
    }
}

/// A single wall or trail segment in the arena.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaWallSegment {
    /// Segment start endpoint
    pub start: ArenaCoord,
    /// Segment end endpoint
    pub end: ArenaCoord,
    /// Wall height (0 for trails, >0 for arena walls/rim)
    pub height: f32,
    /// Non-zero if this segment blocks movement
    pub obstacle: u32,
    /// Player ID that created this trail (0 = arena boundary)
    pub owner_id: u32,
    /// Team ID (0 = no team / arena wall)
    pub team_id: u32,
    /// Creation tick (0 = unknown or permanent boundary)
    pub creation_tick: u64,
    /// Unique segment identifier within this observation
    pub segment_id: u64,
}

/// Authoritative player state from the game simulation.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaPlayerState {
    /// Unique player identifier
    pub player_id: u32,
    /// Team identifier (0 = no team)
    pub team_id: u32,
    /// Current position
    pub position: ArenaCoord,
    /// Current direction (unit vector)
    pub direction: ArenaCoord,
    /// Current speed (units per second)
    pub speed: f32,
    /// Current face index in navigation mesh (0 = unknown)
    pub face_index: u32,
    /// Player status flags (bitfield)
    pub flags: u32,
    /// Current round number
    pub round_number: u32,
    /// Time of last direction change (game ticks)
    pub last_turn_tick: u64,
    /// Reserved for future expansion
    pub reserved: [u64; 3],
}

/// Arena boundaries (playable area).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaBounds {
    pub min: ArenaCoord,
    pub max: ArenaCoord,
}

impl ArenaBounds {
    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn area(&self) -> f32 {
        self.width() * self.height()
    }

    pub fn contains(&self, coord: ArenaCoord) -> bool {
        coord.x >= self.min.x
            && coord.x <= self.max.x
            && coord.y >= self.min.y
            && coord.y <= self.max.y
    }
}

/// Current game state information.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaGameState {
    /// Current round number
    pub round_number: u32,
    /// Current game tick within the round
    pub round_tick: u64,
    /// Game mode identifier
    pub game_mode: u32,
    /// Number of alive players
    pub alive_players: u32,
    /// Total number of players in round
    pub total_players: u32,
    /// Arena area (for AI strategy selection)
    pub arena_area: f32,
    /// Reserved for future expansion
    pub reserved: [u64; 4],
}

/// Complete authoritative arena observation snapshot.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArenaObservation {
    /// ABI version this observation was created with
    pub abi_version: u32,
    /// Snapshot generation counter
    pub generation: u64,
    /// Game tick when snapshot was captured
    pub capture_tick: u64,
    /// Arena boundaries
    pub bounds: ArenaBounds,
    /// Game state
    pub game_state: ArenaGameState,
    /// Wall/trail segments (pointer to C-owned array)
    pub walls: *const ArenaWallSegment,
    pub wall_count: usize,
    /// Player states (pointer to C-owned array)
    pub players: *const ArenaPlayerState,
    pub player_count: usize,
    /// Reserved for future expansion
    pub reserved: [u64; 4],
}

impl ArenaObservation {
    /// Returns true if the observation has a compatible ABI version.
    pub fn is_compatible(&self) -> bool {
        self.abi_version == ARENA_OBSERVATION_ABI_VERSION
    }
}

/// Errors that can occur during observation capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationError {
    /// Null pointer passed to capture function.
    NullPointer,
    /// ABI version mismatch.
    IncompatibleAbi,
    /// No active game round.
    NoActiveRound,
    /// Memory allocation failure.
    OutOfMemory,
    /// Unknown error code.
    Unknown(i32),
}

impl std::fmt::Display for ObservationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NullPointer => write!(f, "null pointer passed to capture"),
            Self::IncompatibleAbi => write!(f, "incompatible ABI version"),
            Self::NoActiveRound => write!(f, "no active game round"),
            Self::OutOfMemory => write!(f, "out of memory"),
            Self::Unknown(code) => write!(f, "unknown error code: {}", code),
        }
    }
}

impl std::error::Error for ObservationError {}

/// Configuration for the arena intelligence system.
#[derive(Clone, Copy, Debug)]
pub struct ArenaIntelligenceConfig {
    /// Spatial grid cell size (default: 16.0 units)
    pub cell_size: f32,
    /// Maximum number of grid cells (default: 4096)
    pub max_grid_cells: i64,
    /// Reachability analysis resolution
    pub reachability_resolution: f32,
    /// Enable territory estimation
    pub enable_territory: bool,
    /// Enable escape route detection
    pub enable_escape_routes: bool,
}

impl Default for ArenaIntelligenceConfig {
    fn default() -> Self {
        Self {
            cell_size: 16.0,
            max_grid_cells: 4096,
            reachability_resolution: 1.0,
            enable_territory: true,
            enable_escape_routes: true,
        }
    }
}

/// A wall segment from an observation with additional computed fields.
#[derive(Clone, Debug)]
pub struct ObservationWallSegment {
    pub start: Coord,
    pub end: Coord,
    pub height: f32,
    pub obstacle: bool,
    pub owner_id: u32,
    pub team_id: u32,
    pub creation_tick: u64,
    pub segment_id: u64,
    pub length: f32,
    pub midpoint: Coord,
    pub normal: Coord,
    pub bounds_min: Coord,
    pub bounds_max: Coord,
}

impl ObservationWallSegment {
    /// Create from a raw arena wall segment.
    pub fn from_arena(wall: &ArenaWallSegment) -> Self {
        let start = Coord::new(wall.start.x, wall.start.y);
        let end = Coord::new(wall.end.x, wall.end.y);
        let direction = end - start;
        let length = direction.norm();
        let normal = if length > 0.0 {
            Coord::new(-direction.y / length, direction.x / length)
        } else {
            Coord::ZERO
        };
        let midpoint = (start + end) * 0.5;

        Self {
            start,
            end,
            height: wall.height,
            obstacle: wall.obstacle != 0,
            owner_id: wall.owner_id,
            team_id: wall.team_id,
            creation_tick: wall.creation_tick,
            segment_id: wall.segment_id,
            length,
            midpoint,
            normal,
            bounds_min: Coord::new(start.x.min(end.x), start.y.min(end.y)),
            bounds_max: Coord::new(start.x.max(end.x), start.y.max(end.y)),
        }
    }

    /// Check if this segment is a trail (player-created).
    pub fn is_trail(&self) -> bool {
        self.owner_id != 0
    }

    /// Check if this segment is an arena boundary.
    pub fn is_boundary(&self) -> bool {
        self.owner_id == 0 && self.team_id == 0 && self.creation_tick == 0
    }
}

/// Player state with additional computed fields.
#[derive(Clone, Debug)]
pub struct ObservationPlayerState {
    pub player_id: u32,
    pub team_id: u32,
    pub position: Coord,
    pub direction: Coord,
    pub speed: f32,
    pub face_index: u32,
    pub flags: u32,
    pub round_number: u32,
    pub last_turn_tick: u64,
    pub is_alive: bool,
    pub is_active: bool,
    pub is_human: bool,
    pub is_local: bool,
}

impl ObservationPlayerState {
    /// Create from a raw arena player state.
    pub fn from_arena(player: &ArenaPlayerState) -> Self {
        Self {
            player_id: player.player_id,
            team_id: player.team_id,
            position: Coord::new(player.position.x, player.position.y),
            direction: Coord::new(player.direction.x, player.direction.y),
            speed: player.speed,
            face_index: player.face_index,
            flags: player.flags,
            round_number: player.round_number,
            last_turn_tick: player.last_turn_tick,
            is_alive: player.flags & 0x1 != 0,
            is_active: player.flags & 0x2 != 0,
            is_human: player.flags & 0x4 != 0,
            is_local: player.flags & 0x8 != 0,
        }
    }
}

/// Arena bounds from observation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaBoundsCoord {
    pub min: Coord,
    pub max: Coord,
}

impl ArenaBoundsCoord {
    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn area(&self) -> f32 {
        self.width() * self.height()
    }

    pub fn contains(&self, coord: Coord) -> bool {
        coord.x >= self.min.x
            && coord.x <= self.max.x
            && coord.y >= self.min.y
            && coord.y <= self.max.y
    }
}

impl From<&ArenaBounds> for ArenaBoundsCoord {
    fn from(bounds: &ArenaBounds) -> Self {
        Self {
            min: Coord::new(bounds.min.x, bounds.min.y),
            max: Coord::new(bounds.max.x, bounds.max.y),
        }
    }
}

/// A spatial grid for efficient wall/trail queries.
/// Uses the same approach as the engine's WallGrid but operates on
/// observation data rather than live engine state.
#[derive(Clone, Debug)]
pub struct ObservationSpatialGrid {
    pub cell_size: f32,
    cells: std::collections::HashMap<(i32, i32), Vec<usize>>,
    pub segments: Vec<ObservationWallSegment>,
    pub bounds: ArenaBoundsCoord,
}

impl ObservationSpatialGrid {
    /// Create a new spatial grid from an arena observation.
    /// # Safety
    /// The observation's wall array must be initialized and readable for its
    /// declared count for the duration of this call.
    pub unsafe fn from_observation(
        obs: &ArenaObservation,
        config: &ArenaIntelligenceConfig,
    ) -> Self {
        let bounds = ArenaBoundsCoord::from(&obs.bounds);
        let mut grid = Self {
            cell_size: config.cell_size,
            cells: std::collections::HashMap::new(),
            segments: Vec::with_capacity(obs.wall_count),
            bounds,
        };

        // Convert and insert all wall segments
        for i in 0..obs.wall_count {
            let wall = unsafe { &*obs.walls.add(i) };
            let segment = ObservationWallSegment::from_arena(wall);
            grid.insert_segment(i, &segment);
        }

        grid
    }

    /// Insert a wall segment into the spatial grid.
    fn insert_segment(&mut self, index: usize, segment: &ObservationWallSegment) {
        self.segments.push(segment.clone());
        let cell_bounds = self.cell_bounds(&segment.bounds_min, &segment.bounds_max);

        for x in cell_bounds.0..=cell_bounds.1 {
            for y in cell_bounds.2..=cell_bounds.3 {
                self.cells.entry((x, y)).or_default().push(index);
            }
        }
    }

    /// Compute cell bounds for a coordinate range.
    fn cell_bounds(&self, min: &Coord, max: &Coord) -> (i32, i32, i32, i32) {
        let cell = |coord: f32| (coord / self.cell_size).floor() as i32;
        (cell(min.x), cell(max.x), cell(min.y), cell(max.y))
    }

    /// Get candidate segment indices for a line segment query.
    pub fn candidates(&self, start: Coord, end: Coord) -> Vec<usize> {
        let min_c = start.min(end);
        let max_c = start.max(end);
        let cell_bounds = self.cell_bounds(&min_c, &max_c);
        let mut seen = std::collections::HashSet::new();

        for x in cell_bounds.0..=cell_bounds.1 {
            for y in cell_bounds.2..=cell_bounds.3 {
                if let Some(indices) = self.cells.get(&(x, y)) {
                    for &idx in indices {
                        seen.insert(idx);
                    }
                }
            }
        }

        let mut candidates: Vec<_> = seen.into_iter().collect();
        candidates.sort_unstable();
        candidates
    }

    /// Get a segment by index.
    pub fn segment(&self, index: usize) -> Option<&ObservationWallSegment> {
        self.segments.get(index)
    }

    /// Get all trail segments (player-created walls).
    pub fn trails(&self) -> Vec<&ObservationWallSegment> {
        self.segments.iter().filter(|s| s.is_trail()).collect()
    }

    /// Get all boundary segments.
    pub fn boundaries(&self) -> Vec<&ObservationWallSegment> {
        self.segments.iter().filter(|s| s.is_boundary()).collect()
    }

    /// Get all segments owned by a specific player.
    pub fn segments_by_owner(&self, owner_id: u32) -> Vec<&ObservationWallSegment> {
        self.segments
            .iter()
            .filter(|s| s.owner_id == owner_id)
            .collect()
    }

    /// Get the grid bounds.
    pub fn bounds(&self) -> ArenaBoundsCoord {
        self.bounds
    }
}

/// Convert an arena observation to a complete arena intelligence snapshot.
///
/// # Safety
/// Both arrays must remain initialized, readable for their declared count,
/// and immutable for the duration of the conversion.
pub unsafe fn observation_to_intelligence(
    obs: &ArenaObservation,
    config: &ArenaIntelligenceConfig,
) -> Result<ArenaIntelligenceSnapshot, ObservationError> {
    if !obs.is_compatible() {
        return Err(ObservationError::IncompatibleAbi);
    }

    let bounds = ArenaBoundsCoord::from(&obs.bounds);
    // SAFETY: The caller guarantees readable wall backing storage.
    let spatial_grid = unsafe { ObservationSpatialGrid::from_observation(obs, config) };

    // Convert players
    let mut players = Vec::with_capacity(obs.player_count);
    for i in 0..obs.player_count {
        let player = unsafe { &*obs.players.add(i) };
        players.push(ObservationPlayerState::from_arena(player));
    }

    Ok(ArenaIntelligenceSnapshot {
        bounds,
        spatial_grid,
        players,
        generation: obs.generation,
        capture_tick: obs.capture_tick,
        game_state: ArenaGameState {
            round_number: obs.game_state.round_number,
            round_tick: obs.game_state.round_tick,
            game_mode: obs.game_state.game_mode,
            alive_players: obs.game_state.alive_players,
            total_players: obs.game_state.total_players,
            arena_area: obs.game_state.arena_area,
            reserved: obs.game_state.reserved,
        },
    })
}

/// Complete arena intelligence snapshot at a point in time.
#[derive(Clone, Debug)]
pub struct ArenaIntelligenceSnapshot {
    pub bounds: ArenaBoundsCoord,
    pub spatial_grid: ObservationSpatialGrid,
    pub players: Vec<ObservationPlayerState>,
    pub generation: u64,
    pub capture_tick: u64,
    pub game_state: ArenaGameState,
}

impl ArenaIntelligenceSnapshot {
    /// Get the local player.
    pub fn local_player(&self) -> Option<&ObservationPlayerState> {
        self.players.iter().find(|p| p.is_local)
    }

    /// Get all alive players.
    pub fn alive_players(&self) -> Vec<&ObservationPlayerState> {
        self.players.iter().filter(|p| p.is_alive).collect()
    }

    /// Get all opponent players (alive, not local).
    pub fn opponents(&self) -> Vec<&ObservationPlayerState> {
        self.players
            .iter()
            .filter(|p| p.is_alive && !p.is_local)
            .collect()
    }

    /// Get all trails.
    pub fn trails(&self) -> Vec<&ObservationWallSegment> {
        self.spatial_grid.trails()
    }

    /// Get all boundaries.
    pub fn boundaries(&self) -> Vec<&ObservationWallSegment> {
        self.spatial_grid.boundaries()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::coord::Coord;

    fn create_test_observation() -> ArenaObservation {
        // Use static arrays to avoid dangling pointers
        static WALLS: &[ArenaWallSegment] = &[
            ArenaWallSegment {
                start: ArenaCoord { x: -50.0, y: -50.0 },
                end: ArenaCoord { x: 50.0, y: -50.0 },
                height: 0.0,
                obstacle: 1,
                owner_id: 0,
                team_id: 0,
                creation_tick: 0,
                segment_id: 1,
            },
            ArenaWallSegment {
                start: ArenaCoord { x: 50.0, y: -50.0 },
                end: ArenaCoord { x: 50.0, y: 50.0 },
                height: 0.0,
                obstacle: 1,
                owner_id: 0,
                team_id: 0,
                creation_tick: 0,
                segment_id: 2,
            },
            ArenaWallSegment {
                start: ArenaCoord { x: 0.0, y: -20.0 },
                end: ArenaCoord { x: 0.0, y: 20.0 },
                height: 0.0,
                obstacle: 1,
                owner_id: 1,
                team_id: 0,
                creation_tick: 100,
                segment_id: 3,
            },
        ];

        static PLAYERS: &[ArenaPlayerState] = &[
            ArenaPlayerState {
                player_id: 1,
                team_id: 0,
                position: ArenaCoord { x: -10.0, y: 0.0 },
                direction: ArenaCoord { x: 1.0, y: 0.0 },
                speed: 20.0,
                face_index: 0,
                flags: 0x1 | 0x8, // Alive, Local
                round_number: 1,
                last_turn_tick: 50,
                reserved: [0; 3],
            },
            ArenaPlayerState {
                player_id: 2,
                team_id: 0,
                position: ArenaCoord { x: 10.0, y: 0.0 },
                direction: ArenaCoord { x: -1.0, y: 0.0 },
                speed: 20.0,
                face_index: 0,
                flags: 0x1, // Alive
                round_number: 1,
                last_turn_tick: 60,
                reserved: [0; 3],
            },
        ];

        let bounds = ArenaBounds {
            min: ArenaCoord { x: -50.0, y: -50.0 },
            max: ArenaCoord { x: 50.0, y: 50.0 },
        };

        let game_state = ArenaGameState {
            round_number: 1,
            round_tick: 100,
            game_mode: 0,
            alive_players: 2,
            total_players: 2,
            arena_area: 10000.0,
            reserved: [0; 4],
        };

        ArenaObservation {
            abi_version: 1,
            generation: 42,
            capture_tick: 100,
            bounds,
            game_state,
            walls: WALLS.as_ptr(),
            wall_count: WALLS.len(),
            players: PLAYERS.as_ptr(),
            player_count: PLAYERS.len(),
            reserved: [0; 4],
        }
    }

    #[test]
    fn test_observation_to_intelligence() {
        let obs = create_test_observation();
        let config = ArenaIntelligenceConfig::default();
        // SAFETY: The fixture arrays have static storage duration.
        let snapshot = unsafe { observation_to_intelligence(&obs, &config) }.unwrap();

        assert_eq!(snapshot.generation, 42);
        assert_eq!(snapshot.capture_tick, 100);
        assert_eq!(snapshot.players.len(), 2);
        assert_eq!(snapshot.spatial_grid.segments.len(), 3);

        // Check local player
        let local = snapshot.local_player().unwrap();
        assert_eq!(local.player_id, 1);
        assert!(local.is_local);
        assert!(local.is_alive);

        // Check opponents
        let opponents = snapshot.opponents();
        assert_eq!(opponents.len(), 1);
        assert_eq!(opponents[0].player_id, 2);

        // Check trails
        let trails = snapshot.trails();
        assert_eq!(trails.len(), 1);
        assert_eq!(trails[0].owner_id, 1);

        // Check boundaries
        let boundaries = snapshot.boundaries();
        assert_eq!(boundaries.len(), 2);
    }

    #[test]
    fn test_spatial_grid_candidates() {
        let obs = create_test_observation();
        let config = ArenaIntelligenceConfig::default();
        // SAFETY: The fixture arrays have static storage duration.
        let snapshot = unsafe { observation_to_intelligence(&obs, &config) }.unwrap();

        // Query candidates for a line crossing the middle trail
        let start = Coord::new(-20.0, 0.0);
        let end = Coord::new(20.0, 0.0);
        let candidates = snapshot.spatial_grid.candidates(start, end);

        // Should find the middle trail (index 2) and possibly boundaries
        assert!(!candidates.is_empty());
    }

    #[test]
    fn test_wall_segment_properties() {
        let wall = ArenaWallSegment {
            start: ArenaCoord { x: 0.0, y: 0.0 },
            end: ArenaCoord { x: 10.0, y: 0.0 },
            height: 0.0,
            obstacle: 1,
            owner_id: 42,
            team_id: 1,
            creation_tick: 1000,
            segment_id: 2,
        };

        let segment = ObservationWallSegment::from_arena(&wall);

        assert_eq!(segment.length, 10.0);
        assert!(segment.is_trail());
        assert!(!segment.is_boundary());
        assert_eq!(segment.owner_id, 42);
        assert_eq!(segment.team_id, 1);
        assert_eq!(segment.creation_tick, 1000);
        assert_eq!(segment.midpoint, Coord::new(5.0, 0.0));
        assert_eq!(segment.normal, Coord::new(0.0, 1.0));
    }

    #[test]
    fn test_boundary_wall_segment() {
        let wall = ArenaWallSegment {
            start: ArenaCoord { x: -50.0, y: -50.0 },
            end: ArenaCoord { x: 50.0, y: -50.0 },
            height: 0.0,
            obstacle: 1,
            owner_id: 0,
            team_id: 0,
            creation_tick: 0,
            segment_id: 1,
        };

        let segment = ObservationWallSegment::from_arena(&wall);

        assert!(!segment.is_trail());
        assert!(segment.is_boundary());
    }

    #[test]
    fn test_player_state_flags() {
        let player = ArenaPlayerState {
            player_id: 1,
            team_id: 0,
            position: ArenaCoord { x: 0.0, y: 0.0 },
            direction: ArenaCoord { x: 1.0, y: 0.0 },
            speed: 20.0,
            face_index: 0,
            flags: 0x1 | 0x2 | 0x8, // Alive, Active, Local
            round_number: 1,
            last_turn_tick: 0,
            reserved: [0; 3],
        };

        let obs_player = ObservationPlayerState::from_arena(&player);

        assert!(obs_player.is_alive);
        assert!(obs_player.is_active);
        assert!(!obs_player.is_human);
        assert!(obs_player.is_local);
    }
}
