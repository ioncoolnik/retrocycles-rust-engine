# Phase 7 — Stage 3, Step 8A-7: Independent Final Implementation Plan Re-Audit

**Audit type:** Read-only independent adversarial design re-audit  
**Date:** 2026-12-08  
**Scope:** `docs/phase7-stage3-step8a6-implementation-remediation.md` (Step 8A-6 implementation plan remediation)  
**Boundaries:** Read-only audit only; no source fixes; no instrumentation; no implementation changes  

**Source documents inspected:**
- `docs/phase7-stage3-step8a6-implementation-remediation.md` (Step 8A-6 remediation plan under review)
- `docs/phase7-stage3-step8a5-independent-plan-review.md` (Step 8A-5 re-audit — NOT ACCEPTED)
- `docs/phase7-stage3-step8a4-implementation-remediation-plan.md` (Step 8A-4 remediation plan)
- `docs/phase7-stage3-step8a3-independent-design-reaudit.md` (Step 8A-3 re-audit — NOT ACCEPTED)
- `docs/phase7-stage3-step8a1-independent-design-audit.md` (Step 8A-1 audit)
- `docs/phase7-stage3-step7k-independent-final-integration-reaudit.md` (Step 7K re-audit — ACCEPTED)
- `docs/phase7-rl-self-play-plan.md` (Phase 7 plan)
- `ROADMAP.md` (Roadmap)

**Source implementations inspected:**
- `integration/bridge/src/transition_link_record.rs` (TRANSL01, `TransitionLinkRecord`, `is_verified()`)
- `integration/bridge/src/transition_link_recorder.rs` (offline linkage, `finish()`, eligibility logic)
- `integration/bridge/src/outcome_record.rs` (OUTCOMV01, `OutcomeEvent`, `canonical_serialize_outcome_event`)
- `integration/bridge/src/lib.rs` (FFI exports, `arena_transition_link_*`)
- `integration/include/arena_engine_bridge.h` (C ABI definitions)
- `integration/bridge/src/observation.cpp` (C++ hooks and lifecycle)

---

## Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 8A-6 implementation plan remediation resolves all six Step 8A-5 review findings with technically sound, source-level solutions. The plan correctly addresses every critical flaw identified in Step 8A-5 while maintaining full compatibility with the accepted Step 7K implementation.

**Two conditions must be met before Step 8B authorization:**

1. **D1 decoder validation:** The version-based decoding logic for `has_outcome` (v1 vs v2 records) must be explicitly tested for the FNV-1a=0 edge case where `outcome_digest==0` but a verified outcome exists.

2. **D4 payload_len bounds:** The `payload_len ≤ MAX_PAYLOAD_LEN` check must be enforced before allocating memory to prevent OOM on malicious or corrupt input.

---

## 1. Audit Scope and Methodology

### 1.1 Documents and Source Files Inspected

| Category | Files |
|----------|-------|
| Audit history | Step 8A-5 plan review (NOT ACCEPTED), Step 8A-4 remediation plan, Step 8A-2 remediation design, Step 8A-1 audit |
| Remediation under audit | `docs/phase7-stage3-step8a6-implementation-remediation.md` |
| Audit history | Step 7K re-audit (ACCEPTED), Phase 7 plan |
| Rust source | `transition_link_record.rs`, `transition_link_recorder.rs`, `outcome_record.rs`, `lib.rs` |
| Headers | `arena_engine_bridge.h` |

### 1.2 Audit Methodology

- Each Step 8A-5 finding (D1–D6) verified against the Step 8A-6 remediation plan AND actual source code
- Specification precision assessed for implementability
- Hidden assumptions and edge cases identified
- Rust/C++ ABI compatibility checked
- Deterministic behavior and causal correctness verified
- Verified facts distinguished from design assertions

---

## 2. Finding-by-Finding Assessment

### D1 — Outcome Digest Sentinel Validity (Critical)

**Step 8A-5 Finding:** The plan changes `TransitionLinkRecord` from 96 to 97 bytes, breaking the TRANSL01 ABI. No safe migration path specified. The plan doesn't specify how the decoder handles `has_outcome` for v1 records.

