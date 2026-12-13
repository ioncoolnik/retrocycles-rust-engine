# Phase 4 architecture review: Arena Intelligence

Status: **Stage 6 automated validation passed; matched live performance validation remains outstanding**. The spatial side channel remains default-off and log-only. Phase 3B was closed
with the limits recorded in `docs/phase3b-benchmark.md`.

## Stage 6 validation gates (2026-12-05)

The automated run is preserved at `artifacts/phase4-stage6-automated/20261205-165632-58b928ca/` (`summary.json`, `measurements.csv`, `report.md`, and raw command logs). Its 26 checks passed. Five repetitions each of the synthetic copy/enqueue, synthetic worker, and canonical replay checks produced 15 measurement rows. These results do not substitute for a matched live Win32 display trial.

| Automated gate | Result | Evidence |
| --- | --- | --- |
| Canonical replay with active spatial worker | Pass | Five 229-record runs produced identical baseline and spatial-enabled planner checksum `fa1cec27bebf19f5`; geometry supplied only to the side worker was synthetic. The replay file SHA-256 was checked against `47AC91E8AFA228F0E853FC2EF102D6EAF9C983291566CDCA68E6A168294C2AF7`. |
| Maximum-capacity and failure tests | Pass | Tests cover 4,096 spans, 64 players, queue saturation, stale snapshots, repeated generations, capacity rejection, and owned snapshot lifetime. Territory work is skipped above 8,192 cell-player visits. A type-level test confirms spatial submission returns no action. |
| Synthetic copy/enqueue, host x64 release | Pass | Across five 1,000-call trials, median copy time was 16.7 µs per call (trial medians 14.8–21.5 µs), median p95 copy time 33.4 µs (26.1–33.7 µs). Enqueue timer values rounded to 0.0 µs median and 0.1 µs p95; this does not mean zero cost. The Windows thread CPU total had coarse 15.625 ms quantization. |
| Synthetic spatial worker, host x64 release | Pass | Across five 600-pass trials, median processing time was 368.1 µs per pass (trial medians 357.1–384.8 µs), median p95 704.9 µs (672.8–724.6 µs). The test fixture caused 281 Rust allocations, 674,528 allocated bytes, and 641,376 scoped peak live bytes per pass in every trial. This scoped allocator excludes native allocations and fixed startup buffers. |
| Build and code checks | Pass | Workspace debug/release tests, release bridge allocation-profile tests, formatting, strict bridge Clippy in default and profile modes, original-source patch validation, Win32 MSVC and GNU bridge release tests/builds, and two validator parser tests passed. Both Win32 bridge test sets reported 50 passed, 8 ignored, 0 failed. |
| Matched live frame, allocation, and control measurements | Pending | No accepted paired Stage 6 CPU/PresentMon trial exists. Automated replay verifies planner output invariance for identical inputs; structural isolation and tests support no action route, but live gameplay equivalence and frame impact remain unmeasured. |

| Gate | Result | Evidence or limitation |
| --- | --- | --- |
| Worker allocation counts, bytes, scoped peak | Pass in tests; live pending | Opt-in `spatial-allocation-profile` uses a thread-local counting allocator around spatial analysis. It records successful Rust allocations/deallocations, total bytes, and peak bytes live within that scope. It excludes native C++, SDL, fixed startup buffers, and process-wide private memory. |
| Copy/enqueue separated from worker timing | Pass in code; live pending | `queued` rows contain game-thread validation/copy and nonblocking enqueue durations; worker rows contain processing duration and result age. |
| Default-off and no action route | Pass in code/tests; live pending | Spatial and territory switches default off. The independent worker only writes a side CSV. A focused test shows identical `plan_scored` output around spatial analysis on identical planner inputs. No spatial result enters controls. |
| First Win32 diagnostic build | Failed live launch | The isolated UCRT-toolchain executable SHA-256 `9715814F1144BDB05503E0CBC543CA597935822D75A6E7A33E8915D9F675CD36` compiled and linked, but a1 exited as a round began. Windows Error Reporting recorded `0xC0000005` in `ntdll.dll`; the game process ended before the 20-second CPU window. Spatial was disabled. Raw a1 files are preserved; the runtime mismatch is a hypothesis, not a proven cause. |
| Replacement Win32 diagnostic build | Build and smoke pass | A separate 32-bit MSVCRT-linked integrated client is staged under `artifacts/phase4-stage6-validation-msvcrt/runtime/`, SHA-256 `D086C20AF820A1B85352315DF11D0CCC1B94FFCA96C0D13B93546C6AEFA627A9`. Its DLLs are PE i386 and required language files are present. Manual smoke a5 entered a round, completed a 20.0389-second CPU window, accepted 205 snapshots with zero rejects, and processed 105 planner decisions with zero drops or adapter failures. No new Windows crash was recorded. This does not establish matched live performance. |
| Three-mode live CPU/PresentMon comparison | Pending | The first UCRT a1 was rejected after a process crash. The replacement MSVCRT a5 passed a manual smoke match. The replacement MSVCRT a1 produced a 20-second CPU log but entered Local Game before monitoring started, so it is rejected as an unpaired trial. Raw files are preserved. Fresh a6 replaces it; no valid paired trial has been captured yet. |
| Planner checksum and gameplay equivalence | Pending live evidence | Checksums are captured in every trial. Manual matches cannot produce identical input sequences; compare checksum only on the same recorded planner input. No live equivalence claim. |

