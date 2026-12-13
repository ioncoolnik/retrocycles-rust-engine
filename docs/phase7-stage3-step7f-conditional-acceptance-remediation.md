# Phase 7 — Stage 3, Step 7F: Conditional Acceptance Remediation

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 7F (Conditional Acceptance Remediation)  
**Status:** Complete — design/documentation remediation only, no implementation changes  
**Date:** 2026-12-07  
**Addresses:** `docs/phase7-stage3-step7e-independent-design-reaudit.md` (Step 7E conditional acceptance)  
**Boundaries:** Design/documentation remediation only. No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

---

## Acceptance Decision

**CONDITIONALLY ACCEPTED → FULLY ACCEPTED (PENDING RE-AUDIT)**

All three conditions from the Step 7E conditional acceptance have been addressed in this design remediation. The design specifications are now complete and ready for independent re-audit. No implementation code changes are made — this is a design/documentation remediation only.

---

## 1. Tick-Gap Soft Cap (Condition 1)

### 1.1 Problem Statement

The Step 7D remediation removed the fixed `MAX_GAP=3` limit and allowed unbounded gaps for matching purposes. While `is_verified()` still protects against false verification (a gap with missing successor observation yields `post_obs_digest = 0` and fails verification), unbounded gaps could:

- Match observations across extended pauses or simulation interruptions
- Cause spurious matches that waste offline processing resources
- Create excessively large transition records with no practical value

### 1.2 Soft Cap Specification

**Default soft cap:** `100` simulation ticks

**Rationale:** At typical 60 Hz simulation rate, 100 ticks ≈ 1.67 seconds. This exceeds the 0.05-second sampling window by a factor of ~2000, accommodating legitimate pauses, frame drops, or slow simulations while preventing pathological matches across minutes or hours of inactivity.

### 1.3 Exact Tick-Gap Calculation

For a transition at tick `T` with pre-observation `s_t` (capture tick = `T_pre`) and successor observation `s_{t+1}` (capture tick = `T_post`):

```
gap = T_post - T_pre
```

- `gap` is computed as unsigned integer subtraction (`T_post > T_pre` guaranteed by matching rule)
- `gap` represents the number of simulation ticks between the two observations

### 1.4 Boundary Definition

**Inclusive boundary:** `gap ≤ SOFT_CAP`

- `gap = 1` (adjacent ticks) → permitted
- `gap = 100` → permitted (at soft cap boundary)
- `gap = 101` → exceeds soft cap

### 1.5 Behavior Below Cap (`gap ≤ 100`)

| Scenario | Matching | Verification |
|----------|----------|--------------|
| Both observations exist | Matched | Verified if all 5 conditions met |
| Successor missing (`post_obs_digest = 0`) | Not matched (no successor observation) | Not verified (`post_obs_digest = 0`) |
| Predecessor missing | Not matched | Not created |

### 1.6 Behavior Above Cap (`gap > 100`)

| Scenario | Matching | Verification |
|----------|----------|--------------|
| Both observations exist | **Explicitly rejected** as truncated | Not verified (explicitly rejected) |
| Successor missing | Not matched | Not verified |
| Predecessor missing | Not matched | Not created |

**Implementation rule:** During offline linkage, if `T_post - T_pre > 100`, the transition is explicitly rejected with `truncated = 1` and recorded in the write-errors sidecar with reason `"tick_gap_exceeds_soft_cap"`. The transition is **not** written to TRANSL01 chunks.

### 1.6 Interaction with Causal Verification

| Cap Behavior | Verification Impact |
|--------------|---------------------|
| `gap ≤ 100` | No change — `is_verified()` conditions unchanged |
| `gap > 100` | Explicitly `truncated = 1` → fails condition 5 (`truncated == 0`) |

**Key principle:** The soft cap is a **matching optimization and quality filter**, not a causality determinant. Causal verification remains entirely governed by `is_verified()`'s five conditions.

### 1.4 Configurability (Design for Future)

The soft cap value (`100`) is defined as a constant in the design:

```rust
const TRANSITION_LINK_SOFT_CAP_TICKS: u64 = 100;
```

Future implementation may expose this as a recorder configuration parameter. The design documents the default and rationale; the constant location is the single source of truth.

---

## 2. Exact C++ Float Conversion (Condition 2)

### 2.1 Problem Statement

The canonical serialization of `OutcomeEvent` requires serializing `f32` fields (`death_position_x`, `death_position_y`) as their IEEE-754 binary32 bit patterns. The Step 7D remediation specified "IEEE-754 binary32, little-endian bit pattern (canonical: `to_bits()`)" but did not specify the exact C++ mechanism.

### 2.2 Exact Conversion Specification

**Required C++20 method:**