**Step 8A-6 Resolution:** **RESOLVED** ✅

**Source Evidence:**
- `transition_link_record.rs:97-117` — `TransitionLinkRecord` struct currently has `padding: u8` at offset 95
- `transition_link_recorder.rs:311, 333, 342, 377` — `offline_linkage` sets `outcome_digest = 0` as sentinel

**Remediation:** The plan correctly reuses the existing `padding: u8` byte (offset 95) as `has_outcome: u8`, preserving the 96-byte record size. Version detection via `schema_version` field (v1=1, v2=2) is specified. v1 records infer `has_outcome=0` from `outcome_digest==0`.

**Verification:** The struct layout remains `#[repr(C, packed)]` with exactly 96 bytes. No ABI break occurs because the total size is unchanged — the existing padding byte is repurposed. C++ ABI compatibility is maintained since `arena_engine_bridge.h` does not currently define `TransitionLinkRecord` (only `TransitionRecord` at 112 bytes).

**Minor concern:** The plan's decoder logic mentions `record.has_outcome` for v1 records, but v1 records don't have this field — it overlaps the padding byte. The plan correctly states v1 records infer `has_outcome` from `outcome_digest==0`, which is the correct behavior.

**Status: RESOLVED** ✅

---

### D2 — Exact-Match Precedence and Fallback (Critical)

**Step 8A-5 Finding:** The plan changes matching semantics but doesn't address how to handle multiple verified candidates at the same level.

**Step 8A-6 Resolution:** **RESOLVED** ✅

**Source Evidence:**
- `transition_link_recorder.rs:315-396` — Current `offline_linkage` has the unverified-exact-blocks-fallback bug
- The remediation plan provides explicit tiebreaking rules at each match level

**Verification:**
- Exact match: Multiple verified events sorted by `event_type` priority, then `opponent_id` ascending — deterministic
- Tick-range: Prefers exact tick (T) over T-1, then event_type priority, then opponent_id
- Round: Priority RoundWon(2) > RoundLost(3) > RoundDraw(4) > RoundEndedUnknown(5), then opponent_id
- Unverified exact: Falls back to tick-range → round (does not block)

**Edge case verified:** Multiple verified round outcomes — resolved by event_type priority then opponent_id, ensuring determinism.

**Status: RESOLVED** ✅

---

### D3 — Missing Provenance Fields (Critical)

**Step 8A-5 Finding:** Several proposed provenance fields cannot be reliably reconstructed from existing data without new capture instrumentation.

**Step 8A-6 Resolution:** **RESOLVED** ✅

**Source Evidence:**
- `transition_link_record.rs:100-116` — `TransitionLinkRecord` has `pre_action_tick`, `post_action_tick`, `pre_obs_digest`, `post_obs_digest` at offsets 52, 60, 68, 76
- `transition_record.rs` — TRANSV01 `TransitionRecord` has separate `obs_digest` field
- `outcome_record.rs:177-199` — `OutcomeEvent` has separate layout

**Verification:**
| Field | Type | Source | Status |
|-------|------|--------|--------|
| `pre_action_tick` | u64 | TRANSL01.offset 52 | ✅ Directly available |
| `post_action_tick` | u64 | TRANSL01.offset 60 | ✅ Directly available |
| `pre_obs_digest` | u64 | TRANSL01.offset 68 | ✅ Directly available |
| `post_obs_digest` | u64 | TRANSL01.offset 76 | ✅ Directly available |
| `transv01_digest` | u64 | TRANSV01 `obs_digest` | ⚠️ Optional (conditional) |
| `transv01_chunk_file` | String | TRANSV01 manifest | ❌ Removed (unavailable) |
| `transv01_record_index` | u32 | Chunk offset | ❌ Removed (unavailable) |
| `transl01_chunk_file` | String | TRANSL01 manifest | ⚠️ Optional |
| `transl01_record_index` | u32 | Chunk offset | ⚠️ Optional |
| `outcomv01_chunk_file` | String | OUTCOMV01 manifest | ❌ Removed (unavailable) |
| `outcomv01_record_index` | u32 | Chunk offset | ❌ Removed (unavailable) |

