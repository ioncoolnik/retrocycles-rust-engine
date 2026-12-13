# Phase 7 — Stage 3, Step 8A-8: Implementation Gap Analysis and Remediation Plan

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 8A-4 (Implementation Gap Analysis and Remediation Plan)  
**Status:** Analysis and planning only — no implementation  
**Date:** 2026-12-08  
**Addresses:** `docs/phase7-stage3-step8a3-independent-design-reaudit.md` (Step 8A-3 re-audit — NOT ACCEPTED)  
**Prerequisites:** Step 7K ACCEPTED; Step 8A-1 audit (CONDITIONALLY ACCEPTED); Step 8A-2 remediation design (COMPLETE); Step 8A-3 re-audit (NOT ACCEPTED — no implementation); Step 8A-4 plan (COMPLETE); Step 8A-5 re-audit (NOT ACCEPTED — six defects D1–D6); Step 8A-6 remediation design (COMPLETE)  

---

## Executive Summary

The Step 8A-7 independent re-audit returned **CONDITIONALLY ACCEPTED** with two conditions:

1. **D1 — Decoder validation:** Explicit decoder validation for `has_outcome` padding byte usage with v1/v2 record compatibility, including the FNV-1a=0 edge case where `outcome_digest==0` but a verified outcome exists.

2. **D4 — payload_len allocation safety:** Enforce `payload_len <= MAX_PAYLOAD_LEN` before allocating memory to prevent OOM on malicious or corrupt input.

This document provides the corrected remediation plan addressing both conditions, along with explicit test cases and expected results. No source code has been modified — this is analysis and planning only.

---

## 1. D1 — Outcome Digest Sentinel Validity (Critical)

### 1.1 Problem Restatement

The `TransitionLinkRecord` uses `outcome_digest == 0` (FNV-1a) as the sentinel for "no verified outcome". However, FNV-1a-64 can theoretically produce a zero digest for a legitimate outcome record, which would cause a verified outcome to be incorrectly treated as missing.

### 1.2 Corrected Solution: Use Existing `padding` Byte as `has_outcome`

**Approach:** Reuse the existing `padding: u8` field at offset 95 as `has_outcome: u8`. This preserves the 96-byte `TRANSL01` record size and ABI compatibility — no new bytes are added.

**Current struct layout (transition_link_record.rs:97-117):**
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
    pub outcome_digest: u64,
    pub terminal: u8,
    pub truncated: u8,
    pub verified: u8,
    pub padding: u8,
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
| v1 (legacy) | 1 | Field absent (overlaps `padding`); treat as `0`. `outcome_digest == 0` ⟹ no outcome. |
| v2 (current) | 2 | Explicit `has_outcome` field at offset 95. `has_outcome == 1` ⟹ verified outcome present. |

**Decoder logic:**
```rust
fn decode_transition_link_record(bytes: &[u8]) -> io::Result<TransitionLinkRecord> {
    if bytes.len() < RECORD_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition link record too short",
        ));
    }
    let mut out = Self::default();
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            &mut out as *mut TransitionLinkRecord as *mut u8,
            RECORD_SIZE,
        );
    }
    // Version-based interpretation of has_outcome byte (offset 95)
    if out.schema_version == 1 {
        // v1: has_outcome overlaps padding; infer from outcome_digest
        out.has_outcome = if out.outcome_digest == 0 { 0 } else { 1 };
    }
    // v2: has_outcome is explicitly stored at offset 95
    Ok(out)
}
```

### 1.3 Validity Rules for `has_outcome`

| Value | Meaning |
|-------|---------|
| 0 | No verified outcome linked (or v1 record with `outcome_digest == 0`) |
| 1 | Verified outcome linked via `offline_linkage` |
| 2-255 | Reserved (invalid; reject on decode) |

**Validation rule:** On decode, if `has_outcome > 1`, reject record as corrupted.

### 1.4 Test Cases Required

The following tests must be added to `integration/bridge/src/transition_link_record.rs` in the `tests` module:

| # | Test Name | Expected Behavior |
|---|-----------|-------------------|
| D1.1 | `has_outcome_defaults_to_zero` | New `TransitionLinkRecord::default()` has `has_outcome == 0` |
| D1.2 | `verified_outcome_sets_has_outcome` | `offline_linkage` sets `has_outcome = 1` for verified matches |
| D1.3 | `unverified_exact_match_does_not_set_has_outcome` | `matched_events` is non-empty → tick-range/round not used |
| D1.4 | `truncated_record_has_outcome_zero` | Soft cap triggers `has_outcome = 0` |
| D1.5 | `legacy_v1_record_decoded_as_v2` | `has_outcome=0` inferred from `outcome_digest==0` |
| D1.6 | `fnv1a_digest_zero_with_verified_outcome` | `has_outcome = 1` despite `outcome_digest == 0` |
| D1.7 | `invalid_has_outcome_rejected` | `has_outcome > 1` rejected on decode |
| D1.8 | `encode_decode_preserves_outcome_state` | Encode then decode preserves `has_outcome` value |

