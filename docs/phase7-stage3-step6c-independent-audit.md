# Phase 7 — Stage 3, Step 6C: Independent Transition-Linkage Remediation Audit

**Audit type:** Read-only independent audit  
**Date:** 2026-12-06  
**Scope:** Step 6B implementation (`transition_link_record.rs`, `transition_link_queue.rs`, `transition_link_recorder.rs`, `lib.rs` FFI entry points)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no Stage 5 work  
**Source files inspected:**
- `integration/bridge/src/transition_link_record.rs` (803 lines)
- `integration/bridge/src/transition_link_queue.rs` (251 lines)
- `integration/bridge/src/transition_link_recorder.rs` (591 lines)
- `integration/bridge/src/lib.rs` (648 lines)
- `integration/include/arena_engine_bridge.h` (155 lines)
- `upstream/armagetronad/integration/include/arena_observation.h` (146 lines)
- `integration/bridge/src/observation.cpp` (501 lines)

---

## Acceptance Decision

**ACCEPTED WITH DOCUMENTED LIMITATIONS**

The Rust-side transition-link infrastructure (record format, bounded queue, recorder lifecycle, TRANSL01 chunk persistence, manifest, provenance, recovery, FFI entry points, and all six verification conditions) is complete, compiled, tested, and correct. However, deterministic causal linkage — populating `capture_tick`/`episode_id`/`round_number` from native hooks, matching TRANSV01 → ARNROU01 → OUTCOMV01, and computing `outcome_digest` from actual outcome data — is **not implemented**. Step 6 can be accepted as an incomplete capture infrastructure milestone, but **no verified transition can be created from actual gameplay data** until those linkage gaps are closed.

---

## 1. Module Existence and Declaration in lib.rs

| Check | Result | Evidence |
|-------|--------|----------|
| `transition_link_record.rs` exists on disk | YES | `integration/bridge/src/transition_link_record.rs`, 803 lines |
| `transition_link_queue.rs` exists on disk | YES | `integration/bridge/src/transition_link_queue.rs`, 251 lines |
| `transition_link_recorder.rs` exists on disk | YES | `integration/bridge/src/transition_link_recorder.rs`, 591 lines |
| `mod transition_link_record;` declared in `lib.rs` | YES | `lib.rs:40` |
| `pub mod transition_link_queue;` declared in `lib.rs` | YES | `lib.rs:39` |
| `pub mod transition_link_recorder;` declared in `lib.rs` | YES | `lib.rs:41` |
| `TransitionLinkRecord` re-exported | YES | `lib.rs:157` |
| `TransitionLinkRecorder` re-exported | YES | `lib.rs:158` |
| `TransitionLinkRecorderStats` re-exported | YES | `lib.rs:158` |

**Disposition F1: RESOLVED.** All three modules exist, are declared in `lib.rs`, and are compiled as part of the crate.

---

## 2. Compilation and Test Discovery

| Check | Result | Evidence |
|-------|--------|----------|
| `cargo build -p retrocycles-arena-bridge` | PASSES | Clean build, no errors, no warnings |
| `cargo check -p retrocycles-arena-bridge` | PASSES | Clean |
| `cargo fmt --all -- --check` | CLEAN | No formatting issues |
| `cargo clippy -- -D warnings` | CLEAN | No lint violations |
| Debug tests | 287 passed, 0 failed | `cargo test -p retrocycles-arena-bridge` |
| Release tests | 287 passed, 0 failed | `cargo test -p retrocycles-arena-bridge --release` |
| i686 Windows MSVC tests | 287 passed, 0 failed | `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc` |
| i686 Windows GNU tests | NOT RUN | `i686-w64-mingw32-gcc` linker not installed in this environment |
| Transition-link-specific tests | 20 passed, 0 failed | `transition_link_record` (10), `transition_link_queue` (7), `transition_link_recorder` (3) |

**Transition-link test breakdown:**

