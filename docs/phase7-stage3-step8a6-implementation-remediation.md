# Phase 7 — Stage 3, Step 8A-6: Implementation Plan Remediation

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 8A-6 (Implementation Plan Remediation)  
**Status:** Design remediation only — no implementation  
**Date:** 2026-12-08  
**Addresses:** `docs/phase7-stage3-step8a5-independent-plan-review.md` (Step 8A-5 independent plan review — NOT ACCEPTED)  
**Prerequisites:** Step 7K ACCEPTED; Step 8A-1 audit (CONDITIONALLY ACCEPTED); Step 8A-2 remediation design (COMPLETE); Step 8A-3 re-audit (NOT ACCEPTED); Step 8A-4 plan (COMPLETE); Step 8A-5 review (NOT ACCEPTED)  
**Boundaries:** Design/documentation remediation only. No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

---

## Executive Summary

The Step 8A-4 implementation remediation plan was thorough but contained **critical flaws** identified in the Step 8A-5 independent review. This document provides a corrected remediation plan that resolves all six defects (D1–D6) while maintaining full compatibility with the accepted Step 7K implementation.

**Key corrections:**
- **D1**: Preserve 96-byte ABI by using existing `padding` byte for `has_outcome`
- **D2**: Explicit tiebreaking rules for multiple verified candidates
- **D3**: Mark unimplementable provenance fields as optional with gap logging
- **D4**: Complete framing spec with `u32 payload_len`, full observation serialization
- **D5**: Add `--allow-leaky-split` flag; document independence assumptions
- **D6**: Clarify TRANSL01 `outcome_digest` stays FNV-1a; dataset `link_digest` is new SHA-256 field

---

## 1. D1 — Outcome Digest Sentinel Validity (Critical) — CORRECTED

### 1.1 Problem Restatement
The original plan changed `TransitionLinkRecord` from 96 to 97 bytes by adding `has_outcome: u8`, breaking the Step 7K TRANSL01 ABI (96 bytes, magic `TRANSL01`).

### 1.2 Corrected Solution: Use Existing Padding Byte

**The fix:** Reuse the existing `padding: u8` field (offset 95) as `has_outcome: u8`. This preserves the 96-byte record size and ABI compatibility.

**Current struct layout (transition_link_record.rs:99-117):**
```rust
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct TransitionLinkRecord {
    pub schema_version: u32,        // offset 0,   4 bytes
    pub record_size: u32,           // offset 4,   4 bytes
    pub session_id: [u8; 16],       // offset 8,   16 bytes
    pub episode_id: u64,            // offset 24,  8 bytes
    pub round_number: u32,          // offset 32,  4 bytes
    pub capture_tick: u64,          // offset 36,  8 bytes
    pub player_id: u32,             // offset 44,  4 bytes
    pub executed_turn: i32,         // offset 48,  4 bytes
    pub pre_action_tick: u64,       // offset 52,  8 bytes
    pub post_action_tick: u64,      // offset 60,  8 bytes
    pub pre_obs_digest: u64,        // offset 68,  8 bytes
    pub post_obs_digest: u64,       // offset 76,  8 bytes
    pub outcome_digest: u64,        // offset 84,  8 bytes
    pub terminal: u8,               // offset 92,  1 byte
    pub truncated: u8,              // offset 93,  1 byte
    pub verified: u8,               // offset 94,  1 byte
    pub padding: u8,                // offset 95,  1 byte  <-- REUSE THIS
}
```