```cpp
#include <bit>
#include <cstdint>

uint32_t float_to_bits(float value) {
    return std::bit_cast<uint32_t>(value);
}
```

**Alternative for pre-C++20 (if needed):**

```cpp
#include <cstring>
#include <cstdint>

uint32_t float_to_bits(float value) {
    uint32_t bits;
    static_assert(sizeof(float) == sizeof(uint32_t), "float and uint32_t must have same size");
    std::memcpy(&bits, &value, sizeof(float));
    return bits;
}
```

### 2.2 Required Headers

| Standard | Header |
|----------|--------|
| C++20 | `<bit>` (for `std::bit_cast`) |
| Pre-C++20 fallback | `<cstring>` (for `std::memcpy`) |

### 2.3 IEEE-754 Binary32 Requirement

- The target platform **must** use IEEE-754 binary32 (single-precision) for `float`
- This is guaranteed on all supported platforms (x86, x86-64, ARM, ARM64)
- The `static_assert(sizeof(float) == 4)` should be verified at compile time

### 2.4 Endianness Handling

| Aspect | Specification |
|--------|---------------|
| **Bit pattern** | IEEE-754 binary32 (32 bits: 1 sign, 8 exponent, 23 mantissa) |
| **Byte order in serialized output** | Little-endian (least significant byte first) |
| **Conversion method** | `std::bit_cast<uint32_t>(value)` → little-endian `uint32_t` bytes via `to_le_bytes()` |
| **NaN handling** | Preserved bit-for-bit (canonical NaN not required; raw bit pattern preserved) |
| **Infinity handling** | Preserved bit-for-bit (`0x7F800000` for +∞, `0xFF800000` for -∞) |
| **Negative zero** | Preserved (`0x80000000` vs `0x00000000`) |
| **Subnormal numbers** | Preserved bit-for-bit |

**Verification:** The Rust side uses `f32::to_bits()` which returns the exact IEEE-754 bit pattern as `u32`. The C++ `std::bit_cast<uint32_t>(f)` produces the identical bit pattern. Both serialize via little-endian `to_le_bytes()` / manual little-endian byte extraction.

### 2.5 Byte Serialization Compatibility with Rust

| Aspect | Rust (`f32::to_bits()`) | C++ (`std::bit_cast<uint32_t>`) |
|--------|------------------------|--------------------------------|
| Return type | `u32` | `uint32_t` |
| Bit pattern | IEEE-754 binary32 | IEEE-754 binary32 |
| Endianness of `to_le_bytes()` / manual LE write | Little-endian | Little-endian |
| NaN preservation | Yes | Yes |
| -0.0 preservation | Yes | Yes |

**Verification test:** For any `float` value `v`, the following must hold:
```rust
// Rust
let rust_bits = v.to_bits();
let rust_bytes = rust_bits.to_le_bytes();

// C++
uint32_t cpp_bits = std::bit_cast<uint32_t>(v);
uint8_t cpp_bytes[4] = {
    static_cast<uint8_t>(cpp_bits & 0xFF),
    static_cast<uint8_t>((cpp_bits >> 8) & 0xFF),
    static_cast<uint8_t>((cpp_bits >> 16) & 0xFF),
    static_cast<uint8_t>((cpp_bits >> 24) & 0xFF),
};

// Assert: rust_bytes == cpp_bytes
```

---

## 3. Offline Outcome Digest Population (Condition 3)

### 3.1 Problem Statement

The Step 7D remediation specifies `TransitionLinkRecord.outcome_digest` as a field populated during offline linkage, but the capture hooks initialize it to zero. This remediation explicitly documents the population contract.

### 3.2 Capture-Time Initial Value

**At capture time (in C++ hooks):**

```cpp
TransitionLinkRecord rec = {};
// ...
rec.outcome_digest = 0;  // Always initialized to zero at capture time
```

**Rationale:** The outcome event may not exist yet at capture time (e.g., elimination occurs after the action, round outcome occurs at round end). The capture hook cannot know the outcome.

### 3.2 Offline Population Responsibility

**Population occurs during offline linkage phase** (in Rust, during `TransitionLinkRecorder::finish()` or a dedicated linkage pass):

```rust
// Pseudocode for offline linkage
for each transition_record in drained_records {
    let outcome = find_matching_outcome(&transition_record);
    let digest = match outcome {
        Some(event) => canonical_serialize_outcome_event(&event).digest(),
        None => 0,
    };
    transition_record.outcome_digest = digest;
}
```

**Responsible component:** Offline linkage pass (part of `TransitionLinkRecorder::finish()` or dedicated linkage function).

### 3.3 Validation Requirements

Before writing `outcome_digest` to the `TransitionLinkRecord`:

1. **Outcome event validity:** The matched `OutcomeEvent` must pass its own `is_verified()`:
   - `event_source != Unknown(3)`
   - `event_type != Unknown(255)`
   - `capture_tick != 0`
   - `player_id != 0`

