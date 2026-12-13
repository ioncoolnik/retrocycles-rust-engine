# Phase 7 — Stage 3, Step 2A: Executed-Action Capture Implementation Audit

**Audit type:** Read-only correctness, safety, and compatibility audit  
**Date:** 2026-12-06  
**Scope:** Completed Step 2 implementation (transition_record.rs, transition_queue.rs, transition_recorder.rs, C++ hook, source attribution, FFI, recorder lifecycle)  
**Boundaries:** No source code modifications, no fixes, no training/policy control, no Stage 3 Step 3 work

---

## 1. Packed-Struct Field Access — Alignment Safety and UB

### Verified: Safe

`TransitionRecord` is `#[repr(C, packed)]` with all multi-byte fields at potentially unaligned offsets (e.g., `capture_tick: u64` at offset 36, `episode_id: u64` at offset 24, `executed_turn: i32` at offset 52). All field reads go through safe accessor methods using `std::ptr::read_unaligned`:

- `read_u32(offset)` — line 187-193 of `transition_record.rs`
- `read_u64(offset)` — line 196-202
- `read_i32(offset)` — line 205-211
- `read_u8(offset)` — line 214-218

These are used consistently by:
- `is_verified()` (line 225-232)
- `is_truncated()` (line 235-237)
- `executed_turn_opt()` (line 240-243)
- All test assertions (lines 596-617, 644-650, 698-721)

`TransitionChunkHeader` is also `#[repr(C, packed)]` with `read_u32`/`read_u64` accessors (lines 306-322), used by tests and by `transition_recorder.rs` (line 132-133: `r.read_u64(36)`).

### Serialization safety

- `encode()` (line 246-253): Copies the entire struct as raw bytes via `std::slice::from_raw_parts(self as *const TransitionRecord as *const u8, RECORD_SIZE)`. This is a byte-level copy of a packed struct — safe, no field reference created.
- `decode()` (line 256-272): Copies bytes into `Self::default()` via `std::ptr::copy_nonoverlapping`. Also byte-level — safe, no misaligned reference created.

### Layout assertions

- `const _: () = assert!(std::mem::size_of::<TransitionRecord>() == RECORD_SIZE);` (line 276) — compile-time 112-byte check.
- `const _: () = assert!(std::mem::size_of::<TransitionChunkHeader>() == TransitionChunkHeader::CHUNK_HEADER_SIZE);` (line 364-366) — compile-time 40-byte check.
- `TransitionRecorderStats::new()` sets `size: std::mem::size_of::<Self>() as u32` (line 40) and test `stats_size_is_constant` verifies it (transition_recorder.rs line 435-439).

### Finding 1.1 (Verified)
All packed-struct field access uses `read_unaligned`. No undefined behavior from misaligned references. Serialization/de-serialization is byte-level only. Layout assertions are present and compile-time enforced.

**Severity:** None (verified safe)

---

## 2. Source-Context Setup, Use, and Cleanup

### Trace of attribution mechanism

`sg_transition_action_source` is a `static uint8_t` (line 88 of `gCycleMovement.cpp`), initialized to 255 (unknown). Accessors:
- `sg_SetTransitionActionSource(uint8_t)` (line 91-93)
- `sg_GetTransitionActionSource()` (line 96-98)
- `sg_ClearTransitionActionSource()` (line 101-103)

Declared in `arena_observation.h` (lines 122-124).

### Call sites and cleanup

**`uBindPlayer::DoActivate` (`uInput.cpp`, line 774):**
```cpp
if (ePlayer==0)
    ret = GlobalAct(act,x);          // <-- NO source set (GAP 2.1)
else
{
    sg_SetTransitionActionSource(1); // human
    ret = uPlayerPrototype::PlayerConfig(ePlayer-1)->Act(act,x);
    sg_ClearTransitionActionSource();
}
```
- **GAP 2.1:** The `ePlayer==0` branch calls `GlobalAct(act,x)` without setting source. A global action (e.g., a menu toggle that triggers `Act`) would execute with whatever stale source value is in the static variable.

**RLBOT `Activate` (`gCycle.cpp`, line 646):**
```cpp
sg_SetTransitionActionSource(2); // native_bot
if (!owner_->Alive() || !owner_->Vulnerable())
{
    sg_ClearTransitionActionSource();
    return;                        // <-- properly clears on early exit
}
// ... multiple Act() calls ...
sg_ClearTransitionActionSource();   // <-- clears at normal exit
return;
```
- All exit paths within the RLBOT block properly clear the source.

