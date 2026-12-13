# Phase 7 — Stage 3, Step 8A-11: Independent Final Source-Code Re-Audit

**Audit type:** Independent source-code re-audit  
**Date:** 2026-12-08  
**Scope:** Step 8A-10 source implementation  
**Boundaries:** Audit only; no source modifications  

**Source files inspected:**
- `integration/bridge/src/transition_link_record.rs` (TRANSL01 record struct, `decode`, `encode`, tests)
- `integration/bridge/src/transition_link_recorder.rs` (`offline_linkage`, `finish()`, `set_outcome_events`, tests)
- `integration/bridge/src/lib.rs` (FFI exports, module declarations)
- `integration/bridge/src/dataset/mod.rs` (module declaration)
- `integration/bridge/src/dataset/serialize.rs` (`FrameHeader`, `MAX_PAYLOAD_LEN`, frame encode/decode)
- `integration/bridge/src/dataset/chunk.rs` (`ChunkHeader`, chunk encode/decode, `decode_frame`)
- `integration/include/arena_engine_bridge.h` (C ABI header)

---

## Final Acceptance Decision

**CONDITIONALLY ACCEPTED** — REMEDIATION REQUIRED

Step 8A-10 implements both D1 and D4 in actual source code, and all tests pass. However, three specific gaps prevent unconditional acceptance:

| # | Defect | Severity | Description | Required Remediation |
|---|--------|----------|-------------|---------------------|
| 1 | No version-aware decoding | High | `decode()` performs raw memory copy regardless of `schema_version`. Old v1 records with `padding = 0` decode as `has_outcome = 0` even if they had valid outcomes (`outcome_digest != 0`). Existing v1 records on disk lose outcome presence information. | Add version-aware decode: v1 infers `has_outcome` from `outcome_digest != 0`; v2 reads explicit byte |
| 2 | No `has_outcome` value validation | Medium | No rejection of `has_outcome > 1` values during decode. Invalid values pass through silently. | Reject `has_outcome > 1` in `decode()` |
| 3 | Missing boundary test | Low | No test for `payload_len == MAX_PAYLOAD_LEN` exactly. Only `MAX_PAYLOAD_LEN + 1` is tested. | Add test for payload exactly at MAX_PAYLOAD_LEN |

**Step 8B implementation remains NOT AUTHORIZED** pending remediation of items 1–3.

---

## Repository and Git Diff Evidence

**Branch:** `main`  
**Working tree:** Modified files include `lib.rs`, `transition_link_record.rs`, `transition_link_recorder.rs`, `ROADMAP.md`; new `dataset/` directory

**Git diff summary for modified files:**
- `integration/bridge/src/lib.rs`: Added `pub mod dataset;` and FFI functions (`arena_transition_link_offline_linkage`, `arena_transition_link_set_session_id`, etc.)
- `integration/bridge/src/transition_link_record.rs`: Replaced `padding: u8` with `has_outcome: u8` at offset 95; added 5 D1 tests
- `integration/bridge/src/transition_link_recorder.rs`: Changed `record.outcome_digest = 0` sentinel assignments to `record.has_outcome = 0`; added `record.has_outcome = 1` for verified outcomes

**New files:**
- `integration/bridge/src/dataset/mod.rs`
- `integration/bridge/src/dataset/serialize.rs`
- `integration/bridge/src/dataset/chunk.rs`

---

## D1 Findings — Explicit Outcome Presence

### Layout verification

**`integration/bridge/src/transition_link_record.rs`:**

| Check | Result | Line |
|-------|--------|------|
| `has_outcome` at offset 95 | ✅ Confirmed | 129 |
| `has_outcome` replaces `padding` | ✅ Confirmed | Table line 109 |
| Record size = 96 bytes | ✅ Confirmed via `const _: () = assert!(...)` | 267 |
| `outcome_digest` at offset 84 | ✅ Confirmed | Table line 92 |
| All other field offsets unchanged | ✅ Confirmed | Table lines 80–109 |

