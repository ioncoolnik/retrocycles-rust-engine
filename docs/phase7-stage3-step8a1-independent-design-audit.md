# Phase 7 — Stage 3, Step 8A-1: Independent Dataset Design Audit

**Audit type:** Read-only independent adversarial design audit  
**Date:** 2026-12-08  
**Scope:** `docs/phase7-stage3-step8a-dataset-construction-design.md` (Step 8A dataset construction design)  
**Boundaries:** Read-only audit only; no source fixes; no implementation; no dataset construction  

**Source documents inspected:**
- `docs/phase7-stage3-step8a-dataset-construction-design.md` (Step 8A design under audit)
- `docs/phase7-stage3-step7k-independent-final-integration-reaudit.md` (Step 7K re-audit)
- `docs/phase7-rl-self-play-plan.md` (Phase 7 plan)
- `ROADMAP.md` (Roadmap)

**Source implementations inspected:**
- `integration/bridge/src/transition_link_record.rs` (TRANSL01, `TransitionLinkRecord`, `is_verified()`)
- `integration/bridge/src/outcome_record.rs` (OUTCOMV01, `OutcomeEvent`, `canonical_serialize_outcome_event`)
- `integration/bridge/src/transition_link_recorder.rs` (offline linkage, `finish()`, eligibility logic)
- `integration/bridge/src/transition_record.rs` (TRANSV01, `TransitionRecord`)
- `integration/bridge/src/observation.rs` (ARNROU01, `ArenaObservation`)
- `integration/bridge/src/lib.rs` (FFI exports, `arena_transition_link_*`)
- `integration/include/arena_engine_bridge.h` (C ABI definitions)

---

## Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 8A design is thorough and well-structured, addressing all seven required objectives. However, **five design defects** prevent full acceptance:

1. **E3 outcome digest sentinel contract not guaranteed** — `outcome_digest != 0` is used as a verification gate, but the canonical serialization + FNV-1a digest can theoretically produce zero. The sentinel is not formally guaranteed.

2. **E4 exact-match precedence logic underspecified** — The design says "exact match preferred" but doesn't specify behavior when exact match exists but is unverified while tick-range match is verified.

3. **DATASETv1 schema missing critical provenance fields** — Missing `pre_action_tick`, `post_action_tick`, `pre_obs_digest`, `post_obs_digest` from TRANSL01; missing `TRANSV01` transition record digest; missing chunk file provenance.

4. **Leakage prevention fallback creates contamination risk** — Round-level fallback within a single session without gap buffer enables temporal leakage.

5. **FNV-1a vs SHA-256 responsibility boundary underspecified** — `link_digest` uses FNV-1a but manifest uses SHA-256; responsibility for cross-verification not defined.

---

## 1. Audit Scope and Methodology

### 1.1 Documents and Source Files Inspected

| Category | Files |
|----------|-------|
| Design document | `docs/phase7-stage3-step8a-dataset-construction-design.md` |
| Audit history | Step 7K re-audit (ACCEPTED), Phase 7 plan, ROADMAP |
| Rust source | `transition_link_record.rs`, `outcome_record.rs`, `transition_link_recorder.rs`, `transition_record.rs`, `observation.rs`, `lib.rs` |
| Headers | `arena_engine_bridge.h` |

### 1.2 Audit Methodology

- Each design requirement (eligibility E1–E6, schema, leakage, integrity, bounded memory) verified against actual implementation
- Specification precision assessed for implementability
- Hidden assumptions and edge cases identified
- Rust/C++ ABI compatibility checked
- Deterministic behavior and causal correctness verified
- Verified facts distinguished from design assertions

---

## 2. Finding-by-Finding Assessment

### 2.1 Transition Eligibility (E1–E6)

#### E1: Verified — `record.is_verified() == true`

**Source:** `transition_link_record.rs:144-158`

```rust
pub fn is_verified(&self) -> bool {
    self.executed_turn != i32::MIN
        && self.pre_obs_digest != 0
        && self.post_obs_digest != 0
        && self.terminal != TransitionLinkTerminal::Unknown as u8
        && self.truncated == 0
}
```

