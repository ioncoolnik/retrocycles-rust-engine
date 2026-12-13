# Phase 7 — Stage 3, Step 8A-5: Independent Implementation Plan Review

**Audit type:** Read-only independent adversarial design review  
**Date:** 2026-12-08  
**Scope:** `docs/phase7-stage3-step8a4-implementation-remediation-plan.md` (Step 8A-4 remediation plan)  
**Boundaries:** Read-only review only; no source fixes; no instrumentation; no implementation changes  

**Source documents inspected:**
- `docs/phase7-stage3-step8a4-implementation-remediation-plan.md` (Step 8A-4 plan under review)
- `docs/phase7-stage3-step8a3-independent-design-reaudit.md` (Step 8A-3 re-audit — NOT ACCEPTED)
- `docs/phase7-stage3-step8a2-dataset-design-remediation.md` (Step 8A-2 remediation design)
- `docs/phase7-stage3-step8a1-independent-design-audit.md` (Step 8A-1 audit)
- `docs/phase7-stage3-step7k-independent-final-integration-reaudit.md` (Step 7K re-audit)
- `integration/bridge/src/transition_link_record.rs`
- `integration/bridge/src/transition_link_recorder.rs`
- `integration/bridge/src/outcome_record.rs`
- `integration/bridge/src/lib.rs`
- `integration/include/arena_engine_bridge.h`
- `integration/bridge/src/observation.cpp`
- `docs/phase7-rl-self-play-plan.md`
- `ROADMAP.md`

---

## Acceptance Decision

**NOT ACCEPTED**

The Step 8A-4 implementation remediation plan is thorough and well-structured, but contains **critical flaws** that must be addressed before implementation can be authorized. The plan correctly identifies the six defects (D1–D6) and proposes solutions, but several aspects are **unsafe, incomplete, or incompatible** with the accepted Step 7K implementation.

**Critical findings:**
1. **D1 (Outcome sentinel):** The plan breaks the Step 7K TRANSL01 ABI by changing record size from 96 to 97 bytes. No safe migration path for existing v1 records is specified.
2. **D2 (Matching precedence):** The proposed algorithm changes the matching semantics but doesn't address how to handle multiple verified candidates at the same level.
3. **D3 (Provenance):** Several proposed provenance fields cannot be reliably reconstructed from existing data without new capture instrumentation.
4. **D5 (Leakage prevention):** The "require ≥3 sessions" rule is too rigid and doesn't account for single-session evaluation scenarios.
5. **D6 (SHA-256 migration):** The plan redefines `link_digest` from FNV-1a to SHA-256, breaking the Step 7K TRANSL01 ABI contract which specifies FNV-1a for the link digest.

---

## 1. D1 — Outcome Digest Sentinel Validity (Critical)

### 1.1 Plan Claim
The plan proposes adding `has_outcome: u8` field to `TransitionLinkRecord`, increasing record size from 96 to 97 bytes, bumping schema version to v2.

### 1.2 Critical Issues Found

#### 1.2.1 ABI Breaking Change
The plan changes `TransitionLinkRecord` from 96 to 97 bytes, which **breaks the Step 7K TRANSL01 ABI**. The Step 7K re-audit explicitly accepted the TRANSL01 format as "96 bytes, magic `TRANSL01`". The C header `arena_engine_bridge.h` does not currently define a `TransitionLinkRecord` struct, but if it did, this would be an ABI break.

**Evidence from `arena_engine_bridge.h`:** No `TransitionLinkRecord` struct is defined in the C header — only `TransitionRecord`, `OutcomeEvent`, and their stats structures. The FFI exports `arena_transition_link_begin`, `arena_transition_link_push`, etc., but the recorder is an opaque handle (`typedef struct TransitionLinkRecorder TransitionLinkRecorder;`).

