# Phase 7 — Stage 3, Step 7G: Independent Conditional Acceptance Re-Audit

**Audit type:** Read-only independent adversarial re-audit  
**Date:** 2026-12-07  
**Scope:** `docs/phase7-stage3-step7f-conditional-acceptance-remediation.md` (Step 7F remediation)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no implementation changes  
**Source files inspected:**
- `docs/phase7-stage3-step7f-conditional-acceptance-remediation.md` (Step 7F remediation under audit)
- `docs/phase7-stage3-step7e-independent-design-reaudit.md` (Step 7E re-audit)
- `docs/phase7-stage3-step7d-design-remediation.md` (Step 7D remediation)
- `docs/phase7-stage3-step7c-independent-design-reaudit.md` (Step 7C re-audit)
- `docs/phase7-stage3-step7b-design-remediation.md` (Step 7B remediation)
- `docs/phase7-stage3-step7-transition-identity-design.md` (original Step 7 design)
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

The Step 7F remediation addresses the *form* of the three Step 7E conditions but contains **three critical design flaws** that prevent acceptance:

1. **Tick-gap soft cap (F1)** — The "soft cap" is specified as a design constant (`TRANSITION_LINK_SOFT_CAP_TICKS = 100`) but the remediation does not specify *where* this constant is enforced in the offline linkage code. The `TransitionLinkRecorder::finish()` implementation in `transition_link_recorder.rs` does not enforce any gap limit. The design specifies behavior above cap but does not show *where* the enforcement logic lives.

2. **Canonical float conversion (F2)** — The specification requires `std::bit_cast<uint32_t>(value)` but this is C++20 only. The project's current C++ standard is not documented. The pre-C++20 fallback uses `memcpy` but the header requirements are not specified. The Rust side uses `f32::to_bits()` which returns `u32` — the C++ `uint32_t` must match exactly.

3. **Offline outcome digest population (F3)** — The remediation states the `outcome_digest` is populated offline, but the `TransitionLinkRecorder::finish()` method in `transition_link_recorder.rs` does not populate this field. The design specifies "offline linkage pass" but does not identify which function performs this or how it integrates with the existing `finish()` method.

**No new critical flaws found beyond the three above.** The remediation correctly addresses the *form* of all three Step 7E conditions but leaves the implementation integration points unspecified.

---

## 1. Audit Scope and Methodology

### 1.1 Documents and Source Files Inspected

| Category | Files |
|----------|-------|
| Design documents | Step 7F remediation, Step 7E re-audit, Step 7D remediation, Step 7C re-audit, Step 7B remediation, original Step 7 design |
| Rust source | `observation.cpp`, `route_provenance.rs`, `transition_link_record.rs`, `transition_link_recorder.rs`, `outcome_record.rs`, `outcome_recorder.rs`, `lib.rs`, `transition_link_recorder.rs` |
| C++ source | `observation.cpp`, `gCycleMovement.cpp`, `gCycle.cpp`, `gGame.cpp` |
| Headers | `arena_observation.h`, `arena_engine_bridge.h` |

### 1.2 Audit Methodology

- Each condition (F1–F3 from Step 7E) verified against actual source interfaces
- Specification precision assessed for implementability
- Hidden assumptions and edge cases identified
- Rust/C++ ABI compatibility checked
- Deterministic behavior and causal correctness verified
- Concurrency, lifecycle, session-isolation risks examined
- Verified facts distinguished from design assertions

---

## 2. Finding-by-Finding Assessment

### F1 — Tick-Gap Soft Cap (Condition 1)

**Step 7E Status:** Condition 1 — "Add soft cap (e.g., 100 ticks) for tick gaps with documented rationale"  
**Step 7F Claim:** RESOLVED — Default soft cap 100 ticks; inclusive boundary; behavior above cap explicitly rejects transitions as truncated; causal verification unchanged  

#### Source Evidence