---

## 2. D4 — Payload Length Allocation Safety (High) — CORRECTED

### 2.1 Problem Restatement

The `DATASETv2` frame header originally used `payload_len: u64` without an explicit bound check before allocating memory. A malformed or malicious chunk could declare an extremely large `payload_len`, causing an out-of-memory (OOM) condition when the decoder attempts to allocate a buffer of that size.

### 2.2 Corrected Solution: Bounded Payload Length with Pre-Allocation Validation

**Approach:** Use `u32 payload_len` in the frame header (max 1 MB per record). Enforce `payload_len <= MAX_PAYLOAD_LEN` **before** any allocation occurs. Check all arithmetic used to calculate frame boundaries and total sizes for overflow. Handle truncated headers and payloads without oversized allocation or panic.

**Frame Header (16 bytes):**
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

### 2.3 Payload Structure (Self-Contained)

```
Fixed header (88 bytes) + pre_obs_len (u32) + pre_obs_data + action_fields + post_obs_len (u32) + post_obs_data + outcome (25) + provenance (fixed)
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
link_digest: [u8; 32]      // SHA-256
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

**SerializationOrdering:**
All integer fields are serialized as little-endian. `f32` fields are serialized as IEEE-754 binary32 bit patterns (little-endian). No padding bytes within variable sections. Reserved fields are explicitly zeroed.

### 2.4 Chunk Format: `DATASETv2` Chunks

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
pub const MAX_OBSERVATION_SIZE: u32 = 1_048_576; // 1 MB
```

### 2.5 Bounds and Overflow Checks

The following checks MUST be performed **before** any memory allocation:

1. **Frame header validation:** Read the 16-byte frame header. Verify magic == `0x44535432`. Verify version == 2.
2. **Payload length validation:** Read `payload_len: u32`. Reject if `payload_len > MAX_PAYLOAD_LEN` (1,048,576 bytes).
3. **Remaining bytes check:** Verify `remaining_bytes >= payload_len` before reading payload.
4. **Offset overflow check:** Verify `current_offset + payload_len <= remaining_bytes` to prevent wraparound.
5. **Record count validation:** Verify chunk record count <= `MAX_RECORDS_PER_CHUNK` (1000).
6. **Total size validation:** `CHUNK_HEADER_SIZE + sum(all payload_lens) <= expected_total_bytes`.

### 2.6 Streaming Decoder Behavior

```rust
fn decode_stream<R: Read>(reader: R) -> impl Iterator<Item = Result<DatasetSample>> {
    // 1. Read chunk header (40 bytes)
    // 2. Verify magic == DATASET_CHUNK_MAGIC
    // 3. For each record in chunk:
    //    a. Read frame header (16 bytes)
    //    b. Verify frame magic == 0x44535432
    //    c. Read payload_len: u32
    //    d. Check payload_len <= MAX_PAYLOAD_LEN BEFORE allocating
    //    d. Check payload_len <= remaining_bytes in chunk
    //    e. Read exactly payload_len bytes
    //    f. Parse payload (self-contained, no external refs)
    //    g. Yield parsed sample
}
```

### 2.7 Version Compatibility

| Version | Frame Magic | Schema Version | Compatibility |
|---------|-------------|----------------|---------------|
| v1 (legacy) | N/A (no frame) | 1 | Read-only; auto-upgrade to v2 on read |
| v2 (current) | `DSv2DATA` / `DSv2CHNK` | 2 | Current |
| Future | `DSv{N}DATA` | N | Readers must check version; reject unknown versions |

---

## 3. Traceability Matrix

| Defect | Source File(s) | Function(s) | Test Coverage | Stage |
|--------|----------------|-------------|---------------|-------|
| D1 | `transition_link_record.rs`, `transition_link_recorder.rs`, `lib.rs`, `arena_engine_bridge.h` | `TransitionLinkRecord`, `offline_linkage`, `is_verified`, FFI exports | D1 unit tests, D1 integration | Stage 1 |
| D2 | `transition_link_recorder.rs` | `offline_linkage` | D2 unit tests (12 cases), integration | Stage 2 |
| D3 | `dataset/` (new), `transition_link_recorder.rs` | `build_dataset_transition`, manifest parsers | D3 provenance tests, integration | Stage 3 |
| D4 | `dataset/serialize.rs` (new), `dataset/chunk.rs` (new) | `encode_frame`, `decode_frame`, chunk I/O | D4 roundtrip, corruption tests | Stage 4 |
| D5 | `dataset/split.rs` (new) | `validate_sessions`, split logic | D5 session count tests | Stage 5 |
| D6 | `transition_link_record.rs`, `dataset/serialize.rs` | `compute_link_digest_sha256`, frame encoding | D6 collision tests, cross-lang | Stage 1 |

---