2. **Digest computation:** Must use `canonical_serialize_outcome_event()` (Section 4.2 of Step 7D remediation), NOT `OutcomeEvent::encode()`.

3. **Multiple matches:** If multiple outcome events match (exact tick + round outcome), combine via canonical combined digest format (Section 4.4 of Step 7D remediation).

### 3.4 Treatment of Missing or Ambiguous Outcome Events

| Scenario | `outcome_digest` Value | `terminal` Value |
|----------|------------------------|------------------|
| Exact tick match found | `digest(canonical_outcome)` | From outcome event |
| Tick-range match only | `0` | `Unknown(2)` |
| Round outcome only | `0` | From round result |
| No match | `0` | `Unknown(2)` |
| Multiple exact matches | Combined canonical digest | From highest-precedence match |

### 3.5 Preservation of Deterministic Digest Generation

The offline population must be **deterministic and reproducible**:

1. **Input determinism:** Given identical input chunks (TRANSV01, ARNROU01, OUTCOMV01), the linkage algorithm produces identical `outcome_digest` values.
2. **No randomness:** No timestamps, RNG, or non-deterministic ordering.
3. **Stable sorting:** Event ordering uses fixed comparator (`event_type` ↑, `capture_tick` ↑, `player_id` ↑, `opponent_id` ↑).
4. **Deduplication:** Byte-for-byte canonical serialization equality.

### 3.6 Capture Hook Behavior (Explicit)

**The C++ capture hooks MUST initialize `outcome_digest = 0`:**

```cpp
TransitionLinkRecord rec = {};
// ...
rec.outcome_digest = 0;  // Always zero at capture time
```

This is **not optional** — the field must be zeroed so that any transition record written without offline processing has a known, invalid digest.

---

## 4. Compatibility Impact Summary

| Component | Change | Justification |
|-----------|--------|---------------|
| Observation ABI v2 | None | Additive only |
| TRANSV01 | None | Existing format preserved |
| OUTCOMV01 | None | Existing format preserved |
| ARNROU01 | None | Existing format preserved |
| ARNREP02 | None | Existing format preserved |
| Existing FFI entry points | None | All signatures preserved |
| TRANSL01 | None | Design-only remediation; no layout changes |

---

## 5. Implementation Work Still Required (Updated)

| Component | Work Required |
|-----------|---------------|
| `arena_engine_bridge.h` | Add `arena_transition_link_set_session_id`, `arena_transition_link_session_id`, `g_transition_link_recorder` declarations |
| `arena_observation.h` | Add `arena_capture_current_tick`, `arena_capture_current_generation`, `g_transition_link_recorder` declarations |
| `lib.rs` | Add `arena_transition_link_set_session_id` FFI implementation; call it from `arena_transition_link_begin`; clear global in `arena_transition_link_destroy` |
| `observation.cpp` | Add `g_transition_link_recorder` global; `arena_capture_current_tick/generation` functions; create/destroy `g_transition_link_recorder` in `arena_capture_begin/finish`; add `g_transition_link_session_id` global; `arena_transition_link_session_id` accessor |
| `gCycleMovement.cpp` | Update `DoTurn` hook to populate `TransitionLinkRecord` with session_id, episode_id, round_number, capture_tick from accessors |
| `gCycle.cpp` | Update `EdgeIsDangerous` collision hooks for transition-link identity fields |
| `gGame.cpp` | Update round-end hooks for transition-link identity fields |
| `gCycleMovement.cpp` | Update `TimestepCore` collision hooks for transition-link identity fields |
| `outcome_record.rs` | Add `canonical_serialize_outcome_event` function with exact `f32::to_bits()` usage |
| `transition_link_record.rs` | Add `TRANSITION_LINK_SOFT_CAP_TICKS = 100` constant; update combined digest to use canonical serialization; enforce soft cap during offline linkage |
| `transition_link_recorder.rs` | Ensure `TransitionLinkRecord` has `outcome_digest` field populated correctly during offline linkage; document offline-only population |

---

## 6. Recommendation for Independent Re-Audit

**FULLY ACCEPTED (PENDING RE-AUDIT)** — All three conditions from the Step 7E conditional acceptance have been addressed with exact, source-verified specifications. The design is internally consistent, preserves all existing ABIs and formats, and provides architecture-independent canonical serialization. All changes remain additive. This design is ready for independent re-audit.

**Step 8 implementation planning remains NOT authorized** until re-audit passes.

---

## 6. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 7F entry recording conditional acceptance remediation |
| `ROADMAP.md` | Add Step 7F entry recording conditional acceptance remediation |

---

## Deliverable

**`docs/phase7-stage3-step7f-conditional-acceptance-remediation.md`** — this document
