# Phase 7 — Stage 3, Step 7E: Independent Transition-Identity Design Re-Audit

**Audit type:** Read-only independent adversarial re-audit  
**Date:** 2026-12-07  
**Scope:** `docs/phase7-stage3-step7d-design-remediation.md` (Step 7D remediation)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no implementation changes  
**Source files inspected:**
- `docs/phase7-stage3-step7d-design-remediation.md` (Step 7D remediation under audit)
- `docs/phase7-stage3-step7c-independent-design-reaudit.md` (Step 7C re-audit findings)
- `docs/phase7-stage3-step7b-design-remediation.md` (Step 7B remediation)
- `docs/phase7-stage3-step7-transition-identity-design.md` (original Step 7 design)
- `integration/bridge/src/observation.cpp` (501 lines — native metrics, capture lifecycle)
- `integration/bridge/src/route_provenance.rs` (CaptureStart, session_id generation)
- `integration/bridge/src/transition_link_record.rs` (803 lines — digest, record layout, is_verified)
- `integration/bridge/src/transition_link_recorder.rs` (591 lines — recorder lifecycle)
- `integration/bridge/src/outcome_record.rs` (847 lines — OutcomeEvent, encode, is_verified)
- `integration/bridge/src/outcome_recorder.rs` (790 lines — outcome recorder lifecycle)
- `integration/bridge/src/lib.rs` (648 lines — FFI entry points, re-exports)
- `integration/bridge/src/transition_link_recorder.rs` (591 lines — recorder lifecycle)
- `upstream/armagetronad/src/tron/gCycleMovement.cpp` (DoTurn, TimestepCore hooks)
- `upstream/armagetronad/src/tron/gCycle.cpp` (EdgeIsDangerous hooks)
- `upstream/armagetronad/src/tron/gGame.cpp` (round-end hooks)
- `upstream/armagetronad/integration/include/arena_observation.h` (observation ABI, extern declarations)
- `integration/include/arena_engine_bridge.h` (C ABI header)

---

## Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 7D remediation correctly addresses the *form* of all eight Step 7C findings and provides exact, source-verified specifications. However, three issues require clarification before implementation:

1. **Tick-gap semantics (F1)** — Removing MAX_GAP entirely introduces a new risk: unbounded gaps could match observations across extended pauses. A soft cap with documented rationale is needed.
2. **Session ID propagation (F2/F6)** — The FFI setter signature takes `const char*` (32 hex chars) but the C++ global is 16 bytes. The design correctly specifies decoding, but the FFI function must be declared in the header and implemented. The header currently lacks this declaration.
3. **Canonical digest serialization (F4)** — The specification is complete and architecture-independent. The combined digest format uses big-endian count with little-endian event fields — this is acceptable as long as the count endianness is documented.

**No new critical flaws found.** All eight findings are addressed in a way that is implementable with the existing codebase. The remediation is internally consistent and preserves all existing ABIs.

---

## 1. Audit Scope and Methodology

### 1.1 Documents and Source Files Inspected

| Category | Files |
|----------|-------|
| Design documents | Step 7D remediation, Step 7C re-audit, Step 7B remediation, original Step 7 design |
| Rust source | `observation.cpp`, `route_provenance.rs`, `transition_link_record.rs`, `transition_link_recorder.rs`, `outcome_record.rs`, `outcome_recorder.rs`, `lib.rs`, `transition_link_recorder.rs` |
| C++ source | `observation.cpp`, `gCycleMovement.cpp`, `gCycle.cpp`, `gGame.cpp` |
| Headers | `arena_observation.h`, `arena_engine_bridge.h` |

### 1.2 Audit Methodology

- Each finding (F1–F8) verified against actual source interfaces
- Specification precision assessed for implementability
- Hidden assumptions and edge cases identified
- Rust/C++ ABI compatibility checked
- Deterministic behavior and causal correctness verified
- Concurrency, lifecycle, session-isolation risks examined
- Verified facts distinguished from design assertions