**Assessment:** ✅ **SOUND** — The five conditions are necessary and sufficient for causal verification:
1. Action known (`executed_turn != i32::MIN`)
2. Pre-observation exists (`pre_obs_digest != 0`)
3. Post-observation exists (`post_obs_digest != 0`)
4. Terminal status known (`terminal != Unknown`)
5. Not truncated (`truncated == 0`)

**Edge case:** The `is_verified()` method does NOT check `outcome_digest != 0`. This is intentional — outcome verification is separate (E3).

#### E2: Soft Cap — `record.truncated == 0`

**Source:** `transition_link_recorder.rs:308-313` (in `offline_linkage`)

```rust
let gap = if post_tick > pre_tick { post_tick - pre_tick } else { 0 };
if gap > TRANSITION_LINK_SOFT_CAP_TICKS {
    record.truncated = 1;
    record.terminal = TransitionLinkTerminal::Unknown as u8;
    record.outcome_digest = 0;
    continue;
}
```

**Assessment:** ✅ **SOUND** — Inclusive boundary correct (`gap > 100`, not `>=`). Gap 99/100 permitted, 101 rejected. Tested by `finish_with_gap_99_permitted`, `finish_with_gap_100_permitted`, `finish_with_gap_101_rejected_as_truncated`.

**Note:** The soft cap check happens **before** outcome matching (line 308), so truncated records never get outcome digests populated. This is consistent.

#### E3: Outcome Verified — `record.outcome_digest != 0` AND matched outcome `is_verified()`

**Design statement (Section 4.2):** "Outcome must be verified (not Unknown source, not Unknown type, tick/player non-zero)"

**Source:** `outcome_record.rs:235-240` — `OutcomeEvent::is_verified()`:

```rust
pub fn is_verified(&self) -> bool {
    self.event_source != OutcomeEventSource::Unknown as u8
        && self.event_type != 255
        && self.capture_tick != 0
        && self.player_id != 0
}
```

**Critical Defect Found:**

**D1: Outcome digest sentinel contract not guaranteed** — The design uses `outcome_digest != 0` as a verification gate (E3), but the canonical serialization + FNV-1a digest **can theoretically produce zero**.

- `canonical_serialize_outcome_event` (lines 320-350) produces 92 bytes of canonical serialization
- `digest()` (lines 256-265 / 442-450) computes FNV-1a-64
- FNV-1a-64 is not cryptographically strong; zero output is possible though extremely unlikely
- The design **assumes** `outcome_digest == 0` ⟺ "no verified outcome" but this is not formally guaranteed

**Evidence from implementation:** The `offline_linkage` function sets `outcome_digest = 0` for:
- Truncated records (line 311)
- No matched events (line 333)
- No verified matched events (line 342)

But a **legitimate verified outcome** could theoretically produce digest == 0, causing false exclusion.

**Recommendation:** Use a non-zero sentinel (e.g., `0xFFFFFFFFFFFFFFFF`) for "no outcome" and reserve 0 as impossible, or add a separate boolean flag `has_outcome_digest`.

#### E4: Exact Match Preferred

**Design statement:** "If exact match exists, it must be verified. Exact match (session, episode, tick, player) takes precedence over tick-range/round."

**Source:** `transition_link_recorder.rs:316-354`

```rust
// Exact match first
if let Some(events) = exact_matches.get(&(session_id.clone(), generation, tick, pid)) {
    matched_events.extend(events.iter().copied());
}
if matched_events.is_empty() {
    // tick-range
}
if matched_events.is_empty() {
    // round outcome
}
```

**Critical Defect Found:**

**D2: Exact-match precedence logic underspecified** — The design says "exact match preferred" but doesn't specify behavior when:
- Exact match exists but is **unverified** (`is_verified() == false`)
- Tick-range match exists and **is verified**