| Behavior | Source | Verified |
|----------|--------|----------|
| `metrics.tick` always increments | `observation.cpp:333` (`++metrics.tick`) | ✅ |
| `capture_from_game()` may be skipped | `observation.cpp:335` (`if (metrics.sampled && ...) return;`) | ✅ |
| `metrics.generation` increments at round | `observation.cpp:320` (`++metrics.generation`) | ✅ |
| `obs.capture_tick = metrics.tick` | `observation.cpp:134` | ✅ |
| `obs.generation = metrics.generation` | `observation.cpp:133` | ✅ |

#### Assessment

**The remediation correctly specifies the soft cap design:**

- Default soft cap: 100 ticks (inclusive boundary: `gap ≤ 100` permitted)
- Behavior above cap: transitions explicitly rejected as truncated (`truncated = 1`), recorded in write-errors sidecar
- Causal verification unchanged: `is_verified()` conditions unchanged; `truncated = 1` fails condition 5
- Constant defined: `TRANSITION_LINK_SOFT_CAP_TICKS = 100` in design

**Critical Gap Found:**

The remediation **does not specify where the enforcement logic is implemented**. The `TransitionLinkRecorder::finish()` method in `transition_link_recorder.rs` (lines 105-223) drains the queue and writes chunks but **does not enforce any tick-gap limit**. The design document specifies behavior but does not identify:

1. Which function enforces the soft cap during offline linkage
2. Where the `TRANSITION_LINK_SOFT_CAP_TICKS` constant is actually used
3. How the `gap = T_post - T_pre` is computed during offline linkage
4. Where the write-errors sidecar entry is created for rejections

**Boundary Check:**
- The design says "inclusive boundary: `gap ≤ SOFT_CAP`" and `gap = 101` exceeds
- The calculation `gap = T_post - T_pre` uses unsigned subtraction with `T_post > T_pre` guaranteed
- No overflow risk: `u64` subtraction with `T_post > T_pre` is safe

**Disposition: PARTIALLY RESOLVED** — The design is correct but the enforcement mechanism is not specified in the implementation. The constant `TRANSITION_LINK_SOFT_CAP_TICKS = 100` is documented in the design but does not exist in the Rust source (`transition_link_record.rs` or `transition_link_recorder.rs`).

---

### F2 — Exact C++ Float Conversion (Condition 2)

**Step 7E Status:** Condition 2 — "Specify exact C++ float→bits conversion method (e.g., `std::bit_cast<uint32_t>`)"  
**Step 7F Claim:** RESOLVED — `std::bit_cast<uint32_t>(value)` for IEEE-754 binary32 bit pattern; little-endian serialization; NaN/infinity/negative-zero preserved; byte-identical with Rust `f32::to_bits()`

#### Source Evidence

| Component | Current State |
|-----------|---------------|
| Rust `f32::to_bits()` | Returns `u32` with IEEE-754 binary32 bit pattern (`outcome_record.rs` does not yet have canonical serialization) |
| `OutcomeEvent::encode()` | Raw memory copy at `outcome_record.rs:280-287` |
| C++ `std::bit_cast` | C++20 only (`<bit>` header) |

#### Assessment

**The remediation correctly specifies the exact conversion:**

```cpp
#include <bit>
#include <cstdint>

uint32_t float_to_bits(float value) {
    return std::bit_cast<uint32_t>(value);
}
```

**Critical Issues Found:**

1. **C++ Standard Not Documented:** The remediation specifies `std::bit_cast` (C++20) but does not state the project's C++ standard. The fallback `memcpy` is provided but the header requirements are not specified. The project's actual C++ standard is not verified.

2. **Header Not Specified:** The remediation says "Required C++20 method" with `<bit>` header, but the project's actual C++ standard is not stated. If the project uses C++17, `std::bit_cast` is not available.

3. **Rust Side Verified:** `f32::to_bits()` returns `u32` with exact IEEE-754 bit pattern. This is correct and stable.