The three live modes all use **probe-shadow** with planner recording enabled:
spatial off; spatial on/territory off; spatial on/territory on. This keeps the
planner workload and probes configured alike while varying only the spatial
side channel. The 20-second CPU window and 45-second PresentMon trace use the
existing Phase 3B timestamp-overlap and foreground checks. Presented-frame
intervals come from PresentMon rather than SDL swap calls. The helper rejects
wrong executable/PID/hash, altered configuration, incomplete CPU windows,
missing spatial allocation profile, or unsynchronized traces. Queue drops,
worker age/latency, allocator counts, planner timing, CPU intervals, and
presentation status remain **unmeasured live** until manual trials finish.
Stage 6 is not fully validated and Phase 5 has not begun.

## Incremental validation record

- Stage 1: `integration/bridge/src/spatial_input.rs` reuses the live ABI v2
  validator and types, checks the expected generation and tick, then copies
  validated spans and players into owned vectors. It requires at least one
  known rim segment and marks raw trails `UnknownTrail`. It does not establish
  that the rim is closed or that unknown trails are safe. Debug and release
  focused tests passed. A synthetic release baseline for 100 validated copies
  of 4,096 spans was 2.8066 ms total (about 28 µs per copy); this is not a
  live game-thread measurement.
- Stage 2: `integration/bridge/src/spatial_index.rs` builds a separate dense,
  bounded cell index over the owned spans, with explicit cell/reference caps
  and sorted candidate indices. Out-of-bounds geometry and over-capacity work
  return errors. It makes no collision claim. Debug and release focused tests,
  full workspace debug/release tests, and strict bridge Clippy passed. A
  synthetic release baseline for 100 builds over 4,096 spans was 11.8048 ms
  total (about 118 µs per build); this is not live-frame latency.
- Stage 3: `integration/bridge/src/free_space.rs` classifies bounded cells as
  confirmed occupied, confirmed available, or unknown relative to captured
  geometry. It only confirms interior availability when the native rim spans
  form a verified simple convex polygon. Raw trail and unclassified-span
  crossings remain unknown; open, concave, or over-limit rims cannot confirm
  interior availability. Cells intersecting a known rim, or lying entirely
  outside a verified convex rim, are occupied for this grid analysis. This is
  not native collision or future-safety truth. The index borrows its owned
  input immutably so a raster cannot accidentally use an index built from a
  different snapshot. A synthetic release baseline for 100 raster passes was
  139.3 µs at 16 cells, 1.8957 ms at 1,024 cells, and 7.0886 ms at 4,096
  cells (about 1.4, 19, and 71 µs per pass). These are single synthetic runs,
  not live-frame distributions. Five Stage 3 tests passed in debug and release;
  the benchmark test is ignored by default. The full debug and release
  workspace suites passed; strict bridge Clippy, 30 Win32 release bridge tests,
  and the Win32 release bridge build also passed. The three ignored tests are
  opt-in synthetic baselines from stages 1–3. These Stage 3 timings predate
  the Stage 4 grid-line fix and are not current-build figures.