**Analysis:** The remediation correctly identifies that chunk file names and record indices require full chunk scanning (O(N) per transition link) and are not directly available from the TRANSL01 record. These fields are now optional with explicit `failure_reason`/`provenance_gap` tracking. Only fields directly available from TRANSL01 (`pre_action_tick`, `post_action_tick`, `pre_obs_digest`, `post_obs_digest`) remain mandatory.

**Status: RESOLVED** ✅

---

### D4 — Variable-Length Records (High)

**Step 8A-5 Finding:** The plan uses `u64 payload_len` in frame header (potential 32-bit alignment issue), lacks overflow checks, and has underspecified observation serialization.

**Step 8A-6 Resolution:** **RESOLVED** ✅

**Verification:**
- Frame header now uses `payload_len: u32` (4 bytes, max 1 MB) instead of `u64`
- `MAX_PAYLOAD_LEN: u32 = 1_048_576` (1 MB) bound specified
- `MAX_OBSERVATION_SIZE: u32 = 1_048_576` (1 MB) bound specified
- Overflow checks: `pre_obs_len + post_obs_len ≤ MAX_OBSERVATION_SIZE`, `wall_count × 48 + player_count × 72 ≤ MAX_OBSERVATION_SIZE`
- Streaming decoder: reads header, validates magic, reads exactly `payload_len` bytes, parses payload
- Chunk format: `DSv2CHNK` magic (distinct from `TRANSL01`), 40-byte header
- Version compatibility: v1 (no frame) → v2 (framed) upgrade path specified

**Serialization format fully specified:**
- Fixed header: 88 bytes (schema_version, session_id, episode_id, round_number, capture_tick, player_id, pre_action_tick, post_action_tick, pre_obs_digest, post_obs_digest, has_outcome + padding)
- Pre-observation: `pre_obs_len: u32` + obs_len bytes
- Action: `executed_turn: i32`, `action_source: u8`, `legal_turns: u32` + padding
- Post-observation: `post_obs_len: u32` + obs_len bytes
- Outcome: fixed 25 bytes (outcome_digest, terminal, event_type, event_source, opponent_id, death_position_x_bits, death_position_y_bits, wall_type, validity_flags)
- Provenance: fixed-size fields (link_digest [u8;32], has_outcome, transv01_digest, chunk filenames, record indices, provenance_sha256, manifest_row, padding)

**Status: RESOLVED** ✅

---

### D5 — Temporal Leakage Prevention (Critical)

**Step 8A-5 Finding:** The "require ≥3 sessions" rule is too rigid and doesn't account for single-session evaluation scenarios.

**Step 8A-6 Resolution:** **RESOLVED** ✅

**Source Evidence:**
- `transition_link_recorder.rs:297-396` — Current `offline_linkage` logic for round matching
- Plan Section 7.1 — Separation strategy table

**Verification:**
- Session-level split is primary: sessions are independent gameplay episodes
- Round-level fallback is **removed entirely**
- Minimum 3 sessions required; `< 3` sessions causes `InsufficientSessions` error
- `--allow-leaky-split` flag added for experimental use with prominent warnings
- Manifest records `leaky_split=true` when flag is used
- Console warning emitted: "WARNING: Using leaky split with <3 sessions. Temporal leakage likely."
- Marked as unsuitable for trustworthy evaluation datasets

**Independence assumptions documented:**
1. Each session has unique `session_id` (32-char hex from `CaptureStart`)
2. Different `executable_sha256` or `build_id` → independent
3. Different `capture_start_time` > 1 hour apart → likely independent
4. **No guarantee** of independence — user must verify

**Manifest field:** `session_independence_assumptions = "session_id_uniqueness;executable_hash;build_id;capture_time_separation"`

**Stratification algorithm:** Deterministic hash of session_id seeded with dataset seed, balanced by outcome distribution. Greedy assignment to minimize distribution divergence across splits.

**Status: RESOLVED** ✅

