# Phase 7 — Stage 3, Step 7C: Independent Transition-Identity Design Re-Audit

**Audit type:** Read-only independent re-audit  
**Date:** 2026-12-06  
**Scope:** `docs/phase7-stage3-step7b-design-remediation.md` (Step 7B remediation)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no implementation changes  
**Source files inspected:**
- `docs/phase7-stage3-step7b-design-remediation.md` (design under re-audit)
- `docs/phase7-stage3-step7a-independent-design-audit.md` (Step 7A findings)
- `docs/phase7-stage3-step7-transition-identity-design.md` (original Step 7 design)
- `docs/phase7-rl-self-play-plan.md` (Phase 7 plan)
- `ROADMAP.md` (project roadmap)
- `integration/bridge/src/observation.cpp` (501 lines — native metrics, capture lifecycle)
- `integration/bridge/src/route_provenance.rs` (CaptureStart, session_id generation)
- `integration/bridge/src/transition_link_record.rs` (803 lines — digest, record layout, is_verified)
- `integration/bridge/src/transition_link_recorder.rs` (591 lines — recorder lifecycle)
- `integration/bridge/src/outcome_record.rs` (847 lines — OutcomeEvent, encode, is_verified)
- `integration/bridge/src/outcome_recorder.rs` (790 lines — outcome recorder lifecycle)
- `integration/bridge/src/lib.rs` (648 lines — FFI entry points, re-exports)
- `upstream/armagetronad/src/tron/gCycleMovement.cpp` (DoTurn, TimestepCore hooks)
- `upstream/armagetronad/src/tron/gCycle.cpp` (EdgeIsDangerous hooks)
- `upstream/armagetronad/src/tron/gGame.cpp` (round-end hooks)
- `upstream/armagetronad/integration/include/arena_observation.h` (observation ABI, extern declarations)
- `integration/include/arena_engine_bridge.h` (C ABI header)

---

## Acceptance Decision

**NOT ACCEPTED**

The Step 7B remediation addresses the *form* of all five Step 7A findings but contains **two critical design flaws** that prevent acceptance:

1. **session_id format mismatch (Critical):** Rust `session_id` is a 32-character hex-encoded string (`route_provenance.rs:65`), but Step 7B proposes a 16-byte raw array `g_transition_link_session_id[16]` with a `len != 16` rejection check. These formats are incompatible. No conversion mechanism is specified.

2. **Multi-event digest serialization not architecture-independent (Critical):** Step 7B proposes combining `OutcomeEvent::encode()` outputs (raw packed memory copies of `#[repr(C, packed)]` structs containing `f32` fields) with a big-endian u16 count. This produces architecture-dependent digests that cannot be reproduced across different platforms. No canonical field-level serialization is specified.

Additionally, the proposed `arena_transition_link_set_session_id()` FFI function does **not exist** in the current codebase (`lib.rs`), `g_transition_link_recorder` is **not declared** in `arena_observation.h`, and `arena_capture_begin()` does **not create** `g_transition_link_recorder` (`observation.cpp:268-276`).

---

## 1. Finding-by-Finding Table (F1–F5)

| # | Finding | Step 7A Status | Step 7B Claim | Step 7C Re-Audit Disposition | Evidence |
|---|---------|---------------|---------------|------------------------------|----------|
| F1 | Tick continuity rule invalidated by sampling guard | Critical — UNRESOLVED | **RESOLVED** (MAX_GAP=3) | **PARTIALLY RESOLVED** | MAX_GAP=3 is an assumption, not verified; variable frame rates/pauses can exceed it |
| F2 | No concrete session_id propagation mechanism | Critical — UNRESOLVED | **RESOLVED** (C++ global + FFI setter) | **UNRESOLVED** (Critical flaw) | session_id format mismatch (32 hex chars vs 16 raw bytes); FFI function doesn't exist; recorder not created in C++ |
| F3 | Tick-range matching not operationalized | High — PARTIAL | **RESOLVED** (outcome_digest=0, terminal=Unknown) | **RESOLVED** | Correctly fails `is_verified()` conditions 3 and 4 |
| F4 | Multi-event digest serialization not specified | High — PARTIAL | **RESOLVED** (exact byte format) | **UNRESOLVED** (Critical flaw) | `OutcomeEvent::encode()` is raw packed memory copy; architecture-dependent; big-endian count mixed with native-endian fields |
| F5 | Round outcome attribution boundary unclear | Medium — PARTIAL | **RESOLVED** (terminal context only) | **RESOLVED** | `is_verified()` requires obs digests which round outcomes don't provide |