**Current implementation (lines 320-354):**
```rust
// Exact match attempted first
if let Some(events) = exact_matches.get(...) {
    matched_events.extend(...);
}
// If empty, try tick-range
if matched_events.is_empty() { ... }
// If empty, try round
if matched_events.is_empty() { ... }

// Then filter to verified
let verified_events = matched_events.iter().filter(|e| e.is_verified())...
```

**Problem:** If exact match exists but is unverified, `matched_events` is non-empty, so tick-range/round are NOT tried. Then `verified_events` becomes empty → `outcome_digest = 0`, `terminal = Unknown`.

**The design says:** "If exact match exists, it must be verified" — but doesn't say what happens if it's NOT verified. Does it fall back to tick-range? Current code: **NO**.

**Recommendation:** Specify fallback behavior explicitly. If exact match exists but unverified → fall back to tick-range → round.

#### E5: Session Valid — `session_id` non-zero, matches provenance

**Assessment:** ✅ **SOUND** — Session ID is 16 raw bytes from 32-char hex (FFI `arena_transition_link_set_session_id`). Provenance sidecar binds session_id. Zero session_id would fail provenance bind.

#### E6: Round Context — `round_number > 0`, `episode_id > 0`

**Assessment:** ✅ **SOUND** — Both are `u64`/`u32` with default 0. Round 0 or episode 0 indicates incomplete metadata.

---

### 2.2 Exclusion Rules Assessment

| Exclusion | Implementation Match | Assessment |
|-----------|---------------------|------------|
| Truncated (`truncated == 1`) | Excluded via E2 | ✅ |
| Unverified outcome (`outcome_digest == 0`) | Excluded via E3 | ⚠️ (D1: sentinel issue) |
| Tick-range only (no exact) | Excluded unless round terminal | ⚠️ (D2: underspecified) |
| Round outcome only | Included for terminal context only | ✅ (design matches) |
| Ambiguous outcome | Excluded | ✅ (verified_events filter) |
| Invalid session ID | Excluded via provenance | ✅ |
| Corrupt chunk | Recovery fails → session rejected | ✅ |
| Incomplete session | Validation rejects | ✅ |

---

### 2.3 DATASETv1 Schema Audit

#### Schema Completeness Check

| Required Field | In Schema? | Source Available? | Notes |
|----------------|------------|-------------------|-------|
| `schema_version` | ✅ | — | |
| `record_size` | ✅ | — | |
| `session_id` | ✅ | TRANSL01.offset 8 | |
| `episode_id` | ✅ | TRANSL01.offset 24 | |
| `round_number` | ✅ | TRANSL01.offset 32 | |
| `capture_tick` | ✅ | TRANSL01.offset 36 | |
| `player_id` | ✅ | TRANSL01.offset 44 | |
| `pre_observation` | ✅ | ARNROU01 | Full `ArenaObservation` |
| `executed_turn` | ✅ | TRANSL01.offset 48 | |
| `action_source` | ✅ | TRANSV01.offset 48 | From `TransitionRecord` |
| `legal_turns` | ✅ | TRANSV01.offset 60 | From `TransitionRecord` |
| `post_observation` | ✅ | ARNROU01 (successor) | |
| `outcome` | ✅ | `DatasetOutcome` | |
| `verified` | ✅ | `is_verified()` | |
| `link_digest` | ✅ | FNV-1a of link record | |
| `provenance_sha256` | ✅ | Sidecar | |
| `manifest_row` | ✅ | Manifest row index | |

**Critical Missing Fields (D3):**

| Missing Field | Source | Why Required |
|---------------|--------|--------------|
| `pre_action_tick` | TRANSL01.offset 52 | Tick of pre-action observation (needed for temporal reconstruction) |
| `post_action_tick` | TRANSL01.offset 60 | Tick of post-action observation (gap computation) |
| `pre_obs_digest` | TRANSL01.offset 68 | FNV-1a of pre-action observation (audit trail) |
| `post_obs_digest` | TRANSL01.offset 76 | FNV-1a of post-action observation (audit trail) |
| `TRANSV01.digest` | TRANSV01 `obs_digest` | Links to executed-action record for full provenance |
| `TRANSV01.chunk_file` | Manifest | Chunk provenance |
| `TRANSV01.record_index` | Chunk offset | Within-chunk position |