- Stage 4: `integration/bridge/src/reachability.rs` labels connected regions
  of **confirmed-available** cells with bounded, deterministic row-major
  four-neighbor traversal. Occupied and unknown cells block traversal. Seed
  results distinguish known region/count, occupied, unknown, and outside;
  nonfinite seeds, grid mismatches, invalid limits, and capacity exhaustion
  return explicit errors. This is a known-only lower bound, without native
  collision or future-safety claims. Stage 4 also fixed the Stage 2 index so
  spans exactly on grid lines enter both adjacent cells; regression tests
  cover the previously missed trail cells. Four focused Stage 4 tests passed
  in debug and release (one synthetic benchmark ignored by default). Full
  workspace debug/release tests, strict bridge Clippy, 36 Win32 release bridge
  tests, and the Win32 release bridge build passed. An isolated synthetic
  release run of 100 analyses took 207.1 µs at 64 cells, 1.6878 ms at 1,024
  cells, and 5.6534 ms at 4,096 cells (about 2.1, 16.9, and 56.5 µs per
  pass). These are one-run synthetic figures, not live-game distributions.
- Stage 5: `integration/bridge/src/territory.rs` assigns **geometric influence**
  on confirmed-available cells by shortest four-neighbor path from eligible
  active-player seeds. It runs one bounded BFS per player, sorted by player ID,
  then marks equal minimum distances contested. Unknown and occupied cells
  remain distinct and are never counted as influence. Available regions with
  no eligible seed remain unassigned. The output includes per-player and
  per-region counts, explicit seed states, unknown-cell count, classification
  coverage, unknown coverage, and influence coverage. Coverage is evidence
  accounting, **not calibrated confidence** or actual territory ownership.
  Default caps are 4,096 cells, 64 players, and 262,144 cell visits. Invalid
  or stale player data, mismatched grids, and exceeded caps fail explicitly.
  Five focused Stage 5 tests passed in debug and release; the synthetic
  benchmark is ignored by default. Full debug/release workspace tests, strict
  bridge Clippy, 41 Win32 release bridge tests, and the Win32 release bridge
  build passed. Five release-mode synthetic runs were saved under
  `artifacts/phase4-stage5-territory-20261205-final/`:

  | Cells | Players | Median per pass | Five-run range |
  | ---: | ---: | ---: | ---: |
  | 64 | 2 | 2.18 µs | 1.70–16.34 µs |
  | 1,024 | 2 | 22.91 µs | 20.78–40.11 µs |
  | 4,096 | 2 | 144.82 µs | 133.62–196.86 µs |
  | 4,096 | 64 | 2,154.94 µs | 2,017.00–3,590.70 µs |

  These are host release-test timings over synthetic square arenas, not Win32
  game-loop or live-match measurements. The 64-player case exceeds the
  current shadow worker's 2 ms total decision budget even in isolation.
  Stage 6 must not assume this implementation fits that budget; profile and
  choose bounded scheduling or a justified optimization before integration.
  An active player's observed position may itself lie in an unknown cell
  near its raw trail; that seed is excluded conservatively.
