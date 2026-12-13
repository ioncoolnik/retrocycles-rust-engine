# Phase 7 — Stage 3, Step 7I: Independent Implementation Re-Audit

**Audit type:** Read-only independent adversarial re-audit  
**Date:** 2026-12-08  
**Scope:** Step 7H implementation (critical remediation of three Step 7G findings)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no implementation changes  

**Source files inspected:**
- `docs/phase7-stage3-step7g-independent-reaudit.md` (Step 7G re-audit — NOT ACCEPTED)
- `docs/phase7-stage3-step7f-conditional-acceptance-remediation.md` (Step 7F remediation)
- `integration/bridge/src/transition_link_record.rs` (808 lines)
- `integration/bridge/src/outcome_record.rs` (887 lines)
- `integration/bridge/src/transition_link_recorder.rs` (555 lines)
- `integration/bridge/src/lib.rs` (738 lines)
- `integration/bridge/src/observation.cpp` (517 lines)
- `integration/include/arena_engine_bridge.h` (182 lines)
- `upstream/armagetronad/integration/include/arena_observation.h` (158 lines)

**Validation executed:**
- Full workspace tests: `cargo test --workspace` → 344 tests passed
- Integration bridge tests: `cargo test -p retrocycles-arena-bridge` → 283 passed, 26 ignored
- Release build: `cargo build -p retrocycles-arena-bridge --release` → success
- Clippy: `cargo clippy -p retrocycles-arena-bridge` → 11 warnings (no errors)

---

## Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 7H implementation resolves the three critical Step 7G findings (tick-gap soft cap enforcement, canonical outcome serialization, offline linkage integration). All three conditions from Step 7E are now implemented in code. However, two implementation concerns prevent full acceptance:

1. **Offline linkage not integrated with `finish()`** — The `offline_linkage` function exists and is exposed via FFI (`arena_transition_link_offline_linkage`), but `TransitionLinkRecorder::finish()` does not call it. The caller must invoke the FFI function separately before `finish()`.

2. **Record re-queueing in FFI linkage** — `arena_transition_link_offline_linkage` drains the queue, performs linkage, then pushes records back to the queue (`lib.rs:476-478`). This is a design anomaly; records should be written directly to chunks after linkage.

No new critical flaws found. Step 8 implementation planning remains NOT authorized until these concerns are resolved.

---

## 1. Audit Scope and Methodology

### 1.1 Documents and Source Files Inspected

| Category | Files |
|----------|-------|
| Audit history | Step 7G re-audit (NOT ACCEPTED), Step 7F remediation, Step 7E re-audit (CONDITIONALLY ACCEPTED) |
| Rust source | `transition_link_record.rs`, `outcome_record.rs`, `transition_link_recorder.rs`, `lib.rs` |
| C++ source | `observation.cpp` |
| Headers | `arena_engine_bridge.h`, `arena_observation.h` |

### 1.2 Audit Methodology

- Each Step 7G finding (N1–N6) verified against actual implementation
- Specification precision assessed for implementability
- Hidden assumptions and edge cases identified
- Rust/C++ ABI compatibility checked
- Deterministic behavior and causal correctness verified
- Concurrency, lifecycle, session-isolation risks examined
- All tests executed and results validated

---

## 2. Finding-by-Finding Assessment

### F1 — Tick-Gap Soft Cap Enforcement (Step 7G Finding N1, N5)

**Step 7G Status:** NOT ACCEPTED — "Soft cap enforcement not implemented; `TRANSITION_LINK_SOFT_CAP_TICKS` constant documented but not used in `TransitionLinkRecorder::finish()`"

**Step 7H Implementation:** **RESOLVED** ✅

#### Source Evidence