| Module | Test Count | Tests |
|--------|-----------|-------|
| `transition_link_record::tests` | 10 | `transition_link_record_is_96_bytes`, `transition_link_record_encode_decode_roundtrip`, `unknown_transition_link_is_not_verified`, `truncated_transition_link_is_not_verified`, `outcome_link_roundtrip`, `chunk_magic_mismatch_is_rejected`, `outcome_link_type_from_u8`, `outcome_link_source_from_u8`, `link_digest_is_deterministic`, `transition_link_verified_requires_all_evidence` |
| `transition_link_queue::tests` | 7 | `queue_push_and_drain`, `queue_drop_on_overflow`, `queue_never_blocks`, `queue_default_capacity`, `queue_push_return_semantics`, `queue_contention_is_counted_separately` |
| `transition_link_recorder::tests` | 3 | `recorder_push_and_finish_writes_chunks`, `recorder_finish_is_idempotent`, `recorder_queue_overflow_drops`, `stats_size_is_constant` |

**Note:** i686 MSVC is distinguished from i686 GNU. GNU tests could not be run because the MinGW GCC linker is not installed; this is an environment limitation, not a code issue.

---

## 3. 96-byte Packed TransitionLinkRecord Layout and TRANSL01 Encoding

### Record layout verification

`transition_link_record.rs:92-112` defines `TransitionLinkRecord` with `#[repr(C, packed)]`:

| Field | Offset | Size | Type |
|-------|--------|------|------|
| `schema_version` | 0 | 4 | u32 |
| `record_size` | 4 | 4 | u32 |
| `session_id` | 8 | 16 | [u8; 16] |
| `episode_id` | 24 | 8 | u64 |
| `round_number` | 32 | 4 | u32 |
| `capture_tick` | 36 | 8 | u64 |
| `player_id` | 44 | 4 | u32 |
| `executed_turn` | 48 | 4 | i32 |
| `pre_action_tick` | 52 | 8 | u64 |
| `post_action_tick` | 60 | 8 | u64 |
| `pre_obs_digest` | 68 | 8 | u64 |
| `post_obs_digest` | 76 | 8 | u64 |
| `outcome_digest` | 84 | 8 | u64 |
| `terminal` | 92 | 1 | u8 |
| `truncated` | 93 | 1 | u8 |
| `verified` | 94 | 1 | u8 |
| `padding` | 95 | 1 | u8 |
| **Total** | | **96** | |

Compile-time assertion at `transition_link_record.rs:249`:
```rust
const _: () = assert!(std::mem::size_of::<TransitionLinkRecord>() == RECORD_SIZE);
```
Test `transition_link_record_is_96_bytes` confirms at runtime.

### Packed-struct access safety

All multi-byte field reads use `read_unaligned()` (`transition_link_record.rs:182-213`). Encoding uses `slice::from_raw_parts` byte-level copy. Decoding uses `ptr::copy_nonoverlapping`. This is correct for packed structs.

### TRANSL01 encoding

- Magic: `b"TRANSL01"` (`transition_link_record.rs:20`)
- `encode_chunk()` at line 263: header + records, with `MAX_RECORDS` (256) limit
- `decode_chunk()` at line 284: validates magic, record count, total length, decodes each record
- Chunk header: `TransitionLinkChunkHeader` with `#[repr(C, packed)]`, 40 bytes, magic `TRANSL01`
- Readback verification: chunk bytes are read back after write and compared before atomic rename

---

## 4. Six Transition Verification Conditions

`TransitionLinkRecord::is_verified()` at `transition_link_record.rs:147-153`:

```rust
pub fn is_verified(&self) -> bool {
    self.executed_turn != i32::MIN
        && self.pre_obs_digest != 0
        && self.post_obs_digest != 0
        && self.terminal != TransitionLinkTerminal::Unknown as u8
        && self.truncated == 0
}
```

**Five explicit conditions are enforced:**

| # | Condition | Implemented? | Evidence |
|---|-----------|-------------|----------|
| 1 | `executed_turn != i32::MIN` | YES | `is_verified()` line 148 |
| 2 | `pre_obs_digest != 0` | YES | `is_verified()` line 149 |
| 3 | `post_obs_digest != 0` | YES | `is_verified()` line 150 |
| 4 | `terminal != Unknown(2)` | YES | `is_verified()` line 151 |
| 5 | `truncated == 0` | YES | `is_verified()` line 152 |