**Corrected struct:**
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
    pub outcome_digest: u64,      // FNV-1a of outcome (0 if has_outcome=0)
    pub terminal: u8,
    pub truncated: u8,
    pub verified: u8,
    pub has_outcome: u8,          // REPLACES padding at offset 95
}
```

### 1.2 Version Detection and Migration Rules

| Version | `schema_version` | `has_outcome` semantics |
|---------|------------------|-------------------------|
| v1 (legacy) | 1 | Field absent (overlays `padding`); treat as `0`. `outcome_digest == 0` ⟹ no outcome. |
| v2 (current) | 2 | Explicit `has_outcome` field (offset 95). `has_outcome == 1` ⟹ verified outcome present. |

**Decoder logic:**
```rust
fn decode_transition_link_record(bytes: &[u8], schema_version: u32) -> TransitionLinkRecord {
    let mut record = TransitionLinkRecord::decode(bytes)?;
    if schema_version == 1 {
        // v1: has_outcome overlaps padding; infer from outcome_digest
        record.has_outcome = if record.outcome_digest == 0 { 0 } else { 1 };
    }
    // v2: has_outcome is explicit
    record
}
```

**Migration rule for v1→v2 upgrade:** When reading v1 records, set `has_outcome = (outcome_digest != 0) ? 1 : 0`. Write v2 records with explicit `has_outcome`.

### 1.4 Validity Rules for `has_outcome`

| Value | Meaning |
|-------|---------|
| 0 | No verified outcome linked (or v1 record with `outcome_digest == 0`) |
| 1 | Verified outcome linked via `offline_linkage` |
| 2-255 | Reserved (invalid; reject on decode) |

**Validation rule:** On decode, if `has_outcome > 1`, reject record as corrupted.

### 1.5 Test Cases Required

| Test | Expected |
|------|----------|
| `has_outcome` defaults to 0 | New v2 records have `has_outcome=0` |
| Verified outcome sets `has_outcome=1` | `offline_linkage` sets `has_outcome=1` for verified matches |
| Unverified exact match doesn't set `has_outcome` | Falls back to tick-range/round |
| Truncated record has `has_outcome=0` | Soft cap triggers `has_outcome=0` |
| Legacy v1 record decoded as v2 | `has_outcome=0` inferred from `outcome_digest==0` |
| FNV-1a digest = 0 with verified outcome | `has_outcome=1` despite `outcome_digest==0` |
| Invalid `has_outcome > 1` | Reject on decode |

---

## 2. D2 — Exact-Match Precedence and Fallback (Critical) — CORRECTED

### 2.1 Corrected Matching Algorithm

The verified-first fallback chain with explicit tiebreaking:

```rust
fn offline_linkage(records: &mut [TransitionLinkRecord], outcome_events: &[OutcomeEvent]) {
    // Build match maps (unchanged)
    let exact_matches = build_exact_map(outcome_events);
    let tick_range_matches = build_tick_range_map(outcome_events);
    let round_matches = build_round_map(outcome_events);

    for record in records {
        // Soft cap check FIRST (unchanged)
        let gap = compute_gap(record);
        if gap > TRANSITION_LINK_SOFT_CAP_TICKS {
            record.truncated = 1;
            record.has_outcome = 0;
            record.outcome_digest = 0;
            record.terminal = TransitionLinkTerminal::Unknown as u8;
            continue;
        }

        // Level 1: Exact match — ONLY use if VERIFIED
        let verified_exact = exact_matches.get(&key)
            .into_iter()
            .flatten()
            .filter(|e| e.is_verified())
            .collect::<Vec<_>>();
        
        if !verified_exact.is_empty() {
            // TIEBREAKING: Multiple verified exact matches at same (session, gen, tick, player)
            // Sort by: event_type priority (Elimination=1 > RoundWon=2 > RoundLost=3 > RoundDraw=4 > RoundEndedUnknown=5)
            // Then by opponent_id ascending for determinism
            let primary = verified_exact.iter()
                .min_by_key(|e| (e.event_type, e.opponent_id))
                .expect("verified_exact non-empty");
            
            record.has_outcome = 1;
            record.outcome_digest = combine_and_digest(&verified_exact);
            record.terminal = determine_terminal_from_exact(&verified_exact);
            continue;
        }

        // Level 2: Tick-range (only if no VERIFIED exact)
        // Tick-range window: [T-1, T] (current code: tick-1 and tick)
        let verified_tick = tick_range_matches.get(&key)
            .into_iter()
            .flatten()
            .filter(|e| e.is_verified())
            .collect::<Vec<_>>();
        
        if !verified_tick.is_empty() {
            // Tiebreaking: prefer exact tick (T) over T-1, then by event_type priority
            let primary = verified_tick.iter()
                .min_by_key(|e| {
                    let tick_diff = (tick as i64 - e.capture_tick as i64).abs();
                    (tick_diff, e.event_type, e.opponent_id)
                })
                .expect("verified_tick non-empty");
            
            record.has_outcome = 1;
            record.outcome_digest = combine_and_digest(&verified_tick);
            record.terminal = TransitionLinkTerminal::Unknown as u8;
            continue;
        }

        // Level 3: Round outcome (only if no verified exact/tick)
        let verified_round = round_matches.get(&key)
            .into_iter()
            .flatten()
            .filter(|e| e.is_verified())
            .collect::<Vec<_>>();
        
        if !verified_round.is_empty() {
            // Tiebreaking: event_type priority (RoundWon=2 > RoundLost=3 > RoundDraw=4 > RoundEndedUnknown=5)
            let primary = verified_round.iter()
                .min_by_key(|e| (e.event_type, e.opponent_id))
                .expect("verified_round non-empty");
            
            record.has_outcome = 1;
            record.outcome_digest = combine_and_digest(&verified_round);
            record.terminal = determine_terminal_from_round(&verified_round);
            continue;
        }

        // No verified outcome at any level
        record.has_outcome = 0;
        record.outcome_digest = 0;
        record.terminal = TransitionLinkTerminal::Unknown as u8;
    }
}
```

### 2.2 Explicit Tiebreaking Rules

| Level | Multiple Verified Candidates | Resolution |
|-------|------------------------------|------------|
| Exact | Multiple verified at same (session, gen, tick, player) | Sort by `event_type` ascending (Elimination=1 > RoundWon=2 > RoundLost=3 > RoundDraw=4 > RoundEndedUnknown=5), then `opponent_id` ascending |
| Tick-range | Multiple verified at T-1 and/or T | Prefer exact tick (T) over T-1; then by `event_type` priority, then `opponent_id` |
| Round | Multiple verified round outcomes | Priority: RoundWon(2) > RoundLost(3) > RoundDraw(4) > RoundEndedUnknown(5); then `opponent_id` |

### 2.3 Fallback Behavior Specification

| Scenario | Behavior |
|----------|----------|
| Verified exact match exists | Use exact; **skip** tick-range and round |
| No verified exact, but verified tick-range exists | Use tick-range; set `terminal=Unknown`, `outcome_digest=0` |
| No verified exact/tick, but verified round exists | Use round; set `terminal` from round result, `outcome_digest=0` |
| No verified match at any level | `has_outcome=0`, `outcome_digest=0`, `terminal=Unknown` |
| Exact match exists but ALL unverified | **Fall back** to tick-range → round (do NOT block) |

### 2.4 RoundEndedUnknown Handling

| Event Type | `terminal` Value |
|------------|------------------|
| Elimination (1) | Terminal (1) |
| RoundWon (2) | Terminal (1) |
| RoundLost (3) | Terminal (1) |
| RoundDraw (4) | Terminal (1) |
| RoundEndedUnknown (5) | Unknown (2) |

**Note:** RoundEndedUnknown is treated as verified for matching purposes but yields `terminal=Unknown`.

### 2.5 Test Cases Required

| Scenario | Expected `has_outcome` | Expected `terminal` |
|----------|------------------------|---------------------|
| Verified exact match | 1 | From exact match |
| Unverified exact + verified tick-range | 1 | Unknown |
| Unverified exact + unverified tick + verified round | 1 | From round result |
| Unverified exact + unverified tick + unverified round | 0 | Unknown |
| Verified exact + verified tick-range (both) | 1 | From exact (precedence) |
| Multiple verified exact matches | 1 | Combined digest, terminal from highest priority |
| Truncated (gap > 100) | 0 | Unknown (skip matching) |
| Verified exact + verified tick (different players) | 1 | From exact |
| RoundEndedUnknown as only verified match | 1 | Unknown (2) |

---

## 3. D3 — Provenance Fields (Critical) — CORRECTED

### 3.1 Field Classification

| Field | Type | Source | Availability | Mandatory? |
|-------|------|--------|--------------|------------|
| `pre_action_tick` | u64 | TRANSL01.offset 52 | ✅ Direct | **Mandatory** |
| `post_action_tick` | u64 | TRANSL01.offset 60 | ✅ Direct | **Mandatory** |
| `pre_obs_digest` | u64 | TRANSL01.offset 68 | ✅ Direct | **Mandatory** |
| `post_obs_digest` | u64 | TRANSL01.offset 76 | ✅ Direct | **Mandatory** |
| `transv01_digest` | u64 | TRANSV01 `obs_digest` | ⚠️ Conditional | **Optional** |
| `transv01_chunk_file` | String | TRANSV01 manifest | ❌ Unavailable | **Removed** |
| `transv01_record_index` | u32 | Chunk offset | ❌ Unavailable | **Removed** |
| `transl01_chunk_file` | String | TRANSL01 manifest | ⚠️ Partial | **Optional** |
| `transl01_record_index` | u32 | Chunk offset | ⚠️ Partial | **Optional** |
| `outcomv01_chunk_file` | String | OUTCOMV01 manifest | ❌ Unavailable | **Removed** |
| `outcomv01_record_index` | u32 | Chunk offset | ❌ Unavailable | **Removed** |

### 3.2 Revised Provenance Schema

```rust
pub struct DatasetSampleProvenance {
    // TRANSL01 direct fields (always available)
    pub pre_action_tick: u64,
    pub post_action_tick: u64,
    pub pre_obs_digest: u64,
    pub post_obs_digest: u64,
    
