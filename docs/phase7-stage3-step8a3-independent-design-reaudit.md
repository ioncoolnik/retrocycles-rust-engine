# Phase 7 — Stage 3, Step 8A-3: Independent Dataset Design Re-Audit

**Audit type:** Read-only independent adversarial design re-audit  
**Date:** 2026-12-08  
**Scope:** Step 8A-2 remediation design document vs. actual implementation  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no implementation changes  

**Source documents inspected:**
- `docs/phase7-stage3-step8a1-independent-design-audit.md` (Step 8A-1 audit)
- `docs/phase7-stage3-step8a2-dataset-design-remediation.md` (Step 8A-2 remediation)
- `docs/phase7-stage3-step8a-dataset-construction-design.md` (Step 8A design)
- `docs/phase7-stage3-step7k-independent-final-integration-reaudit.md` (Step 7K re-audit)
- `docs/phase7-rl-self-play-plan.md` (Phase 7 plan)
- `ROADMAP.md` (Roadmap)

**Source implementations inspected:**
- `integration/bridge/src/transition_link_record.rs` (TRANSL01, `TransitionLinkRecord`, `is_verified()`)
- `integration/bridge/src/transition_link_recorder.rs` (offline linkage, `finish()`, eligibility logic)
- `integration/bridge/src/outcome_record.rs` (OUTCOMV01, `OutcomeEvent`, `canonical_serialize_outcome_event`)
- `integration/bridge/src/transition_record.rs` (TRANSV01, `TransitionRecord`)
- `integration/bridge/src/observation.rs` (ARNROU01, `ArenaObservation`)
- `integration/bridge/src/lib.rs` (FFI exports, `arena_transition_link_*`)
- `integration/include/arena_engine_bridge.h` (C ABI definitions)

---

## Acceptance Decision

**NOT ACCEPTED**

The Step 8A-2 remediation is a **design document only** — the actual implementation has **not been modified**. The six defects (D1–D6) identified in Step 8A-1 remain **unresolved in the codebase**. The remediation document describes *intended* changes but none have been implemented in the actual Rust source files.

**Critical finding:** The remediation document (Step 8A-2) is a design document describing intended changes, but **no implementation has been performed**. The six defects (D1–D6) identified in Step 8A-1 remain **fully present in the actual codebase**.

---

## 1. Audit Scope and Methodology

### 1.1 Documents and Source Files Inspected

| Category | Files |
|----------|-------|
| Audit history | Step 8A-1 audit, Step 8A-2 remediation, Step 8A design |
| Rust source | `transition_link_record.rs`, `transition_link_recorder.rs`, `outcome_record.rs`, `transition_record.rs`, `observation.rs`, `lib.rs` |
| Headers | `arena_engine_bridge.h`, `arena_observation.h` |
| Audit history | Step 8A-1 audit, Step 7K re-audit, Phase 7 plan |

### 1.2 Audit Methodology

- Each remediation claim (D1–D6) verified against **actual source implementation**
- Specification precision assessed for implementability
- Hidden assumptions and edge cases identified
- Rust/C++ ABI compatibility checked
- Deterministic behavior and causal correctness verified
- Verified facts distinguished from design assertions

---

## 2. Finding-by-Finding Assessment

### D1 — Outcome Digest Sentinel Validity (Critical)

**Step 8A-1 Finding:** `outcome_digest == 0` used as sentinel for "no verified outcome" but FNV-1a-64 can theoretically produce zero.

**Remediation Claim (D1):** Add explicit `has_outcome: bool` field to `TransitionLinkRecord`.

**Actual Implementation Status:** **NOT IMPLEMENTED**

**Evidence from `transition_link_record.rs` (lines 99-117):**
```rust
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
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
    pub outcome_digest: u64,      // Still u64, used as sentinel
    pub terminal: u8,
    pub truncated: u8,
    pub verified: u8,
    pub padding: u8,
}
```

**Current `offline_linkage` behavior (lines 311, 333, 342):**
```rust
// Still uses outcome_digest == 0 as sentinel
record.outcome_digest = 0;  // Lines 311, 333, 342, 377
```

**The `has_outcome` field does NOT exist in the actual struct.** The remediation document describes adding it, but the struct definition at `transition_link_record.rs:99-117` still has only 96 bytes with the original 12 fields.

**Disposition: NOT RESOLVED** — The sentinel problem remains in the actual code.

---

### D2 — Exact-Match Precedence and Fallback (Critical)

**Step 8A-1 Finding:** Exact match precedence logic underspecified; unverified exact match blocks fallback to tick-range/round.

**Remediation Claim (D2):** Explicit fallback chain: exact (verified) → tick-range (verified) → round (verified); unverified exact does not block fallback.

**Actual Implementation Status:** **NOT IMPLEMENTED**

