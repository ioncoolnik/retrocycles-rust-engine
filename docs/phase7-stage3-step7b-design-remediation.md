# Phase 7 — Stage 3, Step 7B: Transition-Identity Design Remediation

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 7B (Transition-Identity Design Remediation)  
**Status:** Complete — read-only design remediation, no implementation changes  
**Date:** 2026-12-06  
**Revises:** `docs/phase7-stage3-step7-transition-identity-design.md` (Step 7 design)  
**Addresses:** `docs/phase7-stage3-step7a-independent-design-audit.md` (Step 7A audit, all 5 findings)  
**Boundaries:** Read-only design remediation stage. No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

---

## Acceptance Recommendation

**PROVISIONALLY ACCEPTED AS DESIGN (PENDING RE-AUDIT)** — This remediation addresses all five findings from the Step 7A independent audit. The design is internally consistent, preserves all existing ABIs and formats, and provides concrete mechanisms for tick continuity across sampling gaps, session ID propagation, tick-range matching formalization, multi-event digest serialization, and round outcome attribution boundaries. All changes remain additive. However, this design has not yet been independently re-audited. It must be re-reviewed before any implementation begins.

---

## 1. Finding-by-Finding Disposition (from Step 7A Audit)

| # | Finding | Step 7A Status | Step 7B Disposition | Section |
|---|---------|---------------|---------------------|---------|
| 1 | Tick continuity rule (`s_{t+1}.capture_tick == s_t.capture_tick + 1`) invalidated by sampling guard at `observation.cpp:335` | Critical — UNRESOLVED | **RESOLVED** — Replaced with strictly-increasing-within-generation rule with MAX_GAP bound | Section 2 |
| 2 | No concrete `session_id` propagation mechanism from Rust `CaptureStart` to C++ hooks | Critical — UNRESOLVED | **RESOLVED** — C++ global `g_transition_link_session_id[16]` set via `arena_transition_link_begin()` accessor | Section 3 |
| 3 | Tick-range matching not operationalized in verification conditions | High — PARTIALLY RESOLVED | **RESOLVED** — Tick-range matches produce `outcome_digest = 0`, `terminal = Unknown`, never independently verified | Section 4 |
| 4 | Multi-event digest serialization not specified | High — PARTIALLY RESOLVED | **RESOLVED** — Exact deterministic byte format defined (version, count, ordering, endianness, duplicates, empty behavior) | Section 5 |
| 5 | Round outcome attribution boundary unclear | Medium — PARTIALLY RESOLVED | **RESOLVED** — Round outcomes are terminal context only, never causal linkage for individual actions | Section 6 |

---

## 2. Correct Tick Continuity

### 2.1 Source Investigation: `observation.cpp:333-335`

The sampling guard at `observation.cpp:333-335` is:

```cpp
++metrics.tick;                           // line 333 — always increments
++metrics.round_tick;                     // line 334 — always increments
if (metrics.sampled && time >= metrics.last_time && time < metrics.last_time + .05) return;  // line 335 — may skip observation
```

Key facts verified against source:
- `metrics.tick` is **strictly increasing** (no gaps in the counter itself)
- `capture_from_game()` (line 340) may be **skipped** due to the sampling guard at line 335
- Observation `capture_tick` values **can have gaps** where observations were skipped
- `metrics.sampled` is set to `true` after the first valid capture (line 336)
- `metrics.last_time` is updated to the current time after each capture (line 337)
- The sampling window is 0.05 seconds

### 2.2 Separation of Concerns

| Concept | Definition | Source |
|---------|-----------|--------|
| **Simulation tick identity** | `metrics.tick` value at the time of an event | `observation.cpp:333` |
| **Observation capture sequence** | The ordered sequence of observations actually produced by `capture_from_game()` | `observation.cpp:130-181` |
| **Observation sampling intervals** | The 0.05-second window that may cause `capture_from_game()` to be skipped | `observation.cpp:335-337` |

### 2.3 Revised Tick Continuity Rule

**Old rule (rejected):** `s_{t+1}.capture_tick == s_t.capture_tick + 1`

**New rule:** For a transition at tick T with pre-observation `s_t` and successor observation `s_{t+1}`:

1. **Same generation:** `s_t.generation == s_{t+1}.generation` (hard rejection if mismatch)
2. **Strictly increasing:** `s_{t+1}.capture_tick > s_t.capture_tick` (hard rejection if not)
3. **Maximum gap bound:** `s_{t+1}.capture_tick - s_t.capture_tick <= MAX_GAP` where `MAX_GAP = 3` (derived from 0.05s sampling window at ~60Hz simulation rate)
4. **No duplicate ticks:** `s_{t+1}.capture_tick != s_t.capture_tick` (covered by rule 2)
5. **Same player:** `s_t.player_id == s_{t+1}.player_id` (hard rejection if mismatch)

**MAX_GAP derivation:**
- Sampling window = 0.05 seconds
- Typical simulation rate = ~60 Hz (1 tick ≈ 16.67ms)
- Maximum ticks skipped = ceil(0.05 / 0.01667) = 3 ticks
- MAX_GAP = 3 means up to 3 consecutive observations may be skipped between `s_t` and `s_{t+1}`

**Causal verification preserved:** The gap bound does not weaken causal verification. A transition with a gap > MAX_GAP is rejected as truncated (`truncated = 1`, not verified). The verification conditions (`is_verified()`) remain unchanged — all five conditions must still be met independently.

### 2.4 Association Across Sampling Gaps

```
s_t (ARNROU01, generation=G, capture_tick=T, player_id=P)
    │
    ├─ [sampling guard may skip ticks T+1, T+2, ...]
    │
    ▼
a_t (TRANSV01, generation=G, capture_tick=T, player_id=P)
    │  executed_turn = dir (-1/0/+1)
    ▼
s_{t+1} (ARNROU01, generation=G, capture_tick=T+Δ, player_id=P)
    │  where 1 <= Δ <= MAX_GAP (Δ may be > 1 due to sampling gaps)
```

**Linkage key:** `(session_id, generation, capture_tick, player_id)` — unchanged from Step 7 design.

**Gap tolerance:** Δ > 1 is permitted as long as Δ <= MAX_GAP. The transition records `post_action_tick = s_{t+1}.capture_tick` (the actual tick of the successor observation, not T+1).

---

## 3. Session ID Propagation

### 3.1 Design Overview

**Mechanism:** A C++ global `g_transition_link_session_id[16]` is initialized from Rust via `arena_transition_link_begin()` and cleared at `arena_transition_link_destroy()`. C++ capture hooks read this global to populate `session_id` in `TransitionRecord` and `OutcomeEvent`.

This is additive — no existing FFI signatures change. A new C ABI accessor pair is added:

```c
// New declarations in arena_engine_bridge.h
const uint8_t *arena_transition_link_session_id(void);
```

### 3.2 Initialization

**Rust side (`lib.rs`):**
```rust
#[no_mangle]
pub unsafe extern "C" fn arena_transition_link_begin(
    path: *const c_char,
    status: *mut i32,
) -> *mut TransitionLinkRecorder {
    // ... existing code ...
    match TransitionLinkRecorder::start(...) {
        Ok(recorder) => {
            // Set the C++ session_id global before returning
            let session_id = recorder.session_id(); // 16 bytes
            set_transition_link_session_id(session_id); // new FFI call
            if !status.is_null() {
                unsafe { status.write(1) };
            }
            Box::into_raw(Box::new(recorder))
        }
        Err(_) => std::ptr::null_mut(),
    }
}
```

**New FFI function (`lib.rs`):**
```rust
#[no_mangle]
pub unsafe extern "C" fn arena_transition_link_set_session_id(
    session_id: *const u8,
    len: u32,
) {
    if session_id.is_null() || len != 16 { return; }
    // Copy 16 bytes into C++ global via extern "C" linkage
    extern "C" {
        static mut g_transition_link_session_id: [u8; 16];
    }
    unsafe {
        g_transition_link_session_id.copy_from_slice(std::slice::from_raw_parts(session_id, 16));
    }
}
```

**C++ side (`observation.cpp`):**
```cpp
static uint8_t g_transition_link_session_id[16] = {0};

extern "C" const uint8_t *arena_transition_link_session_id() {
    return g_transition_link_session_id;
}
```

### 3.3 Storage and Ownership