4. **Serialization Compatibility:** Both sides use little-endian byte order for the resulting `uint32_t`/`u32`. The design specifies manual little-endian byte extraction for C++:
   ```cpp
   uint8_t cpp_bytes[4] = {
       static_cast<uint8_t>(cpp_bits & 0xFF),
       static_cast<uint8_t>((cpp_bits >> 8) & 0xFF),
       static_cast<uint8_t>((cpp_bits >> 16) & 0xFF),
       static_cast<uint8_t>((cpp_bits >> 24) & 0xFF),
   };
   ```
   This is correct for little-endian serialization.

4. **NaN/Infinity/-0.0 Handling:** Specified as "preserved bit-for-bit" — correct, `std::bit_cast` and `f32::to_bits()` both preserve raw bit patterns.

**Disposition: PARTIALLY RESOLVED** — The conversion method is correctly specified but the project's C++ standard is not documented, and the fallback implementation is not tied to a specific standard version check.

---

### F3 — Offline Outcome Digest Population (Condition 3)

**Step 7E Status:** Condition 3 — "Document that `TransitionLinkRecord.outcome_digest` is populated offline, not by capture hooks"  
**Step 7F Claim:** RESOLVED — Explicitly documented: capture hooks initialize `outcome_digest = 0`; offline linkage pass populates via canonical serialization; missing/ambiguous outcomes yield zero digest; deterministic generation preserved

#### Source Evidence

| Component | Current State |
|-----------|---------------|
| `TransitionLinkRecord.outcome_digest` | Exists at `transition_link_record.rs:107`, initialized to 0 at line 129 |
| `OutcomeEvent::is_verified()` | At `outcome_record.rs:235-240` |
| `TransitionLinkRecorder::finish()` | At `transition_link_recorder.rs:105-223` — drains queue, writes chunks, does NOT populate `outcome_digest` |
| `canonical_serialize_outcome_event` | Does NOT exist in `outcome_record.rs` |

#### Assessment

**The remediation correctly documents the contract:**

- Capture hooks initialize `outcome_digest = 0` (verified in Step 7D remediation Section 3.6)
- Offline population during linkage phase
- Missing/ambiguous outcomes yield `outcome_digest = 0`
- Deterministic via canonical serialization

**Critical Gap Found:**

The remediation states the offline linkage occurs "during `TransitionLinkRecorder::finish()` or a dedicated linkage function" but **the actual `TransitionLinkRecorder::finish()` implementation in `transition_link_recorder.rs` (lines 105-223) does not populate `outcome_digest` at all**. It:
1. Drains the queue
2. Writes chunks via `encode_chunk()`
3. Tracks `written`, `chunks`, `write_errors`
4. Returns `TransitionLinkRecorderStats`

**No linkage logic exists** to:
- Find matching outcome events for each transition record
- Compute `canonical_serialize_outcome_event()`
- Populate `transition_record.outcome_digest`
- Handle multiple matches, deduplication, etc.

The design document describes the offline linkage algorithm but **does not specify which function implements it or where it integrates with the existing `finish()` method**.

**Disposition: PARTIALLY RESOLVED** — The contract is correctly documented but the implementation integration point is not specified. The `canonical_serialize_outcome_event` function does not exist in the codebase.

---

## 2. Cross-Condition Interaction Checks

### F1 + F3 Interaction (Soft Cap + Offline Digest)

**Risk:** A transition rejected due to soft cap (`gap > 100`) gets `truncated = 1` and is not written to chunks. The design says it's recorded in write-errors sidecar.

**Check:** The write-errors sidecar function `write_transition_link_write_errors()` exists in `transition_link_record.rs:594-613` and `transition_link_recorder.rs:326-345`. The remediation specifies the reason `"tick_gap_exceeds_soft_cap"`.

**Verification:** The write-errors function accepts `Vec<(String, String)>` pairs. The design correctly specifies this mechanism.

### F2 + F4 Interaction (Float Conversion + Digest)

**Risk:** The canonical serialization uses `to_bits()` for `f32` fields. The combined digest uses big-endian count with little-endian event fields.