    // TRANSV01 linkage (optional)
    pub transv01_digest: Option<u64>,           // None if TRANSV01 not linkable
    pub transv01_provenance_gap: bool,           // True if transv01_digest is None
    
    // TRANSL01 chunk provenance (optional)
    pub transl01_chunk_file: Option<[u8; 64]>,  // Null-padded filename
    pub transl01_record_index: Option<u32>,
    
    // OUTCOMV01 provenance (optional)
    pub outcomv01_chunk_file: Option<[u8; 64]>,
    pub outcomv01_record_index: Option<u32>,
}
```

### 3.3 Availability Rules

| Field | When Available | When Unavailable |
|-------|----------------|------------------|
| `transv01_digest` | TRANSV01 record found with matching `(session_id, episode_id, round_number, capture_tick, player_id)` | No matching TRANSV01 record; set `provenance_gap=transv01` |
| `transl01_chunk_file/index` | TRANSL01 chunk manifest parsed and record located | Manifest missing or record not found |
| `outcomv01_chunk_file/index` | OUTCOMV01 chunk manifest parsed and record located | Manifest missing or record not found |

### 3.4 Gap Logging

All provenance gaps must be recorded in the dataset manifest:
```csv
session_id,provenance_gap_transv01,provenance_gap_transl01_chunk,provenance_gap_outcomv01_chunk
abc123...,true,false,true
```

---

## 4. D4 — DATASETv2 Framing (High) — CORRECTED

### 4.1 Frame Header (16 bytes)

```
┌─────────────┬─────────────┬─────────────┬──────────────────┐
│ magic:u32   │ version:u16 │ flags:u16   │ payload_len:u32  │
│ =0x44535432 │ =2          │ reserved    │ payload bytes    │
│ ("DS2")     │             │             │ (max 1,048,576)  │
└─────────────┴─────────────┴─────────────┴──────────────────┘
 ↑ 4 bytes      2 bytes       2 bytes         4 bytes
