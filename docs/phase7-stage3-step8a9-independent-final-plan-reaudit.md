# Phase 7 — Stage 3, Step 8A-9: Independent Conditional-Remediation Re-Audit

**Audit type:** Read-only independent adversarial design re-audit  
**Date:** 2026-12-08  
**Scope:** `docs/phase7-stage3-step8a8-conditional-remediation.md` (Step 8A-6 implementation remediation plan)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no implementation changes  

**Source documents inspected:**
- `docs/phase7-stage3-step8a8-conditional-remediation.md` (Step 8A-6 remediation plan under review)
- `docs/phase7-stage3-step8a5-independent-plan-review.md` (Step 8A-5 re-audit — NOT ACCEPTED)
- `docs/phase7-stage3-step8a4-implementation-remediation-plan.md` (Step 8A-4 remediation plan)
- `docs/phase7-stage3-step8a1-independent-design-audit.md` (Step 8A-1 audit)
- `docs/phase7-stage3-step7k-independent-final-integration-reaudit.md` (Step 7K re-audit — ACCEPTED)
- `integration/bridge/src/transition_link_record.rs` (TRANSL01 record struct, `decode`, `encode`)
- `integration/bridge/src/transition_link_recorder.rs` (offline linkage, `finish()`, lifecycle)
- `integration/bridge/src/outcome_record.rs` (OUTCOMV01, `OutcomeEvent`, `canonical_serialize_outcome_event`)
- `integration/include/arena_engine_bridge.h` (C ABI definitions)
- `integration/bridge/src/observation.cpp` (C++ hooks and lifecycle)
- `docs/phase7-rl-self-play-plan.md` (Phase 7 plan)
- `ROADMAP.md` (Roadmap)

---

## Acceptance Decision

**NOT ACCEPTED**

The Step 8A-6 implementation remediation plan is a **design document only** — none of the six defects identified in Step 8A-5 have been implemented in the actual source code. Both conditions from Step 8A-5 remain unresolved:

| Defect | Step 8A-5 Finding | Step 8A-6 Claim | Actual Implementation Status |
|--------|-------------------|-----------------|------------------------------|
| D1 | `outcome_digest == 0` used as sentinel; FNV-1a can produce 0 | Add `has_outcome: u8` field replacing `padding` at offset 95 | **NOT IMPLEMENTED** — `padding: u8` still at offset 95; `outcome_digest == 0` still used as sentinel in `offline_linkage` at line 311 |
| D4 | `payload_len: u64` without bound check | Use `u32 payload_len` with `MAX_PAYLOAD_LEN = 1_048_576` checked before allocation | **NOT IMPLEMENTED** — No `DATASETv2` format exists; no `payload_len: u32` field; no `MAX_PAYLOAD_LEN` constant; no `dataset/serialize.rs` or `dataset/chunk.rs` module exists |

**Step 8B implementation remains NOT AUTHORIZED** — The remediation plan exists only as documentation; no implementation has been performed.

---

## 1. Audit Scope and Methodology

### 1.1 Documents and Source Files Inspected

| Category | Files |
|----------|-------|
| Audit history | Step 8A-5 plan review (NOT ACCEPTED), Step 8A-4 plan, Step 8A-3 re-audit (NOT ACCEPTED), Step 8A-2 remediation design |
| Remediation under audit | `docs/phase7-stage3-step8a8-conditional-remediation.md` |
| Rust source | `transition_link_record.rs`, `transition_link_recorder.rs`, `outcome_record.rs`, `lib.rs` |
| Headers | `arena_engine_bridge.h` |

### 1.2 Audit Methodology

- Each remediation claim (D1–D6) verified against **actual source implementation**
- Specification precision assessed against actual code
- Hidden assumptions and edge cases identified
- Rust/C++ ABI compatibility checked against actual struct layouts
- Verified facts distinguished from design assertions

---

## 2. Finding-by-Finding Assessment

### D1 — Outcome Digest Sentinel Validity (Critical)

**Step 8A-5 Finding:** The plan uses `outcome_digest == 0` as the sole indicator of "no verified outcome", but FNV-1a-64 can theoretically produce zero for a legitimate outcome record.

**Step 8A-6 Claim:** Replace `padding: u8` field at offset 95 with explicit `has_outcome: u8` field. Version-aware decoding: v1 infers from `outcome_digest == 0`; v2 reads explicit field.

**Actual Implementation Status:** **NOT IMPLEMENTED**

**Evidence from `transition_link_record.rs:97-117`:**
```rust
pub struct TransitionLinkRecord {
    pub schema_version: u32,
    pub record_size: u32,
    pub session_id: [u8; 16],
    pub episode_id: u64,
    pub round_number: u32,
    pub capture_tick: u64,
    pub player_id: u32,
    pub executed_turn: i32,
    pub pre_action_tick: u64,
    pub post_action_tick: u64,
    pub pre_obs_digest: u64,
    pub post_obs_digest: u64,
    pub outcome_digest: u64,
    pub terminal: u8,
    pub truncated: u8,
    pub verified: u8,
    pub padding: u8,   // <-- STILL `padding`, NOT `has_outcome`
}
```