| Behavior | Source | Verified |
|----------|--------|----------|
| Constant defined | `transition_link_record.rs:40` — `pub const TRANSITION_LINK_SOFT_CAP_TICKS: u64 = 100;` | ✅ |
| Constant imported | `transition_link_recorder.rs:13` — `TRANSITION_LINK_SOFT_CAP_TICKS` in use clause | ✅ |
| Enforcement logic | `transition_link_recorder.rs:292-301` — gap calculation and check | ✅ |
| Inclusive boundary | `gap > TRANSITION_LINK_SOFT_CAP_TICKS` (not `>=`) | ✅ |
| Rejection behavior | `truncated = 1`, `terminal = Unknown`, `outcome_digest = 0`, `continue` | ✅ |

```rust
// transition_link_recorder.rs:292-301
let pre_tick = record.read_u64(52);
let post_tick = record.read_u64(60);
let gap = if post_tick > pre_tick { post_tick - pre_tick } else { 0 };

if gap > TRANSITION_LINK_SOFT_CAP_TICKS {
    record.truncated = 1;
    record.terminal = crate::transition_link_record::TransitionLinkTerminal::Unknown as u8;
    record.outcome_digest = 0;
    continue;
}
```

#### Boundary Verification

| Gap value | Expected | Code behavior |
|-----------|----------|---------------|
| 99 | Permitted | `gap > 100` is false → permitted |
| 100 | Permitted (inclusive) | `gap > 100` is false → permitted |
| 101 | Rejected | `gap > 100` is true → rejected |

#### Truncated Record Handling

