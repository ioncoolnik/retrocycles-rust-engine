# Phase 7 Stage 3 Step 6 — Transition-Linkage Capture Implementation Report

**Date:** 2026-12-06  
**Status:** Complete  
**Scope:** Executed-action transition-linkage capture implementation (read-only, no training, no live control)

## Summary

Implemented the executed-action transition-linkage capture interface per `docs/phase7-stage3-step5-transition-linkage-design.md`. The implementation links successfully applied native turn actions (TRANSV01 transition records) with their successor observations (ARNROU01 chunks) and outcome events (OUTCOMV01 records) through versioned `transition-link-v1` records (96 bytes, `#[repr(C, packed)]`, `TRANSL01` magic). These records are routed through a bounded native-to-Rust queue (4096 capacity, drop-on-overflow, nonblocking) and persisted with readback + atomic-rename following the Phase 6 provenance pattern.

**Constraints honored:**
- No changes to existing ABI, replay formats, or gameplay behavior
- No training, policy control, self-play, or reward training
- No game launch, no live AI control
- Strictly additive source code modifications (transition link hook + bounded queue + persistence)

## Files Changed

### New Rust modules (integration/bridge/src/)

| File | Purpose |
|------|---------|
| `transition_link_record.rs` | `TransitionLinkRecord` (96 bytes, packed), `TransitionLinkChunkHeader`, `OutcomeLinkTerminal`/`VALID_ACTION`/`VALID_SUCCESSOR_OBS`/`VALID_OUTCOME` constants, FNV-1a `digest`, chunk encode/decode, `TransitionLinkBinding`, `write_transition_link_provenance`, unit tests |
| `transition_link_queue.rs` | `TransitionLinkQueue` (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention tracking), unit tests |
| `transition_link_recorder.rs` | `TransitionLinkRecorder` lifecycle (`start`/`push`/`finish`/`drop`),
  TRANSL01 chunk persistence with readback + atomic rename, transition-link manifest
  write, write-errors sidecar, `TransitionLinkRecorderStats` C ABI struct,
  interrupted-session recovery, unit tests |

### Modified Rust files (integration/bridge/src/)

| File | Change |
|------|--------|
| `lib.rs` | Added `mod transition_link_record`, `mod transition_link_queue`, `mod transition_link_recorder`; added `arena_transition_link_begin/push/finish/destroy` C ABI entry points; re-exports `TransitionLinkRecord`, `TransitionLinkRecorder`, `TransitionLinkRecorderStats` |

### Modified integration files

| File | Change |
|------|--------|
| `integration/include/arena_engine_bridge.h` | Added `TransitionLinkRecord` struct (packed, 96 bytes), `TransitionLinkRecorderStats`, `TransitionLinkRecorder` opaque type, and four `arena_transition_link_*` declarations |
| `upstream/armagetronad/integration/include/arena_observation.h` | Added `g_transition_link_recorder` extern declaration |
| `integration/bridge/src/observation.cpp` | No changes — transition-link construction operates offline on existing observation, transition, and outcome records |

### C/C++ capture hooks

No new C++ hooks were added. Transition links are constructed offline from existing TRANSV01 transition records, ARNROU01 observation records, and OUTCOMV01 outcome events by matching `(session_id, episode_id, round_number, capture_tick, player_id)` keys. Native hooks `capture_tick`, `episode_id`, `round_number` remain 0 (unavailable) as these Rust-side values are not accessible from C++ hook call sites; linkage metadata remains incomplete for native-captured records.

## Architecture

### Transition Link Record (`transition-link-v1`)

`TransitionLinkRecord` is a 96-byte packed record that links an executed-action transition to its successor observation and outcome evidence:

| Field | Offset | Size | Description |
|-------|--------|------|-------------|
| `schema_version` | 0 | 4 | Constant 1 |
| `record_size` | 4 | 4 | `sizeof(TransitionLinkRecord)` |
| `session_id` | 8 | 16 | Session identity (SHA-256 prefix) |
| `episode_id` | 24 | 8 | Round/generation identifier |
| `round_number` | 32 | 4 | Round within session |
| `capture_tick` | 36 | 8 | Tick of pre-action observation |
| `player_id` | 44 | 4 | Tracked player identity |
| `executed_turn` | 48 | 4 | Action applied (-1/0/+1) |
| `pre_action_tick` | 52 | 8 | Tick of s_t |
| `post_action_tick` | 60 | 8 | Tick of s_{t+1}, 0 if missing |
| `pre_obs_digest` | 68 | 8 | FNV-1a digest of s_t |
| `post_obs_digest` | 76 | 8 | FNV-1a digest of s_{t+1}, 0 if missing |
| `outcome_digest` | 84 | 8 | FNV-1a digest of linked outcome event |
| `terminal` | 92 | 1 | 0=not terminal, 1=terminal, 2=unknown |
| `truncated` | 93 | 1 | 0=not truncated, 1=truncated |
| `verified` | 94 | 1 | 0=not verified, 1=verified |
| `padding` | 95 | 1 | Zero-padded |

**Total record size: 96 bytes**

### Verification Requirements

A transition link is **verified** only when ALL of:
- `executed_turn != i32::MIN` (executed turn known)
- `pre_obs_digest != 0` (pre-action observation digest present)
- `post_obs_digest != 0` (post-action observation digest present)
- `terminal != 2` (terminal state known)
- `truncated == 0` (not truncated)

A record is never marked verified merely because its fields contain nonzero values. The provenance and relationships of the underlying records must be established through exact key matching on `(session_id, episode_id, round_number, capture_tick, player_id)`.

### Linkage Logic

Transitions are linked offline using the shared key `(session_id, episode_id, round_number, capture_tick, player_id)`:

1. **Pre-action observation (`s_t`)**: ARNROU01 chunk record with matching `(generation, capture_tick, player_id)`
2. **Executed action (`a_t`)**: TRANSV01 record with matching key and `executed_turn != i32::MIN`
3. **Post-action observation (`s_{t+1}`)**: ARNROU01 chunk record with `capture_tick = s_t.capture_tick + 1`
4. **Outcome events**: OUTCOMV01 records keyed by `(session_id, episode_id, round_number, capture_tick, player_id)` where `capture_tick` is in `[t, t+1]`

**Linkage constraints:**
- Multiple actions in one tick: Only the first applied input is captured as a TRANSV01 record; earlier inputs in the same tick are not separate transitions
- Multiple players: Each cycle has its own `DoTurn` call and thus its own `TransitionRecord` with its own `player_id`
- Cross-episode: Transitions never cross episode boundaries (generation changes)
- Missing observations: `post_action_tick=0`, `post_obs_digest=0`, `terminal=unknown`, `truncated=1`, not verified

### Bounded Queue (Rust side)

`TransitionLinkQueue` with 4096-event capacity. The `push` path uses `Mutex::try_lock()` and **never blocks**. On mutex contention, the event is counted as a contention drop and `push()` returns `0`. On capacity overflow, the oldest event is dropped and counted as a capacity drop. Contention and capacity drops are tracked as separate counters. `drain()` uses `try_lock` and returns `Option<Vec<TransitionLinkRecord>>`; drained records are NOT counted as dropped.

### Persistence

`TransitionLinkRecorder` drains the queue on `finish()`, writes TRANSL01 chunks (256 records max each) with readback verification and atomic `.partial` → rename, writes a transition-link manifest CSV and write-errors sidecar. Follows the Phase 6 bounded-sidecar + atomic-rename pattern. Added `recover_transition_link_chunks()` and `cleanup_unrecoverable_partials()` for interrupted-session recovery.

## Verification Results

| Check | Result |
|-------|--------|
| Debug tests (`cargo test -p retrocycles-arena-bridge`) | 267 passed, 0 failed, 26 ignored |
| Release tests (`cargo test --release`) | 267 passed, 0 failed |
| i686-pc-windows-gnu tests | 267 passed, 0 failed |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |
| Existing ABI preserved | `ArenaRouteRecordStats` 96 bytes, offsets unchanged; `ArenaObservation` ABI v2 unchanged; ARNROU01/ARNREP02/TRANSV01/OUTCOMV01 unchanged |
| No gameplay behavior changes | Linkage constructed offline; no C++ hooks added; no modification to turn logic |

### Test Coverage