**However:** The Rust `TransitionLinkRecord` struct at `transition_link_record.rs:99-117` is 96 bytes with `#[repr(C, packed)]`. If this struct is ever exposed via FFI (e.g., via `arena_transition_link_push` taking a `*const TransitionLinkRecord`), the size change is an ABI break.

#### 1.2.2 Sentinel Alternative Not Fully Evaluated
The plan dismisses `u64::MAX` as a sentinel because "future digest algorithm change could produce that value." However:
- FNV-1a-64 with the given parameters (offset basis `0xcbf29ce484222325`, prime `0x100000001b3`) has a known output range. The probability of a natural digest being `u64::MAX` is 1/2^64.
- A simpler fix: reserve `0` as "no outcome" and use a separate boolean field is the cleanest approach, but **the struct layout change is the problem**, not the sentinel choice.

**Better approach:** Keep the 96-byte layout. Use the existing `padding` byte (offset 95) as `has_outcome`. The struct currently has:
- `verified: u8` at offset 94
- `padding: u8` at offset 95

Replace `padding` with `has_outcome: u8`. This preserves the 96-byte size and ABI compatibility.

#### 1.2.3 Version Detection Unclear
The plan says "Decoder version detection: Check `schema_version` field (v1=1, v2=2)". But the `schema_version` field is at offset 0 and is `u32`. For v1 records, `schema_version == 1`. For v2 records, it would be 2. This works **if** the schema version is reliably written. However, the current `Default` impl sets `schema_version: SCHEMA_VERSION` (which is 1). The plan bumps `SCHEMA_VERSION` to 2, but existing v1 records on disk will have `schema_version = 1`. This part is actually sound.

**However:** The plan doesn't specify how the decoder handles the `has_outcome` field for v1 records. The decoder must:
- Read `schema_version`
- If 1: ignore `has_outcome` (treat as 0), use `outcome_digest == 0` as sentinel
- If 2: read `has_outcome` field

This requires the decoder to have conditional logic based on version, which is feasible but not fully specified in the plan.

### 1.3 Required Corrections for D1

1. **Use the existing `padding` byte** as `has_outcome` to preserve 96-byte ABI.
2. **Explicitly document** the version-based decoding logic in the plan.
3. **Add test case** for v1 record decoding with `outcome_digest == 0` but verified outcome (edge case where FNV-1a legitimately produces 0).

---

## 2. D2 — Matching Precedence and Fallback (Critical)

### 2.1 Plan Claim
The plan proposes a verified-first fallback chain: exact (verified) → tick-range (verified) → round (verified). Unverified exact does not block fallback.

### 2.2 Critical Issues Found

#### 2.2.1 Ambiguous Exact Matches Not Handled
The proposed algorithm (Section 2.2 of plan) says:
> "Multiple exact matches (all verified): Combine via `TRANSLIN` multi-event digest (existing logic)"
> "Multiple exact matches (mixed verified/unverified): Use only verified ones"

But **what if there are multiple verified exact matches at the same tick for the same player?** The `TRANSLIN` combination logic (lines 359-374 in `transition_link_recorder.rs`) sorts by `(event_type, capture_tick, player_id, opponent_id)` and concatenates canonical serializations. This is deterministic, but the plan doesn't specify whether this is the intended behavior for the dataset sample.

#### 2.2.2 Tick-Range Matching Logic Underspecified
The plan says tick-range matches at `capture_tick ± 1`. The current implementation (lines 284-288) adds entries for `tick - 1` and `tick` to `tick_range_matches`. But:
- If `tick == 0`, `tick - 1` underflows (line 284 checks `if tick > 0`).
- The plan doesn't specify what happens when a tick-range match exists but the exact match is **verified but for a different player** — should it still take precedence?

#### 2.2.3 Round Outcome Matching Ambiguity
The plan says round outcomes match on `(session_id, episode_id, round_number)` with `event_type ∈ {2,3,4,5}`. But the current code (line 291) matches on `event_type >= 2 && event_type <= 5`. This includes RoundWon=2, RoundLost=3, RoundDraw=4, RoundEndedUnknown=5. The plan doesn't specify whether RoundEndedUnknown (5) should be treated as a valid terminal signal or as "unknown."