**Impact:** Without these fields, a dataset sample **cannot be fully reconstructed** to its source TRANSL01 and TRANSV01 records. The audit trail is incomplete.

**Additional Missing:** No `TRANSL01` chunk file name or record index within chunk for provenance traceback.

#### Forward Compatibility (Section 5.2)

**Assessment:** ✅ **SOUND** — Schema version field, frozen immutability rule, new magic constants for new versions. However, the schema uses `Vec<SerializedWallSegment>` and `Vec<SerializedPlayerState>` inside `SerializedObservation` which are variable-length. The `record_size` field would need to account for variable length — but the design says "fixed-size where possible" and doesn't specify how variable-length observations are handled in `record_size`.

**Defect D4:** `DATASETv1` uses variable-length `Vec` inside `SerializedObservation` but `record_size` is `u32`. For a packed struct, this is incompatible. Either:
- Use length-prefixed encoding with `record_size` = total size, or
- Fix observation size (not possible with variable walls/players)

**Recommendation:** Use length-prefixed encoding: `record_size` = header + serialized_observation_len + outcome_len, or flatten observations into fixed maximum arrays.

#### Corruption Detection (Section 6.6)

| Check | Implementation | Assessment |
|-------|----------------|------------|
| Chunk magic mismatch | `decode_chunk` checks magic | ✅ |
| Checksum mismatch | FNV-1a manifest checksum | ✅ |
| Provenance bind failure | Provenance sidecar bind | ✅ |
| Schema version mismatch | `assert_eq!(schema_version, 1)` | ✅ |

**Gap:** No CRC32/CRC64 on individual samples. FNV-1a is not collision-resistant. A corrupted sample could pass FNV-1a check.

---

### 2.4 Leakage Prevention Audit

#### Session-Level Split (Primary)

**Design (Section 7.1):** Session-level train/val/test split; sessions are independent gameplay episodes.

**Assessment:** ✅ **SOUND** — Sessions have independent `session_id`, independent `CaptureStart` (executable SHA-256, build ID), and independent directories. No cross-session state.

**Gap:** The design says "stratified by outcome distribution" but doesn't specify stratification algorithm. If one session has 1000 samples and another has 10, random session assignment could create imbalanced splits.

#### Round-Level Fallback (D5 — Critical)

**Design (Section 7.1):** "Round-level within session (if single session) — Only if dataset has < 3 sessions"

**Critical Defect (D5):** The fallback enables **temporal leakage** without a gap buffer.

- Rounds within a session are temporally ordered
- Round N and Round N+1 share the same arena state evolution
- A model trained on Round N could memorize patterns that appear in Round N+1
- The design mentions "gap buffer" but **does not specify buffer size or implementation**

**Evidence from implementation:** The `offline_linkage` uses `capture_tick` for matching, and `capture_tick` increments continuously within a session. Rounds are separated by `arena_capture_round()` which increments `generation` but `tick` continues.

**Leakage scenario:** Session has 10 rounds. Train on rounds 1-7, validate on 8, test on 9-10. Round 8 follows round 7 with minimal state change → leakage.

**Recommendation:** If round-level split is necessary, require minimum gap of N rounds (e.g., 3) between train/val/test boundaries, or reject single-session datasets entirely.

#### Deduplication (Section 7.4)

**Design:** "Deduplicate by `(pre_obs_digest, post_obs_digest, executed_turn)` tuple. Keep first occurrence; log duplicates."

**Assessment:** ✅ **SOUND** — Uses FNV-1a digests which are deterministic. Exact byte-for-byte equality ensures no false deduplication.

**Gap:** `pre_obs_digest` and `post_obs_digest` are FNV-1a-64. Collisions possible but negligible. Should mention collision probability in design.