- Stage 6: `integration/bridge/src/ai/shadow/spatial_shadow.rs` adds a separate
  `sync_channel(1)` worker and one reusable game-thread snapshot buffer. The
  existing `arena_shadow_submit` first submits its unchanged planner job, then
  optionally revalidates and copies ABI v2 walls and players before attempting
  a nonblocking spatial enqueue. The queued buffer contains no C++ pointers.
  The worker reconstructs a temporary view pointing only into that owned
  buffer, revalidates it, and runs index, free-space, reachability, and
  optionally territory. Results are written to `<arena-shadow.csv>.spatial.csv`;
  they never enter `plan_scored`, native AI actions, controls, or gameplay.
  `RETROCYCLES_ARENA_SPATIAL_SHADOW=1` enables the side channel, and
  `RETROCYCLES_ARENA_SPATIAL_TERRITORY=1` independently enables territory
  only when the side channel is enabled. Both default off.
  Spatial statuses distinguish queued, queue saturation, invalid input,
  stale snapshot, capacity/geometry failure, analysis failure, and skipped
  territory workload. Territory is skipped when cells × players exceeds
  8,192 visits. This conservative gate avoids the measured 64-player
  synthetic case; it is not a live-performance guarantee. The side log records
  game-thread copy and enqueue time, worker analysis time, result age,
  counts, and a deterministic spatial checksum. The existing planner log
  retains its decision checksum and timing fields. A separate worker does
  not eliminate CPU contention.

  On the host x64 release test, 100 synthetic maximum-span (4,096 walls)
  copy+enqueue operations took 3.994 ms total, about 40 µs each. This is
  not a live Win32 frame measurement. A later single opt-in allocation-profile
  build took 1.454 ms for the same synthetic loop; single-run variation is
  substantial, so neither figure establishes live overhead. The focused Stage 6 tests passed
  (one opt-in synthetic benchmark ignored by default), including copied
  ownership, revalidation, stale generation/age, deterministic checksum,
  queue saturation, capacity handling, and unchanged `plan_scored` output
  around spatial analysis. Full workspace debug/release tests, strict bridge
  Clippy, Win32 release bridge tests, and Win32 release bridge build passed.
  No live matched trial has enabled this setting yet. Native control/input
  equivalence is supported by the absence of an action route, not by a live
  gameplay test. Worker allocation counts, bytes, and scoped peak memory are
  now instrumented in the opt-in diagnostic build but have not been measured
  in a live match. The preallocated snapshot buffer is bounded by 4,096 walls
  and 64 players. Measure live allocation distributions, queue drops, and
  matched frame impact before enabling this beyond diagnostics.

## Current architecture and evidence

- The original C++ client owns movement, collisions, trails, rendering, and
  controls. `integration/bridge/src/observation.cpp::capture_from_game` takes
  bounded, synchronous snapshots after native stepping. Its fixed buffers
  hold at most 4,096 rim/trail spans and 64 players. An over-capacity snapshot
  is rejected. The Rust ABI v2 validator in `integration/bridge/src/observation.rs`
  checks versions, generation and step, geometry, IDs, and timestamps.
- Native rim segments are marked blocking. Captured trail spans are marked
  `obstacle=0`, though their owner and team IDs are recorded. They are raw
  `gNetPlayerWall` endpoints; holes, wall expiry, and native collision side
  effects are absent. `creation_tick` is currently zero. Therefore a spatial
  estimate cannot claim native collision equivalence or future safety.
- `integration/bridge/src/ai/shadow.rs::adapt` copies only the local player,
  at most eight nearby players, sensor clearances, legal-turn mask, and native
  three-heading/nine-exit probes into a bounded worker job. It does not copy
  wall spans or arena bounds. The worker uses a one-job queue, stale-result
  checks, panic containment, and a 2 ms planner budget; proposals never enter
  game controls. `planner.rs::plan_scored` scores three legal headings using
  clearance, exit count, and linear opponent extrapolation.
- `src/arena_intelligence/mod.rs` already contains segment/player wrappers
  and `ObservationSpatialGrid`, a hash map from integer cells to segment
  indices. `candidates` deduplicates and sorts. It does **not** implement
  territory, reachability, escape analysis, or trail expiry. Its duplicate
  observation structs say ABI v1, while the live bridge uses ABI v2; it is not
  connected to the shadow worker. The configuration's `max_grid_cells` and
  `reachability_resolution` are unused by the grid constructor, so the
  current grid has no enforced work or allocation bound. It must not be
  passed live ABI v2 memory as if layouts were interchangeable.

## Proposed components and order

1. **Owned validated spatial input (implemented, isolated).** Add a bounded, explicit conversion
   from the already validated ABI v2 snapshot into owned arrays of bounds,
   rim segments, raw trail spans, players, generation, tick, and capture
   time. Validate counts and finite coordinates before copying; reject stale
   generations. Give raw trails an `UnknownCollisionState` marker rather than
   treating their current `obstacle=0` as passable or silently making them
   exact blocking walls. Keep native sensor/probe values separately.
2. **Bounded segment index (implemented, isolated).** Reuse the grid concept, but enforce configured
   cell and candidate limits, finite positive cell size, and deterministic
   ordering. A dense cell-to-index table is preferable if validated bounds
   fit the cap; otherwise use a bounded sparse map. Build once per accepted
   snapshot or use an epoch-stamped reusable buffer after profiling. Expose
   broad-phase candidate queries and exact segment intersections. Return
   `Unknown` when data or work limits prevent a sound answer.
