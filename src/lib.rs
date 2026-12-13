//! Reusable engine systems for arena simulations.
//!
//! The library owns geometry, timing, resource loading, settings, and session
//! primitives. The application supplies its rules, assets, and user interface.

pub mod arena_intelligence;
#[cfg(windows)]
pub mod audio;
pub mod clock;
pub mod collision;
pub mod config;
pub mod coord;
pub mod dynamic_grid;
pub mod edge_path;
pub mod geometry;
#[cfg(windows)]
pub mod graphics;
pub mod input;
pub mod legacy_edges;
pub mod mesh;
pub mod navigation;
pub mod net;
pub mod replay;
pub mod resource;
pub mod settings;
pub mod topology;
pub mod waypoints;
#[cfg(windows)]
pub mod window;
pub mod world;

#[cfg(test)]
pub mod arena_intelligence_tests {
    use crate::arena_intelligence::*;
    use crate::coord::Coord;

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

        let local = snapshot.local_player().unwrap();
        assert_eq!(local.player_id, 1);
        assert!(local.is_local);
        assert!(local.is_alive);

        let opponents = snapshot.opponents();
        assert_eq!(opponents.len(), 1);
        assert_eq!(opponents[0].player_id, 2);

        let trails = snapshot.trails();
        assert_eq!(trails.len(), 1);
        assert_eq!(trails[0].owner_id, 1);

        let boundaries = snapshot.boundaries();
        assert_eq!(boundaries.len(), 2);
    }

    #[test]
    fn test_spatial_grid_candidates() {
        let obs = create_test_observation();
        let config = ArenaIntelligenceConfig::default();
        // SAFETY: The fixture arrays have static storage duration.
        let snapshot = unsafe { observation_to_intelligence(&obs, &config) }.unwrap();

        let start = Coord::new(-20.0, 0.0);
        let end = Coord::new(20.0, 0.0);
        let candidates = snapshot.spatial_grid.candidates(start, end);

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

    fn create_test_observation() -> ArenaObservation {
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
}