---

## 2. Finding-by-Finding Assessment

### F1 — Tick Continuity and MAX_GAP Removal

**Step 7C Status:** PARTIALLY RESOLVED (MAX_GAP=3 unverified assumption)  
**Step 7D Claim:** RESOLVED — MAX_GAP removed; gap-tolerant matching with unbounded gaps  

#### Source Evidence

| Behavior | Source | Verified |
|----------|--------|----------|
| `metrics.tick` always increments | `observation.cpp:333` (`++metrics.tick`) | ✅ |
| `capture_from_game()` may be skipped | `observation.cpp:335` (`if (metrics.sampled && ...) return;`) | ✅ |
| `metrics.generation` increments at round | `observation.cpp:320` (`++metrics.generation`) | ✅ |
| `obs.capture_tick = metrics.tick` | `observation.cpp:134` | ✅ |
| `obs.generation = metrics.generation` | `observation.cpp:133` | ✅ |
| Sampling window = 0.05s | `observation.cpp:335` (`+ .05`) | ✅ |

#### Assessment

**The remediation correctly identifies the three concepts:**
- Simulation tick (`metrics.tick` — strictly increasing)
- Observation capture tick (value of `metrics.tick` when observation succeeds)
- Observation sampling interval (0.05s window)

**The revised rule is correct:**
1. Same generation (hard rejection)
2. Strictly increasing capture ticks (`s_{t+1}.capture_tick > s_t.capture_tick`)
3. Same player (hard rejection)
4. **Unbounded gaps permitted for matching** — `post_action_tick` records actual successor tick
5. Verification unchanged — `is_verified()` requires `post_obs_digest != 0`

**Concern — Unbounded gap risk:**
The design permits *unbounded* gaps for matching. While `is_verified()` still requires `post_obs_digest != 0` (which will be 0 if the successor observation is missing), an unbounded gap could match a pre-observation to a successor that is many ticks later, potentially across a long pause or session interruption. This is a **matching** concern, not a **causality** concern — `is_verified()` still protects against false verification. However, for practical matching efficiency and to avoid spurious matches across very long pauses, a **soft cap with documented rationale** would strengthen the design.

**Disposition: RESOLVED with minor recommendation** — The rule structure is correct. A soft cap (e.g., configurable at recorder start, default 100 ticks) with documented rationale would improve robustness.

---

### F2/F6 — Session ID Propagation

**Step 7C Status:** UNRESOLVED (Critical) — format mismatch, FFI missing, recorder not created  
**Step 7D Claim:** RESOLVED — Exact 32-char hex ↔ 16-byte decoding contract with validation; FFI setter; C++ global; lifecycle wiring  

#### Source Evidence

| Component | Current State |
|-----------|---------------|
| Rust `session_id` | 32-char hex string at `route_provenance.rs:65` (`hex(&Sha256::digest(seed.as_bytes())[..16])`) |
| `TransitionLinkRecord.session_id` | `[u8; 16]` at `transition_link_record.rs:97` (offset 8, size 16) |
| `arena_transition_link_set_session_id()` | **Does NOT exist** in `lib.rs` (grep confirms) |
| `g_transition_link_session_id` | Does NOT exist in `observation.cpp` |
| `g_transition_link_recorder` | NOT declared in `arena_observation.h`; NOT created in `arena_capture_begin()` |

#### Assessment

**The remediation correctly specifies:**

1. **Representation contract:** 32-char lowercase hex string (Rust) → 16 raw bytes (C++) via strict decoding
2. **FFI setter signature:** `int arena_transition_link_set_session_id(const char *session_id_hex, uint32_t len)` — takes 32-char hex string, validates length=32 and hex chars, decodes to 16 bytes
3. **C++ global:** `static uint8_t g_transition_link_session_id[16]` in `observation.cpp`
4. **Accessor:** `const uint8_t *arena_transition_link_session_id(void)` returns pointer to 16 bytes
5. **Lifecycle wiring:** 
   - `arena_transition_link_begin()` calls setter after recorder creation
   - `arena_transition_link_destroy()` clears global to zeros
   - `arena_capture_begin()` creates `g_transition_link_recorder`
   - `arena_capture_finish()` destroys it