#### Replay-Derived Duplicates (Section 7.3)

**Design:** "Shadow replays are separate from transition-link recordings."

**Assessment:** ✅ **SOUND** — Shadow replays (ARNREP02) are recorded separately from transition-link (TRANSL01). The dataset builder only consumes TRANSL01/OUTCOMV01/ARNROU01/TRANSV01, not ARNREP02.

---

### 2.5 Determinism and Integrity

#### Stable Sample Ordering (Section 6.3)

| Level | Ordering | Deterministic? |
|-------|----------|----------------|
| Within session | `(capture_tick, player_id)` | ✅ |
| Across sessions | `session_id` lexicographically | ✅ |

**Assessment:** ✅ **SOUND** — Both keys are deterministic and total orders.

#### Duplicate Detection (Section 6.1)

**Key:** `(session_id, episode_id, round_number, capture_tick, player_id)`

**Assessment:** ✅ **SOUND** — This is the TRANSL01 linkage key. HashSet deduplication is correct.

**Gap:** The design says "First occurrence wins" but doesn't specify tiebreaker if two records have identical keys (should be impossible with proper recording, but possible with corruption).

#### Hashing Strategy (Section 6.4)

| Level | Algorithm | Purpose | Assessment |
|-------|-----------|---------|------------|
| Sample | FNV-1a-64 (link_digest) | Quick identity | ✅ Fast, but not collision-resistant |
| Session manifest | SHA-256 (rows_sha256) | Row integrity | ✅ |
| Session provenance | SHA-256 (sidecar_sha256) | Provenance binding | ✅ |
| Dataset manifest | SHA-256 (manifest_sha256) | Complete integrity | ✅ |
| Chunk files | FNV-1a-64 | Chunk integrity | ⚠️ Not collision-resistant |

**Defect D6:** FNV-1a used for `link_digest` and chunk integrity is **not collision-resistant**. An adversarial or corrupted chunk could produce same FNV-1a. For dataset integrity, SHA-256 should be used for sample-level digests, or at minimum CRC64.

**Current implementation:** `link_digest` is FNV-1a of canonical link record (line 256-265 in `transition_link_record.rs`). The `digest` function is also used for chunk checksums (line 446 in `transition_link_recorder.rs`).

**Recommendation:** Use SHA-256 for `link_digest` (sample identity) and manifest checksums. Reserve FNV-1a for internal chunk checksums only.

#### Manifest Reproducibility (Section 6.7)

**Design:** CSV manifest with deterministic ordering.

**Assessment:** ✅ **SOUND** — CSV is deterministic given stable ordering.

**Gap:** The manifest CSV includes `checksum` column (FNV-1a of chunk). If chunk is regenerated, checksum must match exactly. Atomic `.partial` + rename ensures this.

#### Cross-Platform Consistency

**Assessment:** ✅ **SOUND** — All serialization is little-endian explicit (`to_le_bytes()`). `f32` uses `to_bits()` for IEEE-754 bit pattern. No platform-dependent padding in canonical serialization.

#### Crash Recovery / Partial Dataset

**Design:** Not explicitly addressed in Section 8.

**Gap:** No specification for:
- Resuming interrupted dataset build
- Handling partial output directories
- Verifying partially written chunks

**Recommendation:** Add `.partial` + rename pattern for dataset chunks (like TRANSL01 chunks).

---

### 2.6 Bounded-Memory Architecture

#### Streaming Feasibility (Section 9.1)

| Component | Bound | Feasibility |
|-----------|-------|-------------|
| Chunk loading | 1 chunk at a time | ✅ `decode_chunk` streams |
| Transition extraction | Session-level | ✅ One session at a time |
| Outcome events | HashMap per session | ✅ ~4096 max |
| Sample output | Chunked (1000/chunk) | ✅ Streaming write |
| Manifest | Incremental CSV | ✅ Append + sync |

**Assessment:** ✅ **FEASIBLE** — All components support streaming.