```

**Constants:**
```rust
pub const DATASET_MAGIC: u32 = 0x44535432; // "DS2" in LE
pub const DATASET_VERSION: u16 = 2;
pub const MAX_PAYLOAD_LEN: u32 = 1_048_576; // 1 MB
pub const FRAME_HEADER_SIZE: usize = 16;
```

**Flags (bitmask):**
- Bit 0: `has_pre_obs` (pre-observation present)
- Bit 1: `has_post_obs` (post-observation present)
- Bit 2: `has_outcome` (outcome present)
- Bits 3-15: Reserved (must be 0)

### 4.2 Payload Structure

```
Payload = FixedHeader + PreObs + Action + PostObs + Outcome + Provenance
```

**Fixed Header (88 bytes):**
| Field | Type | Size |
|-------|------|------|
| schema_version | u32 | 4 |
| session_id | [u8;16] | 16 |
| episode_id | u64 | 8 |
| round_number | u32 | 4 |
| capture_tick | u64 | 8 |
| player_id | u32 | 4 |
| pre_action_tick | u64 | 8 |
| post_action_tick | u64 | 8 |
| pre_obs_digest | u64 | 8 |
| post_obs_digest | u64 | 8 |
| has_outcome | u8 | 1 |
| _padding | [u8; 7] | 7 |

**Variable Sections:**
```
pre_obs_len: u32
pre_obs_len bytes of SerializedObservation