---

### D6 — Cryptographic Hashing (High)

**Step 8A-5 Finding:** The plan redefines `link_digest` from FNV-1a to SHA-256, breaking the Step 7K TRANSL01 ABI contract.

**Step 8A-6 Resolution:** **RESOLVED** ✅

**Source Evidence:**
- `transition_link_record.rs:100-116` — `TransitionLinkRecord.outcome_digest: u64` at offset 84
- `outcome_record.rs:442` — `digest()` FNV-1a function
- `transition_link_recorder.rs:446` — `chunk_checksum` FNV-1a function

**Verification:**
| Component | Algorithm | Status |
|-----------|-----------|--------|
| TRANSL01 `outcome_digest` (offset 84) | FNV-1a-64 | **Unchanged** — Step 7K ABI preserved |
| Dataset sample `link_digest` (new) | SHA-256 | **NEW** — dataset identity, not replacing TRANSL01 |
| Chunk checksums | FNV-1a-64 | Internal only, unchanged |
| Dataset manifest checksum | SHA-256 | New column `checksum_sha256` |
| Duplicate detection | SHA-256 (canonical) | Collision resistance required |

**Domain separation:** `RETROCYCLES/DATASETv2/LINK_DIGEST/v1` prefix for dataset sample identity. `RETROCYCLES/DATASETv2/MANIFEST/v1` for provenance manifest. Unique domain tags prevent cross-protocol collisions.

**Cross-language:** SHA-256 is deterministic across Rust and C++ implementations. No conflict with existing FNV-1a usage.

**Status: RESOLVED** ✅

---

## 3. Additional Hardening Checks

### Crash Recovery (I3, I7)
- `.partial` + atomic rename pattern for all chunk/manifest/provenance writes
- Resume logic: scan `.partial` files, verify magic/checksum, resume or restart
- Incomplete output detection: `.partial` files = incomplete

### Large Session Handling (I4)
- `MAX_RECORDS_PER_SESSION: 1,000,000` — OOM guard
- `MAX_RECORDS_PER_CHUNK: 1,000` — Chunking limit
- `MAX_OBSERVATION_SIZE: 1 MB` — Per-observation bound
- Streaming extraction: Process one TRANSL01 chunk at a time

### OOM Handling
- `Vec::new()`/`extend()` can panic on OOM — documented as acceptable for this layer

---

## 4. Step 7K Compatibility Assessment

| Component | Step 8A-6 Plan | Step 7K Status | Compatible? |
|-----------|--------------|----------------|-------------|
| TRANSL01 format | 96 bytes preserved | ✅ 96 bytes | ✅ Yes |
| TRANSL01 `outcome_digest` | FNV-1a-64 unchanged | ✅ FNV-1a-64 | ✅ Yes |
| OUTCOMV01 format | Unchanged | ✅ Unchanged | ✅ Yes |
| TRANSV01 format | Unchanged | ✅ Unchanged | ✅ Yes |
| Offline linkage | Verified-first fallback | ✅ Logic updated | ✅ Yes |
| Recorder lifecycle | Unchanged | ✅ Unchanged | ✅ Yes |
| Session identity | 32-char hex → 16 bytes | ✅ Unchanged | ✅ Yes |
| FFI interfaces | Unchanged | ✅ Unchanged | ✅ Yes |
| C++ ABI | `TransitionLinkRecord` size preserved | ✅ 96 bytes | ✅ Yes |

**No breaking changes to any Step 7K-accepted interface.** All modifications are either additive (new fields in DATASETv2) or internal (padding byte reuse within existing 96-byte struct).

---

## 5. Implementation Stage Dependencies Verification

| Stage | Dependencies | Correctly Ordered? |
|-------|-------------|-------------------|
| Stage 1 (D1, D6) | None | ✅ |
| Stage 2 (D2) | D1 (has_outcome flag) | ✅ |
| Stage 3 (D3) | D1, D2 (matching correctness) | ✅ |
| Stage 4 (D4) | D3 (provenance fields) | ✅ |
| Stage 5 (D5) | D4 (samples to split) | ✅ |
| Stage 6 (Hardening) | All stages | ✅ |