| Component | Storage | Ownership | Lifetime |
|-----------|---------|-----------|----------|
| `g_transition_link_session_id[16]` | C++ static in `observation.cpp` (anonymous namespace) | C++ capture hooks read; Rust sets via FFI | From `arena_transition_link_begin()` to `arena_transition_link_destroy()` |
| `TransitionLinkRecorder.session_id` | Rust `String` | `TransitionLinkRecorder` | From `start()` to `finish()`/`drop()` |

**Ownership rule:** Rust owns the session_id value (generated by `CaptureStart::now()`). C++ holds a read-only copy for the duration of the capture session. The C++ global is zero-initialized and overwritten on each `arena_transition_link_begin()` call.

### 3.4 Access from Hooks

**Action hooks (`gCycleMovement::DoTurn`):**
```cpp
if (g_transition_recorder) {
    TransitionRecord rec = {};
    // ... existing fields ...
    rec.session_id = {0}; // zero-initialized
    memcpy(rec.session_id, arena_transition_link_session_id(), 16); // NEW
    // ...
    arena_transition_push(g_transition_recorder, &rec);
}
```

**Outcome hooks (`gCycleMovement::Die`, `TimestepCore`, `EdgeIsDangerous`, `gGame` round-end):**
```cpp
if (g_outcome_recorder) {
    OutcomeEvent rec = {};
    // ... existing fields ...
    rec.session_id = {0}; // zero-initialized
    memcpy(rec.session_id, arena_transition_link_session_id(), 16); // NEW
    // ...
    arena_outcome_push(g_outcome_recorder, &rec);
}
```

### 3.5 Shutdown and Cleanup

**`arena_transition_link_destroy()`:**
```rust
#[no_mangle]
pub unsafe extern "C" fn arena_transition_link_destroy(session: *mut TransitionLinkRecorder) {
    if !session.is_null() && session.is_aligned() {
        let mut recorder = unsafe { Box::from_raw(session) };
        let _ = recorder.finish();
    }
    // Clear C++ session_id global
    extern "C" {
        static mut g_transition_link_session_id: [u8; 16];
    }
    unsafe {
        g_transition_link_session_id = [0; 16];
    }
}
```

**C++ side (`observation.cpp`, `arena_capture_finish()`):**
```cpp
if (g_transition_link_recorder) {
    TransitionLinkRecorderStats stats = {};
    arena_transition_link_finish(g_transition_link_recorder, &stats);
    arena_transition_link_destroy(g_transition_link_recorder);
    g_transition_link_recorder = nullptr;
}
// session_id global is cleared by arena_transition_link_destroy()
```

### 3.6 Thread-Safety Requirements

- `metrics` (tick/generation) is accessed only from the main game thread — single-threaded within capture path
- `g_transition_link_session_id` is written once at session begin (Rust side, before any hooks fire) and read by hooks on the same main game thread
- No concurrent read/write races within the capture path
- The global is cleared at session end, after all hooks have stopped firing

**Status: Thread-safe within the single-threaded capture path.**

### 3.7 Failure Behavior

| Scenario | Detection | Handling |
|----------|-----------|----------|
| `session_id` not set (global all zeros) | Hook reads all-zero session_id | Hook still pushes record with `session_id = [0; 16]`; offline linkage can match by `(generation, capture_tick, player_id)` alone but cross-session linkage is degraded |
| `arena_transition_link_begin()` fails | Returns null pointer | No session_id global is set; hooks check `g_transition_link_recorder != nullptr` before pushing |
| `len != 16` in `arena_transition_link_set_session_id` | Length check fails | No-op; session_id global remains zeros |
| Multiple `arena_transition_link_begin()` calls | Second call overwrites global | Previous session's identity is lost; this is a misuse case prevented by recorder lifecycle (only one active session at a time) |

**No stale IDs leak across sessions:** The global is zero-initialized, overwritten on each `begin()`, and cleared on `destroy()`.

---

## 4. Formalize Tick-Range Matching

### 4.1 Matching Strategies and Confidence Levels

