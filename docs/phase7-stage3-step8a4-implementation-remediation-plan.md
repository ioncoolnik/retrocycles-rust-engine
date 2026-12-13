# Phase 7 — Stage 3, Step 8A-4: Implementation Gap Analysis and Remediation Plan

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 8A-4 (Implementation Gap Analysis and Remediation Plan)  
**Status:** Analysis and planning only — no implementation  
**Date:** 2026-12-08  
**Addresses:** `docs/phase7-stage3-step8a3-independent-design-reaudit.md` (Step 8A-3 re-audit — NOT ACCEPTED)  
**Prerequisites:** Step 7K ACCEPTED; Step 8A-1 audit (CONDITIONALLY ACCEPTED); Step 8A-2 remediation design (COMPLETE); Step 8A-3 re-audit (NOT ACCEPTED — no implementation)  

---

## Executive Summary

The Step 8A-3 independent re-audit confirmed that **none of the six defects (D1–D6) identified in Step 8A-1 have been implemented** in the actual codebase. The Step 8A-2 remediation document describes a complete design, but **zero implementation has been performed**. All six defects remain in the actual Rust source code.

This document provides a concrete, source-level remediation plan with:
- Exact files and functions requiring changes
- ABI and format compatibility analysis
- Ordered implementation stages with dependencies
- Test cases and validation criteria
- Migration and rollback strategy

---

## 1. Defect D1 — Outcome Digest Sentinel Validity (Critical) — CORRECTED

### 1.1 Source Evidence

**Current `TransitionLinkRecord` (transition_link_record.rs:99-117):**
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
    pub outcome_digest: u64,      // Used as sentinel (0 = no outcome)
    pub terminal: u8,
    pub truncated: u8,
    pub verified: u8,
    pub padding: u8,
}
```

**Current `offline_linkage` logic (transition_link_recorder.rs:311, 333, 342, 377):**
```rust
// Sets outcome_digest = 0 as sentinel for "no outcome"
record.outcome_digest = 0;  // Lines 311, 333, 342, 377
```

**FNV-1a digest function (transition_link_record.rs:256-265):**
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

### 1.2 Compatibility Analysis — CORRECTED

| Aspect | Impact | Mitigation |
|--------|--------|------------|
| **Record size** | **96 bytes preserved** | Reuse existing `padding` byte (offset 95) as `has_outcome` |
| **TRANSL01 chunk format** | `RECORD_SIZE` constant unchanged (96) | No chunk format change |
| **C++ ABI** | `arena_engine_bridge.h` struct definition | Update C header in lockstep; 96-byte layout preserved |
| **Existing v1 records** | Fully readable | Version detection in decoder; v1 infers `has_outcome` from `outcome_digest` |

### 1.3 Required Changes — CORRECTED

| File | Function/Struct | Change |
|------|-----------------|--------|
| `transition_link_record.rs` | `TransitionLinkRecord` struct | Replace `padding: u8` with `has_outcome: u8` at offset 95 |
| `transition_link_record.rs` | `RECORD_SIZE` constant | **Unchanged** (96 bytes) |
| `transition_link_record.rs` | `SCHEMA_VERSION` | Bump to 2 |
| `transition_link_record.rs` | `Default` impl | Initialize `has_outcome: 0` |
| `transition_link_record.rs` | `is_verified()` | Unchanged (doesn't check outcome) |
| `transition_link_record.rs` | `decode()` / version detection | Add version-aware decode logic |
| `transition_link_recorder.rs` | `offline_linkage` | Set `has_outcome = 1` only for verified outcomes |
| `transition_link_recorder.rs` | `offline_linkage` | Set `has_outcome = 0` for truncated/no-match/unverified |
| `lib.rs` | `TransitionLinkRecord` re-export | Re-export updated struct |
| `arena_engine_bridge.h` | `TransitionLinkRecord` struct | Update C struct to match 96-byte layout with `has_outcome` at offset 95 |

### 1.4 Backward Compatibility Strategy — CORRECTED

- **Decoder version detection**: Check `schema_version` field (v1=1, v2=2)
- **v1 records**: Implicitly `has_outcome = 0` (since `outcome_digest == 0` was the only sentinel); padding byte ignored
- **v2 records**: Use explicit `has_outcome` flag at offset 95 (replaces padding)
- **Dataset builder**: Must handle both versions during migration period
- **Record size**: **Preserved at 96 bytes** — no ABI break

### 1.5 Test Cases Required

| Test | Expected Behavior |
|------|-------------------|
| `has_outcome` flag defaults to 0 | New records have `has_outcome=0` |
| Verified outcome sets `has_outcome=1` | `offline_linkage` sets `has_outcome=1` for verified matches |
| Unverified exact match doesn't set `has_outcome` | Falls back to tick-range/round |
| Truncated record has `has_outcome=0` | Soft cap triggers `has_outcome=0` |
| Legacy v1 record decoded as v2 | `has_outcome=0` inferred from `outcome_digest==0` |
| FNV-1a digest = 0 with verified outcome | `has_outcome=1` despite `outcome_digest==0` |

---

## 2. Defect D2 — Exact-Match Precedence and Fallback (Critical)

### 2.1 Source Evidence

**Current `offline_linkage` logic (transition_link_recorder.rs:315-395):**

```rust
// Current problematic logic:
let mut matched_events: Vec<&OutcomeEvent> = Vec::new();
if let Some(events) = exact_matches.get(&(session_id.clone(), generation, tick, pid)) {
    matched_events.extend(events.iter().copied());
}