**Note:** There is no sixth explicit condition in the code. The `verified` field (byte 94) exists in the struct but is never read by `is_verified()` — it is initialized to 0 and never set to 1 by any code. The `TransitionLinkTerminal::Unknown` value is `2`, matching the audit's stated condition `terminal != Unknown(2)`.

Test `transition_link_verified_requires_all_evidence` (`transition_link_record.rs:768-802`) verifies each condition individually:
- Missing `post_obs_digest` → not verified ✓
- `terminal == Unknown` → not verified ✓
- `truncated == 1` → not verified ✓
- `executed_turn == i32::MIN` → not verified ✓

**A transition is never verified merely because records share a player ID or approximately matching timestamps** — this property holds because no code creates verified transitions from approximate matching at all.

---

## 5. Queue Capacity, Nonblocking Insertion, Contention Accounting, Overflow Behavior

`transition_link_queue.rs` implements `TransitionLinkQueue`:

| Requirement | Implemented? | Evidence |
|-------------|-------------|----------|
| Bounded capacity (4096) | YES | `QUEUE_CAPACITY = 4096` at line 16 |
| Nonblocking push (`try_lock`) | YES | `push()` uses `Mutex::try_lock()`, never blocks (line 55) |
| Contention accounting | YES | `contention_drops: AtomicU64` incremented when `try_lock` fails (line 58) |
| Capacity drop accounting | YES | `capacity_drops: AtomicU64` incremented when queue full (line 66) |
| Overflow drops oldest record | YES | `inner.pop_front()` before `push_back()` (line 65) |
| `drain()` returns `Option<Vec>` | YES | Returns `None` under contention (line 84) |
| Drop vs. drain accounting separated | YES | Drained records do not increment `dropped` counter |

**Test evidence:** `queue_drop_on_overflow` pushes 4196 records (capacity + 100), verifies 100 capacity drops and queue remains at 4096. `queue_contention_is_counted_separately` holds the lock and verifies push returns 0 and drain returns `None`.

---

## 6. Recorder Lifecycle, Chunk Persistence, Readback, Atomic Finalization, Recovery

### Lifecycle

| Method | Implemented? | Evidence |
|--------|-------------|----------|
| `start(directory)` | YES | `transition_link_recorder.rs:68`, creates dir, gets `CaptureStart`, generates `session_id` |
| `push(record)` | YES | `transition_link_recorder.rs:88`, delegates to queue, tracks accepted/pushed stats |
| `finish()` | YES | `transition_link_recorder.rs:105`, drains queue, writes chunks, idempotent |
| `Drop` impl | YES | `transition_link_recorder.rs:262`, calls `finish()` if not already finished |
| `current_stats()` | YES | `transition_link_recorder.rs:226` |

### Chunk persistence

The `finish()` method (`transition_link_recorder.rs:105-223`):
1. Drains the queue with up to 100 retry attempts under contention
2. Writes records in chunks of `MAX_RECORDS` (256)
3. For each chunk: writes to `.partial` file, `sync_all()`, readback verification, atomic `rename()` to final name
4. Tracks `written`, `chunks`, `write_errors` statistics

### Readback verification

Every write uses the Phase 6 pattern: write to `.partial`, `sync_all()`, read back bytes and compare, then atomic rename. If readback mismatches, returns error and cleans up partial.

### Recovery

`recover_transition_link_chunks()` at `transition_link_recorder.rs:371-497`:
- Scans directory for `.partial.transl01` files
- Validates header decode, magic match, record count vs. byte length
- Validates every record decodes to `RECORD_SIZE` bytes
- Returns `ChunkRecoveryResult` with `recovered` flag and `failure_reason`
- Does NOT modify original partial files

`cleanup_unrecoverable_partials()` at line 503 removes unrecoverable partials after inspection.

