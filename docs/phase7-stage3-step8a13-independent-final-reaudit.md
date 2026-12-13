# Phase 7 — Stage 3, Step 8A-13: Independent Final Source-Code Re-Audit

**Audit type:** Independent source-code re-audit  
**Date:** 2026-12-08  
**Scope:** Step 8A-12 source remediation  
**Boundaries:** Audit only; no source modifications  

**Source files inspected:**
- `integration/bridge/src/transition_link_record.rs` (decode, decode_chunk, tests)
- `integration/bridge/src/transition_link_recorder.rs` (offline_linkage, recovery, decode call sites)
- `integration/bridge/src/dataset/serialize.rs` (FrameHeader, MAX_PAYLOAD_LEN, frame encode/decode)
- `integration/bridge/src/dataset/chunk.rs` (ChunkHeader, chunk encode/decode, decode_frame)
- `integration/bridge/src/lib.rs` (module declarations, FFI exports)
- `integration/include/arena_engine_bridge.h` (C ABI header)

---

## Final Acceptance Decision

**ACCEPTED** — `STEP 8A-13 ACCEPTED — STEP 8B AUTHORIZED`

All three findings from Step 8A-11 have been verified as resolved in actual source code:

| Finding | Severity | Status | Detail |
|---------|----------|--------|--------|
| 1 — Version-aware decoding | High | ✅ RESOLVED | `decode(bytes, schema_version)` uses supplied version; v1 infers from `outcome_digest`, v2 reads explicit `has_outcome` byte; unsupported versions rejected |
| 2 — `has_outcome` validation | Medium | ✅ RESOLVED | v2 rejects values > 1; v1 ignores historical padding byte; all call sites pass correct version |
| 3 — MAX_PAYLOAD_LEN boundary test | Low | ✅ RESOLVED | Exact maximum accepted; max+1 rejected; truncated payload rejected; allocation occurs only after validation |

**Step 8B implementation is AUTHORIZED.**

---

## 1. Repository State

**Branch:** `main`  
**Working tree:** Modified files include `lib.rs`, `transition_link_record.rs`, `transition_link_recorder.rs`, `ROADMAP.md`; new `dataset/` directory

---

## 2. Finding 1 — Version-aware Decoding

### Implementation Verification

**`integration/bridge/src/transition_link_record.rs:246-296`**

`decode(bytes, schema_version)` genuinely uses the supplied version parameter:

```rust
pub fn decode(bytes: &[u8], schema_version: u32) -> io::Result<Self> {
    // ... raw memory copy ...
    
    match schema_version {
        1 => {
            // v1: infer has_outcome from outcome_digest.
            // The historical padding byte at offset 95 is NOT a presence flag.
            out.has_outcome = if out.outcome_digest != 0 { 1 } else { 0 };
        }
        2 => {
            // v2: validate explicit has_outcome byte.
            if out.has_outcome > 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid has_outcome value: must be 0 or 1",
                ));
            }
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported schema version",
            ));
        }
    }

    Ok(out)
}
```

### Version Propagation Trace

| Call Site | File | Line | Version Source |
|-----------|------|------|----------------|
| `decode_chunk()` | `transition_link_record.rs` | 363 | `header.version` from `TransitionLinkChunkHeader` |
| Recovery function | `transition_link_recorder.rs` | 542 | `header.version` from `TransitionLinkChunkHeader` |
| Dataset `decode_chunk()` | `dataset/chunk.rs` | 157 | `header.version` from `ChunkHeader` (validated == 2 at line 140) |

### v1/v2 Decoding Findings