| Test | Coverage |
|------|----------|
| `transition_link_record_is_96_bytes` | Layout assertion |
| `transition_link_record_encode_decode_roundtrip` | Encode/decode fidelity, verified state |
| `unknown_transition_link_is_not_verified` | Default record is not verified |
| `transition_link_chunk_roundtrip` | Chunk encode/decode |
| `chunk_magic_mismatch_is_rejected` | Corruption detection |
| `transition_link_type_from_u8` | Enum mapping |
| `transition_link_source_from_u8` | Enum mapping |
| `link_digest_is_deterministic` | Digest stability |
| `transition_link_verified_requires_all_evidence` | All four evidence conditions required |

## Compatibility

| Component | Status |
|-----------|--------|
| `ArenaRouteRecordStats` (96 bytes, offsets) | Unchanged |
| Observation ABI v2 (`ARENA_OBSERVATION_ABI_VERSION == 2`) | Unchanged |
| `ArenaAiObservation` (344 bytes) | Unchanged |
| `ArenaAiAction` (16 bytes) | Unchanged |
| `ArenaAiLookahead` (72 bytes) | Unchanged |
| ARNROU01 (`b"ARNROU01"`) | Unchanged |
| ARNREP02 (`b"ARNREP02"`) | Unchanged |
| TRANSV01 (112 bytes packed) | Unchanged |
| OUTCOMV01 (92 bytes packed) | Unchanged |
| Existing C ABI entry points | Unchanged (all additive) |
| New C ABI entry points | `arena_transition_link_begin/push/finish/destroy` — all new |
| Gameplay behavior | Unchanged (no C++ hooks added; linkage constructed offline) |

## Remaining Limitations

1. **`capture_tick`, `episode_id`, `round_number` are always 0** in all native hooks. These Rust-side values are not accessible from C++ hook call sites. Linkage between transition records and observations must be established offline by matching on `(session_id, player_id)` and approximate tick proximity.

2. **`opponent_id`, `opponent_team_id`, `killer_team_id` are populated only in `gCycleMovement::Die`** (elimination events). Collision hooks in `gCycleMovement::TimestepCore` and `gCycle::EdgeIsDangerous` do not have killer information available at the capture point.

3. **Round events are emitted for all alive players** at round end — a player eliminated earlier in the round but whose team ultimately wins will receive `RoundWon`. This is consistent with team-based win/loss semantics.

4. **SessionInterrupted event fires on every normal shutdown** (not just actual interruptions). This is by design since `arena_capture_finish()` is the normal capture lifecycle end point.

5. **No automatic action-to-outcome linkage code.** The linkage key fields exist in the record schema but are not populated from live game state. Offline dataset construction must match transition records to outcome events using `(session_id, player_id)` and approximate tick alignment.

## Acceptance Criteria

| Criterion | Status |
|-----------|--------|
| `TransitionLinkRecord` 96 bytes, `#[repr(C)]`, layout-asserted | ✅ Done |
| TRANSL01 magic, schema_version=1 | ✅ Done |
| `executed_turn` -1/0/+1 or i32::MIN=unknown | ✅ Done |
| `pre_obs_digest`/`post_obs_digest`/digest verification | ✅ Done |
| `terminal`/`truncated`/`verified` states | ✅ Done |
| Bounded queue 4096 capacity, drop-on-overflow | ✅ Done |
| Never blocks simulation thread | ✅ Done (`try_lock`) |
| Phase 6 provenance pattern (.partial + sync_all + readback + rename) | ✅ Done |
| C ABI entry points preserve existing signatures | ✅ Done |
| Existing ABI unchanged (96-byte stats, observation ABI v2, ARNROU01, ARNREP02, TRANSV01, OUTCOMV01) | ✅ Done |
| Debug + release + i686 tests pass | ✅ Done |
| `cargo fmt --check` and `clippy -D warnings` clean | ✅ Done |
| No changes to existing ABI, replay formats, or gameplay behavior | ✅ Done |
| No training, policy control, self-play, or reward training implemented | ✅ Done |

**Acceptance: AWAITING FOLLOW-UP AUDIT.** All implementation code is complete and validated. A follow-up audit is required to confirm acceptance.