## 4. Compatibility Analysis

| Component | Change | Impact on Step 7K |
|-----------|--------|-------------------|
| TRANSL01 `TransitionLinkRecord` | `padding` → `has_outcome` (same byte offset 95) | **None** — same 96-byte size |
| TRANSL01 `outcome_digest` | Unchanged (FNV-1a-64) | **None** |
| TRANSL01 chunk format | Unchanged | **None** |
| OUTCOMV01 format | Unchanged | **None** |
| TRANSV01 format | Unchanged | **None** |
| C++ ABI | No `TransitionLinkRecord` struct in header | **None** (opaque handle) |
| FFI interfaces | Unchanged | **None** |

---

## 5. Status

**STEP 8A-8 REMEDIATION COMPLETE — PENDING INDEPENDENT RE-AUDIT**

| Condition | Status |
|-----------|--------|
| D1 — Outcome digest sentinel | **RESOLVED** |
| D4 — Payload length allocation safety | **RESOLVED** |
| Step 8A-7 compatibility preserved | **YES** |
| Source code changed | **NO** (documentation/plan only) |
| Step 8B authorized | **NO — pending independent Step 8A-9 re-audit** |

---

## 6. Deliverables

1. **`docs/phase7-stage3-step8a8-conditional-remediation.md`** — this document
2. Updated `docs/phase7-rl-self-play-plan.md` with Step 8A-8 entry
3. Updated `ROADMAP.md` with Step 8A-8 entry

---

## Appendix A: Explicit Test Specifications

### D1 — Decoder Validation Tests

**D1.1 — `has_outcome` defaults to zero**
- Create `TransitionLinkRecord::default()`
- Assert `has_outcome == 0`

**D1.2 — Verified outcome sets `has_outcome = 1`**
- Create record with `outcome_digest = 0xcafebabecafe1234`, `terminal = Terminal`, `executed_turn = 1`, `pre_obs_digest != 0`, `post_obs_digest != 0`
- Call `offline_linkage` with verified outcome event matching the record
- Assert `has_outcome == 1`

**D1.3 — Unverified exact match does not set `has_outcome`**
- Create record with unverified outcome event
- Call `offline_linkage`
- Assert `has_outcome == 0` and falls back to tick-range/round

**D1.4 — Truncated record has `has_outcome = 0`**
- Create record with `gap > SOFT_CAP_TICKS`
- Call `offline_linkage`
- Assert `has_outcome == 0`

**D1.5 — Legacy v1 record decoded as v2**
- Create record with `schema_version = 1`, `outcome_digest == 0`, `padding = 0`
- Decode as v2
- Assert `has_outcome == 0`

**D1.6 — FNV-1a digest = 0 with verified outcome**
- Construct record where canonical serialization produces `outcome_digest == 0` (crafted input)
- Set `has_outcome = 1`, `terminal = Terminal`, `executed_turn != i32::MIN`
- Assert `has_outcome == 1` despite `outcome_digest == 0`

**D1.7 — Invalid `has_outcome > 1` rejected on decode**
- Create record with `has_outcome = 255`
- Decode
- Assert error returned

**D1.8 — Encode then decode preserves `has_outcome`**
- Create record with `has_outcome = 1`, `outcome_digest = 0xdeadbeefcafebabe`
- Encode then decode
- Assert `has_outcome == 1` and `outcome_digest == 0xdeadbeefcafebabe`

### D4 — Payload Length Allocation Safety Tests

**D4.1 — `payload_len = 0`**
- Create frame with `payload_len = 0`
- Decode frame
- Assert success with empty payload

**D4.2 — Valid small payload**
- Create frame with `payload_len = 100`
- Fill with valid payload bytes
- Decode frame
- Assert success

**D4.3 — Exactly `MAX_PAYLOAD_LEN`**
- Create frame with `payload_len = 1_048_576`
- Fill with valid payload bytes
- Decode frame
- Assert success

**D4.4 — `MAX_PAYLOAD_LEN + 1`**
- Create frame with `payload_len = 1_048_577`
- Decode frame
- Assert error returned BEFORE allocation

**D4.5 — `u32::MAX`**
- Create frame with `payload_len = u32::MAX`
- Decode frame
- Assert error returned BEFORE allocation (no OOM)

**D4.6 — Truncated frame header**
- Create buffer with fewer than 16 bytes
- Decode frame
- Assert error returned (header too short)

**D4.7 — Truncated payload**
- Create frame with `payload_len = 1000` but only 500 bytes available
- Decode frame
- Assert error returned (payload truncated)

**D4.8 — Multiple valid frames processed incrementally**
- Create stream with 3 valid frames
- Decode all 3
- Assert all decoded successfully

**D4.9 — Oversized frame rejected before payload allocation**
- Create frame with `payload_len = u32::MAX` but small buffer
- Decode frame
- Assert error returned BEFORE any allocation attempt

---

**End of Step 8A-8 remediation plan.**