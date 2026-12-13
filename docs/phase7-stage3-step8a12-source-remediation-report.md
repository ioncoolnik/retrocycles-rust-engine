# Phase 7 — Stage 3, Step 8A-12: Source Remediation Report

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 8A-12  
**Date:** 2026-12-08  
**Status:** IMPLEMENTED — INDEPENDENT RE-AUDIT REQUIRED  

**Scope:** Resolve all three findings from Step 8A-11 independent audit.

---

## 1. Finding 1 — High: Version-aware TransitionLinkRecord Decoding

### Problem

`TransitionLinkRecord::decode()` performed a raw memory copy of all 96 bytes without checking `schema_version`. Historical v1 records with `outcome_digest != 0` but padding byte = 0 at offset 95 would decode as `has_outcome = 0`, incorrectly losing outcome-presence information.

### Fix

**File:** `integration/bridge/src/transition_link_record.rs`

**Change:** `decode()` now accepts a `schema_version: u32` parameter and performs version-aware decoding:

| Version | `has_outcome` semantics |
|---------|-------------------------|
| v1 (schema_version == 1) | Infers `has_outcome = 1` when `outcome_digest != 0`; `has_outcome = 0` when `outcome_digest == 0`. Historical padding byte at offset 95 is ignored. Verified v1 outcome with zero digest cannot be distinguished from missing outcome — inherent v1 limitation. |
| v2 (schema_version == 2) | Reads explicit `has_outcome` byte at offset 95. Values > 1 rejected. Preserves verified zero-digest outcomes (`has_outcome = 1`, `outcome_digest = 0`). |
| Other | Rejected with `InvalidData` error |

**Line reference:** `decode()` at `transition_link_record.rs:247-295`

### Call sites updated

| File | Line | Change |
|------|------|--------|
| `transition_link_record.rs` | 363 | `decode_chunk()` passes `header.version` to `record.decode()` |
| `transition_link_recorder.rs` | 542 | Recovery function passes `header.version` to `record.decode()` |
| `dataset/chunk.rs` | 157 | `decode_chunk()` passes `header.version` to `record.decode()` |

### Regression tests added

| Test | Line | Purpose |
|------|------|---------|
| `v1_decode_ignores_historical_padding_byte` | ~909 | v1 with nonzero padding and nonzero digest → `has_outcome = 1` |
| `v1_decode_zero_digest_with_nonzero_padding_has_outcome_zero` | ~922 | v1 with zero digest and nonzero padding → `has_outcome = 0` |
| `decode_rejects_unsupported_schema_version` | ~972 | Schema version 99 rejected |

Existing tests updated to pass schema version argument:
- `transition_link_record_encode_decode_roundtrip` (line ~676): passes `1` (v1), expects `has_outcome = 1` inferred from nonzero digest
- `has_outcome_set_and_preserved` (line ~862): passes `2` (v2), expects `has_outcome = 1`
- `v1_decode_infers_has_outcome_from_outcome_digest` (line ~870): passes `1` (v1)
- `v1_decode_with_zero_digest_has_outcome_zero` (line ~884): passes `1` (v1)
- `v2_decode_preserves_has_outcome` (line ~898): passes `2` (v2)

---

## 2. Finding 2 — Medium: Validate has_outcome

### Problem

v2 decoding did not reject `has_outcome > 1` values. Invalid presence flags (2-255) passed through silently.

### Fix

**File:** `integration/bridge/src/transition_link_record.rs`

**Change:** Added validation in `decode()` for `schema_version == 2` (line ~280-287):

```rust
if out.has_outcome > 1 {
    return Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid has_outcome value: must be 0 or 1",
    ));
}
```

V1 records are NOT subjected to this validation — the historical padding byte is ignored entirely for v1.

### Regression tests added

