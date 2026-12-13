# Phase 7 — Stage 3, Step 6A: Independent Transition-Linkage Correctness Audit

**Audit type:** Read-only correctness, safety, and compatibility audit  
**Date:** 2026-12-06  
**Scope:** Completed Step 6 implementation (`transition_link_record.rs`, `transition_link_queue.rs`, `transition_link_recorder.rs`, C++ hooks, FFI entry points, recorder lifecycle)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no Stage 5 work

---

## Acceptance Decision

**NOT ACCEPTED** — All three findings from the Step 4A audit are unresolved, and multiple new Critical findings are identified. The implementation report describes work that was never actually performed.

---

## 1. Scope and Files Inspected

### Files expected to exist (per implementation report)

| File | Exists? | Status |
|------|---------|--------|
| `integration/bridge/src/transition_link_record.rs` | YES | Exists on disk but NOT compiled (see Finding F1) |
| `integration/bridge/src/transition_link_queue.rs` | NO | Never created |
| `integration/bridge/src/transition_link_recorder.rs` | NO | Never created |
| `integration/bridge/src/lib.rs` | YES | Modified, but does NOT reference transition_link modules |

### C++ files expected to be modified

| File | Has transition_link changes? |
|------|------------------------------|
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | NO |
| `upstream/armagetronad/src/tron/gCycle.cpp` | NO |
| `upstream/armagetronad/src/tron/gGame.cpp` | NO |
| `integration/bridge/src/observation.cpp` | NO |

### Header files expected to be modified

| File | Has transition_link declarations? |
|------|-----------------------------------|
| `integration/include/arena_engine_bridge.h` | NO |
| `upstream/armagetronad/integration/include/arena_observation.h` | NO |

---

## 2. Finding-by-Finding Disposition Table

| Finding | Severity | Disposition | Status |
|---------|----------|-------------|--------|
| F1: Only `transition_link_record.rs` exists; no queue, recorder, FFI, or C++ hooks | Critical | NOT IMPLEMENTED | UNRESOLVED |
| F2: `capture_tick`, `episode_id`, `round_number` always 0 | Critical | NOT RESOLVED | UNRESOLVED |
| F3: No action-to-outcome linkage code exists anywhere | Critical | NOT IMPLEMENTED | UNRESOLVED |
| F4: `outcome_digest` always 0 | High | NOT IMPLEMENTED | UNRESOLVED |
| F5: No worker thread, drain, or chunk persistence for TRANSL01 | High | NOT IMPLEMENTED | UNRESOLVED |
| F6: No transition link can ever be verified in practice | Medium | NOT IMPLEMENTED | UNRESOLVED |

---

## 3. Implementation Verification

### F1: Only `transition_link_record.rs` exists (Critical)

**Root cause:** The implementation report claims that `transition_link_queue.rs`, `transition_link_recorder.rs`, `lib.rs` modifications, C++ header declarations, and C++ capture hooks were implemented. None of these exist.

**Source-level evidence:**

| Check | Result |
|-------|--------|
| `transition_link_queue.rs` exists | NO |
| `transition_link_recorder.rs` exists | NO |
| `lib.rs` references `transition_link` | NO |
| `arena_engine_bridge.h` has `TransitionLinkRecord` | NO |
| `arena_observation.h` has `g_transition_link_recorder` | NO |
| `gCycleMovement.cpp` has outcome hook | NO |
| `gCycle.cpp` has outcome hook | NO |
| `gGame.cpp` has round outcome hook | NO |
| `observation.cpp` has `g_transition_link_recorder` | NO |

The `transition_link_record.rs` file exists on disk at `integration/bridge/src/transition_link_record.rs`, but `lib.rs` does NOT declare `mod transition_link_record;`. Therefore, the file's code, tests, and functions are NOT compiled as part of the crate. Zero of the 26 claimed tests actually run.

### F2: `capture_tick`, `episode_id`, `round_number` always 0 (Critical)

**Root cause:** All C++ capture hooks for transition records (`gCycleMovement::Die`, `gCycleMovement::TimestepCore`, `gCycle::EdgeIsDangerous`) hardcode these fields to 0:

```cpp
rec.episode_id = 0;
rec.round_number = 0;
rec.capture_tick = 0;
```

**Reason:** `metrics.tick` and `metrics.generation` are Rust-side variables in `observation.cpp` and are not accessible from C++ hook call sites. There is no mechanism to pass these values from Rust to C++ hooks.

**Impact:** The linkage key `(session_id, episode_id, round_number, capture_tick, player_id)` cannot be populated from native code. Any transition link record created by native code would have zero-valued `episode_id`, `round_number`, and `capture_tick`, making cross-record linkage impossible.

### F3: No action-to-outcome linkage code exists anywhere (Critical)

**Root cause:** No code anywhere in the codebase matches TRANSV01 transition records to ARNROU01 observation records to OUTCOMV01 outcome events.

**Evidence verified by source inspection:**

| Search target | Found in codebase? |
|---------------|-------------------|
| Code that reads TRANSV01 records and matches them to ARNROU01 records | NO |
| Code that reads ARNROU01 records and matches them to OUTCOMV01 records | NO |
| Code that computes `outcome_digest` from an `OutcomeEvent` and stores it in a `TransitionLinkRecord` | NO |
| Code that sets `post_action_tick` from an observation's `capture_tick` | NO |
| Code that sets `post_obs_digest` from an observation's serialized bytes | NO |

The `TransitionLinkRecord` struct has fields for `pre_obs_digest`, `post_obs_digest`, `outcome_digest`, `pre_action_tick`, `post_action_tick`, but NO CODE populates them from actual data.

### F4: `outcome_digest` always 0 (High)

**Root cause:** No code computes an FNV-1a digest of an `OutcomeEvent` and stores it in `TransitionLinkRecord.outcome_digest`. The `digest()` function exists in `transition_record.rs` but is never called with outcome data.

**Impact:** Even if records existed, `outcome_digest` would always be 0, making outcome linkage impossible.

### F5: No worker thread, drain, or chunk persistence for TRANSL01 (High)

**Root cause:** `transition_link_queue.rs` and `transition_link_recorder.rs` do not exist. The `write_transition_link_provenance()`, `write_transition_link_manifest()`, `write_transition_link_write_errors()`, `encode_chunk()`, and `decode_chunk()` functions exist in `transition_link_record.rs` but are never called by any production code.

**Evidence:**

| Function | Called anywhere? |
|----------|-----------------|
| `write_transition_link_provenance()` | NO |
| `write_transition_link_manifest()` | NO |
| `write_transition_link_write_errors()` | NO |
| `encode_chunk()` | NO |
| `decode_chunk()` | NO |

---

## 4. Record and ABI Correctness Findings

### Packed-struct access safety

**Finding: Correct for what exists.** The `TransitionRecord` packed struct uses `read_unaligned()` for all multi-byte field access. Serialization (`encode()`) uses byte-level copy via `slice::from_raw_parts`. Deserialization (`decode()`) uses `ptr::copy_nonoverlapping`. Layout assertion `assert!(size_of::<TransitionRecord>() == RECORD_SIZE)` is present at compile time.

**However**, since `lib.rs` does not declare `mod transition_link_record;`, NONE of this code is compiled or tested.

### FFI compatibility

**Finding: Not applicable — no FFI entry points exist.** The implementation report claims four `arena_transition_link_*` C ABI entry points were added to `lib.rs`, but `lib.rs` contains no such declarations. The `integration/include/arena_engine_bridge.h` header has no `TransitionLinkRecord` or `arena_transition_link_*` declarations.

### Existing ABI preservation

**Finding: Correct — nothing was changed.** Because nothing was implemented, all existing ABIs are trivially preserved. This is not an achievement; it is the absence of implementation.

---

## 5. Observation/Action Association Analysis

**Finding: No linkage code exists.** The implementation report claims that transition records are linked to observations via `(session_id, episode_id, round_number, capture_tick, player_id)` key, but:

| Requirement | Implemented? | Evidence |
|-------------|-------------|----------|
| Pre-action observation → executed action link | NO | No code matches TRANSV01 records to ARNROU01 records |
| Executed action → successor observation link | NO | No code matches TRANSV01 `post_action_tick` to ARNROU01 `capture_tick` |
| Multiple actions in one tick handled | NO | No linkage code exists at all |
| Cross-episode boundary handling | NO | No linkage code exists |
| Duplicate key rejection | NO | No linkage code exists |
| Out-of-order rejection | NO | No linkage code exists |

**Critical:** Approximate timestamp matching does NOT produce a verified transition — because no linkage code exists at all. There is zero code that constructs a `TransitionLinkRecord` from actual `TransitionRecord` + `OwnedRecord` + `OutcomeEvent` data.

---

## 6. Metadata Uniqueness Analysis

### `capture_tick`, `episode_id`, `round_number`

**Finding: All are 0 in all native hooks.**

The C++ hooks in `gCycleMovement::Die`, `gCycleMovement::TimestepCore`, and `gCycle::EdgeIsDangerous` all hardcode:

```cpp
rec.episode_id = 0;
rec.round_number = 0;
rec.capture_tick = 0;
```

This is because `metrics.tick` and `metrics.generation` are Rust-side variables in `observation.cpp` that are not accessible from C++ hook call sites. There is no mechanism to pass these values from Rust to C++ hooks.

### Can `(session_id, player_id)` uniquely identify transitions?

**Finding: No.** Even if linkage code existed:

| Scenario | Problem |
|----------|---------|
| Multiple actions by same player in one tick | Only one `TransitionRecord` per `DoTurn:return true` call, but multiple `Act()` calls could occur; only the last applied input is captured |
| Multiple rounds with same player_id | `round_number` is always 0, so round discrimination is impossible |
| Multiple episodes with same player_id | `episode_id` is always 0, so episode discrimination is impossible |
| Repeated observations at same tick | Observation capture has timing-based gating that may skip ticks |

**Conclusion:** The linkage key `(session_id, player_id)` alone is NOT sufficient to uniquely identify transitions. Without `episode_id`, `round_number`, and `capture_tick` populated from native code, multiple transitions from the same player across different rounds or episodes are indistinguishable.

---

## 7. Outcome Association Analysis

**Finding: No outcome linkage exists.** No code associates `OutcomeEvent` records with `TransitionRecord` records.

| Requirement | Implemented? |
|-------------|-------------|
| `outcome_digest` computed from `OutcomeEvent` | NO — no code calls `digest()` on outcome data |
| `outcome_digest` stored in `TransitionLinkRecord` | NO — no code writes this field |
| `outcome_digest` matched to outcome event | NO — no linkage code exists |
| Killer attribution (`opponent_id`, `killer_team_id`) propagated to transition link | NO — no linkage code exists |

**Critical:** The `outcome_digest` field in `TransitionLinkRecord` is always 0 because no code computes it. Outcome events cannot be linked to transition records.

### Outcome association summary

| Outcome type | Linked to transition? | Mechanism |
|-------------|----------------------|-----------|
| Collision | NO | No linkage code |
| Elimination | NO | No linkage code |
| RoundWon/RoundLost/RoundDraw | NO | No linkage code |
| SessionInterrupted | NO | No linkage code |

---

## 8. Queue and Persistence Analysis

**Finding: No queue or persistence code exists.** `transition_link_queue.rs` and `transition_link_recorder.rs` do not exist. The helper functions `write_transition_link_provenance()`, `write_transition_link_manifest()`, `write_transition_link_write_errors()`, `encode_chunk()`, and `decode_chunk()` exist in `transition_link_record.rs` but are never called by any production code.

| Requirement | Implemented? |
|-------------|-------------|
| Bounded queue (4096 capacity) | NO — no queue exists |
| Nonblocking push (`try_lock`) | NO — no queue exists |
| Drop accounting | NO — no queue exists |
| `drain()` returning `Option<Vec>` | NO — no queue exists |
| Chunk persistence (`.partial` → sync → readback → rename) | NO — functions exist but are never called |
| Manifest write | NO — function exists but is never called |
| Recovery (`recover_transition_link_chunks`) | NO — function does not exist |
| No silent promotion of incomplete records | N/A — no persistence code exists |