---

## 2. Detailed Finding Analysis

### F1 — Tick Identity and MAX_GAP

**Verified facts from source:**

| Claim | Source | Status |
|-------|--------|--------|
| `metrics.tick` always increments at `arena_capture_step()` | `observation.cpp:333` (`++metrics.tick`) | **Verified** |
| `capture_from_game()` may be skipped by sampling guard | `observation.cpp:335` (`if (metrics.sampled && ...) return;`) | **Verified** |
| `metrics.round_tick` increments at `arena_capture_step()` | `observation.cpp:334` (`++metrics.round_tick`) | **Verified** |
| `metrics.round_tick` resets to 0 at `arena_capture_round()` | `observation.cpp:322` (`metrics.round_tick = 0`) | **Verified** |
| `metrics.generation` increments at `arena_capture_round()` | `observation.cpp:320` (`++metrics.generation`) | **Verified** |
| `obs.capture_tick = metrics.tick` in `capture_from_game()` | `observation.cpp:134` | **Verified** |
| `obs.generation = metrics.generation` in `capture_from_game()` | `observation.cpp:133` | **Verified** |

**Design assessment:**

The Step 7B design correctly distinguishes three concepts:
- **Simulation tick identity:** `metrics.tick` (strictly increasing counter)
- **Observation capture sequence:** The ordered sequence of observations actually produced by `capture_from_game()`
- **Observation sampling intervals:** The 0.05-second window that may cause `capture_from_game()` to be skipped

The revised rule replaces `s_{t+1}.capture_tick == s_t.capture_tick + 1` with:
1. Same generation
2. Strictly increasing (`s_{t+1}.capture_tick > s_t.capture_tick`)
3. Maximum gap bound (`s_{t+1}.capture_tick - s_t.capture_tick <= MAX_GAP` where `MAX_GAP = 3`)

**MAX_GAP = 3 is NOT verified:**

The design derives MAX_GAP = 3 from:
- Sampling window = 0.05 seconds
- Typical simulation rate = ~60 Hz (1 tick ≈ 16.67ms)
- Maximum ticks skipped = ceil(0.05 / 0.01667) = 3 ticks

**This is an assumption, not a verified constant.** The actual tick frequency is not fixed at 60 Hz. Under variable frame rates, simulation pauses, or dropped captures, more than 3 ticks could be skipped between observations. The design does not specify:
- How to determine the actual tick frequency at runtime
- How to adjust MAX_GAP for different execution conditions
- What happens when a gap exceeds MAX_GAP (transition rejected as truncated — this is correct, but the threshold itself is unverified)

**Tick gap as matching constraint (not causality):** Correctly specified. A tick gap does not establish causality; it only permits matching. The `is_verified()` conditions remain unchanged and must all be met independently.

**Disposition: PARTIALLY RESOLVED** — The rule structure is correct, but MAX_GAP = 3 is an unverified assumption that may not hold under variable execution conditions.

---

### F2 — Session ID Propagation

**Critical format mismatch found:**

| Component | Format | Size | Source |
|-----------|--------|------|--------|
| Rust `session_id` | Hex-encoded ASCII string | 32 characters | `route_provenance.rs:65`: `hex(&Sha256::digest(seed.as_bytes())[..16])` |
| `TransitionLinkRecord.session_id` | Raw byte array `[u8; 16]` | 16 bytes | `transition_link_record.rs:77` (offset 8, size 16) |
| Step 7B `g_transition_link_session_id` | Raw byte array `[u8; 16]` | 16 bytes | Step 7B Section 3.1 |
| Step 7B `arena_transition_link_set_session_id()` | `len: u32` check `!= 16` | Rejects != 16 | Step 7B Section 3.2 |

**The mismatch:** `hex(&Sha256::digest(seed.as_bytes())[..16])` takes the first 16 bytes of a SHA-256 digest and hex-encodes them, producing a **32-character ASCII string** (e.g., `"a1b2c3d4e5f6a7b8..."`). This 32-character string cannot fit into a 16-byte array, and the `len != 16` check would reject it if the full 32 characters were passed.

**No conversion mechanism is specified.** The design does not state:
- Whether the hex string should be decoded to 16 raw bytes before passing to C++
- Whether the C++ side should store the 32-character hex string instead
- How the C++ hooks would format the session_id for the `TransitionLinkRecord.session_id` field (which expects 16 raw bytes)

