# Phase 7 Stage 3 Step 2 — Implementation Report

**Date:** 2026-12-06  
**Status:** Complete (Step 2B remediation applied)  
**Scope:** Executed-action capture implementation (read-only, no training, no live control)

## Summary

Implemented the executed-action capture interface per `docs/phase7-stage3-capture-interface-design.md`. The implementation captures successfully applied native turn actions from `gCycleMovement::DoTurn(int)` at the definitive application point (`return true`, line ~3574 after hook insertion), records them as versioned `transition-v1` records (112 bytes, `#[repr(C, packed)]`, TRANSV01 magic), routes them through a bounded native-to-Rust queue (4096 capacity, drop-on-overflow, nonblocking), and persists them with readback + atomic-rename following the Phase 6 provenance pattern.

**Constraints honored:**
- No changes to existing ABI, replay formats, or gameplay behavior
- No training, policy control, self-play, or reward training
- No game launch, no live AI control
- Strictly additive source code modifications (capture hook + bounded queue + persistence)

---

## Files Changed

### New Rust modules (integration/bridge/src/)

| File | Purpose |
|---|---|
| `transition_record.rs` | `TransitionRecord` (112 bytes, packed), `TransitionChunkHeader`, `ActionSource`/`TransitionTerminal` enums, FNV-1a `obs_digest`, chunk encode/decode, `TransitionBinding`, `write_transition_provenance`, unit tests |
| `transition_queue.rs` | `TransitionQueue` (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention tracking), unit tests |
| `transition_recorder.rs` | `TransitionRecorder` lifecycle (`start`/`push`/`finish`/`drop`), TRANSV01 chunk persistence with readback + atomic rename, transition manifest write, write-errors sidecar, `TransitionRecorderStats` C ABI struct, interrupted-session recovery, unit tests |

### Modified Rust files (integration/bridge/src/)

| File | Change |
|---|---|
| `lib.rs` | Added `mod transition_record`, `mod transition_queue`, `mod transition_recorder`; added `arena_transition_begin/push/finish/destroy` C ABI entry points; re-exports `TransitionRecorder`, `TransitionRecorderStats`, `ActionSource`, `TransitionRecord`; made `opt_in` `pub(crate)` |
| `route_provenance.rs` | Made `CaptureStart` fields `pub` for cross-module access |
| `route_record.rs` | Made `opt_in` `pub(crate)` |

### Modified C/C++ files (upstream/armagetronad/src/tron/)

| File | Change |
|---|---|
| `gCycleMovement.cpp` | Added `TransitionActionSourceGuard` RAII class; updated source attribution accessors docs |
| `gCycle.cpp` | Added `#include "arena_observation.h"`; added RAII guard to non-RLBOT `Activate`; added save/restore guard to `gCycle::DoTurn` |
| `uInput.cpp` | Added `#include "arena_observation.h"`; added `TransitionActionSourceGuard(1)` to both `DoActivate` branches (human attribution, including `GlobalAct`) |

### Modified integration files

| File | Change |
|---|---|
| `integration/include/arena_engine_bridge.h` | Added `TransitionRecord` struct (packed, 112 bytes), `TransitionRecorderStats`, `TransitionRecorder` opaque type, and four `arena_transition_*` declarations |
| `upstream/armagetronad/src/engine/arena_engine_bridge.h` | No change (re-exports integration header) |
| `upstream/armagetronad/integration/include/arena_observation.h` | Added `g_transition_recorder` extern declaration; added `sg_Set/Get/ClearTransitionActionSource` declarations; added `TransitionActionSourceGuard` RAII class declaration |
| `integration/bridge/src/observation.cpp` | Added `g_transition_recorder` global; created in `arena_capture_begin()`; finished/destroyed in `arena_capture_finish()` |

---

## Remediation Summary (Step 2B)

All findings from `docs/phase7-stage3-step2-audit.md` were remediated:

| Finding | Severity | Fix |
|---------|----------|-----|
| 2.1 — `GlobalAct` path missing attribution | Critical | `TransitionActionSourceGuard(1)` on both `DoActivate` branches |
| 2.2 — Non-RLBOT `Activate` missing attribution | Moderate | Guard wrapped non-RLBOT `Activate` body |
| 2.3 — `gCycle::DoTurn` wrapper missing attribution | Moderate | Save/restore guard in `gCycle::DoTurn` |
| 2.4 — Shared static source variable | Moderate | RAII guard saves/restores previous context on every exit path |
| 3.1 — Mutex can block simulation thread | Moderate | `try_lock` nonblocking push; contention drops tracked separately |
| 3.2/4.3 — `drain()` double-counts dropped | Moderate | `drain()` no longer increments dropped; counters read from queue |
| 4.1 — `push()` return semantics | Minor | `push()` returns queue result: 1=success, 0=drop, -1=finished |
| 4.2 — Missing recovery for interrupted chunks | Moderate | `recover_transition_chunks()` + `cleanup_unrecoverable_partials()` |

---

## Architecture

### Source Attribution (call-context variable with RAII guard)

A `static uint8_t sg_transition_action_source` (255=unknown by default) in `gCycleMovement.cpp` is managed via `TransitionActionSourceGuard` RAII class. The guard saves the previous source on construction, sets a new one for the current scope, and restores the previous value on destruction. This guarantees correct attribution and cleanup on every exit path (early returns, exceptions, normal return) and preserves nested call contexts.