**Verdict:** D1 layout requirements are met. The 96-byte TRANSL01 ABI is preserved.

### Outcome semantics in `offline_linkage`

**`integration/bridge/src/transition_link_recorder.rs`:**

| Scenario | `has_outcome` value | Line |
|----------|---------------------|------|
| Gap > soft cap (truncated) | `0` | 311 |
| No matching outcome events | `0` | 333 |
| Matched events but none verified | `0` | 342 |
| Verified outcome found | `1` | 377 |

**Verdict:** `has_outcome` is set correctly for all scenarios. Verified outcomes with `outcome_digest == 0` remain distinguishable (`has_outcome = 1`, `outcome_digest = 0`).

**Critical finding:** No code uses `outcome_digest == 0` as the sole missing-outcome test. The `is_verified()` method (line 165–171) checks `executed_turn`, `pre_obs_digest`, `post_obs_digest`, `terminal`, `truncated` — not `outcome_digest`. This is correct.

### Version-aware decoding — GAP IDENTIFIED

**`integration/bridge/src/transition_link_record.rs` — `decode()` (line 247–263):**

```rust
pub fn decode(bytes: &[u8]) -> io::Result<Self> {
    if bytes.len() < RECORD_SIZE {
        return Err(...);
    }
    let mut out = Self::default();
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            &mut out as *mut TransitionLinkRecord as *mut u8,
            RECORD_SIZE,
        );
    }
    Ok(out)
}
```

**Issue:** `decode()` performs a raw memory copy of all 96 bytes without checking `schema_version`. This means:

- **v1 records** (byte 95 was `padding = 0` historically): Decode as `has_outcome = 0` regardless of `outcome_digest`. Old v1 records with valid outcomes (`outcome_digest != 0`) will incorrectly decode as having no outcome.
- **v2 records** (byte 95 is explicit `has_outcome`): Decode correctly as `has_outcome = 0` or `1`.

**The Step 8A-8 design specified** version-aware decoding: "v1 infers from `outcome_digest == 0`, v2 uses explicit byte." This is **NOT implemented**. The decode function does not branch on `schema_version`.

**Impact:** Existing v1 TRANSL01 records on disk lose outcome presence information when decoded with the new code. This is a compatibility regression.

### `has_outcome` value validation — GAP IDENTIFIED

**Issue:** `decode()` does not reject `has_outcome > 1` values. A record with byte 95 = 255 would decode as `has_outcome = 255`, which is semantically invalid. No validation exists.

### D1 Tests

| Test | File | Line | Status |
|------|------|------|--------|
| `has_outcome_defaults_to_zero` | `transition_link_record.rs` | 822 | ✅ Pass |
| `has_outcome_set_and_preserved` | `transition_link_record.rs` | 828 | ✅ Pass |
| `v1_decode_infers_has_outcome_from_outcome_digest` | `transition_link_record.rs` | 837 | ✅ Pass (tests raw byte read, not actual inference) |
| `v1_decode_with_zero_digest_has_outcome_zero` | `transition_link_record.rs` | 851 | ✅ Pass |
| `v2_decode_preserves_has_outcome` | `transition_link_record.rs` | 865 | ✅ Pass (tests zero-digest verified outcome) |

**Missing tests:**
- ❌ Invalid `has_outcome > 1` rejection
- ❌ Invalid `schema_version` rejection
- ❌ V1 record with `outcome_digest != 0` preserving outcome presence (the critical legacy case)

---

## D4 Findings — Bounded DATASETv2 Framing

### Frame format verification

**`integration/bridge/src/dataset/serialize.rs`:**

| Check | Result | Line |
|-------|--------|------|
| `magic: u32 = 0x44535432` ("DS4V") | ✅ Confirmed | 14 |
| `version: u16 = 2` | ✅ Confirmed | 17 |
| `payload_len: u32` | ✅ Confirmed | 32 |
| `MAX_PAYLOAD_LEN = 1_048_576` | ✅ Confirmed | 20 |
| LE byte ordering | ✅ Confirmed (`to_le_bytes()`/`from_le_bytes()`) | 48–54, 65–68 |
| No padding/layout assumptions | ✅ Confirmed (explicit byte serialization) | 45–95 |
| `FRAME_HEADER_SIZE = 16` | ✅ Confirmed | 23 |

