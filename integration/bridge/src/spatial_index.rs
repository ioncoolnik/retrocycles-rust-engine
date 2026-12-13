//! Bounded broad-phase index over owned ABI v2 spans. Geometric candidates
//! do not assert native collision danger, especially for raw trails.

use crate::{observation::ArenaCoord, spatial_input::OwnedSpatialInput};

#[derive(Clone, Copy, Debug)]
pub struct IndexConfig {
    pub cell_size: f32,
    pub max_cells: usize,
    pub max_references: usize,
}

impl Default for IndexConfig {
    fn default() -> Self {
        Self {
            cell_size: 16.0,
            max_cells: 4096,
            max_references: 65_536,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexError {
    InvalidConfig,
    InvalidGeometry,
    TooManyCells,
    TooManyReferences,
    AllocationFailed,
}

pub struct SpatialIndex<'a> {
    source: &'a OwnedSpatialInput,
    source_generation: u64,
    source_tick: u64,
    source_span_count: usize,
    min: ArenaCoord,
    max: ArenaCoord,
    cell_size: f32,
    width: usize,
    height: usize,
    cells: Vec<Vec<usize>>,
    references: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GridIdentity {
    source_address: usize,
    cell_size_bits: u32,
    width: usize,
    height: usize,
}

impl<'a> SpatialIndex<'a> {
    pub fn build(input: &'a OwnedSpatialInput, config: IndexConfig) -> Result<Self, IndexError> {
        if !config.cell_size.is_finite()
            || config.cell_size <= 0.0
            || config.max_cells == 0
            || config.max_references == 0
        {
            return Err(IndexError::InvalidConfig);
        }
        let min = input.bounds.min;
        let max = input.bounds.max;
        let width = dimension(min.x, max.x, config.cell_size)?;
        let height = dimension(min.y, max.y, config.cell_size)?;
        let count = width.checked_mul(height).ok_or(IndexError::TooManyCells)?;
        if count > config.max_cells {
            return Err(IndexError::TooManyCells);
        }
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(count)
            .map_err(|_| IndexError::AllocationFailed)?;
        cells.resize_with(count, Vec::new);
        let mut index = Self {
            source: input,
            source_generation: input.generation,
            source_tick: input.capture_tick,
            source_span_count: input.spans.len(),
            min,
            max,
            cell_size: config.cell_size,
            width,
            height,
            cells,
            references: 0,
        };
        for (id, span) in input.spans.iter().enumerate() {
            let a = span.geometry.start;
            let b = span.geometry.end;
            if !index.contains(a) || !index.contains(b) {
                return Err(IndexError::InvalidGeometry);
            }
            let lo = ArenaCoord {
                x: a.x.min(b.x),
                y: a.y.min(b.y),
            };
            let hi = ArenaCoord {
                x: a.x.max(b.x),
                y: a.y.max(b.y),
            };
            let (x0, y0, x1, y1) = index.cell_bounds(lo, hi);
            let needed = (x1 - x0 + 1)
                .checked_mul(y1 - y0 + 1)
                .and_then(|n| index.references.checked_add(n))
                .ok_or(IndexError::TooManyReferences)?;
            if needed > config.max_references {
                return Err(IndexError::TooManyReferences);
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    index.cells[y * width + x]
                        .try_reserve(1)
                        .map_err(|_| IndexError::AllocationFailed)?;
                    index.cells[y * width + x].push(id);
                }
            }
            index.references = needed;
        }
        Ok(index)
    }

    fn contains(&self, p: ArenaCoord) -> bool {
        p.x.is_finite()
            && p.y.is_finite()
            && p.x >= self.min.x
            && p.x <= self.max.x
            && p.y >= self.min.y
            && p.y <= self.max.y
    }

    fn cell(&self, p: ArenaCoord) -> (usize, usize) {
        let x = ((p.x - self.min.x) / self.cell_size) as usize;
        let y = ((p.y - self.min.y) / self.cell_size) as usize;
        (x.min(self.width - 1), y.min(self.height - 1))
    }

    // A segment on a grid line touches cells on both sides. Treat cells as
    // closed rectangles so the raster cannot miss a boundary-aligned trail.
    fn cell_bounds(&self, lo: ArenaCoord, hi: ArenaCoord) -> (usize, usize, usize, usize) {
        let (mut x0, mut y0) = self.cell(lo);
        let (x1, y1) = self.cell(hi);
        if x0 > 0 && self.min.x + x0 as f32 * self.cell_size == lo.x {
            x0 -= 1;
        }
        if y0 > 0 && self.min.y + y0 as f32 * self.cell_size == lo.y {
            y0 -= 1;
        }
        (x0, y0, x1, y1)
    }

    /// Returns sorted, deduplicated span indices; no collision claim is made.
    pub fn candidates(&self, start: ArenaCoord, end: ArenaCoord) -> Result<Vec<usize>, IndexError> {
        if !self.contains(start) || !self.contains(end) {
            return Err(IndexError::InvalidGeometry);
        }
        let lo = ArenaCoord {
            x: start.x.min(end.x),
            y: start.y.min(end.y),
        };
        let hi = ArenaCoord {
            x: start.x.max(end.x),
            y: start.y.max(end.y),
        };
        let (x0, y0, x1, y1) = self.cell_bounds(lo, hi);
        let mut result = Vec::new();
        result
            .try_reserve_exact(self.references)
            .map_err(|_| IndexError::AllocationFailed)?;
        for y in y0..=y1 {
            for x in x0..=x1 {
                result.extend_from_slice(&self.cells[y * self.width + x]);
            }
        }
        result.sort_unstable();
        result.dedup();
        Ok(result)
    }

    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    pub fn reference_count(&self) -> usize {
        self.references
    }

    pub fn matches(&self, input: &OwnedSpatialInput) -> bool {
        std::ptr::eq(self.source, input)
            && self.source_generation == input.generation
            && self.source_tick == input.capture_tick
            && self.source_span_count == input.spans.len()
            && self.min == input.bounds.min
            && self.max == input.bounds.max
    }

    pub fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub(crate) fn identity(&self) -> GridIdentity {
        GridIdentity {
            source_address: std::ptr::from_ref(self.source) as usize,
            cell_size_bits: self.cell_size.to_bits(),
            width: self.width,
            height: self.height,
        }
    }

    /// Map a finite point inside the observed bounds to a bounded grid cell.
    pub fn cell_at(&self, point: ArenaCoord) -> Option<(usize, usize)> {
        self.contains(point).then(|| self.cell(point))
    }

    pub fn cell_rect(&self, x: usize, y: usize) -> Option<(ArenaCoord, ArenaCoord)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let min = ArenaCoord {
            x: self.min.x + x as f32 * self.cell_size,
            y: self.min.y + y as f32 * self.cell_size,
        };
        let max = ArenaCoord {
            x: (min.x + self.cell_size).min(self.max.x),
            y: (min.y + self.cell_size).min(self.max.y),
        };
        Some((min, max))
    }

    pub fn cell_candidates(&self, x: usize, y: usize) -> Option<&[usize]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(&self.cells[y * self.width + x])
    }
}