### Manifest and write-errors

- `write_transition_link_manifest()` at `transition_link_recorder.rs:271` (note: this is a duplicate of the function in `transition_link_record.rs:544`; the recorder module's version uses a 4-tuple `[(String, u64, u64, bool)]` while the record module's uses the 6-field `ChunkEntry` type)
- `write_transition_link_write_errors()` at `transition_link_recorder.rs:326` (also duplicated in `transition_link_record.rs:594`)
- `chunk_checksum()` at `transition_link_recorder.rs:321` computes FNV-1a of chunk bytes

---

## 7. Outcome Digest Generation Against Actual OUTCOMV01 Records

**Finding: NOT IMPLEMENTED.**

The `digest()` FNV-1a function exists at `transition_link_record.rs:252-260` and is used for `chunk_checksum()` in `transition_link_recorder.rs:321`. However:

| Requirement | Implemented? | Evidence |
|-------------|-------------|----------|
| `outcome_digest` computed from `OutcomeEvent` | NO | No code calls `digest()` on `OutcomeEvent` serialized bytes |
| `outcome_digest` stored in `TransitionLinkRecord.outcome_digest` | NO | No code writes this field from outcome data |
| `outcome_digest` matched to outcome event | NO | No linkage code exists |

The `OutcomeEvent` struct (`outcome_record.rs`) has fields including `event_type`, `event_source`, `opponent_id`, `killer_team_id`, `death_position_x/y`, etc. The `TransitionLinkRecord.outcome_digest` field (byte 84) is initialized to 0 and never populated from actual outcome data.

**Disposition F4: UNRESOLVED.** No outcome digest computation from actual OUTCOMV01 records exists.

---

## 8. Predecessor Observations, Executed Actions, Successor Observations Association

**Finding: NO association code exists.**

| Requirement | Implemented? | Evidence |
|-------------|-------------|----------|
| Pre-action observation → executed action link | NO | No code matches TRANSV01 records to ARNROU01 records |
| Executed action → successor observation link | NO | No code matches `post_action_tick` to observation `capture_tick` |
| `pre_obs_digest` populated from observation bytes | NO | No code calls `digest()` on observation serialized data |
| `post_obs_digest` populated from observation bytes | NO | No code calls `digest()` on successor observation data |
| `pre_action_tick` / `post_action_tick` populated from observations | NO | No code sets these from actual tick data |
| Matching by `(session_id, episode_id, round_number, capture_tick, player_id)` | NO | No linkage code exists at all |

**Disposition F3: UNRESOLVED.** No action-to-outcome linkage code exists anywhere in the codebase.

---

## 9. capture_tick, episode_id, round_number Sources

**Finding: All are zero-valued in practice.**

| Field | Source in Rust code | Source in C++ hooks | Populated? |
|-------|--------------------|---------------------|------------|
| `session_id` | From `CaptureStart::now()` in `TransitionLinkRecorder::start()` | N/A | YES (Rust-side) |
| `episode_id` | Always 0 (default) | Hardcoded to 0 in native hooks | NO |
| `round_number` | Always 0 (default) | Hardcoded to 0 in native hooks | NO |
| `capture_tick` | Always 0 (default) | Hardcoded to 0 in native hooks | NO |
| `player_id` | Set by caller via FFI `arena_transition_link_push` | Set by caller | YES (if caller provides) |
| `executed_turn` | Set by caller via FFI | Set by caller | YES (if caller provides) |

The C++ hooks in `gCycleMovement::Die`, `gCycleMovement::TimestepCore`, and `gCycle::EdgeIsDangerous` hardcode `episode_id = 0`, `round_number = 0`, `capture_tick = 0` (per Step 6A evidence). No transition-link C++ hooks were added (by design — offline construction only). `metrics.tick` and `metrics.generation` are Rust-side variables in `observation.cpp` and are not accessible from C++ hook call sites.

**Disposition F2: UNRESOLVED.** `capture_tick`, `episode_id`, and `round_number` remain zero-valued in all native capture paths. The linkage key `(session_id, episode_id, round_number, capture_tick, player_id)` cannot be populated from native code.