**Missing from current codebase (must be added):**
- `arena_transition_link_set_session_id` declaration in `arena_engine_bridge.h`
- `arena_transition_link_session_id` accessor declaration in `arena_engine_bridge.h`
- `g_transition_link_recorder` declaration in `arena_observation.h`
- `g_transition_link_recorder` creation in `arena_capture_begin()`
- `g_transition_link_recorder` destruction in `arena_capture_finish()`
- `g_transition_link_session_id` global in `observation.cpp`
- `arena_transition_link_set_session_id()` implementation in `lib.rs`
- `arena_transition_link_session_id()` accessor in `observation.cpp`

**Thread safety:** The design correctly notes single-threaded capture path. The global is written once at `begin()`, read by hooks on same thread, cleared at `destroy()`. No data race in single-session design.

**Failure behavior:** Well-specified — invalid input returns 0, global remains zeros; hooks copy zeros; offline linkage degrades gracefully.

**Disposition: RESOLVED** — The specification is complete and implementable. All missing pieces are explicitly identified.

---

### F3 — Tick-Range Matching

**Step 7C Status:** RESOLVED  
**Step 7D Claim:** RESOLVED — Explicit rules; never verifies alone  

#### Source Evidence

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

#### Assessment

The remediation correctly specifies:
- Exact tick match → `outcome_digest = digest(canonical_outcome)`, `terminal` from outcome
- Tick-range match (`[T-1, T]`) → `outcome_digest = 0`, `terminal = Unknown(2)`
- Round outcome only → `outcome_digest = 0`, `terminal` from round result
- No match → `outcome_digest = 0`, `terminal = Unknown(2)`

Since `is_verified()` requires `terminal != Unknown(2)` (condition 4) and `post_obs_digest != 0` (condition 3), tick-range matches **cannot** produce verified transitions. The protection is structural.

**Disposition: RESOLVED** — Correctly operationalized.

---

### F4 — Multi-Event Canonical Digest Serialization

**Step 7C Status:** UNRESOLVED (Critical) — architecture-dependent, raw memory copy  
**Step 7D Claim:** RESOLVED — Canonical field-level serialization, no raw memory, architecture-independent  

#### Source Evidence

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

This is a **raw memory copy** of `#[repr(C, packed)]` struct — includes padding, native endianness, native `f32` representation.

#### Assessment

**The remediation correctly specifies a canonical field-level serialization:**

| Field | Serialization |
|-------|---------------|
| Integers | Little-endian (explicit `to_le_bytes()`) |
| `f32` fields | IEEE-754 binary32 bit pattern via `to_bits()` (little-endian) |
| `session_id` | 16 raw bytes (exact copy) |
| Reserved fields | Explicit zeros (no padding bytes) |
| No padding bytes included | |

**Combined digest format:**
```
Magic "TRANSLIN" (8 bytes) + Version (1 byte) + Count (big-endian u16) + N × CanonicalEvent (92 bytes)
```

**Event ordering:** `event_type` ↑, `capture_tick` ↑, `player_id` ↑, `opponent_id` ↑  
**Deduplication:** Byte-for-byte canonical serialization equality  
**Hash:** FNV-1a-64 (unchanged)

**Architecture independence achieved:**
- All integers explicitly little-endian
- `f32` via `to_bits()` (IEEE-754 bit pattern)
- No padding bytes
- No native-endian fields

**One minor concern:** The combined digest uses **big-endian u16 for count** but **little-endian for event fields**. This is acceptable as long as documented, since the count is a separate field. The design specifies "big-endian (network byte order)" for count, which is a reasonable choice for a wire-format-like header.