if matched_events.is_empty() {  // Only falls back if NO exact match at all
    if let Some(events) = tick_range_matches.get(&(...)) { ... }
}
if matched_events.is_empty() {
    if let Some(events) = round_matches.get(&(...)) { ... }
}

// Then filters to verified
let verified_events = matched_events.iter().filter(|e| e.is_verified())...
```

**Problem:** If exact match exists but is unverified, `matched_events` is non-empty → tick-range/round never tried → `verified_events` becomes empty → `outcome_digest = 0`.

### 2.2 Required Algorithm

```rust
fn offline_linkage(records: &mut [TransitionLinkRecord], outcome_events: &[OutcomeEvent]) {
    // Build match maps (unchanged)
    let exact_matches = build_exact_map(outcome_events);
    let tick_range_matches = build_tick_range_map(outcome_events);
    let round_matches = build_round_map(outcome_events);

    for record in records {
        // Soft cap check FIRST (unchanged)
        if gap > SOFT_CAP { set truncated; has_outcome=0; continue; }

        // Level 1: Exact match — ONLY use if VERIFIED
        let verified_exact = exact_matches.get(&key)
            .into_iter()
            .flatten()
            .filter(|e| e.is_verified())
            .collect();
        
        if !verified_exact.is_empty() {
            record.has_outcome = 1;
            record.outcome_digest = combine_and_digest(verified_exact);
            record.terminal = determine_terminal_from_exact(verified_exact);
            continue;  // Skip lower levels
        }

        // Level 2: Tick-range (only if no VERIFIED exact)
        let verified_tick = tick_range_matches.get(&key)
            .into_iter()
            .flatten()
            .filter(|e| e.is_verified())
            .collect();
        
        if !verified_tick.is_empty() {
            record.has_outcome = 1;
            record.outcome_digest = combine_and_digest(verified_tick);
            record.terminal = TransitionLinkTerminal::Unknown;
            continue;
        }

        // Level 3: Round outcome (only if no verified exact/tick)
        let verified_round = round_matches.get(&key)
            .into_iter()
            .flatten()
            .filter(|e| e.is_verified())
            .collect();
        
        if !verified_round.is_empty() {
            record.has_outcome = 1;
            record.outcome_digest = combine_and_digest(verified_round);
            record.terminal = determine_terminal_from_round(verified_round);
            continue;
        }

        // No verified outcome at any level
        record.has_outcome = 0;
        record.outcome_digest = 0;
        record.terminal = TransitionLinkTerminal::Unknown;
    }
}
```

### 2.2 Explicit Tiebreaking Rules

| Level | Multiple Verified Candidates | Resolution |
|-------|------------------------------|------------|
| Exact | Multiple verified exact matches at same (session, gen, tick, player) | Sort by `event_type` ascending (Elimination=1 > RoundWon=2 > RoundLost=3 > RoundDraw=4 > RoundEndedUnknown=5), then `opponent_id` ascending |
| Tick-range | Multiple verified at T-1 and/or T | Prefer exact tick (T) over T-1, then by `event_type` priority, then `opponent_id` |
| Round | Multiple verified round outcomes | Priority: RoundWon(2) > RoundLost(3) > RoundDraw(4) > RoundEndedUnknown(5), then `opponent_id` |

### 2.3 Fallback Behavior Specification

| Scenario | Behavior |
|----------|----------|
| Verified exact match exists | Use exact; **skip** tick-range and round |
| No verified exact, but verified tick-range exists | Use tick-range; set `terminal=Unknown`, `outcome_digest=0` |
| No verified exact/tick, but verified round exists | Use round; set `terminal` from round result, `outcome_digest=0` |
| No verified match at any level | `has_outcome=0`, `outcome_digest=0`, `terminal=Unknown` |
| Exact match exists but ALL unverified | **Fall back** to tick-range → round (do NOT block) |

### 2.3 RoundEndedUnknown Handling

| Event Type | `terminal` Value |
|------------|------------------|
| Elimination (1) | Terminal (1) |
| RoundWon (2) | Terminal (1) |
| RoundLost (3) | Terminal (1) |
| RoundDraw (4) | Terminal (1) |
| RoundEndedUnknown (5) | Unknown (2) |

**Note:** RoundEndedUnknown is treated as verified for matching purposes but yields `terminal=Unknown`.

### 2.4 Test Cases Required

| Scenario | Expected `has_outcome` | Expected `terminal` |
|----------|------------------------|---------------------|
| Verified exact match | 1 | From exact match |
| Unverified exact + verified tick-range | 1 | Unknown |
| Unverified exact + unverified tick + verified round | 1 | From round |
| Unverified exact + unverified tick + unverified round | 0 | Unknown |
| Verified exact + verified tick-range (both) | 1 | From exact (precedence) |
| Multiple verified exact matches | 1 | Combined digest, terminal from exact |
| Truncated (gap > 100) | 0 | Unknown (skip matching) |

---

## 3. Defect D3 — Missing Provenance Fields (Critical)

### 3.1 Required Fields Analysis

| Field | Type | Source | Current Availability |
|-------|------|--------|---------------------|
| `pre_action_tick` | u64 | TRANSL01.offset 52 | ✅ In `TransitionLinkRecord` |
| `post_action_tick` | u64 | TRANSL01.offset 60 | ✅ In `TransitionLinkRecord` |
| `pre_obs_digest` | u64 | TRANSL01.offset 68 | ✅ In `TransitionLinkRecord` |
| `post_obs_digest` | u64 | TRANSL01.offset 76 | ✅ In `TransitionLinkRecord` |
| `transv01_digest` | u64 | TRANSV01 `obs_digest` | Need to load from TRANSV01 chunks |
| `transv01_chunk_file` | String | TRANSV01 manifest | Need manifest parsing |
| `transv01_record_index` | u32 | Chunk offset | Need chunk parsing |
| `transl01_chunk_file` | String | TRANSL01 manifest | Need manifest parsing |
| `transl01_record_index` | u32 | Chunk offset | Need chunk parsing |
| `outcomv01_chunk_file` | String | OUTCOMV01 manifest | Need manifest parsing |
| `outcomv01_record_index` | u32 | Chunk offset | Need chunk parsing |

### 3.2 Implementation Approach

**Phase 1: Extend `DatasetSample` schema**
- Add all 11 provenance fields to `DatasetSample` (or `DATASETv2` payload)
- Update `build_dataset_transition` to populate from available sources

**Phase 2: Implement manifest parsing utilities**
- Parse TRANSV01 manifest CSV for chunk file names and record indices
- Parse OUTCOMV01 manifest CSV
- Parse TRANSL01 manifest CSV (already exists for linkage)

**Phase 3: Implement lookup during sample construction**
- Given a `TransitionLinkRecord`, find corresponding TRANSV01 record via `(session_id, episode_id, round_number, capture_tick, player_id)`
- Look up chunk file and record index from manifests
- Compute/copy `transv01_digest` from TRANSV01 record's `obs_digest`

### 3.3 Files to Modify

| File | Change |
|------|--------|
| `transition_link_record.rs` | Add provenance fields to `DatasetSample` (or new `DatasetSampleV2`) |
| `transition_link_recorder.rs` | Extend `build_dataset_transition` to populate provenance |
| New module: `dataset/provenance.rs` | Manifest parsing and lookup utilities |
| `lib.rs` | Re-export new provenance types |

---

## 4. Defect D4 — Variable-Length Records (High)

### 4.1 Current Problem

**Current `SerializedObservation` (in design doc):**
```rust
pub struct SerializedObservation {
    pub abi_version: u32,
    pub generation: u64,
    pub capture_tick: u64,
    pub bounds: Bounds,
    pub game_state: GameState,
    pub walls: Vec<SerializedWallSegment>,      // Variable!
    pub players: Vec<SerializedPlayerState>,    // Variable!
}
```

**Problem:** `record_size: u32` in `DatasetSample` claims fixed size, but `Vec` makes it variable.

### 4.2 Solution: Framed Record Format (DATASETv2)

**Frame Header (16 bytes):**
```
magic: u32 = 0x44535432 ("DS2")
version: u16 = 2
flags: u16 (bit 0=pre_obs, bit 1=post_obs, bit 2=has_outcome)
payload_len: u64 (exact payload byte count)
```

**Payload Structure:**
```
Fixed header (88 bytes) + pre_obs_len (u32) + pre_obs_data + action_fields + post_obs_len (u32) + post_obs_data + outcome (25) + provenance (fixed)
```

### 4.3 Implementation Plan

**Stage 1: Define new types**
- `DatasetSamplePayload` (owned, variable-length)
- `DatasetChunkHeader` (magic, version, count, first/last tick, gap_before)
- Frame header constants and encoding/decoding

**Stage 2: Serialization/deserialization**
- `encode_sample(sample) -> Vec<u8>` — writes frame header + payload
- `decode_frame(bytes) -> Result<DatasetSample>` — reads frame header, validates length, parses payload
- `encode_chunk(samples) -> Vec<u8>` — chunk header + concatenated frames
- `decode_chunk(bytes) -> (ChunkHeader, Vec<DatasetSample>)`

**Stage 3: Chunk I/O**
- `write_chunk(path, header, samples)` — atomic `.partial` + rename
- `read_chunk(path)` → validates magic, header, each frame

### 4.4 Compatibility

| Aspect | Strategy |
|--------|----------|
| v1 datasets | Read-only support; auto-upgrade on read |
| Chunk magic | `DSv2CHNK` vs `TRANSL01` — distinct |
| Frame magic | `0x44535432` ("DS2") — unique |
| Version field | In frame header and chunk header |

---

## 5. Defect D5 — Leakage Prevention (Critical)

### 5.1 Current Design Flaw

**Current design (Section 7.1):**
```markdown
| **Fallback** | Round-level within session (if single session) | Only if dataset has < 3 sessions |
```

**Problem:** Rounds within a session share arena state; training on Round N, validating on N+1 leaks temporal information.

### 4.2 Required Changes

**Remove fallback entirely:**
- **Dataset builder**: Validate `sessions.len() >= 3` before construction
- **Error**: `InsufficientSessions { have: N, required: 3 }`
- **No fallback logic** in split logic

### 4.3 Implementation

| File | Change |
|------|--------|
| `dataset/builder.rs` (new) | Add `validate_sessions()` check at start of `build()` |
| `dataset/split.rs` (new) | Remove round-level fallback logic; only session-level split |
| `dataset/validate.rs` | Add check for session overlap across splits |

### 4.4 Test Cases

| Scenario | Expected |
|----------|----------|
| 1 session | Error: `InsufficientSessions { have: 1, required: 3 }` |
| 2 sessions | Error: `InsufficientSessions { have: 2, required: 3 }` |
| 3 sessions | Success — 70/15/15 split |
| 10 sessions | Success — stratified split |

---

## 6. Defect D6 — Cryptographic Hashing (High)

### 6.1 Current Usage

| Location | Algorithm | Purpose |
|----------|-----------|---------|
| `transition_link_record.rs:256` `digest()` | FNV-1a-64 | `link_digest`, chunk checksums |
| `outcome_record.rs:442` `digest()` | FNV-1a-64 | Outcome chunk checksums |
| `transition_link_recorder.rs:446` `chunk_checksum` | FNV-1a-64 | TRANSL01 chunk manifest checksums |

### 6.2 Required Changes

| Purpose | Algorithm | Location |
|---------|-----------|----------|
| Sample identity (`link_digest`) | **SHA-256** | Dataset sample `link_digest` field |
| Provenance integrity | **SHA-256** | Manifests, sidecars, duplicate detection |
| Chunk internal checksums | **FNV-1a-64** (keep) | Chunk manifest `checksum` column |
| Dataset manifest checksum | SHA-256 | Manifest `checksum_sha256` column |

### 6.3 Implementation

**New function in `transition_link_record.rs`:**
```rust
pub fn compute_link_digest_sha256(record: &TransitionLinkRecord) -> [u8; 32] {
    let mut out = Vec::with_capacity(96);
    // ... canonical serialization (same fields as outcome_digest but with has_outcome)
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"RETROCYCLES/DATASETv2/LINK_DIGEST/v1");  // Domain separation
    hasher.update(&canonical_bytes);
    hasher.finalize().into()
}
```

**Update `DatasetSample`:**
- `link_digest: [u8; 32]` (was `u64`)
- Manifest `checksum` column becomes `checksum_sha256` (hex string)

### 6.4 Compatibility

| Component | Change | Compatibility |
|-----------|--------|---------------|
| TRANSL01 `link_digest` | Remains FNV-1a (u64) | ✅ Step 7K unchanged |
| Dataset `link_digest` | SHA-256 (`[u8; 32]`) | New field in DATASETv2 |
| Chunk checksums | FNV-1a (unchanged) | ✅ Internal only |
| Manifest checksums | SHA-256 | New column `checksum_sha256` |

---

## 7. Additional Hardening (I1–I7)

### 7.1 Crash Recovery (I3, I7)

| Feature | Implementation |
|---------|----------------|
| `.partial` + atomic rename | All chunk/manifest/provenance writes |
| Resume logic | Scan `.partial`, verify magic/checksum, resume or restart |
| Incomplete output detection | `.partial` files = incomplete; manifest/chunk cross-check |

### 7.2 Large Session Handling (I4)

| Parameter | Value | Enforcement |
|-----------|-------|-------------|
| `MAX_RECORDS_PER_SESSION` | 1,000,000 | Check in `finish()` |
| `MAX_RECORDS_PER_CHUNK` | 1,000 | Chunking logic |
| `MAX_OBSERVATION_SIZE` | 1 MB | Validate during serialization |
| Streaming extraction | Mandatory | Process chunk-by-chunk |

### 7.3 OOM Handling

- `Vec::new()`/`extend()` can panic on OOM
- Acceptable for this layer (consistent with project approach)
- Document in error handling section

---

## 8. Ordered Implementation Stages

### Stage 1: Foundation (D1, D6 — Core Types)
1. Add `has_outcome` to `TransitionLinkRecord` (D1)
2. Bump `SCHEMA_VERSION` to 2, `RECORD_SIZE` to 97
3. Update `offline_linkage` to use `has_outcome`
3. Add SHA-256 `link_digest` computation (D6)
4. Update C header `arena_engine_bridge.h` in lockstep

**Tests:** D1 and D6 test cases

### Stage 2: Matching Logic (D2)
1. Rewrite `offline_linkage` with verified-first fallback
2. Use `has_outcome` flag
3. Add comprehensive matching tests

### Stage 3: Provenance Fields (D3)
1. Extend `DatasetSample` with 11 provenance fields
2. Implement manifest parsing utilities
3. Integrate provenance lookup in `build_dataset_transition`

### Stage 4: Framed Format (D4)
1. Define `DATASETv2` frame/chunk format
2. Implement framed encoder/decoder
2. Update chunk I/O with atomic writes

### Stage 5: Leakage Prevention (D5)
1. Remove round-level fallback
2. Enforce minimum 3 sessions
3. Update split logic

### Stage 6: Hardening & Polish (I1–I7)
1. Crash recovery (`.partial` + atomic rename)
2. Large session bounds
3. Crash recovery / resume logic
4. Validation before dataset complete

---

## 9. Test Matrix

| Defect | Unit Tests | Integration Tests | Property Tests |
|--------|------------|-------------------|----------------|
| D1 | `has_outcome` flag, sentinel=0 edge case | Legacy v1 decode | FNV-1a=0 collision |
| D2 | All fallback combinations | Exact+tick+round interactions | Ambiguity resolution |
| D3 | All 11 fields populated | Provenance reconstruction | Missing source handling |
| D4 | Frame encode/decode roundtrip | Chunk read/write | Truncation/corruption |
| D5 | <3 sessions rejected | ≥3 sessions split | No cross-session leakage |
| D6 | SHA-256 vs FNV-1a boundary | Cross-language verification | Collision resistance |

---

## 10. Migration and Legacy Data Handling

| Legacy Format | Handling |
|---------------|----------|
| TRANSL01 v1 records | Auto-detect `schema_version=1`; infer `has_outcome=0` from `outcome_digest==0` |
| DATASETv1 datasets | Read-only support; auto-upgrade to v2 on read |
| TRANSL01 v2 records | `has_outcome` field present; `SCHEMA_VERSION=2` |
| DATASETv2 datasets | Native format; no conversion needed |

---

## 11. Rollback Strategy

| Stage | Rollback Trigger | Rollback Action |
|-------|------------------|-----------------|
| Stage 1 (D1, D6) | Test failures / ABI break | Revert `TransitionLinkRecord` to v1; revert `link_digest` to FNV-1a |
| Stage 2 (D2) | Matching regressions | Revert `offline_linkage` to previous logic |
| Stage 3 (D3) | Provenance gaps | Make provenance fields optional with gaps logged |
| Stage 4 (D4) | Decode failures | Keep v1 reader; disable v2 writer |
| Stage 5 (D5) | Insufficient sessions error | Re-enable round fallback behind feature flag |

---

## 12. Traceability Matrix

| Defect | Source File(s) | Function(s) | Test Coverage | Stage |
|--------|----------------|-------------|---------------|-------|
| D1 | `transition_link_record.rs`, `transition_link_recorder.rs`, `lib.rs`, `arena_engine_bridge.h` | `TransitionLinkRecord`, `offline_linkage`, `is_verified`, FFI exports | D1 unit tests, D1 integration | Stage 1 |
| D2 | `transition_link_recorder.rs` | `offline_linkage` | D2 unit tests (12 cases), integration | Stage 2 |
| D3 | `dataset/` (new), `transition_link_recorder.rs` | `build_dataset_transition`, manifest parsers | D3 provenance tests, integration | Stage 3 |
| D4 | `dataset/serialize.rs`, `dataset/chunk.rs` (new) | `encode_frame`, `decode_frame`, chunk I/O | D4 roundtrip, corruption tests | Stage 4 |
| D5 | `dataset/split.rs` (new) | `validate_sessions`, split logic | D5 session count tests | Stage 5 |
| D6 | `transition_link_record.rs`, `dataset/serialize.rs` | `compute_link_digest_sha256`, frame encoding | D6 collision tests, cross-lang | Stage 1 |

---

## 13. Risk Assessment and Mitigation

| Risk | Likelihood | Impact | Mitigation |
|------|------------|--------|------------|
| ABI break with C++ | Medium | High | Lockstep header update; versioned structs |
| OOM on large sessions | Low | High | Bounded `MAX_RECORDS_PER_SESSION`; streaming |
| Digest collision (FNV-1a) | Extremely low | Medium | SHA-256 for identity; FNV-1a only for internal checksums |
| Schema migration failure | Low | High | Versioned schemas; v1 read support |
| Round fallback removal breaks users | Medium | Medium | Clear error message; document migration |

---

## 14. Implementation Dependencies

```
Stage 1 (D1, D6)
    ↓
Stage 2 (D2) ──────────────────┐
    ↓                            │
Stage 3 (D3)                     │
    ↓                            │
Stage 4 (D4) ◄──────────────────┘ (D4 needs D3 provenance)
    ↓
Stage 5 (D5) ────────────────────┐
    ↓                             │
Stage 6 (Hardening) ◄────────────┘ (All stages contribute)
```

---

## 15. Deliverables

1. **`docs/phase7-stage3-step8a4-implementation-remediation-plan.md`** — this document
2. Updated `docs/phase7-rl-self-play-plan.md` with Step 8A-4 entry
3. Updated `ROADMAP.md` with Step 8A-4 entry

---

## 16. Status

**IMPLEMENTATION GAP ANALYSIS COMPLETE — PENDING REVIEW**

All six defects (D1–D6) have been traced to exact source locations with concrete remediation steps. The plan is sequenced to minimize risk and maximize reuse of existing tested infrastructure. Step 8B implementation remains unauthorized until this plan is reviewed and Step 8A-3 re-audit accepts the remediation design.