### Allocation safety verification

**Frame header decode (`serialize.rs` line 58–95):**

Execution order:
1. ✅ Check `bytes.len() >= FRAME_HEADER_SIZE` (16 bytes) — line 59
2. ✅ Read `payload_len` from bytes — line 68
3. ✅ Validate magic — line 70
4. ✅ Validate version — line 76
5. ✅ Check `payload_len <= MAX_PAYLOAD_LEN` — line 82
6. ❌ No allocation occurs in `decode()` itself

**Frame payload decode (`chunk.rs` line 165–181):**

```rust
pub fn decode_frame(bytes: &[u8]) -> io::Result<(FrameHeader, Vec<u8>)> {
    if bytes.len() < FRAME_HEADER_SIZE { ... }                    // 1. Header check
    let header = FrameHeader::decode(&bytes[..FRAME_HEADER_SIZE])?;  // 2. Validate magic/version/payload_len
    if bytes.len() < FRAME_HEADER_SIZE + header.payload_len as usize { ... }  // 3. Payload exists
    let payload = bytes[FRAME_HEADER_SIZE..FRAME_HEADER_SIZE + header.payload_len as usize].to_vec();  // 4. Allocate AFTER validation
    Ok((header, payload))
}
```

**Verdict:** Allocation order is correct. `FrameHeader::decode()` validates `payload_len <= MAX_PAYLOAD_LEN` before any allocation occurs. `to_vec()` is only called after bounds are verified. No malformed input can cause an oversized allocation before validation.

**Chunk decode (`chunk.rs` line 126–162):**

```rust
pub fn decode_chunk(bytes: &[u8]) -> io::Result<(ChunkHeader, Vec<TransitionLinkRecord>)> {
    if bytes.len() < ChunkHeader::CHUNK_HEADER_SIZE { ... }       // 1. Header check
    let header = ChunkHeader::decode(...)?;                        // 2. Validate magic/version
    let expected = CHUNK_HEADER_SIZE + record_count * RECORD_SIZE; // 3. Checked arithmetic
    if bytes.len() < expected { ... }                              // 4. Truncation check
    let mut records = Vec::with_capacity(record_count);            // 5. Allocate AFTER validation
    ...
}
```

**Verdict:** Correct. Allocation only occurs after size validation.

### Gap: Chunk format doesn't use frames

**Issue:** `encode_chunk`/`decode_chunk` in `chunk.rs` store raw `TransitionLinkRecord` bytes (96 bytes each), NOT framed records with `FrameHeader`. The `decode_frame()` function exists but is not used by `decode_chunk()`. This is an asymmetry — frames are available but not integrated into the chunk format.

**Assessment:** Not a bug per se — they serve different purposes. But the chunk format does not demonstrate the allocation-safety property for its own records since it stores raw bytes without framing.

### D4 Tests

| Test | File | Line | Status |
|------|------|------|--------|
| `frame_header_encode_decode_roundtrip` | `serialize.rs` | 126 | ✅ Pass |
| `frame_header_rejects_bad_magic` | `serialize.rs` | 142 | ✅ Pass |
| `frame_header_rejects_bad_version` | `serialize.rs` | 151 | ✅ Pass |
| `frame_header_rejects_payload_too_large` | `serialize.rs` | 160 | ✅ Pass |
| `encode_decode_outcome_event_roundtrip` | `serialize.rs` | 170 | ✅ Pass |
| `chunk_header_encode_decode_roundtrip` | `chunk.rs` | 187 | ✅ Pass |
| `chunk_header_rejects_bad_magic` | `chunk.rs` | 209 | ✅ Pass |
| `chunk_header_rejects_bad_version` | `chunk.rs` | 218 | ✅ Pass |
| `chunk_encode_decode_roundtrip` | `chunk.rs` | 227 | ✅ Pass |