| Strategy | Matching Key | Confidence | Causal Linkage? | Verification Impact |
|----------|-------------|------------|-----------------|---------------------|
| Exact tick match | `(generation, capture_tick, player_id)` | High | YES (primary path) | Full verification possible |
| Tick range match | `(generation, player_id, capture_tick in [T-1, T])` | Medium | NO (context only) | `outcome_digest = 0`, `terminal = Unknown` |
| Round outcome match | `(generation, round_number, player_id)` | Low for individual actions | NO (terminal context) | `terminal` from round result, `outcome_digest = 0` |

### 4.2 Tick-Range Matching — Operationalized

**Rule:** Tick-range matching may provide **contextual information** but must **never independently establish causal linkage**.

| Condition | Effect on TransitionLinkRecord |
|-----------|-------------------------------|
| Exact tick match found | `outcome_digest = compute_outcome_digest(event)`, `terminal` from outcome event |
| Tick-range match only (no exact match) | `outcome_digest = 0`, `terminal = Unknown(2)`, transition NOT verified |
| Round outcome match only | `terminal` from round result, `outcome_digest = 0`, transition NOT verified |
| No match at all | `outcome_digest = 0`, `terminal = Unknown(2)`, transition NOT verified |

**Implementation rule in `is_verified()`:** Unchanged — all five conditions must be met:
1. `executed_turn != i32::MIN`
2. `pre_obs_digest != 0`
3. `post_obs_digest != 0`
4. `terminal != Unknown(2)`
5. `truncated == 0`

Since tick-range matches always produce `terminal = Unknown(2)` and `outcome_digest = 0`, they can never satisfy conditions 3 and 4, and therefore can never produce a verified transition.

**Rationale:** A tick-range match means the outcome event occurred within one tick of the transition, but not at the same tick. This could be:
- The outcome of a different action by the same player
- A delayed outcome from a previous action
- A coincidental event

None of these establish causal linkage between a specific action and a specific outcome.

---

## 5. Multi-Event Digest Serialization

### 5.1 Exact Deterministic Byte Format

When multiple `OutcomeEvent` records match the same transition, their digests are combined using the following exact serialization format:

```
CombinedOutcomeDigest ::= 
    0x54 0x52 0x41 0x4E 0x53 0x4C 0x49 0x4E   // Magic: "TRANSLIN" (8 bytes)
    0x01                                       // Format version (1 byte)
    0x00 0xNN                                  // Event count as big-endian u16 (2 bytes)
    [Event 1 bytes]                            // 92 bytes each
    [Event 2 bytes]
    ...
    [Event N bytes]
```

**Total size:** 8 + 1 + 2 + (N × 92) = 11 + 92N bytes

### 5.2 Field Specifications

| Field | Size | Encoding | Description |
|-------|------|----------|-------------|
| Magic | 8 bytes | Fixed ASCII `TRANSLIN` | Format identifier |
| Version | 1 byte | Unsigned | Format version (currently 1) |
| Event count | 2 bytes | Big-endian u16 | Number of events (N) |
| Event bytes | N × 92 bytes | Packed `OutcomeEvent` encoding | Each event serialized via `OutcomeEvent::encode()` |

### 5.3 Event Ordering

Multiple events are sorted before serialization using this deterministic comparator:

1. `event_type` ascending (u8)
2. `capture_tick` ascending (u64)
3. `player_id` ascending (u32)
4. `opponent_id` ascending (u32) — tiebreaker for identical (type, tick, player)

**Duplicate handling:** Identical events (all 92 bytes equal) are deduplicated — only the first occurrence is included in the combined serialization. This prevents double-counting when the same outcome event matches multiple transitions.

### 5.4 Integer Endianness

All multi-byte integers in the combined format use **big-endian (network byte order)**:
- Event count: big-endian u16
- All fields within each `OutcomeEvent` use their native packed encoding (as defined by `#[repr(C, packed)]`)

### 5.5 Hash Algorithm

`digest()` FNV-1a-64 at `transition_link_record.rs:252-260`:
```rust
pub fn digest(bytes: &[u8]) -> u64 {
    let mut state: u64 = 0xcbf29ce484222325;
    let prime: u64 = 0x100000001b3;
    for &byte in bytes {
        state ^= u64::from(byte);
        state = state.wrapping_mul(prime);
    }
    state
}
```

### 5.6 Empty-Event Behavior

