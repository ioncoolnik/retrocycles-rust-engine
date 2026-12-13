//! Arena observation types and FFI bindings for the Retrocycles AI.
//!
//! This module defines the Rust-side representation of the authoritative
//! arena observation ABI defined in `arena_observation.h`.

/// Current ABI version this crate was compiled against.
pub const ARENA_OBSERVATION_ABI_VERSION: u32 = 2;
pub const MAX_OBSERVATION_WALLS: usize = 4096;
pub const MAX_OBSERVATION_PLAYERS: usize = 64;

/// A coordinate transferred by value across the C ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaCoord {
    pub x: f32,
    pub y: f32,
}

impl From<ArenaCoord> for arena_engine::coord::Coord {
    fn from(value: ArenaCoord) -> Self {
        Self::new(value.x, value.y)
    }
}

impl From<arena_engine::coord::Coord> for ArenaCoord {
    fn from(value: arena_engine::coord::Coord) -> Self {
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

impl ArenaWallSegment {
    /// Check if this segment is a trail (player-created).
    pub fn is_trail(&self) -> bool {
        self.owner_id != 0
    }

    /// Check if this segment is an arena boundary.
    pub fn is_boundary(&self) -> bool {
        self.owner_id == 0 && self.team_id == 0 && self.creation_tick == 0
    }

    /// Returns the segment length.
    pub fn length(&self) -> f32 {
        let dx = self.end.x - self.start.x;
        let dy = self.end.y - self.start.y;
        (dx * dx + dy * dy).sqrt()
    }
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

impl ArenaPlayerState {
    /// Check if the player is alive.
    pub fn is_alive(&self) -> bool {
        self.flags & 0x1 != 0
    }

    /// Check if the player is active in the current round.
    pub fn is_active(&self) -> bool {
        self.flags & 0x2 != 0
    }

    /// Check if this is a human player (not AI).
    pub fn is_human(&self) -> bool {
        self.flags & 0x4 != 0
    }

    /// Check if this is the local player (controlled by this client).
    pub fn is_local(&self) -> bool {
        self.flags & 0x8 != 0
    }

    /// Create an owned ArenaPlayerState from a reference.
    pub fn from_arena(player: &ArenaPlayerState) -> ArenaPlayerState {
        *player
    }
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

/// Bounded view of native cycles, rim segments, and raw trail spans.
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

    /// Returns the walls as a slice.
    ///
    /// # Safety
    /// The caller must keep the entire C++ wall array readable and immutable
    /// for the returned borrow.
    pub unsafe fn walls(&self) -> &[ArenaWallSegment] {
        if self.walls.is_null() || self.wall_count == 0 {
            &[]
        } else {
            // SAFETY: Caller guarantees the observation is valid and not freed
            unsafe { std::slice::from_raw_parts(self.walls, self.wall_count) }
        }
    }

    /// Returns the players as a slice.
    ///
    /// # Safety
    /// The caller must keep the entire C++ player array readable and immutable
    /// for the returned borrow.
    pub unsafe fn players(&self) -> &[ArenaPlayerState] {
        if self.players.is_null() || self.player_count == 0 {
            &[]
        } else {
            // SAFETY: Caller guarantees the observation is valid and not freed
            unsafe { std::slice::from_raw_parts(self.players, self.player_count) }
        }
    }

    /// Finds a player by ID.
    ///
    /// # Safety
    /// Same as `players()`.
    pub unsafe fn find_player(&self, player_id: u32) -> Option<&ArenaPlayerState> {
        // SAFETY: self.players() is safe because we're in an unsafe fn and caller guarantees validity
        unsafe { self.players() }
            .iter()
            .find(|p| p.player_id == player_id)
    }

    /// Finds the local player.
    ///
    /// # Safety
    /// Same as `players()`.
    pub unsafe fn local_player(&self) -> Option<&ArenaPlayerState> {
        // SAFETY: self.players() is safe because we're in an unsafe fn and caller guarantees validity
        unsafe { self.players() }
            .iter()
            .find(|p| p.flags & 0x8 != 0)
    }

    /// Returns all trails (walls with owners).
    ///
    /// # Safety
    /// Same as `walls()`.
    pub unsafe fn trails(&self) -> Vec<&ArenaWallSegment> {
        // SAFETY: self.walls() is safe because we're in an unsafe fn and caller guarantees validity
        unsafe { self.walls() }
            .iter()
            .filter(|w| w.owner_id != 0)
            .collect()
    }

    /// Returns all arena boundary walls.
    ///
    /// # Safety
    /// Same as `walls()`.
    pub unsafe fn boundaries(&self) -> Vec<&ArenaWallSegment> {
        // SAFETY: self.walls() is safe because we're in an unsafe fn and caller guarantees validity
        unsafe { self.walls() }
            .iter()
            .filter(|w| w.owner_id == 0 && w.team_id == 0 && w.creation_tick == 0)
            .collect()
    }
}
/// Data derived in Rust from the borrowed live snapshot.
#[repr(C)]
#[derive(Default)]
pub struct ArenaCaptureSummary {
    pub walls: u32,
    pub trails: u32,
    pub players: u32,
    pub alive: u32,
    pub player_x_sum: f64,
    pub player_y_sum: f64,
}

fn finite(coord: ArenaCoord) -> bool {
    coord.x.is_finite() && coord.y.is_finite()
}

unsafe fn checked_slice<'a, T>(ptr: *const T, count: usize) -> Option<&'a [T]> {
    if count == 0 {
        return Some(&[]);
    }
    if ptr.is_null() || !ptr.is_aligned() {
        return None;
    }
    // SAFETY: The FFI caller supplies readable initialized storage.
    Some(unsafe { std::slice::from_raw_parts(ptr, count) })
}

/// Validate and consume one live snapshot, without retaining foreign pointers.
///
/// # Safety
/// The aligned input must be initialized and readable, and each nonempty array
/// must be readable for its stated count for the duration of the call. Output
/// must be aligned, writable, and disjoint from the entire input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_validate_and_construct(
    observation: *const ArenaObservation,
    expected_generation: u64,
    expected_tick: u64,
    output: *mut ArenaCaptureSummary,
) -> i32 {
    if observation.is_null()
        || !observation.is_aligned()
        || output.is_null()
        || !output.is_aligned()
    {
        return -1;
    }
    // SAFETY: The caller supplies readable input.
    let obs = unsafe { &*observation };
    if !obs.is_compatible() {
        return -2;
    }
    if obs.generation == 0
        || obs.capture_tick == 0
        || obs.generation != expected_generation
        || obs.capture_tick != expected_tick
    {
        return -3;
    }
    if obs.wall_count > MAX_OBSERVATION_WALLS || obs.player_count > MAX_OBSERVATION_PLAYERS {
        return -4;
    }
    let time = f64::from_bits(obs.reserved[0]);
    if !time.is_finite()
        || !finite(obs.bounds.min)
        || !finite(obs.bounds.max)
        || !obs.bounds.area().is_finite()
        || obs.bounds.width() <= 0.0
        || obs.bounds.height() <= 0.0
        || obs.game_state.arena_area != obs.bounds.area()
        || obs.game_state.total_players as usize != obs.player_count
        || obs.game_state.round_tick == 0
        || obs.game_state.round_tick > obs.capture_tick
    {
        return -5;
    }
    // SAFETY: Bounds were checked above and the caller owns both arrays.
    let (Some(walls), Some(players)) = (
        unsafe { checked_slice(obs.walls, obs.wall_count) },
        unsafe { checked_slice(obs.players, obs.player_count) },
    ) else {
        return -1;
    };
    let mut snapshot = ArenaCaptureSummary::default();
    for (index, wall) in walls.iter().enumerate() {
        if !finite(wall.start)
            || !finite(wall.end)
            || wall.start == wall.end
            || !wall.height.is_finite()
            || wall.height < 0.0
            || wall.obstacle > 1
            || wall.segment_id != index as u64 + 1
        {
            return -5;
        }
        snapshot.walls += 1;
        snapshot.trails += u32::from(wall.is_trail());
    }
    for (index, player) in players.iter().enumerate() {
        let sampled = f64::from_bits(player.reserved[0]);
        if player.player_id == 0
            || !finite(player.position)
            || !finite(player.direction)
            || (player.direction.x == 0.0 && player.direction.y == 0.0)
            || !player.speed.is_finite()
            || player.speed < 0.0
            || !sampled.is_finite()
            || !f64::from_bits(player.reserved[1]).is_finite()
            || player.flags & !0x3f != 0
            || player.round_number != obs.game_state.round_number
            || players[..index]
                .iter()
                .any(|p| p.player_id == player.player_id)
        {
            return -5;
        }
        if player.is_alive() && (time - sampled).abs() > 0.25 {
            return -3;
        }
        snapshot.players += 1;
        snapshot.alive += u32::from(player.is_alive());
        snapshot.player_x_sum += f64::from(player.position.x);
        snapshot.player_y_sum += f64::from(player.position.y);
    }
    if snapshot.alive != obs.game_state.alive_players {
        return -5;
    }
    // SAFETY: Output is disjoint and writable.
    unsafe { output.write(snapshot) };
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrowed_live_snapshot_reports_data_and_rejects_stale_or_invalid_inputs() {
        let mut player = ArenaPlayerState {
            player_id: 27,
            team_id: 2,
            position: ArenaCoord { x: 2., y: 4. },
            direction: ArenaCoord { x: 0., y: 1. },
            speed: 30.,
            face_index: 0,
            flags: 1 | 8 | 16,
            round_number: 2,
            last_turn_tick: 0,
            reserved: [1_f64.to_bits(), 0, 0],
        };
        let mut obs = ArenaObservation {
            abi_version: ARENA_OBSERVATION_ABI_VERSION,
            generation: 2,
            capture_tick: 25,
            bounds: ArenaBounds {
                min: ArenaCoord { x: 0., y: 0. },
                max: ArenaCoord { x: 10., y: 10. },
            },
            game_state: ArenaGameState {
                round_number: 2,
                round_tick: 3,
                game_mode: 0,
                alive_players: 1,
                total_players: 1,
                arena_area: 100.,
                reserved: [0; 4],
            },
            walls: std::ptr::null(),
            wall_count: 0,
            players: &player,
            player_count: 1,
            reserved: [1_f64.to_bits(), 0, 0, 0],
        };
        let mut result = ArenaCaptureSummary::default();
        // SAFETY: Each test supplies initialized, disjoint input and output.
        assert_eq!(
            unsafe { arena_validate_and_construct(&obs, 2, 25, &mut result) },
            0
        );
        assert_eq!(
            (result.players, result.alive, result.player_x_sum),
            (1, 1, 2.)
        );
        assert_eq!(
            unsafe { arena_validate_and_construct(&obs, 1, 25, &mut result) },
            -3
        );
        assert_eq!(
            unsafe { arena_validate_and_construct(&obs, 2, 24, &mut result) },
            -3
        );
        obs.reserved[0] = 2_f64.to_bits();
        assert_eq!(
            unsafe { arena_validate_and_construct(&obs, 2, 25, &mut result) },
            -3
        );
        obs.reserved[0] = 1_f64.to_bits();
        player.position.x = f32::NAN;
        obs.players = &player;
        assert_eq!(
            unsafe { arena_validate_and_construct(&obs, 2, 25, &mut result) },
            -5
        );
        obs.players = std::ptr::null();
        assert_eq!(
            unsafe { arena_validate_and_construct(&obs, 2, 25, &mut result) },
            -1
        );
        obs.wall_count = MAX_OBSERVATION_WALLS + 1;
        assert_eq!(
            unsafe { arena_validate_and_construct(&obs, 2, 25, &mut result) },
            -4
        );
        assert_eq!(result.player_x_sum, 2.);
    }
}
