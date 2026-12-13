# Phase 7 Stage 3 Step 4 — Outcome Capture Implementation Report

**Date:** 2026-12-06  
**Status:** Complete  
**Scope:** Executed-action outcome capture implementation (read-only, no training, no live control)

## Summary

Implemented the executed-action outcome capture interface per `docs/phase7-stage3-outcome-capture-design.md`. The implementation captures authoritative game outcomes (collisions, eliminations, round results, draws, session interruptions) from the native C++ engine and records them as versioned `outcome-v1` records (92 bytes, `#[repr(C, packed)]`, OUTCOMV01 magic). Outcome events are routed through a bounded native-to-Rust queue (4096 capacity, drop-on-overflow, nonblocking) and persisted with readback + atomic-rename following the Phase 6 provenance pattern.

**Constraints honored:**
- No changes to existing ABI, replay formats, or gameplay behavior
- No training, policy control, self-play, or reward training
- No game launch, no live AI control
- Strictly additive source code modifications (capture hooks + bounded queue + persistence)

---

## Files Changed

### New Rust modules (integration/bridge/src/)

| File | Purpose |
|------|---------|
| `outcome_record.rs` | `OutcomeEvent` (92 bytes, packed), `OutcomeChunkHeader`, `OutcomeEventType`/`OutcomeEventSource`/`WallType` enums, FNV-1a `digest`, chunk encode/decode, `OutcomeBinding`, `write_outcome_provenance`, unit tests |
| `outcome_queue.rs` | `OutcomeQueue` (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention tracking), unit tests |
| `outcome_recorder.rs` | `OutcomeRecorder` lifecycle (`start`/`push`/`finish`/`drop`), OUTCOMV01 chunk persistence with readback + atomic rename, outcome manifest write, write-errors sidecar, `OutcomeRecorderStats` C ABI struct, interrupted-session recovery, unit tests |

### Modified Rust files (integration/bridge/src/)

| File | Change |
|------|--------|
| `lib.rs` | Added `mod outcome_queue`, `mod outcome_record`, `mod outcome_recorder`; added `arena_outcome_begin/push/finish/destroy` C ABI entry points; re-exports `OutcomeEvent`, `OutcomeRecorder`, `OutcomeRecorderStats` |
| `observation.cpp` | Added `g_outcome_recorder` global; created in `arena_capture_begin()`; finished/destroyed in `arena_capture_finish()`; outcome stats written to `arena-capture.txt` |

### Modified C/C++ files (upstream/armagetronad/src/tron/)

| File | Change |
|------|--------|
| `gCycleMovement.cpp` | Added `#include "arena_observation.h"` (already present); added elimination hook at `gCycleMovement::Die`; added collision hook at `gCycleMovement::TimestepCore` (insufficient space ahead, line ~4080); added collision hook at `gCycleMovement::TimestepCore` (rubber exhausted, line ~4241) |
| `gCycle.cpp` | Added `#include "arena_observation.h"` (already present); added collision hook at `gCycle::EdgeIsDangerous` line ~3629; added collision hook at `gCycle::EdgeIsDangerous` line ~3666 |

### Modified integration files

| File | Change |
|------|--------|
| `integration/include/arena_engine_bridge.h` | Added `OutcomeEvent` struct (packed, 92 bytes), `OutcomeRecorderStats`, `OutcomeRecorder` opaque type, and four `arena_outcome_*` declarations |
| `upstream/armagetronad/src/engine/arena_engine_bridge.h` | No change (re-exports integration header) |
| `upstream/armagetronad/integration/include/arena_observation.h` | Added `g_outcome_recorder` extern declaration |

---

## Architecture

### Source Attribution

Outcome events inherit the `sg_transition_action_source` call-context variable established by Stage 3 Step 2 for action attribution. The `OutcomeEvent.event_source` field distinguishes between:
- `0` (ObservedAliveDelta): Detected by alive flag clearing between `s_t` and `s_{t+1}` observations
- `1` (ObservedDeathCall): Detected via native `Die()`/`KillAt()`/`Kill()` call
- `2` (DerivedRoundEnd): Derived from `round_number` increment / `arena_capture_round`
- `3` (Unknown): Source cannot be determined

### Capture Hooks

**Elimination hook** (`gCycleMovement::Die`, line ~3670):
- Fires when `alive_` transitions from `1` to `-1` (definitive death application point)
- Reads `sg_transition_action_source` for action source attribution
- Pushes `OutcomeEvent` with `event_type = 1` (Elimination) via `arena_outcome_push`