| Scenario | Combined Bytes | Digest Value |
|----------|---------------|--------------|
| No matching events | N/A (not computed) | `outcome_digest = 0` |
| One matching event | Single event's 92 bytes | `digest(event_bytes)` |
| Multiple matching events | Magic + version + count + concatenated events | `digest(combined_bytes)` |

### 5.7 Reproducibility

Independent implementations can reproduce identical digests because:
- Magic, version, and count fields are fixed
- Event ordering is fully specified by the comparator
- Event byte representation is the existing `OutcomeEvent::encode()` (packed, layout-asserted)
- Endianness is specified (big-endian for count, packed for event fields)
- Duplicate handling is specified (deduplicate identical bytes)
- Hash algorithm is FNV-1a-64 with specified offset basis and prime

---

## 6. Round Outcome Attribution

### 6.1 Design Principle

**Round outcomes are terminal context, not causal evidence for individual actions.**

RoundWon/RoundLost/RoundDraw events are pushed for **each alive player** at round end (`gGame.cpp:3971-3999`, iterating over all teams and players). These events describe the outcome of the **round**, not the outcome of any specific action by a specific player.

### 6.2 Attribution Rules

| Scenario | Handling | Rationale |
|----------|----------|-----------|
| RoundWon for player's team | `terminal = Terminal(1)` for all transitions by that player in the round | Team won — player survived |
| RoundLost for player's team | `terminal = Terminal(1)` for all transitions by that player in the round | Team lost — player may have been eliminated |
| RoundDraw | `terminal = Terminal(1)` for all alive players' transitions | Round ended without winner |
| RoundEndedUnknown | `terminal = Unknown(2)` | Result undetermined |
| Round outcome + exact tick match outcome | Exact tick match takes precedence for `outcome_digest`; round outcome provides `terminal` | Causal evidence from exact match, terminal context from round |

### 6.3 What Round Outcomes Do NOT Do

- Do **not** produce `outcome_digest != 0` (no causal linkage)
- Do **not** satisfy `post_obs_digest != 0` (no successor observation)
- Do **not** satisfy `executed_turn != i32::MIN` (no action association)
- Do **not** make a transition "verified" by themselves

### 6.4 Example

```
Round 3, generation G:
  - Transition at tick 100, player P: action=turn_left, pre_obs_digest=0xABC, post_obs_digest=0xDEF
  - Round ends: RoundWon for player P's team
  
Result:
  - TransitionLinkRecord: terminal=Terminal(1) (from round outcome)
  - outcome_digest=0x... (from exact tick match if elimination/collision outcome exists at tick 100)
  - outcome_digest=0 if no exact tick match outcome exists
  - Verified ONLY if all five is_verified() conditions are met
```

---

## 7. Compatibility

### 7.1 Preserved ABIs and Formats

| Component | Status | Constraint |
|-----------|--------|------------|
| Observation ABI v2 | Unchanged | `ARENA_OBSERVATION_ABI_VERSION == 2` |
| TRANSV01 | Unchanged | 112-byte packed record, `TRANSV01` magic |
| OUTCOMV01 | Unchanged | 92-byte packed record, `OUTCOMV01` magic |
| ARNROU01 | Unchanged | `b"ARNROU01"` magic |
| ARNREP02 | Unchanged | `b"ARNREP02"` magic |
| Existing FFI entry points | Unchanged | All signatures preserved |
| TRANSL01 | Additive | New 96-byte packed record type |
| `TransitionLinkRecord` layout | Unchanged | 96 bytes, `#[repr(C, packed)]`, existing field offsets |

### 7.2 Additive Interface Changes Only

**`integration/include/arena_engine_bridge.h`:**
- `TransitionLinkRecord` struct (96 bytes, packed)
- `TransitionLinkRecorderStats` struct
- `TransitionLinkRecorder` opaque type
- `arena_transition_link_begin/push/finish/destroy` declarations
- `arena_transition_link_set_session_id` declaration (NEW)

**`upstream/armagetronad/integration/include/arena_observation.h`:**
- `g_transition_link_recorder` extern declaration
- `arena_capture_current_tick()` declaration
- `arena_capture_current_generation()` declaration

**`integration/bridge/src/observation.cpp`:**
- `uint64_t arena_capture_current_tick()` returning `metrics.tick`
- `uint64_t arena_capture_current_generation()` returning `metrics.generation`
- `g_transition_link_recorder` global
- `arena_transition_link_begin/push/finish/destroy` lifecycle calls