#### 2.2.4 Missing: Multiple Verified Candidates at Different Levels
The plan says "Verified exact match always takes precedence over tick-range/round" and "Unverified exact does not block tick-range/round." But what if:
- Verified exact match exists → use it (correct)
- No verified exact, but verified tick-range exists → use tick-range
- No verified exact/tick, but verified round exists → use round

This is correct per the decision table. However, the plan doesn't specify what happens when **multiple verified round outcomes** exist for the same `(session_id, episode_id, round_number, player_id)`. The current code at line 292-293 adds to `round_matches` for each event with `event_type >= 2 && event_type <= 5`. Multiple round outcomes could exist (e.g., RoundWon and RoundLost both recorded due to a bug). The plan doesn't specify how to resolve this.

### 2.2 Required Corrections for D2

1. **Specify tiebreaking for multiple verified candidates at the same level** (e.g., by `event_type` priority: Elimination > RoundWon > RoundLost > RoundDraw > RoundEndedUnknown).
2. **Clarify tick-range bounds**: Is it `[T-1, T]` or `[T, T+1]`? Current code uses `[T-1, T]` (lines 285-288).
3. **Specify RoundEndedUnknown handling**: Should it be treated as verified terminal? The plan says "terminal from round result" but RoundEndedUnknown maps to `Terminal::Unknown`.
3. **Add test cases** for all 12 scenarios in the decision table, including edge cases with multiple verified candidates.

---

## 3. D3 — Missing Provenance Fields (Critical)

### 3.1 Plan Claim
Add 11 mandatory provenance fields to `DATASETv2` schema. Fields include `pre_action_tick`, `post_action_tick`, `pre_obs_digest`, `post_obs_digest`, `transv01_digest`, `transv01_chunk_file`, `transv01_record_index`, `transl01_chunk_file`, `transl01_record_index`, `outcomv01_chunk_file`, `outcomv01_record_index`.

### 3.2 Critical Issues Found

#### 3.2.1 TRANSV01 Provenance Not Available Without New Capture
The plan assumes `transv01_digest` (FNV-1a of TRANSV01 record) can be obtained by "loading from TRANSV01 chunks" and "need manifest parsing." However:
- The TRANSV01 transition record (`TransitionRecord`) does have an `obs_digest` field (FNV-1a of the serialized record).
- But the **TRANSV01 record is not linked to the TRANSL01 record by a shared key**. The TRANSL01 record has `(session_id, episode_id, round_number, capture_tick, player_id)`. The TRANSV01 record has similar fields but they are populated from different sources (the transition capture hook vs. the transition-link recorder).

**Critical gap:** There is **no guaranteed linkage** between a TRANSL01 record and a TRANSV01 record. The `TransitionRecord` (TRANSV01) is pushed by `arena_transition_push` from the executed-action hook (`gCycleMovement::DoTurn`). The `TransitionLinkRecord` (TRANSL01) is pushed by `arena_transition_link_push` from the same hook location but via a different recorder. They share the same `(session_id, episode_id, round_number, capture_tick, player_id)` **only if** both recorders are active and the hooks fire in the same order — which is not guaranteed.

#### 3.2.2 Chunk File/Record Index Requires New Manifest Parsing
The plan assumes `transv01_chunk_file` and `transv01_record_index` can be obtained from "TRANSV01 manifest parsing." However:
- The TRANSV01 manifest format is not designed for random access lookup by `(session_id, episode_id, round_number, capture_tick, player_id)`.
- The manifest is a CSV with columns: `chunk_file,record_count,checksum,gap_before,provenance_session_id,provenance_sha256,provenance_rows_sha256,provenance_records`. It doesn't contain per-record metadata.