**FFI function does not exist:**

```rust
// grep confirms: No matches found for 'set_session_id' or 'arena_transition_link_set' in lib.rs
```

The `arena_transition_link_set_session_id()` function proposed in Step 7B Section 3.2 does **not exist** in the current codebase.

**Recorder not created in C++:**

`observation.cpp:268-276` (`arena_capture_begin()`) creates:
- `route_recorder` via `arena_route_record_begin()`
- `g_transition_recorder` via `arena_transition_begin()`
- `g_outcome_recorder` via `arena_outcome_begin()`

It does **not** create `g_transition_link_recorder`, which Step 7B Section 7.2 proposes.

**arena_observation.h does not declare `g_transition_link_recorder`:**

```cpp
// arena_observation.h:117
extern TransitionRecorder *g_transition_recorder;
// arena_observation.h:124
extern OutcomeRecorder *g_outcome_recorder;
// No declaration for g_transition_link_recorder
```

**Thread safety assessment:**

The design correctly identifies that `metrics` is single-threaded within the capture path. However, `g_transition_link_session_id` would be:
- **Written** by Rust via `arena_transition_link_set_session_id()` FFI call from `arena_transition_link_begin()`
- **Read** by C++ capture hooks (`gCycleMovement::DoTurn`, `TimestepCore`, `EdgeIsDangerous`, `gGame` round-end)

The write happens at `arena_capture_begin()` time (when `arena_transition_link_begin()` is called from observation.cpp:272), before any capture hooks fire. Within the single-threaded capture path, there is no concurrent read/write race. **However**, the design does not specify:
- What happens if `arena_transition_link_begin()` is called multiple times (session replacement racing with active capture)
- Whether the global is protected against re-entrant calls
- What happens if `arena_capture_finish()` does not call `arena_transition_link_destroy()` (currently it does not — observation.cpp:389-394 only handles `g_transition_recorder`)

**Failure behavior:**

| Scenario | Design Handling | Source Verification |
|----------|-----------------|---------------------|
| `session_id` not set (global all zeros) | Hook pushes record with `session_id = [0; 16]` | Step 7B Section 3.7 |
| `arena_transition_link_begin()` fails | Returns null pointer | Step 7B Section 3.7 |
| `len != 16` | No-op; global remains zeros | Step 7B Section 3.7 |
| Multiple `begin()` calls | Second call overwrites global | Step 7B Section 3.7 |

**The format mismatch means the "no-op" case would always trigger** if the Rust hex string (32 chars) is passed with len=32, since `len != 16` would reject it. This means `g_transition_link_session_id` would remain all zeros, and cross-session linkage would be permanently degraded.

**Disposition: UNRESOLVED (Critical flaw)** — session_id format mismatch (32 hex chars vs 16 raw bytes) with no conversion mechanism; FFI function does not exist; recorder not created in C++; thread safety not fully specified.

---

### F3 — Tick-Range Matching

**Verified facts from source:**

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

**Design assessment:**

Step 7B Section 4.2 correctly specifies that tick-range matches produce:
- `outcome_digest = 0`
- `terminal = Unknown(2)`

Since `terminal = Unknown(2)` fails condition 4 (`terminal != Unknown`), and `outcome_digest = 0` does not directly affect `is_verified()` (which checks `post_obs_digest`, not `outcome_digest`), the critical protection is condition 4. A tick-range match cannot produce `terminal != Unknown`, so it cannot produce a verified transition.

**However**, the design does not specify:
- How the implementation enforces `terminal = Unknown(2)` for tick-range matches (this is an implementation detail)
- Whether tick-range matches could accidentally set `terminal` from some other source
- How the implementation distinguishes "exact tick match" from "tick-range match" in the offline linkage code

**Disposition: RESOLVED** — The design correctly specifies that tick-range matches cannot produce verified transitions. The `is_verified()` conditions provide the necessary enforcement.

---

### F4 — Multi-Event Digest Serialization

**Critical architecture-dependence found:**

`OutcomeEvent::encode()` at `outcome_record.rs:280-287`:
```rust
pub fn encode(&self) -> [u8; RECORD_SIZE] {
    let mut out = [0u8; RECORD_SIZE];
    let bytes = unsafe {
        std::slice::from_raw_parts(self as *const OutcomeEvent as *const u8, RECORD_SIZE)
    };
    out.copy_from_slice(bytes);
    out
}
```