**`upstream/armagetronad/src/tron/gCycleMovement.cpp`:**
- `DoTurn` hook: populate `rec.capture_tick`, `rec.episode_id`, `rec.round_number`, `rec.session_id` from new accessors
- `TimestepCore` collision hooks: populate identity fields

**`upstream/armagetronad/src/tron/gCycle.cpp`:**
- `EdgeIsDangerous` collision hooks: populate identity fields

**`upstream/armagetronad/src/tron/gGame.cpp`:**
- Round-end hooks: populate identity fields

### 7.3 No Gameplay Changes

- No modification to `planner.rs`, `arena_ai_decide`, `arena_ai_plan`
- No action injection into the live game
- No automatic gameplay control
- No changes to native physics or collision logic
- No changes to existing record layouts or field offsets

---

## 8. Revised Test Strategy

### 8.1 Test Categories (Updated)

| # | Test | Expected Result | Addresses Finding |
|---|------|-----------------|-------------------|
| 1 | Complete transition: `s_t`, executed action, `s_{t+1}`, elimination outcome all present | Verified, all 5 conditions met | F3 |
| 2 | Missing subsequent observation (`s_{t+1}` absent) | `truncated=1`, not verified | F3 |
| 3 | Missing pre-action observation (`s_t` absent) | Transition not created | F3 |
| 4 | Missing executed action | No TRANSV01 record for tick | F3 |
| 5 | Corrupted transition-link chunk (digest mismatch) | Chunk rejected | F1/F5 |
| 6 | Wrong `action_source=Unknown(255)` | Not verified | F3 |
| 7 | Wrong session ID in manifest binding | Provenance mismatch | F2 |
| 8 | Wrong canonical transition-link digest | Provenance mismatch | F4 |
| 9 | Duplicate transition (same tick, same player) | Rejected, counted as duplicate | F3 |
| 10 | Out-of-order transition (tick not strictly increasing) | Rejected | F3 |
| 11 | Cross-episode transition (generation mismatch) | Rejected | F2 |
| 12 | Truncated transition data | `truncated=1`, not verified | F3 |
| 13 | Queue overflow | `queue_dropped++`, conservation equations hold | F5 |
| 14 | Interrupted session finalization (`.partial` present) | Provenance partial, not verified | F5 |
| 15 | Repeated shutdown | Deterministic, identical bytes | F5 |
| 16 | Multiple actions in one tick | Only last applied input creates transition | F3 |
| 17 | Multiple outcomes in one tick | Multiple outcome events, same tick | F4 |
| 18 | Multiple players eliminated in one tick | One transition per eliminated player | F3 |
| 19 | Recovery preserves verified chunks | `recover_transition_link_chunks()` copies only verified | F5 |
| 20 | `outcome_digest` from actual `OutcomeEvent` | FNV-1a of serialized outcome bytes matches | F4 |
| 21 | `capture_tick` populated from native metrics | Non-zero, matches `metrics.tick` | F2 |
| 22 | `episode_id` populated from native metrics | Non-zero after round 1, matches `metrics.generation` | F2 |
| 23 | `round_number` populated from native metrics | Matches `metrics.generation` | F2 |
| 24 | Identity bridge accessor returns correct values | `arena_capture_current_tick() == metrics.tick` | F2 |
| 25 | **Sampling gap: `s_t` at tick 100, `s_{t+1}` at tick 102** | Δ=2 <= MAX_GAP(3), transition created, NOT verified (missing outcome) | F3 (Issue 1) |
| 26 | **Sampling gap: `s_t` at tick 100, `s_{t+1}` at tick 104** | Δ=4 > MAX_GAP(3), transition rejected as truncated | F3 (Issue 1) |
| 27 | **Tick-range match only (no exact tick match)** | `outcome_digest = 0`, `terminal = Unknown`, NOT verified | F3 (Issue 3) |
| 28 | **Multiple outcomes same tick/player** | Combined digest using exact serialization format | F4 (Issue 4) |
| 29 | **Round outcome without exact tick match** | `terminal` from round result, `outcome_digest = 0`, NOT verified | F3 (Issue 5) |
| 30 | **Session ID propagated to C++ hooks** | `TransitionRecord.session_id` matches `CaptureStart::now()` output | F2 (Issue 2) |