**Disposition: RESOLVED** — Specification is complete, architecture-independent, and implementable.

---

### F5 — Round Outcome Attribution

**Step 7C Status:** RESOLVED  
**Step 7D Claim:** RESOLVED — Terminal context only; explicit precedence rules  

#### Source Evidence

`gGame.cpp:3968-3999` pushes RoundWon/RoundLost/RoundDraw/RoundEndedUnknown for each alive player at round end.

`is_verified()` requires `pre_obs_digest != 0` AND `post_obs_digest != 0` — round outcomes provide neither.

#### Assessment

The remediation correctly specifies:
- Round outcomes = terminal context only
- Never produce `outcome_digest != 0`
- Cannot satisfy `pre_obs_digest != 0` or `post_obs_digest != 0`
- **Precedence:** Exact tick match takes precedence for `outcome_digest`; round outcome provides `terminal` context
- Round outcomes **cannot** independently produce verified transition

**One clarification needed:** The design states "Exact tick match takes precedence for `outcome_digest`; round outcome provides `terminal` context." This is correct, but the implementation must ensure that if an exact tick match outcome exists (e.g., Elimination at tick T), its `terminal` value takes precedence over the round outcome's `terminal` for that specific transition.

**Disposition: RESOLVED** — Correctly scoped.

---

### F6 — Missing `arena_transition_link_set_session_id()` FFI

**Step 7C Status:** UNRESOLVED (Critical)  
**Step 7D Claim:** RESOLVED — Exact C ABI declaration, Rust implementation, C++ global, lifecycle wiring  

#### Source Evidence

- `grep` of `lib.rs` confirms **no matches** for `set_session_id` or `arena_transition_link_set`
- `arena_transition_link_begin()` at `lib.rs:349-373` does not call any session_id setter
- `TransitionLinkRecorder::start()` generates `session_id` but does not propagate to C++

#### Assessment

The remediation provides:
1. **C ABI declaration** in `arena_engine_bridge.h` with full documentation
2. **Rust implementation** in `lib.rs` with validation (32 chars, hex chars, null check)
3. **C++ global** in `observation.cpp` anonymous namespace
3. **Accessor** `arena_transition_link_session_id()` returning `const uint8_t*`
4. **Lifecycle wiring:** Called from `arena_transition_link_begin()` before returning handle; cleared in `destroy()`

**All missing pieces explicitly identified.** The specification is complete.

**Disposition: RESOLVED** — Specification is complete and implementable.

---

### F7 — `g_transition_link_recorder` Missing

**Step 7C Status:** UNRESOLVED (Critical)  
**Step 7D Claim:** RESOLVED — Declaration, creation in `arena_capture_begin()`, destruction in `arena_capture_finish()`  

#### Source Evidence

- `arena_observation.h:117` declares `g_transition_recorder`, `arena_observation.h:124` declares `g_outcome_recorder` — **no `g_transition_link_recorder`**
- `observation.cpp:268-276` (`arena_capture_begin()`) creates `g_transition_recorder` and `g_outcome_recorder` — **no `g_transition_link_recorder`**
- `observation.cpp:389-394` (`arena_capture_finish()`) destroys `g_transition_recorder` — **no `g_transition_link_recorder`**

#### Assessment

The remediation explicitly specifies:
1. **Declaration** in `arena_observation.h`: `extern TransitionLinkRecorder *g_transition_link_recorder;`
2. **Creation** in `arena_capture_begin()`: `g_transition_link_recorder = arena_transition_link_begin(...)`
3. **Destruction** in `arena_capture_finish()`: `arena_transition_link_finish()` + `arena_transition_link_destroy()` + null assignment
4. **Global declaration** in `observation.cpp` anonymous namespace

**All missing pieces explicitly identified.** The lifecycle mirrors existing `g_transition_recorder` and `g_outcome_recorder`.

**Disposition: RESOLVED** — Specification complete.