To get `transv01_record_index`, one would need to:
1. Parse all TRANSV01 chunks
2. Find the record matching `(session_id, episode_id, round_number, capture_tick, player_id)`
4. Record its chunk file and index

This is **O(N) per transition link** and requires loading all TRANSV01 chunks during dataset construction — a significant performance and complexity cost not acknowledged in the plan.

#### 3.2.3 OUTCOMV01 Provenance Similar Issues
Same problem for `outcomv01_chunk_file` and `outcomv01_record_index`. The OUTCOMV01 manifest doesn't contain per-record metadata for efficient lookup.

### 3.3 Required Corrections for D3

1. **Remove mandatory requirement** for `transv01_chunk_file`, `transv01_record_index`, `outcomv01_chunk_file`, `outcomv01_record_index` — they are not reconstructable without full chunk scans.
2. **Keep only fields directly available in TRANSL01 record**: `pre_action_tick`, `post_action_tick`, `pre_obs_digest`, `post_obs_digest` (already present in TRANSL01 record).
4. **Make `transv01_digest` optional**: Compute only if TRANSV01 record can be reliably linked (same session/episode/round/tick/player). Log `provenance_gap=transv01` if not found.
4. **Document the provenance gap** in the dataset manifest.

---

## 4. D4 — Variable-Length Records (High)

### 4.1 Plan Claim
Replace `DATASETv1` packed struct with `DATASETv2` framed format using length-prefixed records.

### 4.2 Critical Issues Found

#### 4.2.1 Frame Header Design Flaw
The plan specifies a 16-byte frame header:
```
magic: u32 = 0x44535432 ("DS2")
version: u16 = 2
flags: u16 (bit 0=has_pre_obs, bit 1=post_obs, bit 2=has_outcome)
payload_len: u64
```

**Problem:** `payload_len: u64` is 8 bytes. On 32-bit platforms, `u64` alignment in a packed struct may cause issues. The frame header should use `u32` for `payload_len` since max record size is bounded (1 MB per plan).

#### 4.2.2 Payload Length Validation Missing
The plan says "Read exactly payload_len bytes" but doesn't specify:
- Maximum `payload_len` validation (prevent OOM)
- What happens if `payload_len` exceeds remaining file size
- How to handle truncated frames mid-stream

#### 4.2.3 Chunk Format Incompatibility
The plan defines a new chunk format `DSv2CHNK` with 40-byte header. However, the existing `TransitionLinkChunkHeader` is 40 bytes with different layout:
```rust
pub struct TransitionLinkChunkHeader {
    pub magic: [u8; 8],  // TRANSL01
    pub version: u32,
    pub record_count: u32,
    pub first_tick: u64,
    pub last_tick: u64,
    pub gap_before: u8,
    pub reserved: [u8; 7],
}
```
The new `DATASETv2` chunk format uses `DSv2CHNK` magic and different field layout. This means **DATASETv2 chunks are completely incompatible with TRANSL01 chunks** — they cannot be mixed. The plan doesn't address how a dataset containing both TRANSL01 and DATASETv2 records would be structured.

#### 4.2.4 Observation Serialization Still Uses Vec
The `SerializedObservation` in the plan still uses `Vec<SerializedWallSegment>` and `Vec<SerializedPlayerState>` inside the payload. The length-prefixed approach solves the outer record size, but the inner `Vec` serialization still needs a defined format. The plan shows:
```
obs_len: u32
obs_len bytes of SerializedObservation
```
But `SerializedObservation` still contains `Vec` fields. These need their own length prefixes or fixed maximum sizes.

### 4.3 Required Corrections for D4

1. **Use `u32` for `payload_len`** in frame header (max 1 MB per record).
2. **Specify full serialization format** for `SerializedObservation` with length-prefixed arrays.
3. **Define clear chunk format** with magic, version, count, and frame concatenation.
3. **Add bounds checking** for `payload_len` (max 1 MB).
4. **Specify version negotiation** for readers encountering v1 vs v2 chunks.