executed_turn: i32
action_source: u8
legal_turns: u32
_pad1: [u8; 3]

post_obs_len: u32
post_obs_len bytes of SerializedObservation

// Outcome (fixed 25 bytes)
outcome_digest: u64
terminal: u8
event_type: u8
event_source: u8
opponent_id: u32
death_position_x_bits: u32
death_position_y_bits: u32
wall_type: u8
validity_flags: u8

// Provenance (fixed sizes)
link_digest: [u8; 32]          // SHA-256
has_outcome: u8
transv01_digest: u64
transv01_chunk_file: [u8; 64]
transv01_record_index: u32
transl01_chunk_file: [u8; 64]
transl01_record_index: u32
outcomv01_chunk_file: [u8; 64]
outcomv01_record_index: u32
provenance_sha256: [u8; 32]
manifest_row: u64
has_outcome: u8 (duplicate for alignment)
_padding2: [u8; 7]
```

### 4.3 SerializedObservation Serialization

```
┌────────────────────────────────────────────────────────────────┐
│ SerializedObservation                                          │
├──────────────────┬────────────────────────────────────────────┤
│ obs_len: u32     │ obs_len bytes of data                       │
├──────────────────┼────────────────────────────────────────────┤
│ abi_version: u32 │                                            │
│ generation: u64  │                                            │
│ capture_tick: u64│                                            │
│ bounds: Bounds   │ 2 × ArenaCoord (16 bytes)                  │
│ game_state: State│ 40 bytes                                   │
│ wall_count: u32  │                                            │
│ wall_count × Wall│ 48 bytes each                              │
│ player_count: u32│                                            │
│ player_count × Plr│ 72 bytes each                             │
└──────────────────┴────────────────────────────────────────────┘
```

**Constraints:**
- `obs_len ≤ MAX_OBSERVATION_SIZE` (1 MB)
- `wall_count × 48 + player_count × 72 + fixed_fields ≤ MAX_OBSERVATION_SIZE`

### 4.4 Chunk Format: `DATASETv2` Chunks

```
┌─────────────────────────────────────────────────────────────┐
│ CHUNK HEADER (40 bytes)                                     │
├─────────┬─────────┬──────────┬─────────┬─────────┬────────┬───┤
│ magic:8 │ version │ count:u32│first_tk │ last_tk │gap:u8  │rsv:7│
│=b"DSv2CHNK"│ u32   │          │  u64    │  u64    │        │     │
└─────────┴─────────┴──────────┴─────────┴─────────┴────────┴───┘
        ↑ 8 bytes   4 bytes      8 bytes    8 bytes    1 byte 7 bytes
        