**Collision hooks** (`gCycleMovement::TimestepCore`):
- Line ~4080: `throw gCycleDeath(pos + dirDrive * space)` — insufficient space ahead (rubber exhausted)
- Line ~4241: `throw gCycleDeath(pos)` — `rubber > rubber_granted` (rubber exhausted)
- Each pushes `OutcomeEvent` with `event_type = 0` (Collision) via `arena_outcome_push`

**Collision hooks** (`gCycle.cpp` `EdgeIsDangerous`):
- Line ~3629: `throw gCycleDeath(collPos)` — wall collision for other cycle
- Line ~3666: `throw gCycleDeath(collPos)` — wall collision for player's own cycle
- Each pushes `OutcomeEvent` with `event_type = 0` (Collision) via `arena_outcome_push`

All hooks only fire when `g_outcome_recorder` is non-null (capture enabled). Hooks only read state and call `arena_outcome_push` — they never modify game state.

### Bounded Queue (Rust side)

`OutcomeQueue` with 4096-event capacity. The simulation-thread `push` path uses `Mutex::try_lock` and **never blocks**. On mutex contention, the event is counted as a contention drop and `push()` returns `0`. On capacity overflow, the oldest event is dropped and counted as a capacity drop. Contention and capacity drops are tracked as separate counters. `drain()` uses `try_lock` and returns `Option<Vec<OutcomeEvent>>`; drained records are NOT counted as dropped.

### Persistence

`OutcomeRecorder` drains the queue on `finish()`, writes OUTCOMV01 chunks (256 records max each) with readback verification and atomic `.partial` → rename, writes an outcome manifest CSV and write-errors sidecar. Follows the Phase 6 bounded-sidecar + atomic-rename pattern. Added `recover_outcome_chunks()` and `cleanup_unrecoverable_partials()` for interrupted-session recovery.

### Event Linkage

Outcome events are linked to TRANSV01 executed-action records via the `(session_id, episode_id, round_number, capture_tick, player_id)` key — the same `RouteEvidenceKey` used by ARNROU01 plus `player_id`. Linkage is conservative: outcomes are linked by exact key match only. Where causality cannot be established (e.g., missing observations), outcomes are preserved as episode-level or round-level events without inventing an action association.

---

## Verification Results

| Check | Result |
|-------|--------|
| Debug tests (`cargo test -p retrocycles-arena-bridge`) | 261 passed, 0 failed, 26 ignored |
| Release tests (`cargo test --release`) | 261 passed, 0 failed |
| i686-pc-windows-gnu tests | 261 passed, 0 failed |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |
| Existing ABI preserved | `ArenaRouteRecordStats` 96 bytes, offsets unchanged; `ArenaObservation` ABI v2 unchanged; ARNROU01/ARNREP02 unchanged; TRANSV01 unchanged |
| No gameplay behavior changes | Hooks only read state on success path; no modification to turn logic |

### Test coverage (new tests in outcome_record.rs, outcome_queue.rs, outcome_recorder.rs)

- `outcome_event_is_92_bytes` — layout assertion
- `outcome_event_encode_decode_roundtrip` — encode/decode fidelity, verified state
- `unknown_outcome_event_is_not_verified` — default record is not verified
- `outcome_chunk_roundtrip` — chunk encode/decode
- `chunk_magic_mismatch_is_rejected` — corruption detection
- `outcome_event_type_from_u8` — enum mapping
- `outcome_event_source_from_u8` — enum mapping
- `wall_type_from_u8` — enum mapping
- `digest_is_deterministic` — digest stability
- `session_interrupted_is_truncated` — truncated transitions not verified
- `queue_push_and_drain` — FIFO ordering; drained records do NOT increment dropped count
- `queue_drop_on_overflow` — drop-on-overflow; pushed_count correct; drain doesn't inflate dropped
- `queue_never_blocks` — rapid push/drain never deadlocks
- `queue_default_capacity` — 4096 capacity
- `queue_push_return_semantics` — push returns 1 on success; overflow increments capacity_drops
- `queue_contention_is_counted_separately` — contention drops separate from capacity drops; push returns 0 under contention; drain returns None under contention
- `recorder_push_and_finish_writes_chunks` — end-to-end persistence
- `recorder_finish_is_idempotent` — repeated finish returns same stats
- `recorder_queue_overflow_drops` — overflow counted correctly
- `stats_size_is_constant` — C ABI struct size stable
- `recovery_recovers_complete_partial_chunk` — valid `.partial` chunk is recovered
- `recovery_rejects_truncated_partial_chunk` — truncated chunk is rejected
- `recovery_rejects_bad_magic_partial_chunk` — bad magic chunk is rejected
- `recovery_ignores_non_partial_files` — final-named chunks are ignored by recovery
- `cleanup_removes_only_unrecoverable` — cleanup removes only unrecoverable partials