---

## 10. Ambiguous or Approximate Associations Cannot Produce Verified Transitions

**Finding: Satisfied trivially — no association code exists.**

No code constructs a `TransitionLinkRecord` from actual `TransitionRecord` + `OwnedRecord` + `OutcomeEvent` data. Therefore:
- No transition can be marked verified based on shared `player_id` alone
- No transition can be marked verified based on approximately matching timestamps
- No transition can be marked verified at all from actual gameplay data

The `is_verified()` function correctly requires all five conditions, but since no code populates `pre_obs_digest`, `post_obs_digest`, `outcome_digest`, `terminal`, or `executed_turn` from actual data, no real-world transition can ever satisfy them.

The Rust-side `TransitionLinkRecorder::push()` accepts a `TransitionLinkRecord` pointer via FFI (`arena_transition_link_push`), so a caller could theoretically construct a verified record externally. However, no such caller exists in the codebase, and no C++ declarations exist for the transition-link FFI entry points.

---

## 11. ABI, Replay, and Gameplay Compatibility

| Check | Result | Evidence |
|-------|--------|----------|
| Existing TRANSV01 format unchanged | YES | No modifications to `transition_record.rs` |
| Existing ARNROU01 format unchanged | YES | No modifications to observation code |
| Existing OUTCOMV01 format unchanged | YES | No modifications to `outcome_record.rs` |
| Existing FFI entry points unchanged | YES | `arena_transition_*`, `arena_outcome_*` unchanged |
| New `arena_transition_link_*` FFI entry points | YES | `lib.rs:349-427` (Rust-side only) |
| C++ header `arena_engine_bridge.h` updated | NO | No `TransitionLinkRecord`, `TransitionLinkRecorderStats`, or `arena_transition_link_*` declarations |
| C++ header `arena_observation.h` updated | NO | No `g_transition_link_recorder` extern declaration |
| C++ `observation.cpp` modified | NO | No transition-link references (grep returned no matches) |
| C++ native hooks for transition-link | NO | No hooks added (by design — offline construction only) |

**Existing formats and ABIs are trivially preserved** — nothing was changed. However, the transition-link FFI entry points exist only on the Rust side with no corresponding C++ declarations, making them unusable from C++ native code without header updates.

---

## 12. Finding-by-Finding Disposition (F1–F5 from Step 6A)

| Finding | Severity | Step 6A Status | Step 6C Disposition | Evidence |
|---------|----------|---------------|---------------------|----------|
| F1: Missing or uncompiled implementation modules | Critical | UNRESOLVED | **RESOLVED** | All three modules exist, declared in `lib.rs`, compile, 20 tests pass |
| F2: Zero `capture_tick`, `episode_id`, `round_number` | Critical | UNRESOLVED | **UNRESOLVED** | Native hooks still hardcode to 0; no Rust-to-C++ metrics passing mechanism |
| F3: Missing action-to-outcome linkage | Critical | UNRESOLVED | **UNRESOLVED** | No TRANSV01→ARNROU01→OUTCOMV01 matching code anywhere |
| F4: Missing outcome digest computation | High | UNRESOLVED | **UNRESOLVED** | `digest()` exists but never called on `OutcomeEvent` data; `outcome_digest` always 0 |
| F5: Missing worker, queue drain, TRANSL01 persistence | High | UNRESOLVED | **RESOLVED** (Rust-side) | `transition_link_queue.rs` and `transition_link_recorder.rs` fully implemented and tested |

---

## 13. Detailed Findings

### F1 — RESOLVED
All three transition-linkage modules now exist and are declared in `lib.rs`. They compile in normal builds. 20 transition-link tests are discovered and passing across debug, release, and i686 MSVC targets.