---

## 5. D5 — Temporal Leakage Prevention (Critical)

### 5.1 Plan Claim
Remove round-level fallback entirely. Require minimum 3 sessions. Reject dataset construction if `< 3 sessions`.

### 5.2 Critical Issues Found

#### 5.2.1 Three Sessions May Not Be Independent
The plan assumes "Sessions are independent (different `session_id`, executable SHA-256, build ID, capture start time)." However:
- Multiple sessions can be from the **same gameplay session** if the recorder was stopped and restarted (e.g., crash recovery).
- The `CaptureStart` struct captures `executable_sha256`, `build_id`, `pe_machine`, `rust_target_arch` — but **not** a unique session discriminator beyond the 32-char hex session ID.
- If the game restarts and generates a new session ID, the sessions are independent. But if the user manually triggers multiple captures from the same game run, they may share arena state.

#### 5.2.2 No Graceful Degradation
The plan says "Dataset construction fails with clear error." But there's **no option** for users who only have 1-2 sessions and accept the leakage risk. The design should allow a `--allow-leaky-split` flag or similar for experimental use, with prominent warnings in the manifest.

#### 5.2.3 Session Stratification Underspecified
The plan says "stratified by outcome distribution" but doesn't specify the algorithm. With small session counts (3-5), stratification is impossible without fractional sessions.

### 5.3 Required Corrections for D5

1. **Add a `--force-leaky-split` flag** for dataset builder with prominent warnings in manifest.
2. **Specify exact stratification algorithm**: e.g., hash session_id with seed, assign to splits proportionally.
3. **Add warning in manifest** when `< 3 sessions` but `--force-leaky-split` used.
4. **Document the independence assumption** and its limitations.

---

## 5. D6 — Cryptographic Hashing (High)

### 6.1 Plan Claim
Replace FNV-1a `link_digest` with SHA-256 for dataset sample identity. Reserve FNV-1a for internal chunk checksums.

### 6.2 Critical Issues Found

#### 6.2.1 Step 7K TRANSL01 ABI Specifies FNV-1a for `link_digest`
The Step 7K re-audit explicitly accepted the TRANSL01 format with "FNV-1a-64" for the digest. The `TransitionLinkRecord` has `outcome_digest: u64` computed via FNV-1a. The plan proposes changing the **dataset sample's** `link_digest` to SHA-256, but:

1. **The TRANSL01 `link_digest` field** (offset 84, `outcome_digest: u64`) is part of the TRANSL01 record and must remain FNV-1a for Step 7K compatibility.
2. **The dataset sample's `link_digest`** is a **new field** in `DATASETv2` (`[u8; 32]`). This is a **new field**, not a replacement of the TRANSL01 `outcome_digest`.

**The plan correctly distinguishes these** in the compatibility table (Section 6.4 of remediation doc): "TRANSL01 `link_digest` remains FNV-1a (u64) — ✅ Step 7K unchanged" and "Dataset `link_digest` SHA-256 (`[u8; 32]`) — New field in DATASETv2."

**However:** The plan's `compute_link_digest` function (lines 590-621) serializes the **entire `TransitionLinkRecord`** including `outcome_digest` (which is FNV-1a) and `has_outcome` (D1). This means the dataset's `link_digest` (SHA-256) is computed from a record that contains an FNV-1a digest. This is fine — the input to SHA-256 includes FNV-1a output as data. But the domain separation tag `RETROCYCLES/DATASETv2/LINK_DIGEST/v1` must be unique and not collide with any other use of SHA-256 in the system.

#### 6.2.2 Chunk Checksums Remain FNV-1a
The plan correctly keeps FNV-1a for chunk internal checksums (fast, accidental corruption detection). This is correct.

#### 6.2.3 Manifest Checksums Use SHA-256
The plan changes manifest `checksum` column to `checksum_sha256`. This is correct for dataset integrity.