**Current `offline_linkage` logic (lines 315-330):**
```rust
// Current implementation - exact match attempted first, NO verification check before blocking fallback
let mut matched_events: Vec<&OutcomeEvent> = Vec::new();
if let Some(events) = exact_matches.get(&(session_id.clone(), generation, tick, pid)) {
    matched_events.extend(events.iter().copied());
}

if matched_events.is_empty() {
    // Only falls back if NO exact match at all (verified OR unverified)
    if let Some(events) = tick_range_matches.get(&(...)) { ... }
}
if matched_events.is_empty() {
    if let Some(events) = round_matches.get(&(...)) { ... }
}
```

**Current behavior:** If ANY exact match exists (verified or not), tick-range and round matching are **skipped entirely**. The verification filter happens AFTER match selection (line 336), not before match selection.

**Remediation design describes a different algorithm** (verified-first at each level), but the actual code still uses the old logic.

**Disposition: NOT RESOLVED** — The fallback bug remains in the actual code.

---

### D3 — Schema Missing Critical Provenance Fields (Critical)

**Step 8A-1 Finding:** `DATASETv1` schema missing 11 critical provenance fields.

**Remediation Claim (D3):** Add 8 mandatory provenance fields to `DATASETv1` (actually `DATASETv2` in remediation).

**Actual Implementation Status:** **NOT IMPLEMENTED**

**Current `DATASETv1` schema in design doc (Section 5.1) still shows:**
- No `pre_action_tick`, `post_action_tick`
- No `pre_obs_digest`, `post_obs_digest`
- No `transv01_digest`, chunk file provenance
- No `has_outcome` field
- `link_digest` still `u64` (FNV-1a), not `[u8; 32]` (SHA-256)

The remediation document describes `DATASETv2` with all these fields, but this is purely in the design document. No implementation exists.

**Disposition: NOT RESOLVED** — No schema changes implemented.

---

### D4 — Variable-Length Records and Fixed Record Size (High)

**Step 8A-1 Finding:** `DATASETv1` uses `Vec` in packed struct with fixed `record_size: u32`.

**Remediation Claim (D4):** Length-prefixed framed records (`DATASETv2`) with explicit framing.

**Actual Implementation Status:** **NOT IMPLEMENTED**

**Current design doc still shows `DATASETv1` with `Vec` fields:**
```rust
pub struct SerializedObservation {
    pub walls: Vec<SerializedWallSegment>,
    pub players: Vec<SerializedPlayerState>,
}
```

The `DATASETv2` framed format is described in the remediation document but **does not exist in the actual design document**. The current design document still shows `DATASETv1` with `Vec` fields.

**Disposition: NOT RESOLVED** — No framing implementation exists.

---

### D5 — Temporal Leakage in Round-Level Fallback (Critical)

**Step 8A-1 Finding:** Round-level fallback within single session enables temporal leakage.

**Remediation Claim (D5):** Remove round-level fallback entirely; require ≥3 sessions.

**Actual Implementation Status:** **NOT IMPLEMENTED**

**Current design document (Section 7.1) STILL shows:**
```markdown
| Level | Strategy | Justification |
|-------|----------|---------------|
| **Primary** | Session-level train/val/test split | Sessions are independent |
| **Fallback** | Round-level within session (if single session) | Only if dataset has < 3 sessions |
```

**The remediation document claims fallback is REMOVED, but the actual design document STILL SHOWS THE FALLBACK.**

The design document Section 7.1 still states:
> **Fallback** | Round-level within session (if single session) | Only if dataset has < 3 sessions

**Disposition: NOT RESOLVED** — The fallback is still documented as present.

---

### D6 — Cryptographic Sample Identity (High)

**Step 8A-1 Finding:** `link_digest` uses FNV-1a-64 (not collision-resistant).

**Remediation Claim (D6):** Use SHA-256 for `link_digest`; reserve FNV-1a for internal chunk checksums.

**Actual Implementation Status:** **NOT IMPLEMENTED**

**Current `transition_link_record.rs` (lines 256-265):**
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

**Current design doc (Section 6.4) still shows:**
```markdown
| **Sample** | FNV-1a-64 (link_digest) | Quick identity check |
```

**The `compute_link_digest` function in the remediation document uses SHA-256, but the actual code still uses FNV-1a.**

**Disposition: NOT RESOLVED** — SHA-256 not implemented.

---

## 3. Additional Hardening Claims vs. Reality

| Claim | Status | Evidence |
|-------|--------|----------|
| Framed `DATASETv2` format | Design only | Not in implementation |
| SHA-256 `link_digest` with domain separation | Design only | FNV-1a still used |
| Round-level fallback removed | Design claims removed | Still in design doc |
| Framed records with length-prefix | Design only | Not implemented |
| `DATASETv2` chunk format | Design only | Not implemented |
| `has_outcome` field in `TransitionLinkRecord` | Design only | Struct unchanged |
| `has_outcome` in `offline_linkage` | Design only | Uses `outcome_digest == 0` |
| Minimum 3 sessions enforced | Design only | No validation in code |
| SHA-256 for `link_digest` | Design only | FNV-1a still used |

---

## 4. Step 7K Compatibility

The Step 7K re-audit confirmed the following are **ACCEPTED and stable**:

| Component | Status |
|-----------|--------|
| TRANSL01 format | ✅ ACCEPTED (96 bytes, magic `TRANSL01`) |
| OUTCOMV01 format | ✅ ACCEPTED (92 bytes, magic `OUTCOMV01`) |
| TRANSV01 format | ✅ ACCEPTED (112 bytes, magic `TRANSV01`) |
| Offline linkage | ✅ ACCEPTED (auto-called in `finish()`) |
| Recorder lifecycle | ✅ ACCEPTED (idempotent `finish()`) |
| Session identity | ✅ ACCEPTED (32-char hex → 16 bytes) |
| FFI interfaces | ✅ Compatible |

**The remediation design maintains compatibility with all accepted Step 7K interfaces** — this part is correctly designed. The problem is that the design changes haven't been implemented.

---

## 5. Cross-Condition Interaction Verification

| Interaction | Design Claim | Actual Code |
|-------------|--------------|-------------|
| Soft cap + Outcome | Truncated → `outcome_digest=0` | ✅ Implemented (line 311) |
| Exact match + Tick-range | Verified exact blocks unverified | ❌ NOT implemented (unverified exact blocks fallback) |
| Soft cap + Round outcome | Truncated skipped before round | ✅ Implemented (line 308) |
| Session isolation + Leakage | Sessions independent | ✅ Design only |
| Digest verification + Schema | `link_digest` in schema | ❌ Schema uses FNV-1a |

---

## 6. Validation Results (Current State)

| Validation | Command | Result |
|------------|---------|--------|
| Full workspace tests | `cargo test --workspace` | **353 passed, 0 failed** |
| Integration bridge tests | `cargo test -p retrocycles-arena-bridge` | **298 passed, 26 ignored** |
| Release build | `cargo build -p retrocycles-arena-bridge --release` | **Success** |
| Strict Clippy | `cargo clippy -p retrocycles-arena-bridge` | **11 warnings (no new), 0 errors** |

**Note:** All tests pass because they test the **current implementation**, which still has the D1-D6 defects. The tests were written for the current (buggy) behavior.

---

## 6. Overall Acceptance Decision

**NOT ACCEPTED**

The Step 8A-2 remediation is **a design document only**. None of the six critical defects (D1–D6) have been implemented in the actual codebase. The remediation document describes *intended* changes but **no implementation has been performed**.

**All six defects (D1–D6) remain fully present in the actual codebase.**

---

## 7. Document Updates Required

| Document | Required Update |
|----------|-----------------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 8A-3 entry recording NOT ACCEPTED |
| `ROADMAP.md` | Add Step 8A-3 entry recording NOT ACCEPTED |

---

## 8. Remaining Defects and Exact Required Corrections

### D1 — Outcome Digest Sentinel
**Required:** Add `has_outcome: u8` field to `TransitionLinkRecord` (bump to 97 bytes, schema v2). Update `offline_linkage` to set `has_outcome = 1` only for verified outcomes. Update E3 to check `has_outcome == 1`.

### D2 — Exact-Match Fallback
**Required:** Rewrite `offline_linkage` to implement verified-first fallback:
1. Check exact matches → filter verified → if any verified, use exact
2. Else check tick-range → filter verified → if any verified, use tick-range
3. Else check round matches → filter verified → if any verified, use round
4. Else no outcome

### D3 — Provenance Fields
**Required:** Add all 11 provenance fields to `DATASETv2` schema. Implement extraction logic to populate from TRANSL01, TRANSV01, OUTCOMV01 chunks and manifests.

### D4 — Variable-Length Records
**Required:** Implement `DATASETv2` framed format with length-prefixed records. Define frame header, payload structure, chunk format. Update `SerializedObservation` to length-prefixed format.

### D5 — Round-Level Fallback
**Required:** Remove round-level fallback logic. Add minimum 3 sessions check. Fail dataset construction if `< 3 sessions`.

### D6 — SHA-256 for Sample Identity
**Required:** Replace FNV-1a `link_digest` with SHA-256. Add domain separation. Keep FNV-1a for internal chunk checksums only.

---

## 7. Validation Results and Limitations

| Validation | Result | Limitation |
|------------|--------|------------|
| Workspace tests | 353 passed | Tests current (buggy) behavior |
| Bridge tests | 298 passed | Tests current (buggy) behavior |
| Release build | Success | Builds current (buggy) code |
| Clippy | 11 warnings | No new warnings |

**Limitation:** Tests validate current behavior, not the remediated design. No tests exist for the remediated design because it hasn't been implemented.

---

## 8. Step 8B Authorization Status

**Step 8B implementation remains NOT authorized.**

The remediation design (Step 8A-2) is complete on paper, but **no implementation exists**. Step 8B requires:
1. Implementation of all six fixes (D1–D6)
2. Passing of all existing tests (regression)
3. New tests for the fixed behavior
4. Independent Step 8A-3 re-audit acceptance

---

## 9. Deliverable

**`docs/phase7-stage3-step8a3-independent-design-reaudit.md`** — this document

**Decision: NOT ACCEPTED** — All six defects (D1–D6) remain unimplemented in the actual codebase. The remediation document describes a design that has not been implemented. Step 8B implementation remains NOT authorized.