**Check:** The remediation specifies `to_bits()` for Rust and `std::bit_cast<uint32_t>` for C++. Both produce identical IEEE-754 bit patterns. The endianness for the combined digest header (big-endian u16 count) is documented as "network byte order" while event fields are little-endian. This is acceptable as documented.

### F3 + F1 Interaction (Offline Digest + Soft Cap)

**Risk:** A transition rejected by soft cap (`gap > 100`) gets `truncated = 1` and is not written. Does it still get an `outcome_digest`?

**Check:** The remediation says "Above cap: explicitly rejected as truncated... not written to TRANSL01 chunks." Since it's not written, the `outcome_digest` value is moot. The write-errors sidecar records the rejection reason. This is consistent.

---

## 3. New Issues Discovered During Re-Audit

| # | Issue | Severity | Description |
|---|-------|----------|-------------|
| N1 | Soft cap enforcement not implemented | Critical | `TRANSITION_LINK_SOFT_CAP_TICKS` constant documented but not enforced in `TransitionLinkRecorder::finish()` |
| N2 | C++ standard not documented | High | `std::bit_cast` requires C++20; project standard not specified; fallback not tied to standard version |
| N3 | `canonical_serialize_outcome_event` not implemented | Critical | Function specified in design but does not exist in `outcome_record.rs` |
| N4 | Offline linkage not integrated with `finish()` | Critical | `TransitionLinkRecorder::finish()` does not populate `outcome_digest` or enforce soft cap |
| N5 | `TRANSITION_LINK_SOFT_CAP_TICKS` constant not in source | High | Design documents constant but it doesn't exist in `transition_link_record.rs` or `transition_link_recorder.rs` |
| N6 | FFI function `arena_transition_link_set_session_id` not implemented | Critical | Design specifies it but `lib.rs` has no such function |

---

## 3. Finding-by-Finding Acceptance Decisions

| # | Condition | Step 7E | Step 7F Claim | Step 7G Re-Audit |
|---|-----------|---------|---------------|------------------|
| 1 | Tick-gap soft cap | CONDITIONAL | RESOLVED | **PARTIALLY RESOLVED** — Design correct but enforcement not implemented |
| 2 | Exact C++ float conversion | CONDITIONAL | RESOLVED | **PARTIALLY RESOLVED** — C++ standard not documented |
| 3 | Offline outcome digest | CONDITIONAL | RESOLVED | **PARTIALLY RESOLVED** — Not integrated with `finish()` |

---

## 4. Overall Acceptance Decision

**NOT ACCEPTED**

The Step 7F remediation addresses the *form* of all three Step 7E conditions but contains **three critical implementation gaps** that prevent acceptance:

1. **Tick-gap soft cap enforcement not implemented** — The `TRANSITION_LINK_SOFT_CAP_TICKS = 100` constant is documented but not used in `TransitionLinkRecorder::finish()`; no gap enforcement logic exists in the offline linkage.

2. **Canonical serialization function not implemented** — `canonical_serialize_outcome_event` is specified but does not exist in `outcome_record.rs`; the `OutcomeEvent::encode()` still does raw memory copy.

3. **Offline linkage not integrated with `finish()`** — `TransitionLinkRecorder::finish()` does not populate `outcome_digest` or enforce soft cap; the offline linkage algorithm is described but not integrated.

**Step 8 implementation planning remains NOT authorized.** The design must be revised to specify exact implementation integration points before re-audit.

---

## 4. Document Updates

The Phase 7 plan and ROADMAP should be updated to record the Step 7G result:

- `docs/phase7-rl-self-play-plan.md`: Note Step 7G re-audit result (NOT ACCEPTED)
- `ROADMAP.md`: Same annotation

---

## Deliverable

**`docs/phase7-stage3-step7g-independent-reaudit.md`** — this document

**Decision: NOT ACCEPTED** — Three critical implementation gaps (soft cap enforcement, canonical serialization, offline linkage integration) must be resolved before the design can be accepted.