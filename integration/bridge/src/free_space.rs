//! Conservative cell classification over an owned ABI v2 snapshot.
//! This is geometry analysis only; native sensors remain collision authority.

use crate::{
    observation::ArenaCoord,
    spatial_index::{GridIdentity, SpatialIndex},
    spatial_input::{CollisionKnowledge, OwnedSpatialInput},
};

const MAX_RIM_EDGES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum RimRejection {
    None = 0,
    EdgeCount = 1,
    InvalidEdge = 2,
    VertexEdgeCount = 3,
    VertexDegree = 4,
    OpenOrDisconnected = 5,
    SelfIntersection = 6,
    MixedTurnDirection = 7,
    Degenerate = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceClass {
    /// The cell intersects a known blocking rim, or lies entirely outside it.
    ConfirmedOccupied,
    /// The whole cell is inside a verified convex rim with no observed span.
    ConfirmedAvailable,
    /// Source geometry or a raw trail cannot establish either conclusion.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceError {
    InvalidGeometry,
    IndexMismatch,
    AllocationFailed,
}

pub struct FreeSpace {
    identity: GridIdentity,
    width: usize,
    height: usize,
    cells: Vec<SpaceClass>,
    pub rim_verified: bool,
}

impl FreeSpace {
    pub fn analyze(input: &OwnedSpatialInput, index: &SpatialIndex) -> Result<Self, SpaceError> {
        if !index.matches(input) {
            return Err(SpaceError::IndexMismatch);
        }
        let (width, height) = index.dimensions();
        if width
            .checked_mul(height)
            .filter(|&n| n == index.cell_count())
            .is_none()
        {
            return Err(SpaceError::IndexMismatch);
        }
        let polygon = verify_convex_rim(input).ok();
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(index.cell_count())
            .map_err(|_| SpaceError::AllocationFailed)?;
        for y in 0..height {
            for x in 0..width {
                let (lo, hi) = index.cell_rect(x, y).ok_or(SpaceError::IndexMismatch)?;
                if !valid_rect(lo, hi) {
                    return Err(SpaceError::InvalidGeometry);
                }
                let candidates = index
                    .cell_candidates(x, y)
                    .ok_or(SpaceError::IndexMismatch)?;
                let mut rim_hit = false;
                let mut uncertain = false;
                for &id in candidates {
                    let span = input.spans.get(id).ok_or(SpaceError::IndexMismatch)?;
                    let a = span.geometry.start;
                    let b = span.geometry.end;
                    if !finite(a) || !finite(b) || a == b {
                        return Err(SpaceError::InvalidGeometry);
                    }
                    if segment_intersects_rect(a, b, lo, hi) {
                        match span.collision {
                            CollisionKnowledge::KnownRim => rim_hit = true,
                            CollisionKnowledge::UnknownTrail | CollisionKnowledge::UnknownOther => {
                                uncertain = true;
                            }
                        }
                    }
                }
                let class = if rim_hit {
                    SpaceClass::ConfirmedOccupied
                } else if uncertain {
                    SpaceClass::Unknown
                } else if let Some(rim) = &polygon {
                    let corners = [
                        lo,
                        ArenaCoord { x: lo.x, y: hi.y },
                        ArenaCoord { x: hi.x, y: lo.y },
                        hi,
                    ];
                    if corners.iter().all(|&p| point_inside_convex(rim, p)) {
                        SpaceClass::ConfirmedAvailable
                    } else if fully_outside_convex(rim, &corners) {
                        SpaceClass::ConfirmedOccupied
                    } else {
                        SpaceClass::Unknown
                    }
                } else {
                    SpaceClass::Unknown
                };
                cells.push(class);
            }
        }
        Ok(Self {
            identity: index.identity(),
            width,
            height,
            cells,
            rim_verified: polygon.is_some(),
        })
    }

    pub fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn matches(&self, index: &SpatialIndex<'_>) -> bool {
        self.identity == index.identity()
    }

    pub(crate) fn identity(&self) -> GridIdentity {
        self.identity
    }

    pub fn cell(&self, x: usize, y: usize) -> Option<SpaceClass> {
        (x < self.width && y < self.height).then(|| self.cells[y * self.width + x])
    }

    pub fn counts(&self) -> [usize; 3] {
        let mut counts = [0; 3];
        for cell in &self.cells {
            counts[match cell {
                SpaceClass::ConfirmedOccupied => 0,
                SpaceClass::ConfirmedAvailable => 1,
                SpaceClass::Unknown => 2,
            }] += 1;
        }
        counts
    }
}

fn finite(p: ArenaCoord) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn valid_rect(lo: ArenaCoord, hi: ArenaCoord) -> bool {
    finite(lo) && finite(hi) && hi.x > lo.x && hi.y > lo.y
}

fn cross(a: ArenaCoord, b: ArenaCoord, c: ArenaCoord) -> f64 {
    (f64::from(b.x) - f64::from(a.x)) * (f64::from(c.y) - f64::from(a.y))
        - (f64::from(b.y) - f64::from(a.y)) * (f64::from(c.x) - f64::from(a.x))
}

fn point_inside_rect(p: ArenaCoord, lo: ArenaCoord, hi: ArenaCoord) -> bool {
    p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y
}

fn on_segment(a: ArenaCoord, b: ArenaCoord, p: ArenaCoord) -> bool {
    cross(a, b, p) == 0.0
        && p.x >= a.x.min(b.x)
        && p.x <= a.x.max(b.x)
        && p.y >= a.y.min(b.y)
        && p.y <= a.y.max(b.y)
}

fn segments_intersect(a: ArenaCoord, b: ArenaCoord, c: ArenaCoord, d: ArenaCoord) -> bool {
    let (ab_c, ab_d, cd_a, cd_b) = (
        cross(a, b, c),
        cross(a, b, d),
        cross(c, d, a),
        cross(c, d, b),
    );
    (ab_c == 0.0 && on_segment(a, b, c))
        || (ab_d == 0.0 && on_segment(a, b, d))
        || (cd_a == 0.0 && on_segment(c, d, a))
        || (cd_b == 0.0 && on_segment(c, d, b))
        || (((ab_c > 0.0 && ab_d < 0.0) || (ab_c < 0.0 && ab_d > 0.0))
            && ((cd_a > 0.0 && cd_b < 0.0) || (cd_a < 0.0 && cd_b > 0.0)))
}

fn segment_intersects_rect(a: ArenaCoord, b: ArenaCoord, lo: ArenaCoord, hi: ArenaCoord) -> bool {
    if point_inside_rect(a, lo, hi) || point_inside_rect(b, lo, hi) {
        return true;
    }
    let bl = lo;
    let br = ArenaCoord { x: hi.x, y: lo.y };
    let tr = hi;
    let tl = ArenaCoord { x: lo.x, y: hi.y };
    [(bl, br), (br, tr), (tr, tl), (tl, bl)]
        .iter()
        .any(|&(c, d)| segments_intersect(a, b, c, d))
}

pub(crate) fn rim_rejection(input: &OwnedSpatialInput) -> RimRejection {
    verify_convex_rim(input).err().unwrap_or(RimRejection::None)
}

fn verify_convex_rim(input: &OwnedSpatialInput) -> Result<Vec<ArenaCoord>, RimRejection> {
    let rim: Vec<_> = input
        .spans
        .iter()
        .filter(|s| s.collision == CollisionKnowledge::KnownRim)
        .collect();
    if !(3..=MAX_RIM_EDGES).contains(&rim.len()) {
        return Err(RimRejection::EdgeCount);
    }
    let mut vertices = Vec::with_capacity(rim.len());
    let mut edges = Vec::with_capacity(rim.len());
    for span in rim {
        let a = span.geometry.start;
        let b = span.geometry.end;
        if !finite(a) || !finite(b) || a == b {
            return Err(RimRejection::InvalidEdge);
        }
        let vertex = |p: ArenaCoord, vertices: &mut Vec<ArenaCoord>| {
            if let Some(i) = vertices.iter().position(|&v| v == p) {
                i
            } else {
                vertices.push(p);
                vertices.len() - 1
            }
        };
        let i = vertex(a, &mut vertices);
        let j = vertex(b, &mut vertices);
        edges.push((i, j));
    }
    if vertices.len() != edges.len() {
        return Err(RimRejection::VertexEdgeCount);
    }
    let mut adjacency = vec![Vec::<usize>::new(); vertices.len()];
    for &(a, b) in &edges {
        adjacency[a].push(b);
        adjacency[b].push(a);
    }
    if adjacency
        .iter()
        .any(|neighbors| neighbors.len() != 2 || neighbors[0] == neighbors[1])
    {
        return Err(RimRejection::VertexDegree);
    }
    let mut order = Vec::with_capacity(vertices.len());
    let (mut previous, mut current) = (usize::MAX, 0_usize);
    for _ in 0..vertices.len() {
        if order.contains(&current) {
            return Err(RimRejection::OpenOrDisconnected);
        }
        order.push(current);
        let neighbors = &adjacency[current];
        let next = if neighbors[0] == previous {
            neighbors[1]
        } else {
            neighbors[0]
        };
        previous = current;
        current = next;
    }
    if current != 0 {
        return Err(RimRejection::OpenOrDisconnected);
    }
    let polygon: Vec<_> = order.into_iter().map(|i| vertices[i]).collect();
    for i in 0..polygon.len() {
        for j in (i + 1)..polygon.len() {
            if j == i + 1 || (i == 0 && j + 1 == polygon.len()) {
                continue;
            }
            if segments_intersect(
                polygon[i],
                polygon[(i + 1) % polygon.len()],
                polygon[j],
                polygon[(j + 1) % polygon.len()],
            ) {
                return Err(RimRejection::SelfIntersection);
            }
        }
    }
    let mut sign = 0.0_f64;
    for i in 0..polygon.len() {
        let turn = cross(
            polygon[i],
            polygon[(i + 1) % polygon.len()],
            polygon[(i + 2) % polygon.len()],
        );
        if turn != 0.0 {
            if sign != 0.0 && turn.signum() != sign {
                return Err(RimRejection::MixedTurnDirection);
            }
            sign = turn.signum();
        }
    }
    if sign == 0.0 {
        return Err(RimRejection::Degenerate);
    }
    if sign < 0.0 {
        Ok(polygon.into_iter().rev().collect())
    } else {
        Ok(polygon)
    }
}

fn point_inside_convex(rim: &[ArenaCoord], p: ArenaCoord) -> bool {
    (0..rim.len()).all(|i| cross(rim[i], rim[(i + 1) % rim.len()], p) > 0.0)
}

fn fully_outside_convex(rim: &[ArenaCoord], corners: &[ArenaCoord; 4]) -> bool {
    (0..rim.len()).any(|i| {
        corners
            .iter()
            .all(|&p| cross(rim[i], rim[(i + 1) % rim.len()], p) < 0.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaBounds, ArenaWallSegment},
        spatial_index::{IndexConfig, IndexError, SpatialIndex},
        spatial_input::OwnedSpan,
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
            players: Vec::new(),
        }
    }

    fn analyze(input: &OwnedSpatialInput, cell_size: f32) -> FreeSpace {
        let index = SpatialIndex::build(
            input,
            IndexConfig {
                cell_size,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        FreeSpace::analyze(input, &index).unwrap()
    }

    #[test]
    fn rim_cells_are_occupied_and_interior_is_available() {
        let input = square(8.0);
        let result = analyze(&input, 2.0);
        assert!(result.rim_verified);
        assert_eq!(result.dimensions(), (4, 4));
        assert_eq!(result.cell(0, 0), Some(SpaceClass::ConfirmedOccupied));
        assert_eq!(result.cell(1, 1), Some(SpaceClass::ConfirmedAvailable));
        assert_eq!(result.cell(4, 1), None);
        assert_eq!(result.counts(), [12, 4, 0]);
    }

    #[test]
    fn overlapping_raw_trails_remain_unknown() {
        let mut input = square(8.0);
        for id in 5..=6 {
            input.spans.push(OwnedSpan {
                geometry: ArenaWallSegment {
                    start: point(3.0, 2.0),
                    end: point(3.0, 6.0),
                    height: 0.0,
                    obstacle: 0,
                    owner_id: id,
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: id as u64,
                },
                collision: CollisionKnowledge::UnknownTrail,
            });
        }
        let result = analyze(&input, 2.0);
        assert_eq!(result.cell(1, 1), Some(SpaceClass::Unknown));
        assert_eq!(result.cell(1, 2), Some(SpaceClass::Unknown));
        assert_eq!(result.cell(2, 1), Some(SpaceClass::ConfirmedAvailable));
    }

    #[test]
    fn trail_on_grid_line_marks_both_adjacent_cells_unknown() {
        let mut input = square(8.0);
        input.spans.push(OwnedSpan {
            geometry: ArenaWallSegment {
                start: point(4.0, 1.0),
                end: point(4.0, 7.0),
                height: 0.0,
                obstacle: 0,
                owner_id: 4,
                team_id: 0,
                creation_tick: 0,
                segment_id: 5,
            },
            collision: CollisionKnowledge::UnknownTrail,
        });
        let result = analyze(&input, 1.0);
        assert_eq!(result.cell(3, 2), Some(SpaceClass::Unknown));
        assert_eq!(result.cell(4, 2), Some(SpaceClass::Unknown));
    }

    #[test]
    fn irregular_convex_rim_marks_outside_without_assuming_bbox_is_playable() {
        let mut input = square(8.0);
        let corners = [
            point(4.0, 0.0),
            point(8.0, 4.0),
            point(4.0, 8.0),
            point(0.0, 4.0),
        ];
        for (i, span) in input.spans.iter_mut().enumerate() {
            span.geometry.start = corners[i];
            span.geometry.end = corners[(i + 1) % 4];
        }
        let result = analyze(&input, 1.0);
        assert!(result.rim_verified);
        assert_eq!(result.cell(0, 0), Some(SpaceClass::ConfirmedOccupied));
        assert_eq!(result.cell(3, 3), Some(SpaceClass::ConfirmedAvailable));
    }

    #[test]
    fn open_or_nonconvex_rim_does_not_confirm_available_space() {
        let mut input = square(8.0);
        input.spans.pop();
        let result = analyze(&input, 2.0);
        assert!(!result.rim_verified);
        assert_eq!(result.cell(1, 1), Some(SpaceClass::Unknown));
        let mut concave = square(8.0);
        let corners = [
            point(0.0, 0.0),
            point(8.0, 0.0),
            point(4.0, 4.0),
            point(8.0, 8.0),
            point(0.0, 8.0),
        ];
        concave.spans = (0..corners.len())
            .map(|i| {
                let mut span = concave.spans[0];
                span.geometry.start = corners[i];
                span.geometry.end = corners[(i + 1) % corners.len()];
                span.geometry.segment_id = i as u64 + 1;
                span
            })
            .collect();
        let result = analyze(&concave, 2.0);
        assert!(!result.rim_verified);
    }

    #[test]
    fn invalid_geometry_mismatch_and_capacity_fail_closed() {
        let input = square(8.0);
        let index = SpatialIndex::build(
            &input,
            IndexConfig {
                cell_size: 2.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        let mut wrong = input.clone();
        wrong.generation = 2;
        assert!(matches!(
            FreeSpace::analyze(&wrong, &index),
            Err(SpaceError::IndexMismatch)
        ));
        let mut invalid = input.clone();
        invalid.spans[0].geometry.start.x = f32::NAN;
        assert!(matches!(
            FreeSpace::analyze(&invalid, &index),
            Err(SpaceError::IndexMismatch)
        ));
        assert!(matches!(
            SpatialIndex::build(&invalid, IndexConfig::default()),
            Err(IndexError::InvalidGeometry)
        ));
        assert!(matches!(
            SpatialIndex::build(
                &input,
                IndexConfig {
                    cell_size: 1.0,
                    max_cells: 4,
                    ..IndexConfig::default()
                }
            ),
            Err(IndexError::TooManyCells)
        ));
    }

    #[test]
    #[ignore = "opt-in synthetic release benchmark; not a live frame result"]
    fn synthetic_multi_size_baseline() {
        for (size, cell_size) in [(8.0, 2.0), (64.0, 2.0), (256.0, 4.0)] {
            let input = square(size);
            let index = SpatialIndex::build(
                &input,
                IndexConfig {
                    cell_size,
                    ..IndexConfig::default()
                },
            )
            .unwrap();
            let start = std::time::Instant::now();
            for _ in 0..100 {
                std::hint::black_box(FreeSpace::analyze(&input, &index).unwrap());
            }
            println!(
                "size={size} cells={} 100 raster passes={:?}",
                index.cell_count(),
                start.elapsed()
            );
        }
    }
}