**Regular (non-RLBOT) `Activate` (`gCycle.cpp`, line 688+):**
- Does NOT call `sg_SetTransitionActionSource` at all. The regular chat AI path leaves the source at whatever stale value was left by a previous caller.

**`gCycle::DoTurn` wrapper (`gCycle.cpp`, line 3707):**
- Calls `gCycleMovement::DoTurn(d)` at line 3734 but does not set source. Any direct caller of `gCycle::DoTurn` (bypassing `gCycle::Act`) will see stale attribution.

**`gCycleMovement::DoTurn` hook (line 3574-3604):**
- Reads `sg_transition_action_source` at the point of turn application. If the static was set by a previous cycle's `Act` call and not cleared, the wrong source is attributed.

### Concurrency and multi-player concerns

- `sg_transition_action_source` is a single `static` (global) variable, not thread-local and not per-cycle. Armagetron's game logic is single-threaded, so concurrent access from multiple OS threads is not a concern. However, within a single tick, multiple cycles may have `DoTurn` called in sequence. If cycle A's `Act` sets source=1 (human) and cycle B's `DoTurn` fires before cycle A's source is cleared (e.g., if cycle A's `Act` calls `DoTurn` for cycle B), cycle B would incorrectly inherit cycle A's source.

- **Nested calls:** `gCycle::Act` does not call itself recursively, so no re-entrancy within the same cycle. But `gCycle::DoTurn` calls `DropWall()` which could theoretically trigger further game logic — the design doc notes this is not a concern for the basic design.

### Finding 2.1 (Critical — stale attribution leak)
The `ePlayer==0` branch in `uBindPlayer::DoActivate` (`GlobalAct` path) does not set `sg_SetTransitionActionSource(1)` before calling `Act`. If a global action triggers `Act` → `Turn` → `DoTurn`, the hook reads whatever stale value remains in `sg_transition_action_source`.

### Finding 2.2 (Moderate — unattributed AI path)
The regular (non-RLBOT) `Activate` in `gCycle.cpp` does not set source attribution. Any turns from the standard chat AI bypass the attribution mechanism and read stale state.

### Finding 2.3 (Moderate — direct `gCycle::DoTurn` callers)
`gCycle::DoTurn` calls `gCycleMovement::DoTurn` without setting source. Direct callers bypass attribution entirely.

### Finding 2.4 (Moderate — global static, not per-cycle)
`sg_transition_action_source` is a single static shared across all cycles. Within one tick, if multiple cycles' `DoTurn` fire in sequence and the source is not cleared between them, the wrong source can be attributed to a cycle.

**Severity:** Finding 2.1 is critical; 2.2, 2.3, 2.4 are moderate.

---

## 3. Queue Synchronization — Blocking, Capacity, Overflow, Ordering

### Mutex and blocking

`TransitionQueue` uses `std::sync::Mutex<VecDeque<TransitionRecord>>`. The `push` method (line 39-48):
```rust
let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
```

`Mutex::lock()` CAN block the calling thread if another thread holds the mutex. The claim in the module doc ("never blocks") and the design doc ("No simulation-thread blocking") are not strictly accurate under mutex contention. The Rust-side `drain()` (called during `finish()` on the same or another thread) holds the mutex while draining and collecting into a `Vec`. If `push` is called concurrently from the simulation thread while `drain()` holds the lock, `push` blocks.

### Capacity and overflow accounting

- Capacity: 4096 (constant `QUEUE_CAPACITY`, line 14)
- Overflow behavior: `pop_front()` (drop oldest), increment `capacity_drops` and `dropped` (lines 41-45)
- `pushed` counts every push including dropped ones (line 47)
- `drain()` also increments `dropped` by the number drained (lines 53-55) — this double-counts: records that were already pushed are counted as `pushed`, then again as `dropped` when drained. The `dropped` counter thus represents "records removed from queue" not "records lost to overflow." This is a semantic mismatch with the `capacity_drops` counter which correctly tracks overflow-only drops.

### Ordering

FIFO ordering via `VecDeque::push_back` / `drain(..)`. Tests verify ordering (`queue_push_and_drain`, lines 106-119).

### Shutdown behavior

`drain()` is called in `TransitionRecorder::finish()` (line 115), which removes all records from the queue. Records remaining in the queue at shutdown are persisted as chunks. The `dropped` counter is incremented by the drained count (line 54-55), which inflates the "dropped" statistic for records that were actually persisted.

### Finding 3.1 (Moderate — queue can block)
`Mutex::lock()` in `push()` can block the simulation thread under contention with `drain()`. The "never blocks" claim is not guaranteed.

### Finding 3.2 (Minor — dropped counter semantics)
`drain()` increments `dropped` by the number of records drained, conflating "drained for persistence" with "dropped/lost." This distorts the overflow accounting.

**Severity:** Finding 3.1 moderate; 3.2 minor.

---

## 4. Recorder Lifecycle — Start, Push, Finish, Drop

### Start

`TransitionRecorder::start()` (line 70-83): Creates directory, initializes `CaptureStart::now()`, creates empty queue, sets `finished=false`, `final_stats=None`. No partial files created at start. ✅

### Push

`push()` (line 89-101): Returns -1 if finished, otherwise pushes to queue. Increments `accepted` and `pushed` atomically. Tracks `was_full` before push to count `capacity_drops`. Returns 1 always (the `was_full` check doesn't change the return value — it always returns 1 even if the record caused an overflow drop). **Minor inconsistency:** The doc says returns 0 if dropped due to overflow, but the code always returns 1 on success (the queue internally drops, but `push()` returns 1).

### Finish

`finish()` (line 106-212):
1. Returns cached `final_stats` if already computed (idempotent) ✅
2. Sets `finished = true`
3. Drains queue into `records` vector
4. Increments `dropped` by drained count (see Finding 3.2)
5. Writes records in chunks of MAX_RECORDS (256)
6. For each chunk: write `.partial` → `sync_all()` → readback verify → check final name doesn't exist → `rename()` to final
7. On write error: increments `write_errors`, cleans up `.partial`, continues
8. Computes and caches `final_stats`

### Drop

`Drop` impl (line 250-256): Calls `finish()` if not already finished. ✅

### Partial-file cleanup

On write error, `.partial` is removed (line 183-184). If `finish()` is interrupted between `rename` of one chunk and the next, previously renamed chunks remain as final files, and subsequent chunks may be left as `.partial`. On restart, a new `TransitionRecorder` would create new chunks starting at index 0, potentially conflicting with existing final-named chunks (the `chunk_path.exists()` check returns `AlreadyExists` error).

### Manifest consistency

`write_transition_manifest()` (line 259-306): Follows the same `.partial` → readback → `rename` pattern. Includes provenance binding fields (session_id, sidecar_sha256, rows_sha256, record_count). ✅

### Recovery after interrupted sessions

No recovery logic exists in `transition_recorder.rs`. If a session is interrupted mid-`finish()`, `.partial` files may remain and final-named chunks may exist. A subsequent capture session would start writing chunks from index 0, conflicting with existing final-named chunks. The `recover_verified_chunks` function in `route_recovery.rs` exists for ARNROU01 chunks but is not integrated with TRANSV01 chunks.

### Finding 4.1 (Minor — push return value mismatch)
`push()` documentation says returns 0 on overflow drop, but code always returns 1 on success. The overflow drop happens inside `queue.push()` but the return value is not propagated.

### Finding 4.2 (Moderate — interrupted session recovery)
No recovery path for TRANSV01 chunks after an interrupted `finish()`. Partial files may remain and chunk index conflicts can occur on restart.

### Finding 4.3 (Moderate — drain double-counts dropped)
`drain()` increments `dropped` by the number of records drained, conflating persisted records with lost records.

**Severity:** 4.1 minor; 4.2 moderate; 4.3 moderate.

---

## 5. Only Successful Turns Generate Events

### Verified: Correct

The capture hook is placed exclusively at the `return true` path in `gCycleMovement::DoTurn` (line 3606), after `dirDrive = nextDirDrive` is committed (line 3567). The `return false` path (lines 3608-3626) handles rejected/queued turns via `pendingTurns` and does NOT invoke the hook.

The hook checks `if (g_transition_recorder)` before pushing, so it is a no-op when capture is disabled.

### Finding 5.1 (Verified)
Only successful turn applications (`DoTurn` returning `true`) generate `arena_transition_push` calls. Rejected turns (timing check fails, queued in `pendingTurns`) do not generate events.

**Severity:** None (verified correct)

---

## 6. Unverified Evidence Cannot Be Classified as Verified

### `is_verified()` checks (transition_record.rs, line 225-232):

```rust
self.read_u8(48) != ActionSource::Unknown as u8        // action_source != unknown (255)
&& self.read_i32(52) != i32::MIN                        // executed_turn != unknown
&& self.read_u64(80) != 0                               // pre_obs_digest present
&& self.read_u64(88) != 0                               // post_obs_digest present
&& self.read_u8(100) != TransitionTerminal::Unknown as u8  // terminal != unknown (2)
&& self.read_u8(101) == 0                               // not truncated
```

All six conditions must hold. Tests confirm:
- `unknown_transition_is_not_verified` (line 622): default record fails on action_source and executed_turn
- `truncated_record_is_not_verified` (line 683): truncated=1 fails
- `verified_requires_all_evidence` (line 694): missing post_digest, missing terminal, unknown source all fail

### Hook-created records are never verified as-is

The C++ hook always creates records with:
- `pre_action_tick = 0`, `post_action_tick = 0`
- `pre_obs_digest = 0`, `post_obs_digest = 0`
- `terminal = 2` (unknown)
- `truncated = 1`

These fail every evidence check in `is_verified()`. They require post-processing to fill in observation digests, terminal state, and truncation flag before they can be verified. This is by design per the temporal ordering in the design doc (pre-action observation → executed action → post-action observation → verified outcomes).

### Finding 6.1 (Verified)
`is_verified()` correctly requires all six evidence conditions. Hook-created records are incomplete by construction and cannot be verified without post-processing.

**Severity:** None (verified correct)

---

## 7. ABI, Replay Format, and Gameplay Compatibility

### Preserved (verified from code and tests)

| Component | Status | Evidence |
|---|---|---|
| `ArenaRouteRecordStats` | 96 bytes, offsets unchanged | `static_assert` in `observation.cpp` line 28-30; test `e2e_96_byte_stats_abi_and_offsets_unchanged` |
| `ArenaObservation` ABI v2 | Unchanged | `observation.cpp` line 23-24 `static_assert`; `ARENA_OBSERVATION_ABI_VERSION == 2` |
| ARNROU01 | `b"ARNROU01"` unchanged | `route_sequence.rs` line 13; test `e2e_arnrou01_sequence_files_unchanged` |
| ARNREP02 | Unchanged | Not modified |
| Existing C ABI entry points | Signatures unchanged | `arena_route_record_begin/submit/finish/shutdown/destroy` untouched |
| Existing capture files | Untouched | No code writes to `artifacts/` |
| Verified executable | Untouched | No build artifacts modified |

### New additive entry points

- `arena_transition_begin`, `arena_transition_push`, `arena_transition_finish`, `arena_transition_destroy` — all new, do not alter existing signatures.
- `TransitionRecord` (112 bytes packed), `TransitionRecorderStats` — new C ABI types.
- `TransitionRecorder` opaque type — forward-declared in header.

### Gameplay paths

The hook only reads state (`sg_transition_action_source`, `Player()->GetNetID()`, `dir`) and calls `arena_transition_push`. It does not modify `dirDrive`, `nextDirDrive`, `pendingTurns`, `turns`, or any game state. No change to turn logic, timing, or physics.

### Finding 7.1 (Verified)
All existing ABI sizes, offsets, entry points, replay formats, and gameplay paths remain compatible. New entries are purely additive.

**Severity:** None (verified correct)

---

## 8. Implementation Report Claims vs Code Evidence

| Report Claim | Code Evidence | Status |
|---|---|---|
| 229 tests pass on debug | Test run: 229 passed, 0 failed | ✅ Supported |
| 229 tests pass on release | Test run: 229 passed, 0 failed | ✅ Supported |
| 229 tests pass on i686 | Test run: 229 passed, 0 failed | ✅ Supported |
| `cargo fmt --check` clean | Verified | ✅ Supported |
| `cargo clippy -D warnings` clean | Verified | ✅ Supported |
| `sg_transition_action_source` cleared at each entry point | GAP: `GlobalAct` path (ePlayer==0) not set; non-RLBOT `Activate` not set | ❌ Not fully supported |
| Hook only fires on `return true` path | Verified at line 3606 | ✅ Supported |
| Queue never blocks | `Mutex::lock()` can block under contention | ❌ Not fully supported |
| Queue drop-on-overflow | Verified in `queue_drop_on_overflow` test | ✅ Supported |
| `push()` returns 0 on overflow | Code always returns 1 on success | ❌ Not supported |
| Interrupted session recovery | No recovery logic in `transition_recorder.rs` | ❌ Not supported |
| No gameplay behavior changes | Hook only reads state | ✅ Supported |
| No training/policy/self-play | No such code added | ✅ Supported |

### Finding 8.1 (Moderate — report overstates cleanup coverage)
The report claims source is "set at each entry point before `gCycle::Act`, cleared after" but the `GlobalAct` path and non-RLBOT `Activate` path do not set/clear source.

### Finding 8.2 (Minor — report overstates queue non-blocking)
The report claims "Never blocks the simulation thread" but `Mutex::lock()` can block under contention.

### Finding 8.3 (Minor — report misstates push return value)
The report's FFI docs say `push()` returns 0 on overflow, but code returns 1.

### Finding 8.4 (Moderate — report claims recovery not addressed)
The report lists "Offline transition construction from synthetic data" as out of scope, but does not acknowledge the gap in interrupted-session recovery for TRANSV01 chunks.

**Severity:** 8.1 moderate; 8.2 minor; 8.3 minor; 8.4 moderate.

---

## Summary of Findings

| ID | Severity | Description |
|----|----------|-------------|
| 2.1 | **Critical** | `GlobalAct` path (`ePlayer==0`) in `uBindPlayer::DoActivate` does not set source attribution — stale source leaks into turn events |
| 1.1 | None | Packed-struct access is safe via `read_unaligned` |
| 2.2 | Moderate | Non-RLBOT `Activate` does not set source attribution |
| 2.3 | Moderate | `gCycle::DoTurn` wrapper calls `gCycleMovement::DoTurn` without setting source |
| 2.4 | Moderate | Single static `sg_transition_action_source` shared across all cycles — potential cross-cycle attribution leak within one tick |
| 3.1 | Moderate | `Mutex::lock()` in `queue::push()` can block the simulation thread under contention — "never blocks" claim not guaranteed |
| 3.2 | Minor | `drain()` double-counts drained records as `dropped`, distorting overflow accounting |
| 4.1 | Minor | `push()` always returns 1 on success; doc says 0 on overflow |
| 4.2 | Moderate | No recovery path for TRANSV01 chunks after interrupted `finish()` |
| 4.3 | Moderate | `drain()` increments `dropped` for records that were persisted, not lost |
| 5.1 | None | Only successful turns generate events — verified correct |
| 6.1 | None | `is_verified()` correctly requires all evidence — verified correct |
| 7.1 | None | ABI/replay/gameplay compatibility preserved — verified correct |
| 8.1-8.4 | Moderate/Minor | Implementation report overstates some claims |

## Acceptance Decision

**NOT FULLY ACCEPTED** — Finding 2.1 (critical stale-attribution leak via `GlobalAct` path) must be corrected before acceptance. Findings 2.2, 2.3, 2.4, 3.1, 4.2, 4.3, and 8.1-8.4 should be addressed in a follow-up.

### Recommended Minimal Fixes (read-only audit — not implemented here)

1. **Fix 2.1:** Add `sg_SetTransitionActionSource(1)` before `GlobalAct(act,x)` and `sg_ClearTransitionActionSource()` after, in `uBindPlayer::DoActivate` `ePlayer==0` branch.
2. **Fix 2.2:** Add source attribution set/clear in the regular (non-RLBOT) `Activate` path in `gCycle.cpp`.
3. **Fix 2.3:** Add source attribution set/clear in `gCycle::DoTurn` or document that direct `DoTurn` callers must set source first.
4. **Fix 2.4:** Consider making `sg_transition_action_source` thread-local or documenting the single-threaded assumption more explicitly.
5. **Fix 3.1:** Update documentation to acknowledge mutex contention can briefly block; or use a lock-free/spinlock queue.
6. **Fix 3.2:** Separate "drained" from "dropped" counters; do not increment `dropped` in `drain()`.
7. **Fix 4.1:** Update `push()` to return 0 when the queue was full and a record was dropped, or update documentation.
8. **Fix 4.2:** Add recovery logic for TRANSV01 chunks after interrupted `finish()` (handle `.partial` cleanup and chunk index conflicts).
9. **Fix 8.1-8.4:** Update implementation report to accurately reflect cleanup coverage, queue blocking behavior, push return value, and recovery gaps.

## Validation Results

| Command | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge` (debug) | 229 passed, 0 failed, 26 ignored |
| `cargo test -p retrocycles-arena-bridge --release` | 229 passed, 0 failed |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-gnu` | 229 passed, 0 failed |
| `cargo fmt --check -p retrocycles-arena-bridge` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |

All Rust-side tests pass. The critical finding (2.1) is in C++ source code which is not compiled/tested in this environment.

---

**Audit conclusion:** The implementation is structurally sound (packed struct access, persistence pattern, verified-state logic, ABI compatibility all correct) but has a critical source-attribution gap in the `GlobalAct` code path that can cause stale attribution to leak into turn events. Do not label fully accepted until Finding 2.1 is resolved.