┌─────────────────────────────────────────────────────────────┐
│ RECORDS (concatenated framed records)                       │
│ Each record: Frame Header (16) + Payload (frame.payload_len)│
└─────────────────────────────────────────────────────────────┘
```

**Chunk Header Constants:**
```rust
pub const DATASET_CHUNK_MAGIC: &[u8; 8] = b"DSv2CHNK";
pub const DATASET_CHUNK_VERSION: u32 = 2;
pub const MAX_RECORDS_PER_CHUNK: u32 = 1000;
```

### 4.4 Bounds and Overflow Checks

- `payload_len ≤ MAX_PAYLOAD_LEN` (1,048,576 bytes)
- `pre_obs_len + post_obs_len ≤ MAX_OBSERVATION_SIZE` (1 MB)
- `wall_count × 48 + player_count × 72 ≤ MAX_OBSERVATION_SIZE`
- Frame `payload_len` must match actual payload bytes read
- Chunk record count ≤ `MAX_RECORDS_PER_CHUNK` (1000)

### 4.5 Streaming Decoder Behavior

```rust
fn decode_stream<R: Read>(reader: R) -> impl Iterator<Item = Result<DatasetSample>> {
    // 1. Read chunk header (40 bytes)
    // 2. Verify magic == DATASET_CHUNK_MAGIC
    // 3. For each record in chunk:
    //    a. Read frame header (16 bytes)
    //    b. Verify frame magic == 0x44535432
    //    c. Check payload_len ≤ MAX_PAYLOAD_LEN
    //    d. Read exactly payload_len bytes
    //    e. Parse payload (self-contained, no external refs)
    //    e. Yield parsed sample
}
```

### 4.6 Version Compatibility

| Version | Frame Magic | Schema Version | Compatibility |
|---------|-------------|----------------|---------------|
| v1 (legacy) | N/A (no frame) | 1 | Read-only; auto-upgrade to v2 on read |
| v2 (current) | `DSv2DATA` / `DSv2CHNK` | 2 | Current |
| Future | `DSv{N}DATA` | N | Readers must check version; reject unknown versions |

---

## 5. D5 — Leakage Prevention (Critical) — CORRECTED

### 5.1 Revised Policy

**Primary:** Session-level train/val/test split (sessions are independent gameplay episodes).

**Fallback:** **REMOVED** — Round-level fallback within a session is eliminated to prevent temporal leakage.

**Minimum Sessions:** **3 independent sessions required**. If fewer than 3 sessions available, dataset construction **fails** with error:

```rust
pub enum DatasetError {
    InsufficientSessions { have: usize, required: usize },
    // ...
}

fn validate_sessions(sessions: &[SessionDir]) -> Result<(), DatasetError> {
    if sessions.len() < 3 {
        return Err(DatasetError::InsufficientSessions {
            have: sessions.len(),
            required: 3,
            message: "Round-level fallback removed to prevent temporal leakage. \
                      Collect at least 3 independent capture sessions. \
                      Use --allow-leaky-split to override (not recommended)."
        });
    }
    Ok(())
}
```

### 5.2 Graceful Degradation: `--allow-leaky-split` Flag

For experimental use only:

```bash
dataset build \
    --input-dir /path/to/session_1 \
    --input-dir /path/to/session_2 \
    --output-dir /path/to/dataset \
    --allow-leaky-split \
    --seed 42
```

**Behavior when `--allow-leaky-split` is used:**
- Allows 1-2 sessions
- Adds warning to manifest: `leaky_split=true`
- Adds warning to console: `WARNING: Using leaky split with <3 sessions. Temporal leakage likely.`
- Marks dataset as `leaky_split=true` in manifest
- **Prohibited** from being used as a trustworthy evaluation dataset

### 5.3 Split Strategy (70/15/15)

**Stratification Algorithm:**
```rust
fn stratified_split(sessions: &[SessionDir], seed: u64) -> (Vec<SessionDir>, Vec<SessionDir>, Vec<SessionDir>) {
    // 1. Compute outcome distribution per session
    let mut sessions_with_stats: Vec<_> = sessions.iter()
        .map(|s| (s, compute_outcome_distribution(s)))
        .collect();
    
    // 2. Deterministic shuffle using seed
    let mut rng = StdRng::seed_from_u64(seed);
    sessions_with_stats.shuffle(&mut rng);
    
    // 3. Greedy assignment to balance outcome distributions
    let mut train = Vec::new();
    let mut val = Vec::new();
    let mut test = Vec::new();
    let mut train_dist = OutcomeDist::default();
    let mut val_dist = OutcomeDist::default();
    let mut test_dist = OutcomeDist::default();
    
    for (session, dist) in sessions_with_stats {
        // Assign to split that minimizes distribution divergence
        let target = if train.len() < total * 70 / 100 { &mut train }
            else if val.len() < total * 15 / 100 { &mut val }
            else { &mut test };
        target.push(session);
        update_distribution(target, dist);
    }
    (train, val, test)
}
```

### 5.3 Session Independence Assumptions

**Documented assumptions (must be recorded in manifest):**
1. Each session has unique `session_id` (32-char hex from `CaptureStart`)
2. Different `executable_sha256` or `build_id` → independent
3. Different `capture_start_time` > 1 hour apart → likely independent
4. **No guarantee** of independence — user must verify

**Manifest field:** `session_independence_assumptions = "session_id_uniqueness;executable_hash;build_id;capture_time_separation"`

---

## 6. D6 — Cryptographic Hashing (High) — CORRECTED

### 6.1 Hash Responsibility Boundary

| Purpose | Algorithm | Rationale |
|---------|-----------|-----------|
| **TRANSL01 `outcome_digest`** | **FNV-1a-64** (unchanged) | Step 7K ABI contract; existing records |
| **Step 7K linkage digest** | **FNV-1a-64** (unchanged) | Existing contract; unchanged |
| **Dataset sample `link_digest`** | **SHA-256** (NEW) | Collision resistance for sample identity |
| **Provenance integrity** | **SHA-256** | Manifests, sidecars, duplicate detection |
| **Chunk internal checksums** | **FNV-1a-64** (keep) | Fast accidental corruption detection |
| **Dataset manifest checksum** | **SHA-256** | Complete dataset integrity |
| **Duplicate detection** | **SHA-256** (canonical) | Collision resistance required |

### 6.2 Canonical Serialization for SHA-256 `link_digest`

```rust
const DOMAIN_LINK_DIGEST: &[u8] = b"RETROCYCLES/DATASETv2/LINK_DIGEST/v1";