**Missing tests:**
- ❌ Payload exactly at `MAX_PAYLOAD_LEN` (boundary test — only `MAX_PAYLOAD_LEN + 1` tested)
- ❌ `decode_frame` with truncated payload
- ❌ Allocation ordering test

---

## Compatibility Findings

| Component | Status | Evidence |
|-----------|--------|----------|
| TRANSL01 96-byte layout | ✅ Preserved | `assert!(size_of == 96)` at `transition_link_record.rs:267` |
| `outcome_digest` FNV-1a-64 | ✅ Unchanged | Still computed in `offline_linkage` at line 378; field at offset 84 |
| C++ ABI | ✅ Preserved | Opaque handle pattern unchanged; `arena_transition_link_*` signatures match existing FFI |
| Session ID FFI | ✅ Unchanged | `arena_transition_link_set_session_id` and `arena_transition_link_session_id` in `lib.rs` |
| Step 7K replay/capture | ✅ Unchanged | No changes to `observation.cpp` or existing capture logic |
| Offline linkage matching | ✅ Unchanged | Same exact/tick-range/round precedence; only `has_outcome` field changed |
| `std::bit_cast` | ✅ Not introduced | Rust uses `f32::to_bits()` for canonical serialization (existing `outcome_record.rs`) |
| FNV-1a outcome digest | ✅ Preserved | Still used in `offline_linkage`; not replaced by SHA-256 |

---

## Validation Results

| Command | Result |
|---------|--------|
| `cargo build -p retrocycles-arena-bridge` | **Success** (0 errors, 0 warnings new) |
| `cargo build -p retrocycles-arena-bridge --release` | **Success** |
| `cargo test -p retrocycles-arena-bridge --lib` | **312 passed, 0 failed, 26 ignored** |
| `cargo test --workspace` | **42 + 6 + 7 + 6 + 312 + 1 = 374 passed, 0 failed** |
| `cargo clippy -p retrocycles-arena-bridge` | **13 warnings (all pre-existing), 0 errors, 0 new** |

**Commands executed:**
```
cargo test -p retrocycles-arena-bridge --lib has_outcome     → 5 passed
cargo test -p retrocycles-arena-bridge --lib dataset::        → 9 passed
cargo test -p retrocycles-arena-bridge --lib transition_link_recorder → 15 passed
```

---

## Unresolved Defects

| # | Severity | Description | File | Line | Remediation |
|---|----------|-------------|------|------|-------------|
| 1 | High | No version-aware decoding. `decode()` raw-copies all 96 bytes without checking `schema_version`. Old v1 records with valid outcomes decode as `has_outcome = 0`. | `transition_link_record.rs` | 247–263 | Add `schema_version` branch: v1 infers from `outcome_digest != 0`; v2 reads explicit byte |
| 2 | Medium | No rejection of `has_outcome > 1` values during decode. Invalid presence flags pass through silently. | `transition_link_record.rs` | 247–263 | Add validation: `if has_outcome > 1 { return Err(...) }` |
| 3 | Low | Missing boundary test for `payload_len == MAX_PAYLOAD_LEN` exactly. | `serialize.rs` | 160–168 | Add test with `payload_len = MAX_PAYLOAD_LEN` |

---

## Step 8B Authorization

**Step 8B implementation remains NOT AUTHORIZED.**

Items 1 and 2 are compatibility regressions that must be fixed before Step 8B can proceed. Item 3 is a test coverage gap.

**Remediation required before Step 8B:**
1. Implement version-aware decoding in `TransitionLinkRecord::decode()`
2. Add `has_outcome` value validation (reject > 1)
3. Add boundary test for `payload_len == MAX_PAYLOAD_LEN`

After remediation, an independent re-audit (Step 8A-12) should verify the fixes before authorizing Step 8B.