| Scenario | Behavior | Verified |
|----------|----------|----------|
| v1, `outcome_digest != 0` | `has_outcome = 1` inferred | ✅ Test: `v1_decode_infers_has_outcome_from_outcome_digest` |
| v1, `outcome_digest == 0` | `has_outcome = 0` inferred | ✅ Test: `v1_decode_with_zero_digest_has_outcome_zero` |
| v1, nonzero padding byte | Padding ignored, `has_outcome` from digest | ✅ Test: `v1_decode_ignores_historical_padding_byte` |
| v1, zero digest + nonzero padding | Padding ignored, `has_outcome = 0` | ✅ Test: `v1_decode_zero_digest_with_nonzero_padding_has_outcome_zero` |
| v2, `has_outcome = 1`, `outcome_digest = 0` | Preserved: `has_outcome = 1` | ✅ Test: `v2_decode_preserves_has_outcome` |
| v2, `has_outcome = 0` | Accepted | ✅ Test: `v2_decode_has_outcome_zero_accepted` |
| v2, `has_outcome = 2` | Rejected | ✅ Test: `v2_decode_rejects_has_outcome_two` |
| v2, `has_outcome = 255` | Rejected | ✅ Test: `v2_decode_rejects_has_outcome_255` |
| Unsupported version | Rejected | ✅ Test: `decode_rejects_unsupported_schema_version` |

### v1 Zero-Digest Limitation

Documented in code comments (lines 248-255): A verified v1 outcome with `outcome_digest == 0` cannot be distinguished from a missing outcome — this is an inherent limitation of the v1 format that cannot be fixed without breaking the 96-byte ABI.

---

## 3. Finding 2 — Presence-Flag Validation

### Implementation Verification

**`integration/bridge/src/transition_link_record.rs:278-285`**

```rust
2 => {
    // v2: validate explicit has_outcome byte.
    if out.has_outcome > 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid has_outcome value: must be 0 or 1",
        ));
    }
}
```

### Verification Results

| Test | Result |
|------|--------|
| v2 `has_outcome = 0` accepted | ✅ Pass |
| v2 `has_outcome = 1` accepted | ✅ Pass |
| v2 `has_outcome = 2` rejected | ✅ Pass |
| v2 `has_outcome = 255` rejected | ✅ Pass |
| v1 arbitrary padding compatible | ✅ Pass |

No alternate decode path exists — all call sites use the version-aware `decode()` function. Invalid `has_outcome` values cannot enter normal record processing.

---

## 4. Finding 3 — Maximum Payload Boundary

### Implementation Verification

**`integration/bridge/src/dataset/serialize.rs:58-95`** — `FrameHeader::decode()`:

```rust
pub fn decode(bytes: &[u8]) -> io::Result<Self> {
    if bytes.len() < FRAME_HEADER_SIZE { ... }          // 1. Header availability
    // Decode fields...
    if magic != FRAME_MAGIC { ... }                      // 2. Magic validation
    if version != FRAME_VERSION { ... }                  // 3. Version validation
    if payload_len > MAX_PAYLOAD_LEN { ... }             // 4. Payload bound check
    Ok(Self { magic, version, flags, payload_len })      // 5. Return validated header
}
```

**`integration/bridge/src/dataset/chunk.rs:165-181`** — `decode_frame()`:

```rust
pub fn decode_frame(bytes: &[u8]) -> io::Result<(FrameHeader, Vec<u8>)> {
    if bytes.len() < FRAME_HEADER_SIZE { ... }           // 1. Header availability
    let header = FrameHeader::decode(...)?;               // 2. Validate magic/version/payload_len
    if bytes.len() < FRAME_HEADER_SIZE + header.payload_len as usize { ... }  // 3. Payload exists
    let payload = bytes[FRAME_HEADER_SIZE..FRAME_HEADER_SIZE + header.payload_len as usize].to_vec();  // 4. Allocate AFTER validation
    Ok((header, payload))
}
```

### Allocation Order Verification

Allocation occurs **only after** all validations pass:
1. ✅ Header length validated (no read past buffer)
2. ✅ Magic validated
3. ✅ Version validated
4. ✅ `payload_len <= MAX_PAYLOAD_LEN` validated before any allocation
5. ✅ Complete payload presence verified before `to_vec()` allocation

### Test Results

