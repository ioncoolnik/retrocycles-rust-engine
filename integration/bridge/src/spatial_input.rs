//! Owned, bounded ABI v2 geometry for future shadow-only spatial analysis.
//! No native pointers survive construction and this module does not send actions.

use crate::observation::{
    ArenaBounds, ArenaCaptureSummary, ArenaObservation, ArenaPlayerState, ArenaWallSegment,
    arena_validate_and_construct,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollisionKnowledge {
    KnownRim,
    UnknownTrail,
    UnknownOther,
}

#[derive(Clone, Copy, Debug)]
pub struct OwnedSpan {
    pub geometry: ArenaWallSegment,
    pub collision: CollisionKnowledge,
}

#[derive(Clone, Debug)]
pub struct OwnedSpatialInput {
    pub bounds: ArenaBounds,
    pub generation: u64,
    pub capture_tick: u64,
    pub round_number: u32,
    pub simulation_time: f64,
    pub spans: Vec<OwnedSpan>,
    pub players: Vec<ArenaPlayerState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputError {
    InvalidSnapshot(i32),
    MissingRim,
    AllocationFailed,
}

impl OwnedSpatialInput {
    /// Copy one complete, validated live observation without retaining C++ storage.
    ///
    /// # Safety
    /// The observation and its nonempty arrays must be aligned, initialized,
    /// readable, and immutable throughout this call. They may be released or
    /// modified after this function returns.
    pub unsafe fn from_live(
        obs: &ArenaObservation,
        expected_generation: u64,
        expected_tick: u64,
    ) -> Result<Self, InputError> {
        let mut summary = ArenaCaptureSummary::default();
        let status = unsafe {
            arena_validate_and_construct(obs, expected_generation, expected_tick, &mut summary)
        };
        if status != 0 {
            return Err(InputError::InvalidSnapshot(status));
        }
        // SAFETY: The validator checked counts, alignment, and all fields;
        // the caller guarantees that backing storage remains readable here.
        let walls = unsafe { obs.walls() };
        let players = unsafe { obs.players() };
        let has_rim = walls
            .iter()
            .any(|wall| wall.is_boundary() && wall.obstacle == 1);
        if !has_rim {
            return Err(InputError::MissingRim);
        }
        let mut spans = Vec::new();
        spans
            .try_reserve_exact(walls.len())
            .map_err(|_| InputError::AllocationFailed)?;
        for &wall in walls {
            let collision = if wall.is_trail() {
                CollisionKnowledge::UnknownTrail
            } else if wall.is_boundary() && wall.obstacle == 1 {
                CollisionKnowledge::KnownRim
            } else {
                CollisionKnowledge::UnknownOther
            };
            spans.push(OwnedSpan {
                geometry: wall,
                collision,
            });
        }
        let mut owned_players = Vec::new();
        owned_players
            .try_reserve_exact(players.len())
            .map_err(|_| InputError::AllocationFailed)?;
        owned_players.extend_from_slice(players);
        Ok(Self {
            bounds: obs.bounds,
            generation: obs.generation,
            capture_tick: obs.capture_tick,
            round_number: obs.game_state.round_number,
            simulation_time: f64::from_bits(obs.reserved[0]),
            spans,
            players: owned_players,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{ARENA_OBSERVATION_ABI_VERSION, ArenaCoord, ArenaGameState};

    fn fixture(walls: &[ArenaWallSegment], players: &[ArenaPlayerState]) -> ArenaObservation {
        ArenaObservation {
            abi_version: ARENA_OBSERVATION_ABI_VERSION,
            generation: 3,
            capture_tick: 7,
            bounds: ArenaBounds {
                min: ArenaCoord { x: 0.0, y: 0.0 },
                max: ArenaCoord { x: 10.0, y: 10.0 },
            },
            game_state: ArenaGameState {
                round_number: 3,
                round_tick: 2,
                game_mode: 0,
                alive_players: 0,
                total_players: players.len() as u32,
                arena_area: 100.0,
                reserved: [0; 4],
            },
            walls: walls.as_ptr(),
            wall_count: walls.len(),
            players: players.as_ptr(),
            player_count: players.len(),
            reserved: [1.0_f64.to_bits(), 0, 0, 0],
        }
    }

    fn rim() -> ArenaWallSegment {
        ArenaWallSegment {
            start: ArenaCoord { x: 0.0, y: 0.0 },
            end: ArenaCoord { x: 10.0, y: 0.0 },
            height: 1.0,
            obstacle: 1,
            owner_id: 0,
            team_id: 0,
            creation_tick: 0,
            segment_id: 1,
        }
    }

    #[test]
    fn owns_validated_spans_and_marks_raw_trails_unknown() {
        let mut walls = [rim(), rim()];
        walls[1].segment_id = 2;
        walls[1].owner_id = 42;
        walls[1].obstacle = 0;
        let obs = fixture(&walls, &[]);
        let input = unsafe { OwnedSpatialInput::from_live(&obs, 3, 7) }.unwrap();
        assert_eq!(input.spans[0].collision, CollisionKnowledge::KnownRim);
        assert_eq!(input.spans[1].collision, CollisionKnowledge::UnknownTrail);
        assert_eq!(input.simulation_time, 1.0);
        walls[1].owner_id = 99;
        assert_eq!(walls[1].owner_id, 99);
        assert_eq!(input.spans[1].geometry.owner_id, 42);
    }

    #[test]
    fn rejects_stale_invalid_and_missing_geometry() {
        let walls = [rim()];
        let obs = fixture(&walls, &[]);
        assert_eq!(
            unsafe { OwnedSpatialInput::from_live(&obs, 4, 7) }.unwrap_err(),
            InputError::InvalidSnapshot(-3)
        );
        let mut invalid = obs;
        invalid.wall_count = crate::observation::MAX_OBSERVATION_WALLS + 1;
        assert_eq!(
            unsafe { OwnedSpatialInput::from_live(&invalid, 3, 7) }.unwrap_err(),
            InputError::InvalidSnapshot(-4)
        );
        let mut invalid = obs;
        invalid.walls = std::ptr::null();
        assert_eq!(
            unsafe { OwnedSpatialInput::from_live(&invalid, 3, 7) }.unwrap_err(),
            InputError::InvalidSnapshot(-1)
        );
        let mut malformed = [rim()];
        malformed[0].end.x = f32::NAN;
        let invalid = fixture(&malformed, &[]);
        assert_eq!(
            unsafe { OwnedSpatialInput::from_live(&invalid, 3, 7) }.unwrap_err(),
            InputError::InvalidSnapshot(-5)
        );
        let empty = fixture(&[], &[]);
        assert_eq!(
            unsafe { OwnedSpatialInput::from_live(&empty, 3, 7) }.unwrap_err(),
            InputError::MissingRim
        );
    }

    #[test]
    #[ignore = "opt-in synthetic construction baseline; not a live frame benchmark"]
    fn synthetic_max_spans_construction_baseline() {
        let walls: Vec<_> = (1..=crate::observation::MAX_OBSERVATION_WALLS)
            .map(|index| {
                let mut wall = rim();
                wall.segment_id = index as u64;
                wall.start.x = (index % 10) as f32;
                wall.end.x = wall.start.x + 1.0;
                wall
            })
            .collect();
        let obs = fixture(&walls, &[]);
        let start = std::time::Instant::now();
        for _ in 0..100 {
            let owned = unsafe { OwnedSpatialInput::from_live(&obs, 3, 7) }.unwrap();
            std::hint::black_box(owned);
        }
        println!("100 max-span validated copies: {:?}", start.elapsed());
    }
}