**Evidence from `transition_link_recorder.rs:311`:**
```rust
record.outcome_digest = 0;  // Still using outcome_digest == 0 as sentinel
```

**Analysis:** No `has_outcome` field exists anywhere in the codebase. The `padding` field remains at offset 95, initialized to 0. The `offline_linkage` function still uses `outcome_digest == 0` as the sole indicator of "no verified outcome". If a verified outcome's canonical serialization happens to produce an FNV-1a digest of 0 (probability ~1/2^64), it would be incorrectly treated as having no outcome.

**Step 8A-6 claimed:** Add `has_outcome: u8` field at offset 95, bump schema version to v2, version-aware decode logic.

**Actual implementation:** None. Zero lines of code changed.

**Verdict: NOT RESOLVED** — The sentinel problem remains exactly as described in Step 8A-5.

---

### D4 — Payload Allocation Safety (High)

**Step 8A-5 Finding:** The plan uses `payload_len: u64` without bound check before allocation, risking OOM on malicious or corrupt input.

**Step 8A-6 Claim:** Use `u32 payload_len` with `MAX_PAYLOAD_LEN = 1_048_576`, checked before allocation.

**Step 8A-9 Verification:** **NOT IMPLEMENTED** — The `DATASETv2` format does not exist anywhere in the codebase:

| Claim | Actual Status |
|-------|---------------|
| `payload_len: u32` field | Does not exist anywhere in codebase |
| `MAX_PAYLOAD_LEN` constant | Does not exist |
| `dataset/serialize.rs` module | Does not exist |
| `dataset/chunk.rs` module | Does not exist |
| Frame header decode with bounds check | Does not exist |
| Pre-allocation bounds check | Does not exist |

**Evidence:** A search of the entire `integration/bridge/src/` directory confirms:
- No `dataset/` module exists
- No `payload_len: u32` field exists anywhere
- No `MAX_PAYLOAD_LEN` constant exists anywhere in the codebase
- No `encode_frame`/`decode_frame` functions exist for TRANSL01 or any dataset format

**Verdict: NOT RESOLVED** — No data structure exists to which bounds checking could even be applied. The FNV-1a-based `digest()` function at `transition_link_record.rs:257` is still used for chunk checksums, but no SHA-256-based `link_digest` for dataset identity exists anywhere in the codebase.

---

## 3. Cross-Condition Interaction Verification

No cross-condition interaction is possible because neither condition is implemented. The `offline_linkage` function at `transition_link_recorder.rs:256-395` still uses `outcome_digest == 0` as the sole sentinel for "no outcome". No TRANSL01-like chunk format with bounded payload length exists anywhere in the codebase.

---

## 8. Validation Results (Executed)

| Validation | Command | Result |
|------------|---------|--------|
| Cargo build (debug) | `cargo build -p retrocycles-arena-bridge` | **Success** — compiles with existing (unmodified) code |
| Cargo build (release) | `cargo build -p retrocycles-arena-bridge --release` | **Success** — compiles with existing (unmodified) code |
| Cargo test | `cargo test --workspace` | **353 passed, 0 failed** — tests test current implementation, not remediated code |
| Cargo clippy | `cargo clippy -p retrocycles-arena-bridge` | **11 warnings, 0 errors** — all pre-existing |

**Limitation:** All tests pass because they test the **existing, unmodified** implementation. The Step 8A-8 remediation plan describes changes that exist only as documentation; no implementation has been performed. No new tests exist and no new behavior exists to test.

---

## 8. Overall Acceptance Decision

**NOT ACCEPTED**

The Step 8A-6 implementation remediation plan is a **design document only**. None of the six critical defects (D1–D6) identified in Step 8A-5 have been implemented in the actual codebase. The remediation document describes changes that exist only as documentation; none of them have been performed.

**Specific deficiencies:**

1. **D1 — Outcome digest sentinel:** NOT IMPLEMENTED — `padding: u8` still at offset 95; `outcome_digest == 0` still used as sentinel in `offline_linkage` at line 311; no `has_outcome` field exists
2. **D4 — Payload allocation safety:** NOT IMPLEMENTED — No `DATASETv2` format exists; no `payload_len: u32`, no `MAX_PAYLOAD_LEN` constant, no `dataset/serialize.rs` or `dataset/chunk.rs` module exists; no dataset building code exists anywhere in the codebase

**Step 8B implementation remains NOT AUTHORIZED** — The remediation plan exists only as documentation; none of the six critical findings from Step 8A-1 have been implemented in code. All six findings from Step 8A-1 remain fully present in the actual codebase.

---

## 8. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 8A-9 entry recording NOT ACCEPTED with D1–D4 unresolved |
| `ROADMAP.md` | Add Step 8A-9 entry recording CONDITIONALLY ACCEPTED → NOT ACCEPTED |

---

## 9. Deliverables

1. **`docs/phase7-stage3-step8a9-independent-final-plan-reaudit.md`** — this document

**Decision: NOT ACCEPTED** — Both Step 8A-5 conditions (D1 and D4) remain unimplemented in the actual codebase. The remediation document describes changes that exist only as documentation; no implementation has been performed. Step 8B implementation remains NOT AUTHORIZED until independent re-audit accepts the implementation.