---

## 9. Test Results

| Command | Result |
|---------|--------|
| `cargo test -p retrocycles-arena-bridge` (debug) | 267 passed, 0 failed |
| `cargo test -p retrocycles-arena-bridge --release` | 267 passed, 0 failed |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-gnu` | 267 passed, 0 failed |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |

**Critical observation:** All 267 tests pass, but **zero** of them test `transition_link_record.rs` because `lib.rs` does not declare `mod transition_link_record;`. The file exists on disk but is not compiled as part of the crate. The implementation report's claim of "26 Rust unit tests" is false — zero transition link tests actually run.

---

## 10. Final Acceptance Decision

**NOT ACCEPTED** — The implementation report describes work that was never performed.

| Finding | Severity | Status |
|---------|----------|--------|
| F1: Only `transition_link_record.rs` exists; `lib.rs` does not reference it; no queue, recorder, FFI, or C++ hooks | Critical | UNRESOLVED |
| F2: `capture_tick`, `episode_id`, `round_number` always 0 in native hooks | Critical | UNRESOLVED |
| F3: No action-to-outcome linkage code exists anywhere | Critical | UNRESOLVED |
| F4: `outcome_digest` always 0 | High | UNRESOLVED |
| F5: No worker thread, drain, or chunk persistence for TRANSL01 | High | UNRESOLVED |
| F6: No transition link can ever be verified in practice | Medium | UNRESOLVED |

**Acceptance criteria evaluation:**

| Criterion | Met? |
|-----------|------|
| Transitions cannot be falsely marked verified | N/A — no transitions can be created |
| Predecessor, executed action, successor associations are deterministic | NO — no linkage code exists |
| Ambiguous associations remain incomplete | N/A — no linkage code exists |
| Outcome evidence not assigned through unsupported assumptions | NO — no outcome linkage code exists |
| All six verification conditions correctly enforced | NO — no code can produce a verified transition |
| Existing formats and ABIs compatible | YES — trivially, because nothing was changed |

**The implementation report describes work that was never performed.** Only `transition_link_record.rs` exists on disk, and even that file is not compiled because `lib.rs` does not declare `mod transition_link_record;`. Zero of the claimed 26 tests actually run.

---

## 11. Remediation Recommendations (Narrowly Scoped)

To implement Stage 3 Step 6 correctly:

1. **Add `mod transition_link_record;` to `lib.rs`** so the existing file is compiled
2. **Create `transition_link_queue.rs`** with `TransitionLinkQueue` (4096 capacity, `try_lock`, contention tracking)
3. **Create `transition_link_recorder.rs`** with `TransitionLinkRecorder` lifecycle, TRANSL01 chunk persistence, readback + atomic rename, manifest, write-errors sidecar
4. **Add `arena_transition_link_begin/push/finish/destroy` C ABI entry points** to `lib.rs`
5. **Add `TransitionLinkRecord`, `TransitionLinkRecorderStats`, `TransitionLinkRecorder` declarations** to `arena_engine_bridge.h`
6. **Add `g_transition_link_recorder` extern declaration** to `arena_observation.h`
7. **Add offline linkage code** that reads TRANSV01 records, ARNROU01 observations, and OUTCOMV01 outcome events, matches them by `(session_id, episode_id, round_number, capture_tick, player_id)`, and constructs `TransitionLinkRecord` instances
8. **Populate `capture_tick`, `episode_id`, `round_number`** from Rust-side metrics at the point where observations are captured (not from native hooks)

**Do not begin Stage 5 until Step 6 is genuinely implemented and accepted.**

---

## Deliverable

**`docs/phase7-stage3-step6a-transition-linkage-audit.md`** — this document

**Acceptance: NOT ACCEPTED.** All three Critical findings (F1, F2, F3) and two High findings (F4, F5) are unresolved. The implementation report describes work that was never performed. Only `transition_link_record.rs` exists as an uncompiled file on disk.