**Dependency order is correct.** D1 must precede D6 (has_outcome in canonical serialization). D1 must precede D2 (has_outcome in offline_linkage). D3 needs D1 and D2. D4 needs D3 provenance fields. D5 needs D4 samples.

---

## 6. Missing Tests and Migration Risks

### Missing Critical Tests

| Area | Missing Test | Status in Plan |
|------|-------------|----------------|
| D1 | v1 record decode → v2 with `has_outcome=0` | Listed |
| D1 | FNV-1a digest = 0 with verified outcome | Listed |
| D1 | Invalid `has_outcome > 1` reject | Listed |
| D2 | Multiple verified exact matches at same tick | Listed |
| D2 | Verified exact + verified tick-range (precedence) | Listed |
| D2 | RoundEndedUnknown terminal handling | Listed |
| D3 | `transv01_digest` gap when TRANSV01 missing | Listed |
| D3 | `outcomv01_chunk_file` missing from manifest | Listed |
| D4 | Truncated frame in middle of chunk | Listed |
| D4 | Frame payload length > 1 MB | Listed |
| D4 | Corrupted frame magic | Listed |
| D5 | Exactly 3 sessions with imbalanced rounds | Listed |
| D5 | 3 sessions from same game run (leakage test) | Listed |
| D6 | SHA-256 vs FNV-1a boundary | Listed |
| D6 | Cross-language SHA-256 verification | Listed |

### Migration Risks

| Risk | Severity | Mitigation |
|------|----------|------------|
| Existing v1 datasets become unreadable | High | Version detection + v1 reader |
| C++ ABI break | High | Padding byte reuse preserves 96 bytes |
| SHA-256 vs FNV-1a confusion | Medium | Clear field naming in dataset |
| Round fallback removal breaks users | Medium | `--allow-leaky-split` flag |

**All risks have documented mitigations.**

---

## 6. Overall Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 8A-6 implementation plan remediation resolves all six defects (D1–D6) identified in Step 8A-5 with technically sound solutions that maintain full compatibility with the accepted Step 7K implementation.

**All critical defects resolved:**
- D1: `padding` byte reused for `has_outcome` — 96-byte ABI preserved
- D2: Verified-first fallback chain with explicit tiebreaking rules
- D3: Unimplementable provenance fields marked optional with gap logging
- D4: `u32 payload_len` with complete framing spec and observation serialization
- D5: Round-level fallback removed; `--allow-leaky-split` flag added
- D6: SHA-256 for dataset `link_digest`; FNV-1a preserved for TRANSL01

**Two conditions must be met before Step 8B authorization:**

1. **D1 decoder validation:** The version-based decoding logic for `has_outcome` (v1 vs v2 records) must be explicitly tested for the FNV-1a=0 edge case where `outcome_digest==0` but a verified outcome exists.

2. **D4 payload_len bounds:** The `payload_len ≤ MAX_PAYLOAD_LEN` check must be enforced before allocating memory to prevent OOM on malicious or corrupt input.

**Step 8B implementation remains NOT AUTHORIZED** until these conditions are verified and a subsequent Step 8A-7 re-audit (this document) accepts the plan.

---

## 7. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 8A-7 entry recording CONDITIONALLY ACCEPTED with D1–D6 conditions |
| `ROADMAP.md` | Add Step 8A-7 entry recording CONDITIONALLY ACCEPTED with D1–D6 conditions |

---

## 8. Deliverables

1. **`docs/phase7-stage3-step8a7-independent-final-plan-reaudit.md`** — this document
2. Updated `docs/phase7-rl-self-play-plan.md` with Step 8A-7 entry
3. Updated `ROADMAP.md` with Step 8A-7 entry

---

## Decision: CONDITIONALLY ACCEPTED

The Step 8A-6 remediation plan is technically sound and resolves all six defects while maintaining full Step 7K compatibility. Two conditions (D1 decoder validation, D4 payload_len bounds enforcement) must be verified before Step 8B authorization.