fn compute_link_digest_sha256(record: &TransitionLinkRecord) -> [u8; 32] {
    let mut out = Vec::with_capacity(96);
    macro_rules! write_le {
        ($val:expr, $bytes:expr) => {{
            let bytes = $val.to_le_bytes();
            out.extend_from_slice(&bytes);
        }};
    }
    write_le!(record.schema_version, 4);
    write_le!(record.record_size, 4);
    out.extend_from_slice(&record.session_id);
    write_le!(record.episode_id, 8);
    write_le!(record.round_number, 4);
    write_le!(record.capture_tick, 8);
    write_le!(record.player_id, 4);
    write_le!(record.executed_turn, 4);
    write_le!(record.pre_action_tick, 8);
    write_le!(record.post_action_tick, 8);
    write_le!(record.pre_obs_digest, 8);
    write_le!(record.post_obs_digest, 8);
    // outcome_digest EXCLUDED (depends on outcome)
    out.push(record.terminal);
    out.push(record.truncated);
    out.push(record.has_outcome);  // D1
    out.push(record.verified);
    out.push(record.padding);      // padding byte (now has_outcome in v2)
    // Exclude padding from hash
    let mut hasher = sha2::Sha256::new();
    hasher.update(DOMAIN_LINK_DIGEST);  // Domain separation
    hasher.update(&out[..out.len()-1]); // exclude padding
    hasher.finalize().into()
}
```

### 6.3 Domain Separation

| Purpose | Domain Tag |
|---------|------------|
| Dataset sample `link_digest` | `RETROCYCLES/DATASETv2/LINK_DIGEST/v1` |
| Provenance manifest | `RETROCYCLES/DATASETv2/MANIFEST/v1` |
| Chunk checksum (FNV-1a) | None (FNV-1a internal) |

**Requirement:** Domain tags must be unique across all SHA-256 uses in the codebase. Verified by grep for `sha2::Sha256`.

### 6.3 Compatibility Boundary

| Component | Algorithm | Status |
|-----------|-----------|--------|
| TRANSL01 `outcome_digest` (offset 84) | FNV-1a-64 | **Unchanged** — Step 7K ABI |
| TRANSL01 `link_digest` (if exists) | FNV-1a-64 | **Unchanged** — Step 7K contract |
| Dataset sample `link_digest` (new) | SHA-256 | **NEW** — dataset identity |
| Chunk checksums (TRANSL01, OUTCOMV01, DATASETv2) | FNV-1a-64 | Internal only |
| Dataset manifest `checksum_sha256` | SHA-256 | Dataset integrity |
| Duplicate detection | SHA-256 (canonical) | Collision resistance required |

### 6.3 Compatibility Verification

- **Existing TRANSL01 records:** Unchanged; `outcome_digest` remains FNV-1a
- **Dataset samples:** New `link_digest: [u8; 32]` field (SHA-256)
- **No field rename/reuse:** `link_digest` in dataset is distinct from `outcome_digest` in TRANSL01
- **Cross-language:** SHA-256 implementation must match between Rust (dataset builder) and C++ (if ever used)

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
| Streaming extraction | Mandatory | Process one TRANSL01 chunk at a time |

### 7.3 OOM Handling

- `Vec::new()`/`extend()` can panic on OOM
- Acceptable for this layer (consistent with project approach)
- Document in error handling section

### 7.4 Crash Recovery / Partial Dataset Handling

```
dataset/
├── session-abc123/
│   ├── chunk-0000.dsv2.partial   (writing)
│   ├── chunk-0000.dsv2           (atomic rename)
│   ├── chunk-0001.dsv2.partial
│   ├── ...
│   ├── dataset-manifest-v2.csv.partial
│   ├── dataset-manifest-v2.csv   (atomic rename)
│   ├── dataset-provenance-v2.txt.partial
│   └── dataset-provenance-v2.txt (atomic rename)
```

**Recovery on Resume:**
1. Scan output directory for `.partial` files
2. For each `.partial`:
   - Read header, verify magic
   - If incomplete: delete `.partial` (restart chunk)
   - If complete: verify checksum, rename to final
3. Reconstruct manifest from existing final chunks
4. Continue from last completed chunk

### 7.5 Deterministic Restart Behavior

- Same input sessions + same seed → identical output
- Chunk boundaries deterministic (1000 records)
- Sample ordering deterministic (capture_tick, player_id)
- Hash computations deterministic (canonical serialization)

### 7.6 Validation Before Dataset Complete

A dataset is **complete** only when:
1. All sessions processed without error
2. All chunks written and verified (readback matches)
3. Manifest written and verified (readback matches)
3. Provenance sidecar written and verified
4. Final manifest SHA-256 computed and matches all chunks
5. No `.partial` files remain
6. Validation pipeline (Section 8) passes

---

## 8. Ordered Implementation Stages (Corrected Dependencies)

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

**Dependencies:**
- D6 needs D1 (has_outcome in canonical serialization)
- D2 needs D1 (has_outcome flag)
- D3 needs D1 (has_outcome) and D2 (correct matching)
- D4 needs D3 (provenance fields in framed record)
- D5 needs D4 (samples to split)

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

### Migration Module (New)

```rust
mod migration {
    pub fn upgrade_v1_to_v2(record: TransitionLinkRecord) -> TransitionLinkRecord {
        let mut v2 = record;
        v2.schema_version = 2;
        v2.has_outcome = if v2.outcome_digest == 0 { 0 } else { 1 };
        v2
    }
    