This does a **raw memory copy** of the `#[repr(C, packed)]` struct. This means:
- All padding bytes are included (indeterminate values)
- Multi-byte integers use **native endianness** (little-endian on x86, big-endian on some architectures)
- `f32` fields (`death_position_x`, `death_position_y` at offsets 62 and 66) use native floating-point representation

**Step 7B design Section 5.4 states:**
> "All multi-byte integers in the combined format use big-endian (network byte order): Event count: big-endian u16. All fields within each OutcomeEvent use their native packed encoding."

**This is internally inconsistent:** The event count is big-endian, but the event fields are native-endian. This means:
- On little-endian systems: count is big-endian, event integers are little-endian
- On big-endian systems: count is big-endian, event integers are big-endian
- The same set of events produces different digests on different architectures

**Additional issues:**
- `f32` fields have no defined canonical serialization — IEEE-754 bit representation varies (though rare, some architectures use different floating-point formats)
- Padding bytes in the packed struct may contain indeterminate values, making deduplication ("Identical events (all 92 bytes equal) are deduplicated") unreliable
- No canonical field-level serialization is specified (e.g., no specification of how each `OutcomeEvent` field should be serialized)

**Disposition: UNRESOLVED (Critical flaw)** — The combined digest cannot be deterministically reproduced across architectures due to native-endian event fields, indeterminate padding bytes, and undefined `f32` serialization.

---

### F5 — Round Outcome Attribution

**Verified facts from source:**

`OutcomeEvent` event types at `outcome_record.rs:33-51`:
- `0` Collision, `1` Elimination, `2` RoundWon, `3` RoundLost, `4` RoundDraw, `5` RoundEndedUnknown, `6` SessionInterrupted

`gGame.cpp:3968-3999` pushes RoundWon/RoundLost/RoundDraw/RoundEndedUnknown events for each alive player at round end.

**Design assessment:**

Step 7B Section 6 correctly specifies that round outcomes are terminal context only:
- Round outcomes set `terminal` but never produce `outcome_digest != 0`
- Round outcomes do not satisfy `pre_obs_digest != 0` or `post_obs_digest != 0`
- Round outcomes alone cannot satisfy `is_verified()` conditions 2 and 3

**Verification:** Since `is_verified()` requires `pre_obs_digest != 0` AND `post_obs_digest != 0` (conditions 2 and 3), and round outcomes do not provide observation digests, round outcomes can never independently produce a verified transition. This is correctly specified.

**However**, the design does not specify:
- How round outcomes interact with exact tick match outcomes (which takes precedence for `terminal`?)
- Whether round outcomes should set `terminal` only if no exact tick match outcome exists
- How to handle conflicting round outcomes for the same player (e.g., RoundWon and RoundLost for different teams)

**Disposition: RESOLVED** — Round outcomes are correctly scoped as terminal context only. They cannot produce verified transitions by themselves.

---

## 3. Additional Findings

### F6 — `arena_transition_link_set_session_id()` Does Not Exist (Critical)

**Source evidence:**
- `grep` of `lib.rs` confirms no matches for `set_session_id` or `arena_transition_link_set`
- `arena_transition_link_begin()` at `lib.rs:349-373` does not call any session_id setter
- `TransitionLinkRecorder::start()` at `transition_link_recorder.rs:68-81` generates `session_id` from `CaptureStart::now()` but does not propagate it to C++

**Impact:** The proposed session_id propagation mechanism cannot be implemented without adding this FFI function.

### F7 — `g_transition_link_recorder` Not Declared or Created (Critical)

**Source evidence:**
- `arena_observation.h:117` declares `g_transition_recorder`, `arena_observation.h:124` declares `g_outcome_recorder` — no `g_transition_link_recorder`
- `observation.cpp:268-276` (`arena_capture_begin()`) creates `g_transition_recorder` and `g_outcome_recorder` but not `g_transition_link_recorder`
- `observation.cpp:389-394` (`arena_capture_finish()`) destroys `g_transition_recorder` but not `g_transition_link_recorder`

**Impact:** The C++ capture hooks cannot access a transition-link recorder, and the session lifecycle is not wired up.

### F8 — Pending-Turn Timing Unresolved (from Step 7A)

**Source evidence:**
- `gCycleMovement.cpp:3627-3639`: `pendingTurns` queue stores turns that fail timing constraint
- `gCycleMovement.cpp:3585`: `dirDrive = nextDirDrive` at the definitive application point
- The capture hook fires at `DoTurn:return true` (application time), not input receipt time