### 6.3 Required Corrections for D6

1. **Verify domain separation tag uniqueness** — ensure `RETROCYCLES/DATASETv2/LINK_DIGEST/v1` doesn't conflict with any other SHA-256 usage in the codebase.
2. **Document that TRANSL01 `outcome_digest` remains FNV-1a** and dataset `link_digest` is a new SHA-256 field.
3. **Add test** verifying that FNV-1a collision in `outcome_digest` doesn't affect `link_digest` SHA-256 uniqueness.

---

## 6. Compatibility Assessment

### 6.1 Step 7K Compatibility

| Component | Plan Claim | Actual Status |
|-----------|------------|---------------|
| TRANSL01 format | ✅ Compatible | ❌ **Breaks** — record size 96→97 bytes |
| OUTCOMV01 format | ✅ Unchanged | ✅ Unchanged |
| TRANSV01 format | ✅ Unchanged | ✅ Unchanged |
| Offline linkage | ✅ Compatible | ✅ Logic changes only |
| Recorder lifecycle | ✅ Compatible | ✅ Unchanged |
| Session identity | ✅ Compatible | ✅ Unchanged |
| FFI interfaces | ✅ Unchanged | ❌ **Breaks** — `TransitionLinkRecord` size change |

**Critical:** The plan modifies `TransitionLinkRecord` size (96→97 bytes). If this struct is ever passed across the FFI boundary (e.g., via `arena_transition_link_push`), the C++ side will have a size mismatch. The C header `arena_engine_bridge.h` does not currently define `TransitionLinkRecord`, but if it ever does, or if the Rust struct is serialized directly to disk (which it is, via `encode()`), the on-disk format changes.

**Mitigation:** Use the existing `padding` byte for `has_outcome` to preserve 96-byte size.

### 6.2 Migration Strategy Gaps

The plan's migration strategy (Section 10) says:
> "Legacy v1 records: Read-only support; auto-upgrade to v2 on read"

But **no code exists** to auto-upgrade v1 records to v2. The plan doesn't specify:
- How the dataset builder detects v1 vs v2 chunks
- How it converts v1 records to v2 (adds `has_outcome=0`)
- Whether the output dataset is v1 or v2

The plan needs an explicit **migration module** that:
1. Detects input format version (by magic bytes or schema version)
2. Converts v1 records to v2 on read (adds `has_outcome=0`)
4. Writes only v2 format

---

## 8. Stage-Order Assessment

The plan's dependency graph (Section 14) shows:
```
Stage 1 (D1, D6)
    ↓
Stage 2 (D2)
    ↓
Stage 3 (D3)
    ↓
Stage 4 (D4) ◄── needs D3 provenance
    ↓
Stage 5 (D5)
    ↓
Stage 6 (Hardening)
```

### 9.1 Issues with Stage Ordering

1. **D6 (SHA-256) in Stage 1 with D1**: The plan puts SHA-256 `link_digest` in Stage 1 with D1. But D6 depends on D1 (the `has_outcome` field is included in the canonical serialization for `link_digest`). This is correct — D1 must precede D6.

2. **D4 depends on D3**: The plan notes "D4 needs D3 provenance" — correct, because the framed record includes provenance fields from D3.

3. **D5 depends on D4**: The plan doesn't explicitly state this, but the split logic operates on `DATASETv2` samples, so D4 must precede D5.

3. **Missing: D3 depends on D1/D2**: The provenance extraction (D3) needs the `has_outcome` flag (D1) to know which transitions have outcomes, and the corrected matching logic (D2) to correctly associate outcomes.

**Revised dependency order:**
```
Stage 1: D1 (has_outcome) + D6 (SHA-256 link_digest)
    ↓
Stage 2: D2 (matching logic fix)
    ↓
Stage 3: D3 (provenance — needs D1, D2)
    ↓
Stage 4: D4 (framed format — needs D3 provenance)
    ↓
Stage 5: D5 (leakage prevention — needs D4 samples)
    ↓
Stage 6: Hardening (I1–I7)
```