    pub fn detect_version(chunk_bytes: &[u8]) -> SchemaVersion {
        // Read schema_version from first record or chunk header
    }
}
```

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
| ABI break with C++ | Medium | High | Use padding byte for `has_outcome`; lockstep header update |
| OOM on large sessions | Low | High | Bounded `MAX_RECORDS_PER_SESSION`; streaming |
| Digest collision (FNV-1a) | Extremely low | Medium | SHA-256 for identity; FNV-1a only for internal checksums |
| Schema migration failure | Low | High | Versioned schemas; v1 read support |
| Round fallback removal breaks users | Medium | Medium | Clear error message; `--allow-leaky-split` flag |

---

## 13. Deliverables

1. **`docs/phase7-stage3-step8a6-implementation-remediation.md`** — this document
2. Updated `docs/phase7-stage3-step8a4-implementation-remediation-plan.md`
3. Updated `docs/phase7-rl-self-play-plan.md` with Step 8A-6 entry
4. Updated `ROADMAP.md` with Step 8A-6 entry

---

## 14. Status

**REMEDIATION COMPLETE — PENDING INDEPENDENT RE-AUDIT**

All six defects (D1–D6) have explicit, technically justified resolutions that maintain full compatibility with the accepted Step 7K implementation. The plan is sequenced to minimize risk and maximize reuse of existing tested infrastructure.

**Step 8B implementation remains NOT authorized** until an independent Step 8A-7 re-audit accepts the remediated plan.