**Impact:** A transition record at tick T may correspond to an input received at tick T-1 or earlier. Step 7B does not address this.

---

## 4. Cross-Checks

### 4.1 `is_verified()` Conditions Against Implementation

| Condition | Field | Implementation | Status |
|-----------|-------|---------------|--------|
| 1 | `executed_turn != i32::MIN` | `transition_link_record.rs:148` | **Verified** |
| 2 | `pre_obs_digest != 0` | `transition_link_record.rs:149` | **Verified** |
| 3 | `post_obs_digest != 0` | `transition_link_record.rs:150` | **Verified** |
| 4 | `terminal != Unknown(2)` | `transition_link_record.rs:151` | **Verified** |
| 5 | `truncated == 0` | `transition_link_record.rs:152` | **Verified** |

All five conditions are correctly implemented. No transition can be verified without actual observation digests and known terminal status.

### 4.2 Matching Key Uniqueness

| Component | Uniqueness | Gaps |
|-----------|------------|------|
| `session_id` | 16 bytes raw (from SHA-256 prefix) | Format mismatch with Rust's 32-char hex string |
| `episode_id` | `metrics.generation` | Always 0 in current C++ hooks |
| `round_number` | `metrics.generation` | Always 0 in current C++ hooks |
| `capture_tick` | `metrics.tick` | Always 0 in current C++ hooks; gaps possible due to sampling |
| `player_id` | `player->ID()` / `Player()->GetNetID()` | Stable within session |

**Cross-session uniqueness:** Without correct session_id propagation (F6), cross-session linkage is impossible.

### 4.3 Duplicate, Missing, Delayed, Out-of-Order Records

| Scenario | Design Handling | Status |
|----------|-----------------|--------|
| Duplicate transition | Rejected, counted as duplicate | **Resolved in design** |
| Missing `s_t` | Transition not created | **Resolved in design** |
| Missing `s_{t+1}` | `truncated=1`, not verified | **Resolved in design** |
| Delayed turn (pending) | Not addressed | **Unresolved (F8)** |
| Out-of-order transition | Rejected | **Resolved in design** |

### 4.4 ABI and Compatibility

| Component | Status | Verification |
|-----------|--------|--------------|
| Observation ABI v2 | Unchanged | `arena_observation.h:11` — `ARENA_OBSERVATION_ABI_VERSION == 2` |
| TRANSV01 | Unchanged | `transition_record.rs:22` — 112 bytes, `TRANSV01` magic |
| OUTCOMV01 | Unchanged | `outcome_record.rs:17` — 92 bytes, `OUTCOMV01` magic |
| ARNROU01 | Unchanged | `b"ARNROU01"` magic |
| ARNREP02 | Unchanged | `b"ARNREP02"` magic |
| Existing FFI entry points | Unchanged | `lib.rs` — all signatures preserved |
| TRANSL01 | Additive | `transition_link_record.rs:20` — new 96-byte record type |

**Compatibility is preserved.** All changes proposed in Step 7B are additive.

---

## 5. Separation of Verified Facts, Design Assumptions, and Unresolved Questions

### Verified Facts (source-verified)

1. `metrics.tick` always increments at `observation.cpp:333`
2. `capture_from_game()` may be skipped by sampling guard at `observation.cpp:335`
3. `TransitionLinkRecord::is_verified()` requires all 5 conditions at `transition_link_record.rs:147-153`
4. `OutcomeEvent::encode()` does raw memory copy at `outcome_record.rs:280-287`
5. `session_id` is hex-encoded 32-char string at `route_provenance.rs:65`
6. `arena_transition_link_set_session_id()` does NOT exist in `lib.rs`
7. `g_transition_link_recorder` is NOT declared in `arena_observation.h`
8. `arena_capture_begin()` does NOT create `g_transition_link_recorder` at `observation.cpp:268-276`

### Design Assumptions (not source-verified)

1. MAX_GAP = 3 is sufficient for all execution conditions (assumes ~60Hz, no pauses)
2. `g_transition_link_session_id` global can be safely written by Rust FFI before any C++ hooks fire
3. Only one active capture session at a time
4. Big-endian count + native-endian event fields is acceptable for digest reproducibility

### Unresolved Questions

