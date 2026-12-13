//! Phase 6 Stage 1: owned route evidence only. No route search or action output.

use crate::{
    free_space::{FreeSpace, SpaceError},
    observation::{ARENA_OBSERVATION_ABI_VERSION, ArenaObservation},
    opponent_input::{
        InputError as PlayerError, LocalState, OpponentInput, SequenceKey, SequenceState,
    },
    route_trace::{self, Stage as TraceStage},
    spatial_index::{IndexConfig, IndexError, SpatialIndex},
    spatial_input::{CollisionKnowledge, InputError as SpatialError, OwnedSpatialInput},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteEvidenceKey {
    pub abi_version: u32,
    pub generation: u64,
    pub round_number: u32,
    pub capture_tick: u64,
    /// Raw IEEE-754 bits retain exact identity without accepting NaN.
    pub simulation_time_bits: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvidenceIdentity {
    pub key: RouteEvidenceKey,
    pub geometry_digest: u64,
    pub observation_digest: u64,
    pub grid_cell_size_bits: u32,
    pub grid_width: usize,
    pub grid_height: usize,
    pub grid_references: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteInputError {
    InvalidSnapshot(i32),
    Invalid,
    Stale,
    OutOfOrder,
    SequenceMismatch,
    DuplicateIdentity,
    AmbiguousLocal,
    MissingLocal,
    IncompleteGeometry,
    Capacity,
    AllocationFailed,
    EvidenceMismatch,
}

/// Entirely owned; the source C++ arrays may be changed immediately after construction.
#[derive(Clone, Debug)]
pub struct RouteFrame {
    identity: EvidenceIdentity,
    sequence: SequenceState,
    local: LocalState,
    geometry: OwnedSpatialInput,
    confirmed_available_cells: usize,
    unknown_cells: usize,
}

fn hash_words(words: impl IntoIterator<Item = u64>) -> u64 {
    words
        .into_iter()
        .fold(0xcbf29ce484222325_u64, |hash, word| {
            (hash ^ word).wrapping_mul(0x100000001b3)
        })
}

fn identities(
    input: &OwnedSpatialInput,
    obs: &ArenaObservation,
    index: &SpatialIndex<'_>,
    config: IndexConfig,
) -> EvidenceIdentity {
    let key = RouteEvidenceKey {
        abi_version: ARENA_OBSERVATION_ABI_VERSION,
        generation: input.generation,
        round_number: input.round_number,
        capture_tick: input.capture_tick,
        simulation_time_bits: input.simulation_time.to_bits(),
    };
    let geometry_digest = hash_words(
        [
            u64::from(input.bounds.min.x.to_bits()),
            u64::from(input.bounds.min.y.to_bits()),
            u64::from(input.bounds.max.x.to_bits()),
            u64::from(input.bounds.max.y.to_bits()),
            input.spans.len() as u64,
        ]
        .into_iter()
        .chain(input.spans.iter().flat_map(|span| {
            let wall = span.geometry;
            [
                u64::from(wall.start.x.to_bits()),
                u64::from(wall.start.y.to_bits()),
                u64::from(wall.end.x.to_bits()),
                u64::from(wall.end.y.to_bits()),
                u64::from(wall.height.to_bits()),
                u64::from(wall.obstacle),
                u64::from(wall.owner_id),
                u64::from(wall.team_id),
                wall.creation_tick,
                wall.segment_id,
                match span.collision {
                    CollisionKnowledge::KnownRim => 1,
                    CollisionKnowledge::UnknownTrail => 2,
                    CollisionKnowledge::UnknownOther => 3,
                },
            ]
        })),
    );
    let observation_digest = hash_words(
        [
            u64::from(key.abi_version),
            key.generation,
            u64::from(key.round_number),
            key.capture_tick,
            key.simulation_time_bits,
            geometry_digest,
            input.players.len() as u64,
        ]
        .into_iter()
        .chain([
            obs.game_state.round_tick,
            u64::from(obs.game_state.game_mode),
            u64::from(obs.game_state.alive_players),
            u64::from(obs.game_state.total_players),
            u64::from(obs.game_state.arena_area.to_bits()),
            obs.game_state.reserved[0],
            obs.game_state.reserved[1],
            obs.game_state.reserved[2],
            obs.game_state.reserved[3],
            obs.reserved[1],
            obs.reserved[2],
            obs.reserved[3],
        ])
        .chain(input.players.iter().flat_map(|player| {
            [
                u64::from(player.player_id),
                u64::from(player.team_id),
                u64::from(player.position.x.to_bits()),
                u64::from(player.position.y.to_bits()),
                u64::from(player.direction.x.to_bits()),
                u64::from(player.direction.y.to_bits()),
                u64::from(player.speed.to_bits()),
                u64::from(player.face_index),
                u64::from(player.flags),
                u64::from(player.round_number),
                player.last_turn_tick,
                player.reserved[0],
                player.reserved[1],
                player.reserved[2],
            ]
        })),
    );
    let (grid_width, grid_height) = index.dimensions();
    EvidenceIdentity {
        key,
        geometry_digest,
        observation_digest,
        grid_cell_size_bits: config.cell_size.to_bits(),
        grid_width,
        grid_height,
        grid_references: index.reference_count(),
    }
}

fn player_error(error: PlayerError) -> RouteInputError {
    match error {
        PlayerError::Invalid => RouteInputError::Invalid,
        PlayerError::Stale => RouteInputError::Stale,
        PlayerError::DuplicateIdentity => RouteInputError::DuplicateIdentity,
        PlayerError::Capacity => RouteInputError::Capacity,
        PlayerError::SequenceMismatch => RouteInputError::SequenceMismatch,
        PlayerError::OutOfOrder => RouteInputError::OutOfOrder,
    }
}

impl RouteFrame {
    pub fn identity(&self) -> EvidenceIdentity {
        self.identity
    }

    pub fn sequence(&self) -> SequenceState {
        self.sequence
    }

    pub fn local(&self) -> LocalState {
        self.local
    }

    pub fn geometry(&self) -> &OwnedSpatialInput {
        &self.geometry
    }

    pub fn cell_coverage(&self) -> (usize, usize) {
        (self.confirmed_available_cells, self.unknown_cells)
    }

    /// Copies and validates one live ABI v2 observation before its C++ buffers expire.
    /// `previous` is the last accepted frame's key; no history is retained here.
    ///
    /// # Safety
    /// The observation and both declared arrays must be aligned, initialized,
    /// readable, and immutable for this call. They need not outlive the call.
    pub unsafe fn from_live(
        obs: &ArenaObservation,
        expected_generation: u64,
        expected_tick: u64,
        previous: Option<RouteEvidenceKey>,
    ) -> Result<Self, RouteInputError> {
        let geometry = route_trace::timed(TraceStage::SpatialInput, || unsafe {
            OwnedSpatialInput::from_live(obs, expected_generation, expected_tick)
        })
        .map_err(|error| match error {
            SpatialError::InvalidSnapshot(-3) => RouteInputError::Stale,
            SpatialError::InvalidSnapshot(-4) => RouteInputError::Capacity,
            SpatialError::InvalidSnapshot(code) => RouteInputError::InvalidSnapshot(code),
            SpatialError::MissingRim => RouteInputError::IncompleteGeometry,
            SpatialError::AllocationFailed => RouteInputError::AllocationFailed,
        })?;
        let marker = previous.map(|key| {
            (
                SequenceKey {
                    generation: key.generation,
                    round_number: key.round_number,
                    capture_tick: key.capture_tick,
                },
                f64::from_bits(key.simulation_time_bits),
            )
        });
        if previous.is_some_and(|key| key.abi_version != ARENA_OBSERVATION_ABI_VERSION) {
            return Err(RouteInputError::EvidenceMismatch);
        }
        let players = OpponentInput::from_owned(&geometry, marker).map_err(player_error)?;
        match players.local {
            LocalState::Missing => return Err(RouteInputError::MissingLocal),
            LocalState::Ambiguous => return Err(RouteInputError::AmbiguousLocal),
            LocalState::Present(_) => {}
        }
        let config = IndexConfig::default();
        let index = route_trace::timed(TraceStage::SpatialIndex, || {
            SpatialIndex::build(&geometry, config)
        })
        .map_err(|error| match error {
            IndexError::TooManyCells | IndexError::TooManyReferences => RouteInputError::Capacity,
            IndexError::AllocationFailed => RouteInputError::AllocationFailed,
            IndexError::InvalidConfig | IndexError::InvalidGeometry => RouteInputError::Invalid,
        })?;
        let space = route_trace::timed(TraceStage::FreeSpace, || {
            FreeSpace::analyze(&geometry, &index)
        })
        .map_err(|error| match error {
            SpaceError::AllocationFailed => RouteInputError::AllocationFailed,
            SpaceError::InvalidGeometry | SpaceError::IndexMismatch => RouteInputError::Invalid,
        })?;
        if !space.rim_verified {
            return Err(RouteInputError::IncompleteGeometry);
        }
        let counts = space.counts();
        Ok(Self {
            identity: identities(&geometry, obs, &index, config),
            sequence: players.sequence,
            local: players.local,
            geometry,
            confirmed_available_cells: counts[1],
            unknown_cells: counts[2],
        })
    }

    pub fn verify_evidence(&self, evidence: EvidenceIdentity) -> Result<(), RouteInputError> {
        (self.identity == evidence)
            .then_some(())
            .ok_or(RouteInputError::EvidenceMismatch)
    }
}

/// Checks the two C01 route-evidence predicates independently for a live
/// observation. Bit 0 means exactly one local-player marker is present; bit 1
/// means the unchanged strict convex-rim verifier certified the arena.
/// Returns zero for an invalid snapshot. This is diagnostic-only and never
/// changes the observation or recorder acceptance rules.
///
/// # Safety
/// `observation` and its declared arrays must remain readable for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_route_preflight_check(
    observation: *const ArenaObservation,
    generation: u64,
    tick: u64,
) -> u32 {
    if observation.is_null() || !observation.is_aligned() {
        return 0;
    }
    let observation = unsafe { &*observation };
    let Ok(owned) = (unsafe { OwnedSpatialInput::from_live(observation, generation, tick) }) else {
        return 0;
    };
    let local_count = owned
        .players
        .iter()
        .filter(|player| player.flags & 8 != 0)
        .count();
    let mut result = u32::from(local_count == 1);
    if let Ok(index) = SpatialIndex::build(&owned, IndexConfig::default())
        && let Ok(space) = FreeSpace::analyze(&owned, &index)
        && space.rim_verified
    {
        result |= 2;
    }
    result
}

/// Strict, read-only detail for the recording-disabled C01 preflight.
/// `rim_rejection`: 0 accepted, 1 edge count, 2 invalid/zero edge,
/// 3 vertex/edge count mismatch, 4 non-degree-two vertex, 5 open/disconnected
/// chain, 6 self-intersection, 7 mixed turn direction, 8 degenerate polygon.
/// # Safety
/// `observation` and its arrays must remain readable for this call; output must
/// point to writable storage for one detail value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_route_preflight_detail(
    observation: *const ArenaObservation,
    generation: u64,
    tick: u64,
    output: *mut ArenaRoutePreflightDetail,
) -> i32 {
    if observation.is_null()
        || !observation.is_aligned()
        || output.is_null()
        || !output.is_aligned()
    {
        return -1;
    }
    let observation = unsafe { &*observation };
    let Ok(owned) = (unsafe { OwnedSpatialInput::from_live(observation, generation, tick) }) else {
        return -2;
    };
    let detail = unsafe { &mut *output };
    detail.status = 0;
    detail.local_marker_count = owned.players.iter().filter(|p| p.flags & 8 != 0).count() as u32;
    let rim: Vec<_> = owned
        .spans
        .iter()
        .filter(|span| span.collision == CollisionKnowledge::KnownRim)
        .collect();
    detail.rim_edge_count = rim.len() as u32;
    let mut vertices = Vec::with_capacity(rim.len().saturating_mul(2));
    for span in rim {
        for point in [span.geometry.start, span.geometry.end] {
            if !vertices.contains(&point) {
                vertices.push(point);
            }
        }
    }
    detail.rim_vertex_count = vertices.len() as u32;
    detail.rim_rejection = crate::free_space::rim_rejection(&owned) as u32;
    0
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ArenaRoutePreflightDetail {
    pub status: u32,
    pub local_marker_count: u32,
    pub rim_edge_count: u32,
    pub rim_vertex_count: u32,
    pub rim_rejection: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{
        ArenaBounds, ArenaCoord, ArenaGameState, ArenaPlayerState, ArenaWallSegment,
        MAX_OBSERVATION_PLAYERS, MAX_OBSERVATION_WALLS,
    };
    use std::collections::{BTreeMap, HashSet};

    struct Fixture {
        walls: Vec<ArenaWallSegment>,
        players: Vec<ArenaPlayerState>,
        generation: u64,
        round: u32,
        tick: u64,
        time: f64,
    }

    impl Fixture {
        fn new() -> Self {
            let points = [(0., 0.), (100., 0.), (100., 100.), (0., 100.)];
            let walls = (0..4)
                .map(|i| {
                    let (x, y) = points[i];
                    let (end_x, end_y) = points[(i + 1) % 4];
                    ArenaWallSegment {
                        start: ArenaCoord { x, y },
                        end: ArenaCoord { x: end_x, y: end_y },
                        height: 1.,
                        obstacle: 1,
                        owner_id: 0,
                        team_id: 0,
                        creation_tick: 0,
                        segment_id: i as u64 + 1,
                    }
                })
                .collect();
            Self {
                walls,
                players: vec![Self::player(1, 0xb)],
                generation: 2,
                round: 2,
                tick: 5,
                time: 1.0,
            }
        }

        fn player(id: u32, flags: u32) -> ArenaPlayerState {
            ArenaPlayerState {
                player_id: id,
                team_id: 1,
                position: ArenaCoord { x: 32., y: 32. },
                direction: ArenaCoord { x: 1., y: 0. },
                speed: 10.,
                face_index: 0,
                flags,
                round_number: 2,
                last_turn_tick: 0,
                reserved: [1_f64.to_bits(), 0_f64.to_bits(), 0],
            }
        }

        fn observation(&self) -> ArenaObservation {
            ArenaObservation {
                abi_version: ARENA_OBSERVATION_ABI_VERSION,
                generation: self.generation,
                capture_tick: self.tick,
                bounds: ArenaBounds {
                    min: ArenaCoord { x: 0., y: 0. },
                    max: ArenaCoord { x: 100., y: 100. },
                },
                game_state: ArenaGameState {
                    round_number: self.round,
                    round_tick: 1,
                    game_mode: 0,
                    alive_players: self.players.iter().filter(|p| p.is_alive()).count() as u32,
                    total_players: self.players.len() as u32,
                    arena_area: 10_000.,
                    reserved: [0; 4],
                },
                walls: self.walls.as_ptr(),
                wall_count: self.walls.len(),
                players: self.players.as_ptr(),
                player_count: self.players.len(),
                reserved: [self.time.to_bits(), 0, 0, 0],
            }
        }

        fn route(&self, previous: Option<RouteEvidenceKey>) -> Result<RouteFrame, RouteInputError> {
            let obs = self.observation();
            unsafe { RouteFrame::from_live(&obs, self.generation, self.tick, previous) }
        }
    }

    #[test]
    fn valid_owned_frame_and_exact_evidence_identity() {
        let mut fixture = Fixture::new();
        fixture.players.push(Fixture::player(2, 3));
        let frame = fixture.route(None).unwrap();
        assert_eq!(frame.identity.key.abi_version, 2);
        assert_eq!(frame.sequence, SequenceState::First);
        assert_eq!(frame.local, LocalState::Present(1));
        assert!(frame.confirmed_available_cells > 0);
        frame.verify_evidence(frame.identity).unwrap();
        let mut different = frame.identity;
        different.geometry_digest ^= 1;
        assert_eq!(
            frame.verify_evidence(different),
            Err(RouteInputError::EvidenceMismatch)
        );
        different = frame.identity;
        different.key.simulation_time_bits = 2_f64.to_bits();
        assert_eq!(
            frame.verify_evidence(different),
            Err(RouteInputError::EvidenceMismatch)
        );
        fixture.players[1].position.x = 70.;
        fixture.walls[0].owner_id = 44;
        assert_eq!(frame.geometry.players[1].position.x, 32.);
        assert_eq!(frame.geometry.spans[0].geometry.owner_id, 0);
        let mut other = frame.identity;
        other.grid_cell_size_bits ^= 1;
        assert_eq!(
            frame.verify_evidence(other),
            Err(RouteInputError::EvidenceMismatch)
        );
    }

    #[test]
    fn capture_preflight_checks_local_marker_and_strict_convex_rim_separately() {
        let mut fixture = Fixture::new();
        let mut observation = fixture.observation();
        assert_eq!(
            unsafe { arena_route_preflight_check(&observation, fixture.generation, fixture.tick) },
            3
        );

        fixture.players[0].flags &= !8;
        observation = fixture.observation();
        assert_eq!(
            unsafe { arena_route_preflight_check(&observation, fixture.generation, fixture.tick) },
            2,
            "valid rim remains independently visible when the local flag is absent"
        );
        let mut detail = ArenaRoutePreflightDetail::default();
        assert_eq!(
            unsafe {
                arena_route_preflight_detail(
                    &observation,
                    fixture.generation,
                    fixture.tick,
                    &mut detail,
                )
            },
            0
        );
        assert_eq!(detail.local_marker_count, 0);
        assert_eq!(detail.rim_rejection, 0);

        fixture.players[0].flags |= 8;
        fixture.walls[1].end = ArenaCoord { x: 40., y: 40. };
        fixture.walls[2].start = ArenaCoord { x: 40., y: 40. };
        observation = fixture.observation();
        assert_eq!(
            unsafe { arena_route_preflight_check(&observation, fixture.generation, fixture.tick) },
            1,
            "concave rim fails the same strict geometry predicate"
        );
        detail = ArenaRoutePreflightDetail::default();
        assert_eq!(
            unsafe {
                arena_route_preflight_detail(
                    &observation,
                    fixture.generation,
                    fixture.tick,
                    &mut detail,
                )
            },
            0
        );
        assert_eq!(detail.local_marker_count, 1);
        assert_eq!(detail.rim_edge_count, 4);
        assert_eq!(detail.rim_vertex_count, 4);
        assert_eq!(
            detail.rim_rejection, 7,
            "concave fixture reports mixed turn direction"
        );

        fixture.walls.pop();
        observation = fixture.observation();
        assert_eq!(
            unsafe {
                arena_route_preflight_detail(
                    &observation,
                    fixture.generation,
                    fixture.tick,
                    &mut detail,
                )
            },
            0
        );
        assert_eq!(
            detail.rim_rejection, 3,
            "edge/vertex count mismatch is distinguished"
        );
    }

    fn map_wall_points(xml: &str) -> Vec<ArenaCoord> {
        let mut inside_wall = false;
        let mut points = Vec::new();
        for line in xml.lines() {
            let line = line.trim();
            if line == "<Wall>" {
                inside_wall = true;
                continue;
            }
            if line == "</Wall>" {
                break;
            }
            if !inside_wall || !line.starts_with("<Point") {
                continue;
            }
            let attribute = |name: &str| {
                let key = format!("{name}=\"");
                line.split_once(&key)
                    .and_then(|(_, rest)| rest.split_once('\"'))
                    .and_then(|(value, _)| value.parse::<f32>().ok())
                    .unwrap_or_else(|| panic!("missing or invalid {name} in {line}"))
            };
            points.push(ArenaCoord {
                x: attribute("x"),
                y: attribute("y"),
            });
        }
        points
    }

    // Synthetic topology helper used only by the preserved open-map regression.
    fn runtime_equivalent_rim_fragments(points: &[ArenaCoord]) -> Vec<ArenaWallSegment> {
        assert_eq!(points.len(), 41);
        let mut walls = Vec::with_capacity(62);
        for side in 0..40 {
            let start = points[side];
            let end = points[side + 1];
            if side < 22 {
                let midpoint = ArenaCoord {
                    x: start.x + (end.x - start.x) * 0.5,
                    y: start.y + (end.y - start.y) * 0.5,
                };
                for (a, b) in [(start, midpoint), (midpoint, end)] {
                    walls.push(ArenaWallSegment {
                        start: a,
                        end: b,
                        height: 10_000.,
                        obstacle: 1,
                        owner_id: 0,
                        team_id: 0,
                        creation_tick: 0,
                        segment_id: walls.len() as u64 + 1,
                    });
                }
            } else {
                walls.push(ArenaWallSegment {
                    start,
                    end,
                    height: 10_000.,
                    obstacle: 1,
                    owner_id: 0,
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: walls.len() as u64 + 1,
                });
            }
        }
        walls
    }

    fn native_rim_fixture(csv: &str) -> Vec<ArenaWallSegment> {
        csv.lines()
            .skip(1)
            .enumerate()
            .map(|(i, line)| {
                let values = line
                    .split(',')
                    .map(|value| value.parse::<f32>().expect("native CSV float"))
                    .collect::<Vec<_>>();
                assert_eq!(values.len(), 6, "native CSV row must have six columns");
                ArenaWallSegment {
                    start: ArenaCoord {
                        x: values[1],
                        y: values[2],
                    },
                    end: ArenaCoord {
                        x: values[3],
                        y: values[4],
                    },
                    height: values[5],
                    obstacle: 1,
                    owner_id: 0,
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: i as u64 + 1,
                }
            })
            .collect()
    }

    fn assert_simple_closed_rim(walls: &[ArenaWallSegment]) {
        let mut degree = BTreeMap::<(u32, u32), usize>::new();
        let mut undirected = HashSet::new();
        for wall in walls {
            let a = (wall.start.x.to_bits(), wall.start.y.to_bits());
            let b = (wall.end.x.to_bits(), wall.end.y.to_bits());
            assert_ne!(
                a, b,
                "runtime extraction must not contain a zero-length rim edge"
            );
            let key = if a <= b { (a, b) } else { (b, a) };
            assert!(
                undirected.insert(key),
                "duplicate runtime rim edge: {key:?}"
            );
            *degree.entry(a).or_default() += 1;
            *degree.entry(b).or_default() += 1;
        }
        assert_eq!(
            degree.len(),
            walls.len(),
            "closed rim needs one vertex per edge"
        );
        assert!(
            degree.values().all(|&count| count == 2),
            "rim has an open end or branch"
        );
    }

    #[test]
    fn c01_closed_40gon_source_polygon_is_strictly_certified() {
        const MAP: &str = include_str!(
            "../../../upstream/runtime/resource/included/C01/polygon/regular/40-gon-closed-1.0.aamap.xml"
        );
        let points = map_wall_points(MAP);
        assert_eq!(
            points.len(),
            41,
            "40 sides are encoded by 41 sequential points"
        );
        assert_eq!(points.first(), points.last(), "C01 map must close exactly");
        let unique_source_vertices = points[..40]
            .iter()
            .map(|point| (point.x.to_bits(), point.y.to_bits()))
            .collect::<HashSet<_>>();
        assert_eq!(unique_source_vertices.len(), 40);

        let turns: Vec<_> = (0..40)
            .map(|i| {
                let a = points[i];
                let b = points[i + 1];
                let c = points[(i + 2) % 40];
                (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x)
            })
            .collect();
        assert!(
            turns.iter().all(|turn| *turn > 0.0),
            "source 40-gon must be strictly convex"
        );

        let walls = (0..40)
            .map(|i| ArenaWallSegment {
                start: points[i],
                end: points[i + 1],
                height: 10_000.,
                obstacle: 1,
                owner_id: 0,
                team_id: 0,
                creation_tick: 0,
                segment_id: i as u64 + 1,
            })
            .collect::<Vec<_>>();
        assert_eq!(walls.len(), 40);
        assert_simple_closed_rim(&walls);

        let mut fixture = Fixture::new();
        fixture.walls = walls;
        fixture.players[0].position = ArenaCoord { x: 250., y: 250. };
        let mut observation = fixture.observation();
        observation.bounds = ArenaBounds {
            min: ArenaCoord { x: 0., y: 0. },
            max: ArenaCoord { x: 500., y: 500. },
        };
        observation.game_state.arena_area = 250_000.;
        let mut detail = ArenaRoutePreflightDetail::default();
        assert_eq!(
            unsafe {
                arena_route_preflight_detail(
                    &observation,
                    fixture.generation,
                    fixture.tick,
                    &mut detail,
                )
            },
            0
        );
        assert_eq!(detail.rim_edge_count, 40);
        assert_eq!(detail.rim_vertex_count, 40);
        assert_eq!(
            detail.rim_rejection, 0,
            "unchanged strict rim predicate must certify it"
        );
        assert_eq!(
            unsafe { arena_route_preflight_check(&observation, fixture.generation, fixture.tick) },
            3,
            "local-player marker and strict convex rim must both pass"
        );
    }

    #[test]
    fn c01_native_closed_40gon_fragments_reproduce_mixed_turn_failure() {
        const NATIVE_RIM: &str = include_str!("../tests/fixtures/c01-closed-40gon-native-rim.csv");
        let walls = native_rim_fixture(NATIVE_RIM);
        assert_eq!(walls.len(), 61, "native parser/grid path produced 61 walls");
        assert_simple_closed_rim(&walls);

        let mut fixture = Fixture::new();
        fixture.walls = walls;
        let mut observation = fixture.observation();
        observation.bounds = ArenaBounds {
            min: ArenaCoord { x: 0., y: 0. },
            max: ArenaCoord { x: 500., y: 500. },
        };
        observation.game_state.arena_area = 250_000.;
        let mut detail = ArenaRoutePreflightDetail::default();
        assert_eq!(
            unsafe {
                arena_route_preflight_detail(
                    &observation,
                    fixture.generation,
                    fixture.tick,
                    &mut detail,
                )
            },
            0
        );
        assert_eq!(detail.rim_edge_count, 61);
        assert_eq!(detail.rim_vertex_count, 61);
        assert_eq!(
            detail.rim_rejection, 7,
            "actual native fragments currently reproduce MixedTurnDirection"
        );
    }

    #[test]
    fn c01_native_closed_40gon_source_segments_are_strictly_certified() {
        const NATIVE_SOURCE_RIM: &str =
            include_str!("../tests/fixtures/c01-closed-40gon-native-source-rim.csv");
        let walls = native_rim_fixture(NATIVE_SOURCE_RIM);
        assert_eq!(walls.len(), 40, "native parser source-edge count");
        assert_simple_closed_rim(&walls);

        let mut fixture = Fixture::new();
        fixture.walls = walls;
        let mut observation = fixture.observation();
        observation.bounds = ArenaBounds {
            min: ArenaCoord { x: 0., y: 0. },
            max: ArenaCoord { x: 500., y: 500. },
        };
        observation.game_state.arena_area = 250_000.;
        let mut detail = ArenaRoutePreflightDetail::default();
        assert_eq!(
            unsafe {
                arena_route_preflight_detail(
                    &observation,
                    fixture.generation,
                    fixture.tick,
                    &mut detail,
                )
            },
            0
        );
        assert_eq!(detail.rim_edge_count, 40);
        assert_eq!(detail.rim_vertex_count, 40);
        assert_eq!(detail.rim_rejection, 0);
    }

    #[test]
    fn c01_original_open_40gon_map_is_rejected() {
        const MAP: &str = include_str!(
            "../../../upstream/runtime/resource/included/Anonymous/polygon/regular/40-gon-0.2.aamap.xml"
        );
        let points = map_wall_points(MAP);
        assert_eq!(points.len(), 41);
        assert_ne!(
            points.first(),
            points.last(),
            "original map's endpoints must remain distinct"
        );
        let walls = runtime_equivalent_rim_fragments(&points);
        assert_eq!(walls.len(), 62);
        let mut fixture = Fixture::new();
        fixture.walls = walls;
        let mut observation = fixture.observation();
        observation.bounds = ArenaBounds {
            min: ArenaCoord { x: 0., y: 0. },
            max: ArenaCoord { x: 500., y: 500. },
        };
        observation.game_state.arena_area = 250_000.;
        let mut detail = ArenaRoutePreflightDetail::default();
        assert_eq!(
            unsafe {
                arena_route_preflight_detail(
                    &observation,
                    fixture.generation,
                    fixture.tick,
                    &mut detail,
                )
            },
            0
        );
        assert_eq!(detail.rim_edge_count, 62);
        assert_eq!(detail.rim_vertex_count, 63);
        assert_eq!(
            detail.rim_rejection, 3,
            "original open map must fail closed"
        );
    }

    #[test]
    fn repeated_abi_v2_sequence_has_stable_owned_digests() {
        let mut first_run = Vec::new();
        for run in 0..5 {
            let mut fixture = Fixture::new();
            let mut previous = None;
            let mut current = Vec::new();
            for step in 0_u32..5 {
                fixture.tick = 5 + u64::from(step);
                fixture.time = 1.0 + f64::from(step) * 0.01;
                fixture.players[0].reserved[0] = fixture.time.to_bits();
                fixture.players[0].position.x = 32. + step as f32;
                let frame = fixture.route(previous).unwrap();
                current.push((frame.identity, frame.sequence));
                previous = Some(frame.identity.key);
            }
            if run == 0 {
                first_run = current;
            } else {
                assert_eq!(first_run, current);
            }
        }
        assert_eq!(first_run[1].1, SequenceState::Consecutive);
        assert_ne!(
            first_run[0].0.observation_digest,
            first_run[1].0.observation_digest
        );
    }

    #[test]
    fn invalid_counts_numbers_and_capacity() {
        let mut fixture = Fixture::new();
        let mut obs = fixture.observation();
        obs.wall_count = MAX_OBSERVATION_WALLS + 1;
        assert_eq!(
            unsafe { RouteFrame::from_live(&obs, 2, 5, None) }.unwrap_err(),
            RouteInputError::Capacity
        );
        obs = fixture.observation();
        obs.player_count = MAX_OBSERVATION_PLAYERS + 1;
        assert_eq!(
            unsafe { RouteFrame::from_live(&obs, 2, 5, None) }.unwrap_err(),
            RouteInputError::Capacity
        );
        obs = fixture.observation();
        obs.bounds.max = ArenaCoord {
            x: 2_000.,
            y: 2_000.,
        };
        obs.game_state.arena_area = 4_000_000.;
        assert_eq!(
            unsafe { RouteFrame::from_live(&obs, 2, 5, None) }.unwrap_err(),
            RouteInputError::Capacity
        );
        fixture.players[0].speed = f32::NAN;
        assert_eq!(
            fixture.route(None).unwrap_err(),
            RouteInputError::InvalidSnapshot(-5)
        );
        fixture.players[0].speed = 10.;
        fixture.walls[0].end.x = f32::INFINITY;
        assert_eq!(
            fixture.route(None).unwrap_err(),
            RouteInputError::InvalidSnapshot(-5)
        );
    }

    #[test]
    fn missing_ambiguous_duplicate_and_stale_player() {
        let mut fixture = Fixture::new();
        fixture.players[0].flags &= !8;
        assert_eq!(
            fixture.route(None).unwrap_err(),
            RouteInputError::MissingLocal
        );
        fixture.players[0].flags |= 8;
        fixture.players.push(Fixture::player(2, 0xb));
        assert_eq!(
            fixture.route(None).unwrap_err(),
            RouteInputError::AmbiguousLocal
        );
        fixture.players[1].player_id = 1;
        assert_eq!(
            fixture.route(None).unwrap_err(),
            RouteInputError::InvalidSnapshot(-5)
        );
        fixture.players.pop();
        fixture.players[0].reserved[0] = 0_f64.to_bits();
        assert_eq!(fixture.route(None).unwrap_err(), RouteInputError::Stale);
    }

    #[test]
    fn chronology_round_changes_and_mismatched_previous_version() {
        let mut fixture = Fixture::new();
        let first = fixture.route(None).unwrap();
        assert_eq!(
            fixture.route(Some(first.identity.key)).unwrap_err(),
            RouteInputError::OutOfOrder
        );
        fixture.tick = 7;
        fixture.time = 1.1;
        fixture.players[0].reserved[0] = fixture.time.to_bits();
        assert_eq!(
            fixture.route(Some(first.identity.key)).unwrap().sequence,
            SequenceState::Gap
        );
        let mut wrong = first.identity.key;
        wrong.abi_version = 9;
        assert_eq!(
            fixture.route(Some(wrong)).unwrap_err(),
            RouteInputError::EvidenceMismatch
        );
        fixture.generation = 3;
        assert_eq!(
            fixture.route(Some(first.identity.key)).unwrap_err(),
            RouteInputError::SequenceMismatch
        );
        fixture.round = 3;
        fixture.players[0].round_number = 3;
        assert_eq!(
            fixture.route(Some(first.identity.key)).unwrap().sequence,
            SequenceState::NewRound
        );
        fixture.generation = 1;
        assert_eq!(
            fixture.route(Some(first.identity.key)).unwrap_err(),
            RouteInputError::OutOfOrder
        );
    }

    #[test]
    fn incomplete_rim_and_unknown_trail_are_never_free() {
        let mut fixture = Fixture::new();
        fixture.walls.truncate(1);
        assert_eq!(
            fixture.route(None).unwrap_err(),
            RouteInputError::IncompleteGeometry
        );
        fixture = Fixture::new();
        let mut trail = fixture.walls[0];
        trail.start = ArenaCoord { x: 40., y: 30. };
        trail.end = ArenaCoord { x: 40., y: 70. };
        trail.owner_id = 2;
        trail.obstacle = 0;
        trail.segment_id = 5;
        fixture.walls.push(trail);
        let frame = fixture.route(None).unwrap();
        assert!(frame.unknown_cells > 0);
        assert_eq!(
            frame.geometry.spans[4].collision,
            CollisionKnowledge::UnknownTrail
        );
    }

    #[test]
    #[ignore = "opt-in synthetic Stage 1 input baseline, not live game timing"]
    fn synthetic_route_input_profile() {
        let fixture = Fixture::new();
        let started = std::time::Instant::now();
        for _ in 0..1000 {
            assert!(fixture.route(None).is_ok());
        }
        eprintln!(
            "synthetic_route_input_us_per_frame={:.3}",
            started.elapsed().as_secs_f64() * 1000.
        );
    }
}