| Test | Line | Purpose |
|------|------|---------|
| `v2_decode_has_outcome_zero_accepted` | ~935 | v2 `has_outcome = 0` accepted |
| `v2_decode_rejects_has_outcome_two` | ~948 | v2 `has_outcome = 2` rejected |
| `v2_decode_rejects_has_outcome_255` | ~960 | v2 `has_outcome = 255` rejected |

---

## 3. Finding 3 — Low: Maximum Payload Boundary Test

### Problem

No test existed for `payload_len == MAX_PAYLOAD_LEN` (exactly 1,048,576 bytes). Only `MAX_PAYLOAD_LEN + 1` was tested.

### Fix

**File:** `integration/bridge/src/dataset/serialize.rs`

**Change:** Added `frame_header_accepts_exact_max_payload` test (line ~170) verifying:
- `payload_len == MAX_PAYLOAD_LEN` is accepted by `FrameHeader::decode()`
- Decoded payload_len equals `MAX_PAYLOAD_LEN`

### Additional allocation-safety tests

**File:** `integration/bridge/src/dataset/chunk.rs`

| Test | Line | Purpose |
|------|------|---------|
| `decode_frame_rejects_truncated_payload` | ~256 | Header claims 1000-byte payload but only 10 bytes follow → rejected |
| `decode_frame_validates_length_before_allocation` | ~275 | Header claims `u32::MAX` payload → rejected before allocation |

---

## 2. Compatibility Verification

| Component | Status | Verification |
|-----------|--------|--------------|
| TRANSL01 96-byte layout | ✅ Preserved | `assert!(size_of == 96)` at line 298 |
| `outcome_digest` offset 84 | ✅ Unchanged | Field at offset 84, FNV-1a-64 still used |
| `has_outcome` offset 95 | ✅ Correct | Field at offset 95, replaces `padding` |
| C++ ABI | ✅ Preserved | Opaque handle pattern unchanged |
| Session ID FFI | ✅ Unchanged | `arena_transition_link_set_session_id`, `arena_transition_link_session_id` unchanged |
| Step 7K replay/capture | ✅ Unchanged | No changes to `observation.cpp` or existing capture logic |
| Offline linkage matching | ✅ Unchanged | Same exact/tick-range/round precedence |
| `std::bit_cast` | ✅ Not introduced | Rust uses `f32::to_bits()` |
| FNV-1a outcome digest | ✅ Preserved | Still computed in `offline_linkage` |

---

## 3. Validation Results

| Command | Result |
|---------|--------|
| `cargo build -p retrocycles-arena-bridge` | **Success** — 0 errors |
| `cargo build -p retrocycles-arena-bridge --release` | **Success** — 0 errors |
| `cargo test -p retrocycles-arena-bridge --lib` | **321 passed; 0 failed; 26 ignored** |
| `cargo test --workspace` | **383 passed; 0 failed** |
| `cargo clippy -p retrocycles-arena-bridge` | **13 warnings (all pre-existing); 0 errors; 0 new** |

### Focused test results

| Test filter | Tests | Passed | Failed |
|-------------|-------|--------|--------|
| `has_outcome` | 9 | 9 | 0 |
| `decode` | 18 | 18 | 0 |
| `dataset::` | 12 | 12 | 0 |

---

## 4. Final Status

**STEP 8A-12 IMPLEMENTED — INDEPENDENT RE-AUDIT REQUIRED**

All three findings from Step 8A-11 have been resolved:

| Finding | Status | Detail |
|---------|--------|--------|
| 1 — Version-aware decoding | ✅ RESOLVED | `decode(schema_version)` distinguishes v1/v2, v1 infers from `outcome_digest`, v2 reads explicit byte |
| 2 — `has_outcome` validation | ✅ RESOLVED | Rejects values > 1 for v2; v1 ignores padding byte |
| 3 — MAX_PAYLOAD_LEN boundary test | ✅ RESOLVED | Tests exact boundary, truncated payload, allocation-before-validation |

Step 8B implementation remains NOT AUTHORIZED pending independent Step 8A-13 re-audit.