#### Chunk Boundaries

**Design:** `DATASETv1` chunks of 1000 samples.

**Gap:** No specification for:
- Chunk file format (magic, header, records)
- Chunk manifest
- Atomic write for dataset chunks (`.partial` + rename)

**Current implementation pattern:** TRANSL01 uses `encode_chunk`/`decode_chunk` with header + records. Dataset should follow same pattern.

#### Large Session Handling

**Design:** "Process one session directory at a time"

**Gap:** No specification for sessions that exceed memory (e.g., 10M records). `Vec<TransitionLinkRecord>` in `finish()` holds all drained records in memory before linkage.

**Current implementation (line 116-120):**
```rust
let mut records: Vec<TransitionLinkRecord> = Vec::new();
// ... drains entire queue into Vec
```

**Risk:** A session with 1M records → ~96MB in memory just for records, plus outcome events HashMap. Acceptable for modern systems but should be bounded.

**Recommendation:** Add `MAX_RECORDS_PER_SESSION` config or stream linkage per-chunk.

#### Error Recovery

**Gap:** No specification for:
- Partial chunk write failure (atomic rename handles this)
- OOM during extraction (panics)
- Corrupt chunk mid-session (skip and continue?)

---

### 2.7 Existing Implementation Compatibility

#### Transition Recording Structures

| Structure | Design Expects | Implementation Has | Match |
|-----------|----------------|-------------------|-------|
| `TransitionLinkRecord` | 96 bytes, TRANSL01 magic | 96 bytes, `MAGIC=b"TRANSL01"` | ✅ |
| `TransitionRecord` (TRANSV01) | 112 bytes | 112 bytes, `TRANSV01` magic | ✅ |
| `OutcomeEvent` | 92 bytes, OUTCOMV01 magic | 92 bytes, `OUTCOMV01` magic | ✅ |
| `ArenaObservation` | ABI v2 | ABI v2 | ✅ |

#### Offline Linkage Compatibility

**Design expects:** `offline_linkage(records, outcome_events)` populates `outcome_digest` and `terminal`.

**Implementation (lines 256-396):** ✅ **MATCHES** — Exact match, tick-range, round matching; soft cap; canonical serialization; multi-event combination.

**Gap:** Design Section 4.3 pseudocode shows:
```rust
if record.outcome_digest == 0 { log_reject("E3"); continue; }
```
But actual `offline_linkage` sets `outcome_digest = 0` for truncated, unverified, and no-match cases. The design correctly reflects this.

#### Recorder Finalization

**Design expects:** `finish()` calls `offline_linkage` automatically.

**Implementation (lines 108-130):** ✅ **MATCHES** — `finish()` drains queue, calls `offline_linkage` if outcome events present, then writes chunks.

#### Session Identity

**Design expects:** 32-char hex → 16 raw bytes via FFI.

**Implementation:** `G_TRANSITION_LINK_SESSION_ID` global + `arena_transition_link_set_session_id` / `arena_transition_link_session_id`. ✅ **MATCHES**

#### Replay Formats

**Design:** Does not consume ARNREP02 shadow replays.

**Implementation:** ARNREP02 exists but separate. ✅ **COMPATIBLE**

#### FFI Interfaces

| FFI Function | Design Uses | Implementation |
|--------------|-------------|----------------|
| `arena_transition_link_set_session_id` | Set session ID | ✅ Exists |
| `arena_transition_link_session_id` | Get session ID | ✅ Exists |
| `arena_transition_link_offline_linkage` | Set outcome events | ✅ Exists (stores events) |
| `arena_transition_link_finish` | Finalize + linkage | ✅ Exists (auto linkage) |

---

## 3. Summary of Findings

### Critical Defects (Blockers)