3. **Conservative free-space raster (implemented, isolated).** Rasterize the known rim and observed
   trail spans into a bounded occupancy grid. Mark uncertain trail cells as
   `Unknown`, preserving the distinction from `Free` and `Blocked`. Respect
   arena rim geometry rather than assuming the axis-aligned bounds rectangle
   is fully playable. Choose resolution from an explicit cell budget and
   observed arena dimensions; do not allocate using the current unbounded
   `reachability_resolution` setting.
4. **Known-only reachability (implemented, isolated).** Use a bounded
   flood fill/BFS over confirmed-available cells with a fixed-capacity queue
   and label array. Unknown and occupied cells block traversal. Report
   deterministic regions, cell counts, and seed states. An upper bound that
   traverses unknown cells and escape-option interpretation remain outside
   this stage. Native probes remain the immediate-hazard reference.
5. **Territory estimate (implemented, isolated).** Run bounded per-player BFS
   over known-available regions and compare shortest path distances. Report
   player influence, contested, unassigned, occupied, and unknown cells
   separately. Movement speed and heading are deliberately excluded from
   this geometric baseline. Never infer win rate or actual ownership from it.
6. **Shadow-only integration (implemented, default off).** Use a separate
   bounded worker and log. Revalidate and copy C++ buffers synchronously;
   never enqueue their pointers. Retain the planner queue, `plan_scored`,
   existing checksums, and native controls. Spatial results have no action
   route. Live performance and allocation measurements remain future gates.

## Tests and validation gates

- ABI v2 layout/ownership, invalid geometry, count limits, stale generation,
  and round-change tests; verify that borrowed C++ arrays are never retained.
- Grid tests for negative coordinates, boundary cells, zero-length/parallel
  spans, deterministic candidate order, cell-cap rejection, and memory bounds.
- Raster and BFS fixtures with enclosed regions, narrow gaps, disconnected
  components, irregular rims, and unknown trail cells. Verify known-only
  region counts and explicit unknown states. Any later upper-bound analysis
  needs separate semantics and tests; this stage does not traverse unknown.
- Replay the canonical 229-decision input file for existing planner output
  compatibility. It contains planner inputs, not full trail geometry; obtain
  a separately versioned geometry recording before claiming deterministic
  spatial replay. Test corruption, truncation, and stale results.
- Benchmark construction, query, flood-fill, and total worker latency with
  multiple arena sizes and the 4,096/64 limits. Measure mean/p95/p99/max,
  allocations and peak memory, queue drops, timeouts, and live frame impact.
  Preserve raw inputs and compare against the Phase 3B baseline under matched
  settings. No performance improvement claim without matched measurements.

## Component interfaces for the remaining stages

`OwnedSpatialInput::from_live(&ArenaObservation, generation, tick)` is the
only proposed entry from borrowed ABI v2 memory. `SpatialIndex::build` borrows
that owned value and returns broad-phase span indices or a capacity/geometry
error. `FreeSpace::analyze` consumes the same owned input and its index and
returns a bounded tri-state raster (`ConfirmedAvailable`,
`ConfirmedOccupied`, `Unknown`). `Reachability::analyze` consumes the matching
owned input, index, raster, and seed positions and returns known-only regions
and explicit seed states. `TerritoryEstimate::analyze` consumes the matching
owned input, index, raster, and reachability result, then reports player
influence and contested/unassigned/unknown coverage. Stage 6 records these
results on its separate spatial worker. The current planner and native sensor
probes remain the immediate-hazard reference.

## Performance targets for implementation review

These are **proposed acceptance targets, not measured results**: all work
must remain bounded at 4,096 segments, 64 players, and an explicit cell cap;
no unbounded game-thread allocation or wait; zero control injection; zero
accepted stale spatial results; and no increase in shadow queue drops on
matched replay. The existing 2 ms worker budget is the hard decision limit.
Set numerical p95/p99 construction and query budgets only after a baseline
measurement on representative live geometry. A possible first goal is p99
well below 2 ms, leaving room for planner and scheduling variability.

## Review decisions before code

Confirm the desired geometry semantics for raw trail spans, the cell/memory
cap, and the format for a new full-geometry replay. Native collision probes
must continue to decide immediate hazard truth when their results exist.