1. How to convert Rust's 32-char hex `session_id` to 16 raw bytes for C++?
2. What happens when `metrics.tick` overflows u64?
3. How are pending turns linked to their original input tick?
4. Should MAX_GAP be configurable or compile-time constant?
5. How to serialize `OutcomeEvent` fields canonically for cross-architecture digest reproducibility?
6. What happens if `arena_capture_finish()` doesn't call `arena_transition_link_destroy()`?

---

## 6. Finding-by-Finding Disposition Summary

| # | Finding | Severity | Step 7A | Step 7B Claim | Step 7C Re-Audit |
|---|---------|----------|---------|---------------|------------------|
| F1 | Tick continuity / MAX_GAP | Critical | UNRESOLVED | RESOLVED | **PARTIALLY RESOLVED** — MAX_GAP=3 unverified assumption |
| F2 | Session ID propagation | Critical | UNRESOLVED | RESOLVED | **UNRESOLVED** — format mismatch (32 hex chars vs 16 bytes); FFI function missing; recorder not created |
| F3 | Tick-range matching | High | PARTIAL | RESOLVED | **RESOLVED** — correctly fails `is_verified()` |
| F4 | Multi-event digest serialization | High | PARTIAL | RESOLVED | **UNRESOLVED** — architecture-dependent; big-endian count + native-endian fields; indeterminate padding |
| F5 | Round outcome attribution | Medium | PARTIAL | RESOLVED | **RESOLVED** — terminal context only, cannot verify alone |

### Additional Findings

| # | Finding | Severity | Disposition |
|---|---------|----------|-------------|
| F6 | `arena_transition_link_set_session_id()` FFI function does not exist | Critical | **UNRESOLVED** — required for session_id propagation |
| F7 | `g_transition_link_recorder` not declared or created | Critical | **UNRESOLVED** — required for recorder lifecycle |
| F8 | Pending-turn timing not addressed | Medium | **UNRESOLVED** — from Step 7A, still open |

---

## 7. Final Acceptance Decision

**NOT ACCEPTED**

The Step 7B remediation contains two critical design flaws:

1. **session_id format mismatch (Critical):** Rust generates a 32-character hex-encoded session_id string, but Step 7B proposes a 16-byte raw array with a `len != 16` rejection check. No conversion mechanism is specified. The required FFI function `arena_transition_link_set_session_id()` does not exist in the codebase.

2. **Multi-event digest serialization not architecture-independent (Critical):** `OutcomeEvent::encode()` performs a raw memory copy of a `#[repr(C, packed)]` struct containing `f32` fields and indeterminate padding bytes. Combining this with a big-endian u16 count produces architecture-dependent digests that cannot be reproduced across platforms.

Additionally, `g_transition_link_recorder` is not declared or created in the C++ codebase, and pending-turn timing remains unaddressed.

**Step 8 implementation planning is NOT authorized.** The design must be revised to address all critical flaws before re-audit.

---

## 8. Required Remediation Before Re-Audit

| # | Issue | Required Action |
|---|-------|-----------------|
| 1 | session_id format mismatch | Define whether session_id is stored as 32-char hex string or 16 raw bytes in C++; specify conversion mechanism; implement `arena_transition_link_set_session_id()` |
| 2 | Digest serialization not canonical | Specify field-level canonical serialization for `OutcomeEvent` (fixed endianness, no padding, explicit `f32` bit representation); use consistent endianness for all fields |
| 3 | `g_transition_link_recorder` missing | Declare in `arena_observation.h`; create in `arena_capture_begin()`; destroy in `arena_capture_finish()` |
| 4 | MAX_GAP unverified | Either make MAX_GAP configurable at runtime, or derive from actual measured tick frequency |
| 5 | Pending-turn timing | Specify how pending turns (applied later than received) are linked to observations |

---

## 9. Document Updates

The Phase 7 plan and ROADMAP should be updated only to record this audit result:

- `docs/phase7-rl-self-play-plan.md`: Note that Stage 3 Step 7B remediation was re-audited and found NOT ACCEPTED; critical flaws in session_id propagation and digest serialization must be resolved
- `ROADMAP.md`: Same annotation

No changes to implementation code are authorized by this audit.

---

## Deliverable

**`docs/phase7-stage3-step7c-independent-design-reaudit.md`** — this document

**Decision: NOT ACCEPTED** — Two critical design flaws (session_id format mismatch, digest serialization not architecture-independent) plus three additional unresolved findings (FFI function missing, recorder not created, MAX_GAP unverified) must be resolved before the design can be accepted.