fn dimension(min: f32, max: f32, cell_size: f32) -> Result<usize, IndexError> {
    let length = f64::from(max) - f64::from(min);
    if !length.is_finite() || length <= 0.0 {
        return Err(IndexError::InvalidGeometry);
    }
    let cells = (length / f64::from(cell_size)).ceil();
    if cells > usize::MAX as f64 || cells < 1.0 {
        return Err(IndexError::TooManyCells);
    }
    Ok(cells as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{ArenaBounds, ArenaWallSegment},
        spatial_input::{CollisionKnowledge, OwnedSpan},
    };

    fn input() -> OwnedSpatialInput {
        let point = |x, y| ArenaCoord { x, y };
        let span = |x, id| OwnedSpan {
            geometry: ArenaWallSegment {
                start: point(x, -10.0),
                end: point(x, 10.0),
                height: 1.0,
                obstacle: 1,
                owner_id: 0,
                team_id: 0,
                creation_tick: 0,
                segment_id: id,
            },
            collision: CollisionKnowledge::KnownRim,
        };
        OwnedSpatialInput {
            bounds: ArenaBounds {
                min: point(-10.0, -10.0),
                max: point(10.0, 10.0),
            },
            generation: 1,
            capture_tick: 1,
            round_number: 1,
            simulation_time: 0.0,
            spans: vec![span(-9.0, 1), span(9.0, 2)],
            players: vec![],
        }
    }

    #[test]
    fn bounded_index_returns_deterministic_candidates_at_negative_coordinates() {
        let source = input();
        let index = SpatialIndex::build(
            &source,
            IndexConfig {
                cell_size: 5.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        assert_eq!(index.cell_count(), 16);
        assert_eq!(index.reference_count(), 8);
        let start = ArenaCoord { x: -10.0, y: 0.0 };
        let end = ArenaCoord { x: 10.0, y: 0.0 };
        assert_eq!(index.candidates(start, end).unwrap(), vec![0, 1]);
        assert_eq!(index.candidates(start, end).unwrap(), vec![0, 1]);
        assert_eq!(index.candidates(start, start).unwrap(), vec![0]);
    }

    #[test]
    fn rejects_invalid_config_geometry_and_capacity() {
        let source = input();
        assert!(matches!(
            SpatialIndex::build(
                &source,
                IndexConfig {
                    cell_size: 0.0,
                    ..IndexConfig::default()
                }
            ),
            Err(IndexError::InvalidConfig)
        ));
        assert!(matches!(
            SpatialIndex::build(
                &source,
                IndexConfig {
                    max_cells: 2,
                    ..IndexConfig::default()
                }
            ),
            Err(IndexError::TooManyCells)
        ));
        assert!(matches!(
            SpatialIndex::build(
                &source,
                IndexConfig {
                    cell_size: 5.0,
                    max_references: 7,
                    ..IndexConfig::default()
                }
            ),
            Err(IndexError::TooManyReferences)
        ));
        let mut outside = input();
        outside.spans[0].geometry.end.x = 11.0;
        assert!(matches!(
            SpatialIndex::build(&outside, IndexConfig::default()),
            Err(IndexError::InvalidGeometry)
        ));
    }

    #[test]
    fn span_on_grid_line_is_indexed_on_both_sides() {
        let mut source = input();
        source.spans[0].geometry.start.x = 0.0;
        source.spans[0].geometry.end.x = 0.0;
        source.spans.truncate(1);
        let index = SpatialIndex::build(
            &source,
            IndexConfig {
                cell_size: 5.0,
                ..IndexConfig::default()
            },
        )
        .unwrap();
        assert!(index.cell_candidates(1, 1).unwrap().contains(&0));
        assert!(index.cell_candidates(2, 1).unwrap().contains(&0));
    }

    #[test]
    #[ignore = "opt-in synthetic index baseline; not a live frame benchmark"]
    fn synthetic_index_construction_baseline() {
        let mut source = input();
        source.spans = (0..4096)
            .map(|i| {
                let mut span = source.spans[0];
                let x = -9.0 + (i % 18) as f32;
                span.geometry.start.x = x;
                span.geometry.end.x = x;
                span.geometry.segment_id = i as u64 + 1;
                span
            })
            .collect();
        let start = std::time::Instant::now();
        for _ in 0..100 {
            let index = SpatialIndex::build(
                &source,
                IndexConfig {
                    cell_size: 5.0,
                    ..IndexConfig::default()
                },
            )
            .unwrap();
            std::hint::black_box(index);
        }
        println!("100 max-span bounded index builds: {:?}", start.elapsed());
    }
}