### 8.2 Test Constraints (Unchanged)

- All tests use temporary directories, clean up after themselves
- No tests write to `artifacts/`
- No tests depend on wall-clock time for identity
- Tests assert actual behavior, not merely no-panic

---

## 9. Explicit Unresolved Questions

| Question | Status | Notes |
|----------|--------|-------|
| Will `arena_capture_current_tick()` and `arena_capture_current_generation()` be called before `arena_capture_begin()` initializes `metrics`? | Open | Hooks check `g_transition_link_recorder != nullptr` before pushing; accessors should be guarded similarly |
| What happens when `metrics.tick` overflows u64? | Open | Effectively impossible (~584 million years at 60 Hz) |
| How are pending turns (delayed by timing constraint) linked to their original input tick? | Open | Capture hook fires at application time, not input receipt time |
| Should `MAX_GAP` be configurable or compile-time constant? | Open | Compile-time constant `MAX_GAP = 3` is proposed |
| Should transition-link chunks use a new manifest file or extend `manifest-v1.csv`? | Open | New file preferred (already implemented in Step 6B) |

---

## 10. Compatibility Impact Summary

| Component | Change | Justification |
|-----------|--------|---------------|
| Observation ABI v2 | None | Additive only |
| TRANSV01 | None | Existing format preserved |
| OUTCOMV01 | None | Existing format preserved |
| ARNROU01 | None | Existing format preserved |
| ARNREP02 | None | Existing format preserved |
| Existing FFI entry points | None | All signatures preserved |
| `arena_engine_bridge.h` | Additive | `TransitionLinkRecord`, `TransitionLinkRecorderStats`, `TransitionLinkRecorder`, `arena_transition_link_*`, `arena_transition_link_set_session_id` |
| `arena_observation.h` | Additive | `g_transition_link_recorder`, `arena_capture_current_tick()`, `arena_capture_current_generation()` |
| `observation.cpp` | Additive | `arena_capture_current_tick()`, `arena_capture_current_generation()`, `g_transition_link_recorder` global, session_id FFI |
| `gCycleMovement.cpp` | Additive | Populate identity fields including `session_id` in capture hooks |
| `gCycle.cpp` | Additive | Populate identity fields including `session_id` in collision hooks |
| `gGame.cpp` | Additive | Populate identity fields including `session_id` in round-end hooks |

---

## 11. Conclusion

This remediation addresses all five findings from the Step 7A independent audit:

1. **Tick continuity (Critical):** Replaced the invalid `s_{t+1}.capture_tick == s_t.capture_tick + 1` rule with a strictly-increasing-within-generation rule with `MAX_GAP = 3`, derived from the 0.05-second sampling window at `observation.cpp:335`. Valid transitions across sampling gaps are preserved; causal verification is unchanged.

2. **Session ID propagation (Critical):** Designed a concrete mechanism — C++ global `g_transition_link_session_id[16]` initialized via new `arena_transition_link_set_session_id()` FFI call from `arena_transition_link_begin()`, read by capture hooks, cleared on `destroy()`. No stale IDs leak across sessions.

3. **Tick-range matching (High):** Operationalized — tick-range matches produce `outcome_digest = 0` and `terminal = Unknown`, never independently verified. The `is_verified()` conditions remain unchanged.

4. **Multi-event digest serialization (High):** Defined exact deterministic byte format — magic `TRANSLIN`, version 1, big-endian u16 event count, events sorted by (event_type, capture_tick, player_id), duplicates deduplicated, FNV-1a-64 hash.

5. **Round outcome attribution (Medium):** Round outcomes are terminal context only — they set `terminal` but never produce `outcome_digest != 0` or establish causal linkage for individual actions.

**All changes are additive** — no existing ABI, replay format, record layout, or gameplay behavior is modified.

**Recommendation:** This design is provisionally accepted pending independent re-audit. The design should be re-reviewed before any implementation begins to confirm all mechanisms are correctly specified and implementable.

---

## 12. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Update Stage 3 Step 7 reference to point to Step 7B remediation |
| `ROADMAP.md` | Update Stage 3 Step 7 status to reference Step 7B remediation |