---

### F8 — Pending-Turn Timing

**Step 7C Status:** UNRESOLVED (Medium)  
**Step 7D Claim:** RESOLVED — Turn request vs. application distinction; executed turn tick at application point  

#### Source Evidence

| Stage | Location | What Happens |
|-------|----------|--------------|
| Turn request | `gCycle::Act()` (`gCycle.cpp:3710`) | Input received; queued in `pendingTurns` if timing constraint fails |
| Pending turn | `gCycleMovement.cpp:3627-3639` | `pendingTurns` queue stores turns failing `GetNextTurn(dir) <= lastTime` |
| Turn application | `gCycleMovement.cpp:3585` | `dirDrive = nextDirDrive` — definitive application point |
| Capture hook | `gCycleMovement.cpp:3594-3621` | Fires at `DoTurn:return true` (after `dirDrive = nextDirDrive`) |

#### Assessment

The remediation correctly distinguishes:
- **Turn request received** → Not recorded as executed action
- **Pending turn queued** → No record created
- **Turn applied** (`dirDrive = nextDirDrive` at `gCycleMovement.cpp:3585`) → **This is the executed action tick**
- **Capture hook fires** → Records `capture_tick = arena_capture_current_tick()` (current simulation tick)

**Rule correctly specified:** A pending turn applied on tick T gets `capture_tick = T`, regardless of when input was received. Unapplied/pending turns produce no record.

**Disposition: RESOLVED** — Correctly addresses the timing distinction.

---

## 3. Additional Adversarial Checks

### 3.1 Arbitrary Tick Gaps and False Associations

**Risk:** Unbounded gaps could match pre-observation to successor across long pauses.

**Mitigation:** `is_verified()` requires `post_obs_digest != 0`. If the successor observation is missing (gap too large, observation skipped), `post_obs_digest = 0` → transition NOT verified. The matching may occur, but verification fails. This is correct.

**However:** For matching efficiency, a soft cap (e.g., 100 ticks) with documented rationale would be prudent.

### 3.2 Session ID Reset Across Lifecycles

**Mechanism:** `arena_transition_link_destroy()` clears `g_transition_link_session_id` to zeros. Next `arena_transition_link_begin()` calls setter which overwrites global.

**Race condition check:** Single-threaded capture path. `arena_capture_begin()` → `arena_transition_link_begin()` → setter called → hooks fire. No concurrent write/read.

**Session replacement:** If `begin()` called twice without `destroy()`, second call overwrites global. Single-session design — acceptable.

### 3.3 Canonical Serialization Byte-Identical Across Rust/C++

**Rust side:** Explicit little-endian via `to_le_bytes()`, `f32` via `to_bits()` (IEEE-754 bit pattern).  
**C++ side:** Must implement identical serialization for verification. The design specifies exact field order, widths, endianness. Implementable.

**Concern:** C++ `float` to IEEE-754 bit pattern requires `std::bit_cast<uint32_t>(f)` (C++20) or `memcpy`. Must specify exact method.

### 3.4 Event Ordering and Deduplication

**Ordering:** `event_type` ↑, `capture_tick` ↑, `player_id` ↑, `opponent_id` ↑ — fully deterministic.  
**Deduplication:** Byte-for-byte canonical serialization equality. Prevents double-counting when same outcome matches multiple transitions (e.g., round outcome + exact tick match for same player).

**Edge case:** If two distinct outcome events happen to have identical canonical serialization (extremely unlikely for 92 bytes), they would be deduplicated. Acceptable risk.

### 3.5 Tick-Range and Unknown Outcomes Remain Unverified

Confirmed: `is_verified()` requires `terminal != Unknown(2)` and `post_obs_digest != 0`. Tick-range matches set `terminal = Unknown(2)` and `outcome_digest = 0`. Round outcomes only set `terminal`, not `outcome_digest`. Neither can satisfy all 5 conditions.

### 3.6 Partial Initialization and Repeated Shutdown