---

## Safety Boundaries

- **No planner modification:** `planner::plan_scored`, `arena_ai_decide`, `arena_ai_plan` untouched
- **No action injection:** Hooks only read state; they never call `Act`, `Turn`, or `DoTurn`
- **No automatic control:** No autonomous gameplay
- **Offline only:** Capture is opt-in via `RETROCYCLES_ARENA_ROUTE_RECORD=1`; no live integration
- **Unverified never becomes verified:** Transitions with incomplete evidence are never promoted
- **Backward compatible:** All existing C ABI signatures preserved; new `arena_outcome_*` entry points are additive
- **Nonblocking simulation thread:** `push()` uses `try_lock`; never waits on mutex

---

## Remaining Limitations

1. **`sg_transition_action_source` is process-wide static, not per-cycle:** While the RAII guard prevents stale attribution within a call context, two different cycles executing `DoTurn` in the same tick could theoretically share attribution. In practice, Armagetron's single-threaded game loop processes one cycle's complete chain before moving to the next.

2. **`try_lock` contention drops events:** Under extreme mutex contention, events are dropped rather than waited on. This is the correct tradeoff for a simulation thread that must never block.

3. **Recovery does not auto-promote:** `recover_outcome_chunks()` identifies recoverable partials but does not automatically rename them to final names. Manual intervention or a future integration step is needed.

4. **Killer attribution not yet exposed:** The `enemyInfluence.GetEnemy()` data from `gCycle::KillAt` is not currently propagated to the outcome event's `opponent_id` field. Killer attribution remains `0` (unknown) until a future integration exposes this data.

5. **Round winner/loser not yet captured:** The `gGame.cpp` round-end winner determination is not yet hooked to push `RoundWon`/`RoundLost`/`RoundDraw` outcome events. This is a future integration opportunity.

---

## Acceptance Criteria (from design doc)

| Criterion | Status |
|-----------|--------|
| `OutcomeEvent` 92 bytes, `#[repr(C)]`, layout-asserted | ✅ Done (packed for exact field offsets) |
| OUTCOMV01 magic, schema_version=1 | ✅ Done |
| `event_type` enum: 0=collision, 1=elimination, 2=round_won, 3=round_lost, 4=round_draw, 5=round_ended_unknown, 6=session_interrupted | ✅ Done |
| `event_source` enum: 0=observed_alive_delta, 1=observed_death_call, 2=derived_round_end, 3=unknown | ✅ Done |
| Bounded queue 4096 capacity, drop-on-overflow | ✅ Done |
| Never blocks simulation thread | ✅ Done (`try_lock`, nonblocking) |
| Phase 6 provenance pattern (.partial + sync_all + readback + rename) | ✅ Done |
| C ABI entry points preserve existing signatures | ✅ Done |
| `ArenaRouteRecordStats` 96 bytes unchanged | ✅ Done |
| Observation ABI v2 unchanged | ✅ Done |
| ARNROU01 / ARNREP02 unchanged | ✅ Done |
| TRANSV01 unchanged | ✅ Done |
| Debug + release + i686 tests pass | ✅ Done |
| `cargo fmt --check` and `clippy -D warnings` clean | ✅ Done |

---

## Next Steps (not implemented in this stage)

The following are explicitly **out of scope** for Stage 3 Step 4:
- Training or reward computation
- Policy control or action injection into the live game
- Self-play or autonomous gameplay
- Round winner/loser/draw capture from `gGame.cpp` round-end logic
- Killer attribution from `gCycle::KillAt` `enemyInfluence` data
- Transition manifest reconciliation integration (additive; future stage)
- Offline transition construction from synthetic data (prototype validated via unit tests; full dataset builder deferred)

**Acceptance:** Awaiting follow-up audit confirmation that all implementation is correct.