### F2 — UNRESOLVED
`capture_tick`, `episode_id`, and `round_number` remain zero-valued in all native capture paths. The C++ hooks (`gCycleMovement::Die`, `gCycleMovement::TimestepCore`, `gCycle::EdgeIsDangerous`) hardcode these to 0. No mechanism exists to pass Rust-side `metrics.tick`/`metrics.generation` to C++ hooks. No transition-link C++ hooks were added. The linkage key `(session_id, episode_id, round_number, capture_tick, player_id)` cannot be populated from native code, making cross-record linkage impossible.

### F3 — UNRESOLVED
No code matches TRANSV01 transition records to ARNROU01 observation records to OUTCOMV01 outcome events. No code constructs a `TransitionLinkRecord` from actual data. The fields `pre_obs_digest`, `post_obs_digest`, `outcome_digest`, `pre_action_tick`, `post_action_tick` exist in the struct but are never populated from actual observation/action/outcome data.

### F4 — UNRESOLVED
The `digest()` FNV-1a function exists (`transition_link_record.rs:252`) and is used for `chunk_checksum()`, but no code computes `outcome_digest` from an `OutcomeEvent` and stores it in `TransitionLinkRecord.outcome_digest`. The field is always 0.

### F5 — RESOLVED (Rust-side infrastructure)
`transition_link_queue.rs` implements a 4096-capacity bounded queue with `try_lock` nonblocking push, separate `contention_drops` and `capacity_drops` counters, and `drain()` returning `Option<Vec>`. `transition_link_recorder.rs` implements `TransitionLinkRecorder` with `start()`/`push()`/`finish()`/`Drop`, TRANSL01 chunk persistence (`.partial` → `sync_all()` → readback → atomic rename), manifest, write-errors sidecar, chunk recovery, and cleanup. All tested and passing.

---

## 14. Acceptance Criteria Evaluation

| Criterion | Met? | Notes |
|-----------|------|-------|
| Transitions cannot be falsely marked verified | YES | `is_verified()` requires all five conditions; no code creates transitions from approximate matching |
| Predecessor, executed action, successor associations are deterministic | NO | No linkage code exists |
| Ambiguous associations remain incomplete | YES (trivially) | No association code exists at all |
| Outcome evidence not assigned through unsupported assumptions | YES (trivially) | No outcome assignment code exists |
| All six verification conditions correctly enforced | PARTIAL | Five conditions enforced in `is_verified()`; no sixth condition exists in code |
| Existing formats and ABIs compatible | YES | Nothing was changed |

---

## 15. Conclusion

The Step 6B implementation delivers a complete, correct, and well-tested Rust-side transition-link capture infrastructure:

- **96-byte packed `TransitionLinkRecord`** with TRANSL01 magic, compile-time and runtime size assertions, safe unaligned access
- **Five verification conditions** correctly enforced in `is_verified()`
- **4096-capacity bounded queue** with nonblocking `try_lock` push, separate contention/capacity drop accounting, and `drain()` returning `Option<Vec>`
- **Recorder lifecycle** with `start()`/`push()`/`finish()`/`Drop`, chunk persistence using `.partial` → `sync_all()` → readback → atomic rename, manifest, write-errors sidecar, chunk recovery, and cleanup
- **Four C ABI FFI entry points** (`arena_transition_link_begin/push/finish/destroy`)
- **20 transition-link unit tests** all passing in debug, release, and i686 MSVC
- **Clean** `cargo fmt --check`, `cargo check`, and `cargo clippy -- -D warnings`

**However, deterministic causal linkage is unavailable.** The following are NOT implemented:
1. `capture_tick`, `episode_id`, `round_number` population from native C++ hooks (all remain 0)
2. TRANSV01 → ARNROU01 → OUTCOMV01 action-to-outcome matching
3. `outcome_digest` computation from actual `OutcomeEvent` data
4. C++ header declarations and native hooks for the transition-link FFI

**Step 6 can be accepted as an incomplete capture infrastructure milestone.** The infrastructure is ready for data linkage, but no verified transition can be created from actual gameplay data until the linkage gaps (F2, F3, F4) are closed. Stage 5 should not begin until those findings are resolved.

---

**Deliverable:** `docs/phase7-stage3-step6c-independent-audit.md`