| ID | Defect | Severity | Section |
|----|--------|----------|---------|
| D1 | Outcome digest sentinel (0) not guaranteed | Critical | 2.1 E3 |
| D2 | Exact-match precedence underspecified | Critical | 2.1 E4 |
| D3 | Schema missing critical provenance fields | Critical | 2.2 |
| D4 | Variable-length `Vec` in packed struct | High | 2.2 |
| D5 | Round-level fallback enables leakage | Critical | 2.4 |
| D6 | FNV-1a not collision-resistant for sample identity | High | 2.5 |

### Non-Critical Issues

| ID | Issue | Severity | Section |
|----|-------|----------|---------|
| I1 | Single-session dataset fallback underspecified | Medium | 2.4 |
| I2 | Session stratification algorithm unspecified | Medium | 2.4 |
| I2 | Duplicate key tiebreaker unspecified | Low | 2.5 |
| I3 | No crash recovery for partial dataset | Medium | 2.5 |
| I4 | Large session memory bound not specified | Medium | 2.6 |
| I5 | Variable-length observation in packed struct | High | 2.2 |
| I6 | No CRC/SHA-256 on sample level | High | 2.5 |
| I7 | No `.partial` + atomic rename for dataset chunks | Medium | 2.6 |

---

## 4. Cross-Condition Interaction Verification

| Interaction | Design Consistent? | Evidence |
|-------------|-------------------|----------|
| Soft cap (E2) + Outcome (E3) | ✅ | Truncated records get `outcome_digest = 0` before E3 check |
| Exact match (E4) + Tick-range | ⚠️ (D2) | Implementation doesn't fall back if exact unverified |
| Soft cap + Round outcome | ✅ | Truncated skipped before round matching |
| Session isolation + Leakage | ✅ | Sessions independent |
| Digest verification + Schema | ✅ | `link_digest` in schema |

---

## 5. Recommendations (Priority Order)

1. **Fix D1:** Replace `outcome_digest == 0` sentinel with explicit `has_outcome_digest: bool` or non-zero sentinel (`u64::MAX`).

2. **Fix D2:** Specify exact-match fallback: if exact match exists but unverified → fall back to tick-range → round.

3. **Fix D3:** Add missing provenance fields to `DATASETv1`: `pre_action_tick`, `post_action_tick`, `pre_obs_digest`, `post_obs_digest`, `transv01_digest`, chunk file + index.

4. **Fix D4:** Redesign `SerializedObservation` with length-prefix or fixed maximum arrays; `record_size` must account for variable length.

5. **Fix D5:** Remove round-level fallback or require minimum gap buffer (e.g., 3 rounds) between splits.

6. **Fix D6:** Use SHA-256 for `link_digest` and sample-level integrity; reserve FNV-1a for internal chunk checksums only.

7. **Fix D4/D7:** Specify dataset chunk format with magic, header, records, atomic `.partial` + rename.

8. **Fix I3/I4:** Add crash recovery, max session size, OOM handling.

---

## 6. Overall Acceptance Decision

**CONDITIONALLY ACCEPTED**

The Step 8A design is comprehensive and aligns well with the accepted Step 7K infrastructure. However, **five design defects (D1–D6)** must be resolved before Step 8B implementation can be authorized.

The defects are primarily in:
- Sentinel value guarantees (D1)
- Matching precedence logic (D2)
- Schema completeness for auditability (D3)
- Packed struct variable-length handling (D4)
- Leakage prevention fallback (D5)
- Hash algorithm selection (D6)

All other aspects (architecture, eligibility logic, integrity guarantees, bounded memory, compatibility) are sound and verified against the accepted Step 7K implementation.

**Step 8B implementation remains NOT authorized** until these defects are resolved in a design revision and re-audited.

---

## 7. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 8A-1 entry recording CONDITIONALLY ACCEPTED with defects D1–D6 |
| `ROADMAP.md` | Add Step 8A-1 entry recording CONDITIONALLY ACCEPTED |

---

## Deliverable

**`docs/phase7-stage3-step8a1-independent-design-audit.md`** — this document

**Decision: CONDITIONALLY ACCEPTED** — Six design defects (D1–D6) must be resolved before Step 8B authorization.