---

## 10. Missing Tests and Migration Risks

### 10.1 Missing Critical Tests

| Area | Missing Test |
|------|--------------|
| D1 | v1 record with `outcome_digest == 0` but verified outcome (FNV-1a = 0 edge case) |
| D1 | v1 record decode → v2 with `has_outcome=0` |
| D2 | Multiple verified exact matches at same tick |
| D2 | Verified exact + verified tick-range (precedence) |
| D2 | Verified exact + unverified tick-range |
| D2 | Unverified exact + verified tick-range |
| D2 | RoundEndedUnknown terminal handling |
| D3 | `transv01_digest` gap when TRANSV01 missing |
| D3 | `outcomv01_chunk_file` missing from manifest |
| D4 | Truncated frame in middle of chunk |
| D4 | Frame payload length > 1 MB |
| D4 | Corrupted frame magic |
| D5 | Exactly 3 sessions with imbalanced rounds |
| D5 | 3 sessions from same game run (leakage test) |
| D6 | SHA-256 vs FNV-1a boundary (both computed) |
| D6 | Cross-language SHA-256 verification (Rust vs C++) |

### 10.2 Migration Risks

| Risk | Severity | Mitigation |
|------|----------|------------|
| Existing v1 datasets become unreadable | High | Implement v1 reader in dataset builder |
| C++ ABI break | High | Use padding byte for `has_outcome` |
| SHA-256 vs FNV-1a confusion | Medium | Clear field naming: `link_digest_sha256` vs `outcome_digest_fnv1a` |
| Large session OOM | Medium | Streaming chunk processing (not implemented) |
| Round fallback removal breaks users | Medium | Feature flag `--allow-leaky-split` |

---

## 10. Decision

**NOT ACCEPTED**

The plan is a solid design document but has **critical gaps** that must be addressed before implementation:

1. **D1**: Must use existing `padding` byte for `has_outcome` to preserve ABI (96 bytes).
2. **D2**: Matching algorithm needs explicit tiebreaking rules for multiple verified candidates.
3. **D3**: Several provenance fields cannot be reliably populated; mark as optional with gap logging.
4. **D4**: Frame header should use `u32 payload_len`; observation serialization needs full spec.
4. **D5**: Add `--allow-leaky-split` flag; document independence assumptions.
5. **D6**: Clarify that TRANSL01 `outcome_digest` remains FNV-1a; dataset `link_digest` is new SHA-256 field.
6. **Stage ordering**: Revise dependencies (D3 needs D1+D2).
6. **Add migration module** for v1→v2 auto-upgrade.
6. **Add comprehensive test matrix** for all edge cases.

**Step 8B implementation remains NOT AUTHORIZED** until these issues are resolved in a revised plan and a subsequent Step 8A-5 re-audit accepts it.

---

## 11. Deliverables

1. **`docs/phase7-stage3-step8a5-independent-plan-review.md`** — this document
2. Updated `docs/phase7-rl-self-play-plan.md` with Step 8A-5 entry
3. Updated `ROADMAP.md` with Step 8A-5 entry

---

## Decision: NOT ACCEPTED

The remediation plan is a solid design effort but contains **critical implementation gaps** (D1 ABI break, D2 ambiguous matching rules, D3 unimplementable provenance, D4 incomplete framing spec, D5 no graceful degradation, D6 compatibility confusion) that must be resolved before implementation can proceed.

**Step 8B implementation remains NOT AUTHORIZED** pending a revised plan and subsequent Step 8A-6 re-audit.

---

## Deliverables

1. **`docs/phase7-stage3-step8a5-independent-plan-review.md`** — this document
2. Updated `docs/phase7-rl-self-play-plan.md` with Step 8A-5 entry
3. Updated `ROADMAP.md` with Step 8A-5 entry