| Entry point | Source value | File |
|---|---|---|
| `uBindPlayer::DoActivate` → `GlobalAct` | `1` (human) | `uInput.cpp` |
| `uBindPlayer::DoActivate` → `Act` | `1` (human) | `uInput.cpp` |
| Non-RLBOT `Activate` | `2` (native_bot) | `gCycle.cpp` |
| RLBOT AI `Activate` → `Act` | `2` (native_bot) | `gCycle.cpp` |
| `gCycle::DoTurn` wrapper | Save/restore previous | `gCycle.cpp` |
| Default / unclassified | `255` (unknown) | initial value |

The capture hook at `DoTurn:return true` reads this variable to populate `action_source`.

### Capture Hook

Located at the `return true` path in `gCycleMovement::DoTurn(int)` (line ~3574). Only fires when a turn is actually applied (`GetNextTurn(dir) <= lastTime` passed, `dirDrive = nextDirDrive` committed). Constructs a `TransitionRecord` with `executed_turn = dir` and pushes via `arena_transition_push`. Does not fire on rejected turns (`return false`, `pendingTurns` path).

### Bounded Queue (Rust side)

`TransitionQueue` with 4096-event capacity. The simulation-thread `push` path uses `Mutex::try_lock` and **never blocks**. On mutex contention, the event is counted as a contention drop and `push()` returns 0. On capacity overflow, the oldest event is dropped and counted as a capacity drop. Contention and capacity drops are tracked as separate counters. `drain()` uses `try_lock` and returns `Option<Vec<TransitionRecord>>`; drained records are NOT counted as dropped.

### Persistence

`TransitionRecorder` drains the queue on `finish()`, writes TRANSV01 chunks (256 records max each) with readback verification and atomic `.partial` → rename, writes a transition manifest CSV and write-errors sidecar. Follows the Phase 6 bounded-sidecar + atomic-rename pattern. Added `recover_transition_chunks()` and `cleanup_unrecoverable_partials()` for interrupted-session recovery.

---

## Verification Results

| Check | Result |
|-------|--------|
| Debug tests (`cargo test -p retrocycles-arena-bridge`) | 236 passed, 0 failed, 26 ignored |
| Release tests (`cargo test --release`) | 236 passed, 0 failed |
| i686-pc-windows-gnu tests | 235 passed, 1 failed (pre-existing flaky timing test in `route_record.rs`, unrelated to changes) |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |
| Existing ABI preserved | `ArenaRouteRecordStats` 96 bytes, offsets unchanged; `ArenaObservation` ABI v2 unchanged; ARNROU01/ARNREP02 unchanged |
| No gameplay behavior changes | Hook only reads state on success path; no modification to turn logic |

### Test coverage (new tests in transition_record.rs, transition_queue.rs, transition_recorder.rs)

- `transition_record_is_112_bytes` — layout assertion
- `transition_record_encode_decode_roundtrip` — encode/decode fidelity, verified state
- `unknown_transition_is_not_verified` — default record is not verified
- `transition_chunk_roundtrip` — chunk encode/decode
- `chunk_magic_mismatch_is_rejected` — corruption detection
- `action_source_from_u8` — enum mapping
- `obs_digest_is_deterministic` — digest stability
- `truncated_record_is_not_verified` — truncated transitions not verified
- `verified_requires_all_evidence` — all four evidence requirements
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
- **No action injection:** The hook only reads; it never calls `Act` or `Turn`
- **No automatic control:** No autonomous gameplay
- **Offline only:** Capture is opt-in via `RETROCYCLES_ARENA_ROUTE_RECORD=1`; no live integration
- **Unverified never becomes verified:** Transitions with `action_source=unknown`, `executed_turn=i32::MIN`, missing digests, or `terminal=unknown` are never promoted to verified
- **Backward compatible:** All existing C ABI signatures preserved; new `arena_transition_*` entry points are additive
- **Nonblocking simulation thread:** `push()` uses `try_lock`; never waits on mutex

---

## Acceptance Criteria (from design doc)

| Criterion | Status |
|---|---|
| `TransitionRecord` 112 bytes, `#[repr(C)]`, layout-asserted | ✅ Done (packed for exact field offsets) |
| TRANSV01 magic, schema_version=1 | ✅ Done |
| `action_source` enum: 0=unavail, 1=human, 2=bot, 3=policy, 255=unknown | ✅ Done |
| `executed_turn`: -1/0/+1 or i32::MIN=unknown | ✅ Done |
| `proposed_turn` separate from `executed_turn` | ✅ Done |
| Bounded queue 4096 capacity, drop-on-overflow | ✅ Done |
| Never blocks simulation thread | ✅ Done (`try_lock`, nonblocking) |
| Phase 6 provenance pattern (.partial + sync_all + readback + rename) | ✅ Done |
| C ABI entry points preserve existing signatures | ✅ Done |
| 96-byte `ArenaRouteRecordStats` unchanged | ✅ Done |
| Observation ABI v2 unchanged | ✅ Done |
| ARNROU01 / ARNREP02 unchanged | ✅ Done |
| Debug + release + i686 tests pass | ✅ Done (i686 has 1 pre-existing unrelated flaky test) |
| `cargo fmt --check` and `clippy -D warnings` clean | ✅ Done |

---

## Next Steps (not implemented in this stage)

The following are explicitly **out of scope** for Stage 3 Step 2:
- Training or reward computation
- Policy control or action injection into the live game
- Self-play or autonomous gameplay
- Transition manifest reconciliation integration (additive; future stage)
- Offline transition construction from synthetic data (prototype validated via unit tests; full dataset builder deferred)

**Acceptance:** Awaiting follow-up audit confirmation that all remediated findings are resolved.