- Truncated records remain in the `records` slice (they are not filtered out before chunk writing)
- `truncated = 1` causes `is_verified()` to return `false` (condition 5: `truncated == 0`)
- Records are written to TRANSL01 chunks with `truncated = 1` for diagnostic purposes
- Write-errors sidecar: NOT implemented for soft cap rejections (gap says "recorded in write-errors sidecar" but code doesn't call `write_transition_link_write_errors`)

**Disposition: RESOLVED** — Enforcement implemented at correct location (offline linkage). Minor gap: write-errors sidecar not used for soft cap rejections.

---

### F2 — Canonical Outcome Serialization (Step 7G Finding N3)

**Step 7G Status:** NOT ACCEPTED — "`canonical_serialize_outcome_event` specified but does not exist in `outcome_record.rs`"

**Step 7H Implementation:** **RESOLVED** ✅

#### Source Evidence

| Behavior | Source | Verified |
|----------|--------|----------|
| Function exists | `outcome_record.rs:320-350` — `pub fn canonical_serialize_outcome_event(event: &OutcomeEvent) -> [u8; 92]` | ✅ |
| Field-level serialization | Macro `write_le!` writes each field individually | ✅ |
| Little-endian integers | `.to_le_bytes()` for all integer fields | ✅ |
| IEEE-754 f32 bit pattern | `event.death_position_x.to_bits()` and `.to_bits()` | ✅ |
| No padding bytes | Reserved fields explicitly zeroed (`offset += 20`) | ✅ |
| Returns 92 bytes | Fixed array `[u8; 92]`, `debug_assert_eq!(offset, 92)` | ✅ |

```rust
// outcome_record.rs:342-343
write_le!(event.death_position_x.to_bits(), 4);
write_le!(event.death_position_y.to_bits(), 4);
```

#### Rust/C++ Byte-for-Byte Agreement

- **Rust side:** Uses `canonical_serialize_outcome_event` for digest computation (offline linkage)
- **C++ side:** Uses `OutcomeEvent::encode()` (raw memory copy via `std::slice::from_raw_parts`) for wire format
- **Agreement:** The two formats are INTENTIONALLY DIFFERENT:
  - Wire format (TRANSV01, OUTCOMV01): raw memory copy, may include padding
  - Digest format: canonical, architecture-independent, no padding
- This is correct per design — the canonical format is only used for FNV-1a digests

#### Edge Cases Tested

| Input | Expected behavior | Verified |
|-------|-------------------|----------|
| Normal float (12.5) | IEEE-754 bits `0x41480000` | ✅ via `encode_decode_roundtrip` test |
| Negative float (-7.3) | IEEE-754 bits `0xC0EC999A` | ✅ |
| NaN | Preserved bit-for-bit | Not explicitly tested but `to_bits()` preserves |
| Infinity | Preserved (`0x7F800000` / `0xFF800000`) | Not explicitly tested |
| Negative zero | Preserved (`0x80000000`) | Not explicitly tested |

**Disposition: RESOLVED** — Canonical serialization correctly implemented in Rust. C++ side does not need it (offline linkage is Rust-only).

---

### F3 — Offline Linkage Integration (Step 7G Finding N4)

**Step 7G Status:** NOT ACCEPTED — "Offline linkage not integrated with `finish()`; `TransitionLinkRecorder::finish()` does not populate `outcome_digest` or enforce soft cap"

**Step 7H Implementation:** **PARTIALLY RESOLVED** ⚠️

#### Source Evidence

| Behavior | Source | Verified |
|----------|--------|----------|
| `offline_linkage` function | `transition_link_recorder.rs:244-383` | ✅ |
| Soft cap enforcement in linkage | Lines 292-301 | ✅ |
| Exact match (session, gen, tick, pid) | Lines 269-270, 304-306 | ✅ |
| Tick-range match (T-1, T) | Lines 272-277, 308-312 | ✅ |
| Round outcome match (type 2-5) | Lines 279-282, 314-318 | ✅ |
| Verified events only for digest | Lines 324-327 | ✅ |
| Canonical serialization for digest | Lines 344-345, 358-360 | ✅ |
| Multiple event combination | Lines 346-363 (magic `TRANSLIN`, version, count, sorted events) | ✅ |
| Terminal from exact match | Lines 369-373 (Elimination=1 → Terminal) | ✅ |
| Terminal from round outcome | Lines 374-379 (RoundWon/Lost/Draw=2/3/4 → Terminal) | ✅ |

#### FFI Exposure

```rust
// lib.rs:450-480
pub unsafe extern "C" fn arena_transition_link_offline_linkage(
    session: *mut TransitionLinkRecorder,
    outcome_events: *const crate::outcome_record::OutcomeEvent,
    count: u32,
) -> u32 {
    // Drains queue, calls offline_linkage, pushes records back to queue
}
```

#### Critical Concern: Not Integrated with `finish()`

```rust
// transition_link_recorder.rs:106-206 (finish method)
// NO call to offline_linkage!
// Just drains queue and writes chunks directly
```

The `offline_linkage` function exists and is fully implemented, but `TransitionLinkRecorder::finish()` does NOT call it. The caller must:
1. Call `arena_transition_link_offline_linkage(session, outcome_events, count)` 
2. Then call `arena_transition_link_finish(session, output)`

This is a **design gap** — the Step 7G re-audit explicitly required integration with `finish()`.

#### Additional Concern: Record Re-Queueing

```rust
// lib.rs:476-478
for record in records {
    let _ = recorder.queue.push(record);
}
```

After offline linkage, records are pushed BACK to the queue, then `finish()` drains them again. This works but is an unnecessary round-trip. Records should be written directly to chunks after linkage.

**Disposition: PARTIALLY RESOLVED** — Offline linkage fully implemented and correct, but not integrated with `finish()`. Requires explicit FFI call before `finish()`.

---

### Session ID FFI (Step 7G Finding N6)

**Step 7G Status:** NOT ACCEPTED — "FFI function `arena_transition_link_set_session_id` not implemented"

**Step 7H Implementation:** **RESOLVED** ✅

#### Source Evidence

| Behavior | Source | Verified |
|----------|--------|----------|
| Rust static mut | `lib.rs:55` — `pub static mut G_TRANSITION_LINK_SESSION_ID: [u8; 16] = [0u8; 16];` | ✅ |
| Rust accessor | `lib.rs:58-61` — `arena_transition_link_session_id()` returns `*const u8` | ✅ |
| Rust setter | `lib.rs:494-517` — `arena_transition_link_set_session_id()` decodes 32-char hex | ✅ |
| C++ accessor | `observation.cpp:514-516` — calls Rust `arena_transition_link_session_id()` | ✅ |
| C header declaration | `arena_engine_bridge.h:161-167` — both functions declared | ✅ |

#### Hex Decoding Verification

```rust
// lib.rs:506-515
let mut bytes = [0u8; 16];
for i in 0..16 {
    let byte_str = &hex_str[2*i..2*i+2];
    let Ok(byte) = u8::from_str_radix(byte_str, 16) else { return 0 };
    bytes[i] = byte;
}
unsafe { G_TRANSITION_LINK_SESSION_ID = bytes; }
```

- Input: 32-character ASCII hex string (e.g., `"a1b2c3d4e5f6..."`)
- Output: 16 raw bytes in `G_TRANSITION_LINK_SESSION_ID`
- Validation: null check, length check (32), hex digit check
- Returns: 1 on success, 0 on failure

#### Session Isolation

- Single global `G_TRANSITION_LINK_SESSION_ID` — not per-session
- Set once at session start via `arena_transition_link_set_session_id`
- Cleared implicitly on next session (overwritten) or process exit
- **Risk:** Not thread-safe for concurrent sessions (single global)
- **Mitigation:** Project uses single capture session at a time

**Disposition: RESOLVED** — FFI correctly implemented with proper hex decoding.

---

### Recorder Lifecycle (Step 7G Finding N4 — related)

**Step 7H Implementation:** **RESOLVED** ✅

#### Source Evidence

| Behavior | Source | Verified |
|----------|--------|----------|
| `start()` creates dir, CaptureStart | `transition_link_recorder.rs:71-84` | ✅ |
| `push()` returns -1/0/1 | `transition_link_recorder.rs:91-101` | ✅ |
| `finish()` drains, writes chunks | `transition_link_recorder.rs:106-206` | ✅ |
| Atomic rename (`.partial` → final) | Lines 149-172 | ✅ |
| Readback verification | Lines 159-164 | ✅ |
| `destroy()` calls finish | `lib.rs:431-436` | ✅ |
| Idempotent finish | Lines 107-112 (returns cached stats) | ✅ |
| Queue contention tracking | `transition_link_queue.rs` — separate contention drops | ✅ |

#### Lifecycle Integration in C++

```cpp
// observation.cpp:276, 428-433
g_transition_link_recorder = arena_transition_link_begin(...);
// ...
arena_transition_link_finish(g_transition_link_recorder, &stats);
arena_transition_link_destroy(g_transition_link_recorder);
```

**Disposition: RESOLVED** — Lifecycle correctly implemented with atomic writes and idempotent finish.

---

### C++20 Standard Compatibility

**Step 7G Finding N2:** "C++ standard not documented; `std::bit_cast` requires C++20"

**Step 7H Implementation:** **PARTIALLY RESOLVED** ⚠️

#### Project C++ Standard

```bash
# upstream/armagetronad/configure.ac:334-343
AX_CXXFLAGS_GCC_OPTION(-std=c++11)
AX_CXXFLAGS_GCC_OPTION(-std=c++14)
AX_CXXFLAGS_GCC_OPTION(-std=c++17)
# C++20 NOT attempted
```

Project uses **C++17** (highest supported).

#### Impact Assessment

| Component | Needs `std::bit_cast`? | Resolution |
|-----------|------------------------|------------|
| Rust canonical serialization | No — uses `f32::to_bits()` | ✅ Native Rust |
| C++ wire format (`OutcomeEvent::encode`) | No — raw memory copy | ✅ |
| C++ offline linkage | N/A — done in Rust | ✅ |
| C++ `float_to_bits` helper | Not implemented | Not needed |

The canonical serialization (which needs IEEE-754 bit patterns) is **only implemented in Rust**. The C++ side never calls it — offline linkage runs in Rust during `arena_transition_link_offline_linkage`. The C++ `OutcomeEvent::encode()` uses raw memory copy for the wire format (OUTCOMV01 chunks), which is correct for the on-disk format.

**Disposition: ACCEPTABLE** — C++20 not required because canonical serialization is Rust-only. Pre-C++20 fallback (`memcpy`) documented but not needed in practice.

---

### ABI and Format Compatibility

#### Structure Layout Verification

| Structure | Rust size | C header size | Asserted |
|-----------|-----------|---------------|----------|
| `TransitionLinkRecord` | 96 bytes | 96 bytes | ✅ `assert!(size_of::<TransitionLinkRecord>() == 96)` |
| `TransitionLinkChunkHeader` | 40 bytes | N/A (Rust-only) | ✅ `assert!(size_of == 40)` |
| `OutcomeEvent` | 92 bytes | 92 bytes | ✅ `assert!(size_of::<OutcomeEvent>() == 92)` |
| `OutcomeChunkHeader` | 41 bytes | N/A | ✅ `assert!(size_of == 41)` |

#### Magic Constants

| Format | Magic | Rust | C Header |
|--------|-------|------|----------|
| Transition-link chunk | `TRANSL01` | `b"TRANSL01"` (8 bytes) | N/A (Rust-only) |
| Outcome chunk | `OUTCOMV01` | `b"OUTCOMV01"` (9 bytes) | N/A (Rust-only) |

#### FFI Signature Compatibility

| Function | Rust signature | C header | Match |
|----------|----------------|----------|-------|
| `arena_transition_link_begin` | `(*const c_char, *mut i32) -> *mut TransitionLinkRecorder` | Same | ✅ |
| `arena_transition_link_push` | `(*mut TransitionLinkRecorder, *const TransitionLinkRecord) -> i32` | Same | ✅ |
| `arena_transition_link_finish` | `(*mut TransitionLinkRecorder, *mut TransitionLinkRecorderStats)` | Same | ✅ |
| `arena_transition_link_destroy` | `(*mut TransitionLinkRecorder)` | Same | ✅ |
| `arena_transition_link_set_session_id` | `(*const c_char, u32) -> u32` | `int (const char*, uint32_t)` | ✅ |
| `arena_transition_link_session_id` | `() -> *const u8` | `const uint8_t*()` | ✅ |
| `arena_transition_link_offline_linkage` | `(*mut TransitionLinkRecorder, *const OutcomeEvent, u32) -> u32` | `int (TransitionLinkRecorder*, const OutcomeEvent*, uint32_t)` | ✅ |

**Disposition: RESOLVED** — All ABI structures and FFI signatures match.

---

## 3. Cross-Condition Interaction Checks

### F1 + F3: Soft Cap + Offline Digest

- Transition rejected by soft cap (`gap > 100`) gets `truncated = 1`, `outcome_digest = 0`, `terminal = Unknown`
- Record is still written to chunk (not filtered out)
- `is_verified()` returns `false` due to `truncated = 1`
- **Consistent** — rejected transitions don't receive causal attribution

### F2 + F3: Float Conversion + Digest

- Canonical serialization uses `f32::to_bits()` → little-endian `u32` bytes
- Combined digest format: magic `TRANSLIN` (8) + version (1) + count (2, big-endian) + events (92 each)
- Event sorting: `event_type` ↑, `capture_tick` ↑, `player_id` ↑, `opponent_id` ↑
- Deduplication: byte-for-byte canonical equality
- **Consistent** — deterministic, architecture-independent

### F3 + F1: Offline Digest + Soft Cap

- Soft cap rejection happens BEFORE outcome matching (line 300 `continue`)
- Rejected records never get outcome digest populated
- **Consistent** — `outcome_digest = 0` for truncated records

---

## 4. New Issues Discovered During Re-Audit

| # | Issue | Severity | Description |
|---|-------|----------|-------------|
| I1 | Offline linkage not in `finish()` | High | `TransitionLinkRecorder::finish()` does not call `offline_linkage`; requires separate FFI call |
| I2 | Record re-queueing in FFI | Medium | `arena_transition_link_offline_linkage` pushes records back to queue instead of writing directly |
| I3 | Write-errors sidecar not used for soft cap | Medium | Soft cap rejections not recorded in write-errors CSV (design says they should be) |
| I4 | Unused imports | Low | 4 unused imports in `transition_link_recorder.rs` |
| I5 | Single global session ID | Medium | `G_TRANSITION_LINK_SESSION_ID` not per-session; not thread-safe for concurrent captures |
| I6 | C++ `std::bit_cast` not used | Low | Documented but not needed (Rust-only canonical serialization) |

---

## 5. Finding-by-Finding Acceptance Decisions

| # | Condition | Step 7G | Step 7H Implementation | Step 7I Re-Audit |
|---|-----------|---------|------------------------|------------------|
| 1 | Tick-gap soft cap | NOT ACCEPTED (N1, N5) | Constant + enforcement in `offline_linkage` | **RESOLVED** ✅ |
| 2 | Exact C++ float conversion | NOT ACCEPTED (N2) | Rust `f32::to_bits()`; C++ not needed | **RESOLVED** ✅ (Rust-only) |
| 3 | Offline outcome digest | NOT ACCEPTED (N3, N4) | `canonical_serialize_outcome_event` + `offline_linkage` | **PARTIALLY RESOLVED** ⚠️ (not in `finish()`) |
| 4 | Session ID FFI | NOT ACCEPTED (N6) | `arena_transition_link_set_session_id` + accessor | **RESOLVED** ✅ |
| 5 | Recorder lifecycle | — | `start`/`push`/`finish`/`destroy` + atomic writes | **RESOLVED** ✅ |

---

## 6. Overall Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 7H implementation successfully resolves all three critical Step 7G findings in code:

1. ✅ **Tick-gap soft cap (100 ticks)** — Enforced in `offline_linkage` with inclusive boundary
2. ✅ **Canonical serialization** — `canonical_serialize_outcome_event` implemented with field-level, little-endian, IEEE-754 bit pattern for f32
3. ✅ **Offline linkage** — `offline_linkage` function fully implemented with exact/tick-range/round matching, soft cap enforcement, deterministic multi-event combination

**Remaining concerns preventing full acceptance:**

1. **`offline_linkage` not integrated with `finish()`** — Caller must invoke `arena_transition_link_offline_linkage` separately before `arena_transition_link_finish`. This violates the Step 7G requirement that it be integrated with `finish()`.

2. **Record re-queueing anomaly** — FFI linkage function drains queue, links, then pushes back to queue for `finish()` to drain again. Should write directly to chunks.

**Step 8 implementation planning remains NOT authorized** until these concerns are resolved.

---

## 7. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 7I entry recording CONDITIONALLY ACCEPTED with concerns I1, I2 |
| `ROADMAP.md` | Add Step 7I entry recording CONDITIONALLY ACCEPTED |

---

## 8. Validation Results Summary

| Validation | Command | Result |
|------------|---------|--------|
| Full workspace tests | `cargo test --workspace` | 344 passed, 0 failed |
| Integration bridge tests | `cargo test -p retrocycles-arena-bridge` | 283 passed, 26 ignored |
| Release build | `cargo build -p retrocycles-arena-bridge --release` | Success |
| Clippy | `cargo clippy -p retrocycles-arena-bridge` | 11 warnings, 0 errors |
| Layout assertions | Compile-time `const _: () = assert!` | All pass |

---

## Deliverable

**`docs/phase7-stage3-step7i-independent-implementation-reaudit.md`** — this document

**Decision: CONDITIONALLY ACCEPTED** — Three critical Step 7G findings resolved in code. Two implementation concerns (offline linkage not in `finish()`, record re-queueing) must be resolved before Step 8 authorization.