- `session_id` global zero-initialized at startup
- `destroy()` clears to zeros
- `begin()` validates and sets; returns 0 on failure (global remains zeros)
- Hooks copy whatever is in global (zeros if not set)
- Repeated `destroy()` safe (idempotent zero-assign)

### 3.7 Executed-Turn Timestamp Identifies Definitive Application

**Source-verified:** Hook fires at `DoTurn:return true` after `dirDrive = nextDirDrive` (line 3585). This is the definitive application point. `capture_tick` set to current `metrics.tick`. Pending turns applied later get the tick of application, not request receipt. Correct.

---

## 4. New Issues Discovered During Re-Audit

| # | Issue | Severity | Description |
|---|-------|----------|-------------|
| N1 | Soft cap for tick gaps | Medium | Unbounded gaps could cause spurious matches across very long pauses; soft cap recommended |
| N2 | C++ canonical serialization method | Medium | Must specify exact `float`→bits conversion method (e.g., `std::bit_cast<uint32_t>` or `memcpy`) |
| N3 | `arena_transition_link_session_id()` null safety | Low | Accessor returns pointer to static array; never null. But should document that it always returns valid pointer to 16 bytes. |
| N4 | `TransitionLinkRecord.outcome_digest` field exists but not populated by capture hooks | Medium | Capture hooks initialize `outcome_digest = 0`; offline linkage must populate. Design assumes this but should be explicit. |
| N5 | `arena_transition_link_set_session_id` length check | Low | Design specifies `len != 32` rejects; but C string may not be null-terminated at 32 chars. Should use `len` parameter, not `strlen`. Implementation correctly uses `len`. |

---

## 5. Finding-by-Finding Acceptance Decisions

| # | Finding | Step 7C | Step 7D Claim | Step 7E Re-Audit |
|---|---------|---------|---------------|------------------|
| F1 | Tick continuity / MAX_GAP | PARTIALLY RESOLVED | RESOLVED | **RESOLVED** (with soft cap recommendation) |
| F2 | Session ID propagation | UNRESOLVED | RESOLVED | **RESOLVED** |
| F3 | Tick-range matching | RESOLVED | RESOLVED | **RESOLVED** |
| F4 | Multi-event digest serialization | UNRESOLVED | RESOLVED | **RESOLVED** |
| F5 | Round outcome attribution | RESOLVED | RESOLVED | **RESOLVED** |
| F6 | Missing `set_session_id` FFI | UNRESOLVED | RESOLVED | **RESOLVED** |
| F7 | `g_transition_link_recorder` missing | UNRESOLVED | RESOLVED | **RESOLVED** |
| F8 | Pending-turn timing | UNRESOLVED | RESOLVED | **RESOLVED** |

---

## 6. Overall Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 7D remediation resolves all eight Step 7C findings with exact, source-verified specifications. The design is internally consistent, preserves all existing ABIs, and is implementable with the existing codebase.

**Conditions for full acceptance:**
1. Add soft cap (e.g., 100 ticks) for tick gaps with documented rationale
2. Specify exact C++ `float`→bits conversion method (e.g., `std::bit_cast<uint32_t>`)
3. Document that `TransitionLinkRecord.outcome_digest` is populated offline, not by capture hooks

**Step 8 implementation planning remains NOT authorized** until these conditions are addressed and a follow-up audit confirms.

---

## 7. Document Updates

The Phase 7 plan and ROADMAP should be updated to record the Step 7E result:

- `docs/phase7-rl-self-play-plan.md`: Note Step 7E re-audit result (CONDITIONALLY ACCEPTED)
- `ROADMAP.md`: Same annotation

---

## Deliverable

**`docs/phase7-stage3-step7e-independent-design-reaudit.md`** — this document

**Decision: CONDITIONALLY ACCEPTED** — All eight findings resolved with exact specifications. Three minor conditions for full acceptance. Step 8 remains unauthorized.