| Test | Result |
|------|--------|
| `frame_header_accepts_exact_max_payload` (`payload_len == MAX_PAYLOAD_LEN`) | ✅ Pass |
| `frame_header_rejects_payload_too_large` (`payload_len == MAX_PAYLOAD_LEN + 1`) | ✅ Pass |
| `decode_frame_rejects_truncated_payload` | ✅ Pass |
| `decode_frame_validates_length_before_allocation` (`u32::MAX` payload, tiny buffer) | ✅ Pass |

---

## 5. Compatibility and Regression Audit

| Component | Status | Evidence |
|-----------|--------|----------|
| TRANSL01 96-byte layout | ✅ Preserved | `assert!(size_of::<TransitionLinkRecord>() == RECORD_SIZE)` at `transition_link_record.rs:300` |
| `outcome_digest` offset 84 | ✅ Unchanged | Field at offset 84 in struct definition (line 125) |
| `has_outcome` offset 95 | ✅ Correct | Field at offset 95 replacing `padding` (line 129) |
| FNV-1a outcome digest | ✅ Unchanged | `digest()` function unchanged at line 303; still used in `offline_linkage` at line 378 |
| C++ ABI | ✅ Preserved | Opaque handle pattern unchanged; `arena_transition_link_*` signatures match existing FFI |
| Session ID FFI | ✅ Unchanged | `arena_transition_link_set_session_id`, `arena_transition_link_session_id` in `lib.rs` |
| Step 7K behavior | ✅ Unchanged | No changes to `observation.cpp` or existing capture logic |
| Offline linkage matching | ✅ Unchanged | Same exact/tick-range/round precedence; only `has_outcome` field changed |
| `std::bit_cast` | ✅ Not introduced | Rust uses `f32::to_bits()` for canonical serialization |
| `outcome_digest` not replaced by SHA-256 | ✅ Confirmed | FNV-1a remains the outcome digest; SHA-256 is a separate Step 8B responsibility |

---

## 6. Independent Validation

| Command | Result |
|---------|--------|
| `cargo build -p retrocycles-arena-bridge` | **Success** — 0 errors |
| `cargo build -p retrocycles-arena-bridge --release` | **Success** — 0 errors |
| `cargo test -p retrocycles-arena-bridge --lib` | **321 passed; 0 failed; 26 ignored** |
| `cargo test --workspace` | **383 passed; 0 failed** |
| `cargo clippy -p retrocycles-arena-bridge` | **13 warnings (all pre-existing); 0 errors; 0 new** |

### Focused Test Results

| Test Filter | Tests | Passed | Failed |
|-------------|-------|--------|--------|
| `has_outcome` | 9 | 9 | 0 |
| `decode` | 18 | 18 | 0 |
| `dataset::` | 12 | 12 | 0 |

---

## 7. Unresolved Findings

None. All three Step 8A-11 findings have been verified as resolved:

1. ✅ Version-aware decoding implemented with `schema_version` parameter
2. ✅ `has_outcome > 1` rejected during v2 decode
3. ✅ MAX_PAYLOAD_LEN boundary test added (exact max accepted, max+1 rejected)

No remaining defects block Step 8B authorization.

---

## 8. Step 8B Authorization Decision

**Step 8B implementation is AUTHORIZED.**

All critical and high-severity requirements from Step 8A-11 have been verified in source code. The implementation:

- Preserves the TRANSL01 96-byte ABI exactly
- Adds explicit outcome presence via `has_outcome` at offset 95
- Provides version-aware decoding for v1/v2 compatibility
- Bounded DATASETv2 framing with `MAX_PAYLOAD_LEN = 1_048_576`
- Validates payload length before any memory allocation
- All 383 workspace tests pass with 0 failures
- Release build succeeds
- Clippy clean (0 new warnings)

---

## 9. Deliverables

| Document | Status |
|----------|--------|
| `docs/phase7-stage3-step8a13-independent-final-reaudit.md` | Created (this document) |

---

## 10. Document Updates

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Step 8A-13 entry added — ACCEPTED — STEP 8B AUTHORIZED |
| `ROADMAP.md` | Step 8A-13 entry added — ACCEPTED — STEP 8B AUTHORIZED |
