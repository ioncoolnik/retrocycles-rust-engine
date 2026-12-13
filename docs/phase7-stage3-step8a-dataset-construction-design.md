# Phase 7 — Stage 3, Step 8A: Dataset Construction Architecture and Design

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Phase:** 7 (final phase)  
**Stage:** 3, Step 8A (Dataset Construction Design)  
**Status:** Design only — no implementation  
**Date:** 2026-12-08  
**Prerequisites verified:** Step 7K ACCEPTED; Transition recording infrastructure ACCEPTED; Canonical outcome serialization ACCEPTED; Offline transition linkage ACCEPTED; Session identity and recorder lifecycle ACCEPTED; Step 8A-1 audit CONDITIONALLY ACCEPTED; Step 8A-2 remediation COMPLETE — PENDING INDEPENDENT RE-AUDIT  
**Remediation:** Step 8A-2 addresses all six Step 8A-1 defects (D1–D6)

---

## 1. Purpose and Scope

This document designs the architecture for constructing a **deterministic, auditable reinforcement-learning dataset** from the accepted Phase 7 transition-recording infrastructure (Steps 2–7K).

### Core Constraints

| Constraint | Requirement |
|------------|-------------|
| **Read-only, offline** | Dataset construction operates on recorded/synthetic observations only; no live game interaction |
| **Preserve the game** | Original physics, rendering, controls, and planner remain unchanged |
| **Deterministic** | Identical inputs → identical dataset; reproducible from recorded inputs |
| **No training** | This is dataset construction only; no reward shaping, model training, or self-play |
| **Bounded memory** | Follow Phase 6 patterns (bounded sidecars, chunked processing, streaming) |

---

## 2. Verified Existing Capabilities (Foundation)

The following infrastructure is **accepted and available** as of Step 7K:

| Component | Format | Key Properties |
|-----------|--------|----------------|
| **Executed-action transitions** | `TRANSV01` (112 bytes) | `TransitionRecord` with `ActionSource`, `TransitionTerminal`, FNV-1a `obs_digest`, chunked (`TransitionChunkHeader`), manifest, provenance |
| **Observations** | `ARNROU01` | `ArenaObservation` ABI v2, walls, players, bounds, game state |
| **Outcome events** | `OUTCOMV01` (92 bytes) | `OutcomeEvent` with `OutcomeEventType`, `OutcomeEventSource`, `WallType`, canonical serialization via `f32::to_bits()` |
| **Transition links** | `TRANSL01` (96 bytes) | `TransitionLinkRecord` linking `(session_id, episode_id, round_number, capture_tick, player_id)` across transitions, observations, outcomes |
| **Canonical serialization** | `canonical_serialize_outcome_event` | Field-level, little-endian, `f32::to_bits()` for IEEE-754 f32, no padding, deterministic |
| **Offline linkage** | `offline_linkage()` in `transition_link_recorder.rs` | Exact/tick-range/round matching, soft cap 100 ticks, multi-event `TRANSLIN` digest |
| **Recorder lifecycle** | `TransitionLinkRecorder::start/push/finish/destroy` | Bounded queue (4096), atomic `.partial`+rename, SHA-256 provenance, idempotent `finish()` |
| **Session identity** | 32-char hex → 16 raw bytes | `arena_transition_link_set_session_id()` FFI, global `G_TRANSITION_LINK_SESSION_ID` |
| **Provenance** | Phase 6 pattern | SHA-256 sidecar, manifest, write-errors sidecar, atomic writes, recovery |

---

## 3. Input Recording Formats and Session Discovery

### 3.1 Input Formats

The dataset builder consumes **complete capture directories** produced by the Phase 7 recorder lifecycle. Each directory contains:

```
capture_dir/
├── chunk-0000.transl01         # TRANSL01 transition-link chunks
├── chunk-0001.transl01
├── ...
├── transition-link-manifest-v1.csv
├── transition-link-provenance-v1.txt
├── transition-link-write-errors-v1.csv
├── chunk-0000.transv01         # TRANSV01 executed-action chunks
├── transition-manifest-v1.csv
├── transition-provenance-v1.txt
├── chunk-0000.outcomv01        # OUTCOMV01 outcome chunks
├── outcome-manifest-v1.csv
├── outcome-provenance-v1.txt
├── chunk-0000.arnrou01         # ARNROU01 observation chunks (optional)
├── ...
```

### 3.2 Session Discovery and Validation

```rust
/// Validates a capture directory for dataset construction.
pub fn validate_capture_session(dir: &Path) -> Result<SessionValidation, ValidationError> {
    // 1. Check required files exist
    // 2. Verify manifest checksums against chunk files
    // 3. Verify provenance sidecar binds manifest rows + session ID
    // 4. Check executable SHA-256 matches known good builds (optional)
    // 5. Validate manifest row counts match chunk record counts
    // 6. Ensure no write-errors sidecar indicates unrecoverable corruption
}
```

**Validation outcomes:**
- **Complete** — All manifests verify, provenance binds, no write errors
- **Incomplete** — Missing manifests, unverified chunks, or write errors present (rejected)
- **Corrupt** — Checksum mismatch, magic mismatch, truncated chunks (rejected)

### 3.3 Session Isolation

Each dataset is built from **one session directory**. Multiple sessions are processed independently and combined only at the final dataset manifest level (Section 6). Session isolation is enforced by:
- Unique `session_id` (32-char hex) per directory
- Separate output directory per session
- Final manifest tracks per-session record counts and SHA-256 digests

---

## 4. Transition Extraction and Eligibility Rules

### 4.1 Transition-Link Record as Source of Truth

The **`TRANSL01` transition-link record** is the primary unit of extraction. Each record represents a candidate transition `s_t → a_t → s_{t+1}` with optional outcome evidence.

### 4.2 Eligibility Rules

A transition is **eligible for dataset inclusion** iff **ALL** of the following hold:

| Rule | Condition | Rationale |
|------|-----------|-----------|
| **E1: Verified** | `record.is_verified() == true` | All 5 verification conditions met (action known, pre/post obs present, terminal known, not truncated) |
| **E2: Soft cap** | `record.truncated == 0` | Gap ≤ 100 ticks (enforced in `offline_linkage`) |
| **E3: Outcome verified** | `record.has_outcome == 1` | Explicit boolean flag indicates verified outcome linked (replaces `outcome_digest != 0` sentinel) |
| **E4: Exact match precedence** | Verified exact match takes precedence; unverified exact does not block tick-range/round fallback | Exact match (session, episode, tick, player) with verified outcome takes precedence over tick-range/round; unverified exact does not block fallback |
| **E5: Session valid** | `session_id` non-zero, matches provenance | Session identity integrity |
| **E6: Round context** | `round_number > 0`, `episode_id > 0` | Meaningful round/episode context |

**Explicitly EXCLUDED (not silently promoted):**

| Exclusion | Handling |
|-----------|----------|
| Truncated transitions (`truncated == 1`) | Excluded; logged in dataset build manifest as `rejected_truncated` |
| Unverified outcome (`has_outcome == 0`) | Excluded; logged as `rejected_unverified_outcome` |
| Tick-range match only (no verified exact) | Excluded unless `terminal` from round outcome is Terminal (RoundWon/Lost/Draw) |
| Round outcome match only (no verified exact/tick-range) | Included **only** for terminal context; `outcome_digest = 0`, `terminal` from round result |
| Ambiguous outcome (multiple unverified) | Excluded; logged as `rejected_ambiguous_outcome` |
| Invalid session ID (zero or mismatch) | Excluded; logged as `rejected_invalid_session` |
| Corrupt chunk (recovery failed) | Entire session rejected; logged in dataset manifest |
| Incomplete session (missing provenance/manifest) | Session rejected; logged as `rejected_incomplete_session` |

### 4.3 Exact-Match Precedence and Fallback Rules (D2)

Outcome matching follows a verified-first fallback chain:

| Level | Match Key | Condition | Outcome |
|-------|-----------|-----------|---------|
| **1. Exact** | `(session_id, episode_id, capture_tick, player_id)` | ≥1 verified exact match | Use exact; combine multiple verified exact matches via `TRANSLIN` digest |
| | | Exact match exists but **all unverified** | Fall back to tick-range |
| **2. Tick-range** | `(session_id, episode_id, capture_tick ± 1, player_id)` | ≥1 verified tick-range match | Use tick-range; sets `terminal=Unknown`, `outcome_digest=0` |
| | | All tick-range unverified | Fall back to round |
| **3. Round** | `(session_id, episode_id, round_number)` with `event_type ∈ {2,3,4,5}` | ≥1 verified round match | Use round; sets `terminal` from round result, `outcome_digest=0` |
| | | All round unverified | No outcome |
| **4. None** | No matches at any level | — | `has_outcome=0`, `outcome_digest=0`, `terminal=Unknown` |

**Key properties:**
- Unverified exact match does **not** block fallback to tick-range or round
- Multiple verified matches at same level → combined via `TRANSLIN` multi-event digest
- Verified exact match always takes precedence over tick-range/round
- Unverified exact match does **not** block fallback to tick-range
- If no verified match at any level → `has_outcome=0`, `outcome_digest=0`, `terminal=Unknown`

### 4.4 Transition Extraction Pipeline

```rust
pub fn extract_eligible_transitions(
    capture_dir: &Path,
) -> Result<Vec<DatasetTransition>, ExtractionError> {
    // 1. Recover and verify TRANSL01 chunks (use existing recovery)
    let recovered = recover_transition_link_chunks(capture_dir)?;
    let verified_chunks: Vec<_> = recovered.into_iter().filter(|r| r.recovered).collect();
    
    // 2. Load outcome events (verify OUTCOMV01 chunks similarly)
    let outcomes = load_verified_outcome_events(capture_dir)?;
    
    // 3. For each transition-link record:
    for record in iter_all_transition_links(verified_chunks) {
        // 4. Apply eligibility rules E1-E6
        if !record.is_verified() { log_reject("E1"); continue; }
        if record.truncated == 1 { log_reject("E2"); continue; }
        if record.has_outcome == 0 { log_reject("E3"); continue; }  // D1: explicit flag
        // E4: exact match precedence handled in offline_linkage
        // E5, E6 checked here
        if record.session_id == [0; 16] { log_reject("E5"); continue; }
        if record.round_number == 0 || record.episode_id == 0 { log_reject("E6"); continue; }
        
        // 5. Construct DatasetTransition (Section 5)
        eligible.push(build_dataset_transition(record, &outcomes)?);
    }
    
    Ok(eligible)
}
```

---

## 5. Dataset Sample Schema

### 5.1 Versioned Sample Format: `DATASETv2` (Framed, Length-Prefixed)

The `DATASETv2` format uses **length-prefixed framed records** to support variable-length observations while maintaining deterministic streaming decode. Each sample is a self-contained, auditable training sample containing all information needed to reconstruct the transition and verify its provenance.

#### Frame Format

```
┌─────────────────────────────────────────────────────────────┐
│ FRAME HEADER (16 bytes)                                     │
├─────────────┬─────────────┬─────────────┬──────────────────┤
│ magic:u32   │ version:u16 │ flags:u16   │ payload_len:u64  │
│ =0x44535432 │ =2          │ reserved    │ payload bytes    │
└─────────────┴─────────────┴─────────────┴──────────────────┘
         ↑ 4 bytes      2 bytes       2 bytes         8 bytes
         
┌─────────────────────────────────────────────────────────────┐
│ PAYLOAD (exactly payload_len bytes)                         │
├─────────────────────────────────────────────────────────────┤
│ DatasetSamplePayload (variable length, fully self-contained) │
└─────────────────────────────────────────────────────────────┘
```

**Frame Header:**
- `magic`: `0x44535432` (`"DS2"` in ASCII)
- `version`: `2` (schema version)
- `flags`: bit 0 = has_pre_obs, bit 1 = has_post_obs, bit 2 = has_outcome
- `payload_len`: exact byte length of payload

#### Payload Structure (Self-Contained, Fully Serialized)

```rust
/// Dataset sample payload (self-contained, variable length)
pub struct DatasetSamplePayload {
    // Fixed header (88 bytes)
    pub schema_version: u32,        // = 2
    pub session_id: [u8; 16],
    pub episode_id: u64,
    pub round_number: u32,
    pub capture_tick: u64,
    pub player_id: u32,
    pub pre_action_tick: u64,       // D3: from TRANSL01.offset 52
    pub post_action_tick: u64,      // D3: from TRANSL01.offset 60
    pub pre_obs_digest: u64,        // D3: from TRANSL01.offset 68
    pub post_obs_digest: u64,       // D3: from TRANSL01.offset 76
    pub has_outcome: u8,            // D1: explicit outcome presence flag
    _padding: [u8; 7],              // align to 8
    
    // Pre-observation (length-prefixed)
    pub pre_obs_len: u32,
    // pre_obs_len bytes of SerializedObservation
    
    // Action
    pub executed_turn: i32,
    pub action_source: u8,
    pub legal_turns: u32,
    _pad1: [u8; 3],
    
    // Post-observation (length-prefixed)
    pub post_obs_len: u32,
    // post_obs_len bytes of SerializedObservation
    
    // Outcome (fixed 25 bytes)
    pub outcome: DatasetOutcome,
    
    // Provenance
    pub link_digest: [u8; 32],      // D6: SHA-256 of canonical link record
    pub has_outcome: u8,
    // Provenance fields (fixed sizes, D3)
    pub transv01_digest: u64,
    pub transv01_chunk_file: [u8; 64],   // null-padded filename
    pub transv01_record_index: u32,
    pub transl01_chunk_file: [u8; 64],
    pub transl01_record_index: u32,
    pub outcomv01_chunk_file: [u8; 64],
    pub outcomv01_record_index: u32,
    pub provenance_sha256: [u8; 32],
    pub manifest_row: u64,
    pub has_outcome: u8,
    _padding2: [u8; 7],
}
```

#### SerializedObservation (Length-Prefixed, Self-Contained)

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

#### DatasetOutcome (Fixed 25 bytes, unchanged)

```rust
pub struct DatasetOutcome {
    pub outcome_digest: u64,
    pub terminal: u8,
    pub event_type: u8,
    pub event_source: u8,
    pub opponent_id: u32,
    pub death_position_x_bits: u32,
    pub death_position_y_bits: u32,
    pub wall_type: u8,
    pub validity_flags: u8,
}
```

### 5.2 Schema Evolution

| Version | Frame Magic | Schema Version | Compatibility |
|---------|-------------|----------------|---------------|
| v1 (legacy) | N/A (no frame) | 1 | Read-only; auto-upgrade to v2 on read |
| v2 (current) | `DSv2DATA` / `DSv2CHNK` | 2 | Current |
| Future | `DSv{N}DATA` | N | Readers must check version; reject unknown versions |

**Immutability rule:** Once a dataset version is published, its schema is frozen. New versions get new magic constants (e.g., `DATASETv3`).

### 5.3 Chunk Format: `DATASETv2` Chunks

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

#### Chunk Header Constants

```rust
pub const DATASET_MAGIC: &[u8; 8] = b"DSv2DATA";
pub const DATASET_CHUNK_MAGIC: &[u8; 8] = b"DSv2CHNK";
pub const DATASET_SCHEMA_VERSION: u16 = 2;
pub const MAX_RECORDS_PER_CHUNK: u32 = 1000;
pub const MAX_OBSERVATION_SIZE: u32 = 1024 * 1024; // 1 MB bound
```

### 5.4 Provenance Fields (D3)

The following mandatory provenance fields are included in every sample:

| Field | Type | Encoding | Mandatory | Source | Validation |
|-------|------|----------|-----------|--------|------------|
| `pre_action_tick` | u64 | LE | Yes | TRANSL01.offset 52 | Must match TRANSL01 record |
| `post_action_tick` | u64 | LE | Yes | TRANSL01.offset 60 | Must match TRANSL01 record |
| `pre_obs_digest` | u64 | LE | Yes | TRANSL01.offset 68 | Must match TRANSL01 record |
| `post_obs_digest` | u64 | LE | Yes | TRANSL01.offset 76 | Must match TRANSL01 record |
| `transv01_digest` | u64 | LE | Yes | TRANSV01 `obs_digest` | Must match TRANSV01 chunk |
| `transv01_chunk_file` | [u8; 64] | UTF-8 null-padded | Yes | Manifest | File must exist |
| `transv01_record_index` | u32 | LE | Yes | Chunk offset | `< chunk.record_count` |
| `transl01_chunk_file` | [u8; 64] | UTF-8 null-padded | Yes | Manifest | File must exist |
| `transl01_record_index` | u32 | LE | Yes | Chunk offset | `< chunk.record_count` |
| `outcomv01_chunk_file` | [u8; 64] | UTF-8 null-padded | If outcome | Manifest | File must exist |
| `outcomv01_record_index` | u32 | LE | If outcome | Chunk offset | `< chunk.record_count` |

**Behavior When Unavailable:**

| Field | If Unavailable | Action |
|-------|----------------|--------|
| `transv01_*` | TRANSV01 not recorded | Set to 0 / empty; log in manifest as `provenance_gap=transv01` |
| `outcomv01_*` | OUTCOMV01 not recorded | Set to 0 / empty; log as `provenance_gap=outcomv01` |
| Chunk file | Missing manifest | Reject session (`rejected_incomplete_session`) |

---

## 6. Data Integrity Guarantees

### 6.1 Duplicate Detection

- **Key:** `(session_id, episode_id, round_number, capture_tick, player_id)`
- **Policy:** First occurrence wins; subsequent duplicates logged and skipped
- **Detection:** HashSet of keys during extraction; O(n) time, O(n) space

### 6.2 Session Isolation

- Each session → independent output directory
- Final manifest aggregates per-session metadata
- No cross-session key collisions (session_id is unique per capture)

### 6.3 Ordering Guarantees

- **Within session:** Records ordered by `(capture_tick, player_id)` — deterministic sort
- **Across sessions:** Sessions ordered by session_id lexicographically
- **Reproducibility:** Same input sessions → same output order

### 6.4 Hash/Checksum Strategy (D6)

| Level | Algorithm | Purpose |
|-------|-----------|---------|
| **Sample identity (`link_digest`)** | **SHA-256** | Collision-resistant sample identity |
| **Session manifest** | SHA-256 (rows_sha256) | Row integrity |
| **Session provenance** | SHA-256 (sidecar_sha256) | Provenance binding |
| **Dataset manifest** | SHA-256 (manifest_sha256) | Complete dataset integrity |
| **Chunk files** | FNV-1a-64 (per Phase 6) | Fast accidental corruption detection only |
| **Duplicate detection** | SHA-256 (canonical) | Collision resistance required |

**Responsibility Boundary:**
- **SHA-256** — Sample identity, provenance integrity, duplicate detection (collision resistance required)
- **FNV-1a-64** — Internal chunk checksums only (fast accidental corruption detection)

#### Canonical Input Serialization for SHA-256 `link_digest`

```rust
fn compute_link_digest(record: &TransitionLinkRecord) -> [u8; 32] {
    let mut out = Vec::new();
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
    // outcome_digest excluded (depends on outcome)
    out.push(record.terminal);
    out.push(record.truncated);
    out.push(record.has_outcome);  // D1
    out.push(record.verified);
    out.push(record.padding);
    // Exclude padding from hash
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"RETROCYCLES/DATASETv2/LINK_DIGEST/v1"); // Domain separation
    hasher.update(&out[..out.len()-1]); // exclude padding
    hasher.finalize().into()
}
```

### 6.5 Missing Data Handling

| Missing Component | Handling |
|-------------------|----------|
| Pre-action observation missing | Transition excluded (E1 fails) |
| Post-action observation missing | Transition excluded (E1 fails) |
| Outcome event missing | Transition excluded (E3 fails) |
| Partial chunk (recovery failed) | Session rejected |
| Missing manifest/provenance | Session rejected |

### 6.6 Corruption Detection

- **Chunk magic mismatch** → reject chunk, log in extraction manifest
- **Checksum mismatch** → reject chunk, attempt recovery via `recover_transition_link_chunks`
- **Provenance bind failure** → reject entire session
- **Schema version mismatch** → reject sample (unknown version)

### 6.7 Reproducible Dataset Manifests

Final dataset manifest (`dataset-manifest-v2.csv`):

```
sample_file,record_count,checksum_sha256,session_id,provenance_sha256,rows_sha256,provenance_records,rejected_truncated,rejected_unverified,rejected_ambiguous,rejected_invalid_session,rejected_incomplete
session-abc123.chunk-0000.dsv2,1247,0xsha256...,abc123...,0xsha256...,0xrows...,1247,3,1,0,0,0
session-def456.chunk-0000.dsv2,982,0xsha256...,def456...,0xsha256...,0xrows...,982,0,0,0,0,0
...
TOTAL,2229,0xmanifest_sha256...
```

---

## 7. Leakage Prevention

### 7.1 Separation Strategy (D5)

| Level | Strategy | Justification |
|-------|----------|---------------|
| **Primary** | Session-level train/val/test split | Sessions are independent gameplay episodes; no cross-session state |
| **Fallback** | **REMOVED** — round-level fallback removed to prevent temporal leakage | Round-level within a session enables temporal leakage; require ≥3 sessions |

**Round-level fallback REMOVED (D5).** If fewer than 3 sessions are available, dataset construction fails with `InsufficientSessions { have: N, required: 3 }`. No silent fallback to contaminated split.

### 7.2 Split Ratios

| Split | Ratio | Method |
|-------|-------|--------|
| Train | 70% | Session-level, stratified by outcome distribution |
| Validation | 15% | Session-level |
| Test | 15% | Session-level, held out until final evaluation |

**Stratification:** Sessions are assigned to splits using a deterministic hash of session_id seeded with the dataset seed, then balanced by outcome distribution to ensure similar class proportions across splits.

### 7.3 Leakage Analysis

| Leakage Type | Risk | Mitigation |
|--------------|------|------------|
| **Session-level** | Low | Sessions are independent; no shared state |
| **Round-level** | **Eliminated** | Round-level fallback removed; require ≥3 sessions |
| **Near-duplicate obs** | Medium | Deduplicate by `(pre_obs_digest, post_obs_digest, executed_turn)` tuple |
| **Temporal** | Low | Sessions are chronologically separated |
| **Replay-derived** | Low | Shadow replays are separate from transition-link recordings |

### 7.4 Deduplication

- **Observation-level:** Deduplicate by `(pre_obs_digest, post_obs_digest, executed_turn)` tuple
- **Policy:** Keep first occurrence; log duplicates in manifest
- **Threshold:** Exact byte-for-byte digest equality
- **Collision probability:** FNV-1a-64 collision probability ≈ 1/2^64; negligible

---

## 8. Dataset Validation

### 8.1 Validation Pipeline

```rust
pub fn validate_dataset(dataset_dir: &Path) -> ValidationReport {
    // 1. Schema validation
    for sample in dataset_dir.iter_samples() {
        assert_eq!(sample.schema_version, 2);
        assert_eq!(sample.payload_len, sample.payload.len());
        validate_observation(&sample.pre_observation);
        validate_observation(&sample.post_observation);
    }
    
    // 2. Transition consistency
    for sample in dataset_dir.iter_samples() {
        // Action legality: executed_turn must be in legal_turns (or unknown)
        if sample.executed_turn != i32::MIN {
            let legal = (sample.legal_turns >> (sample.executed_turn + 1)) & 1;
            assert!(legal == 1 || sample.action_source == 255); // Unknown source may have illegal action
        }
        
        // Digest correctness: recompute link_digest from canonical link record (SHA-256)
        let recomputed = recompute_link_digest_sha256(&sample);
        assert_eq!(recomputed, sample.link_digest);
    }
    
    // 3. Provenance completeness
    // Every sample has provenance_sha256, manifest_row, link_digest, has_outcome
    
    // 4. Class/outcome distributions
    let dist = compute_distributions(dataset_dir);
    log_distributions(dist);
    
    // 5. Duplicate samples
    let duplicates = find_duplicate_keys(dataset_dir);
    assert!(duplicates.is_empty(), "Duplicates found: {:?}", duplicates);
    
    // 6. Train/val/test isolation
    verify_no_session_overlap(dataset_dir);
    
    ValidationReport { ... }
}
```

### 8.2 Distribution Metrics

Track and report:
- **Action distribution:** left/straight/right/unknown counts
- **Outcome distribution:** collision/elimination/round_won/round_lost/round_draw
- **Terminal distribution:** terminal/not_terminal/unknown
- **Action source distribution:** human/bot/policy/unknown
- **Session balance:** samples per session
- **Round balance:** samples per round

### 8.3 Acceptance Thresholds

| Metric | Threshold |
|--------|-----------|
| Duplicate samples | 0 |
| Schema violations | 0 |
| Provenance gaps | 0 |
| Train/val/test session overlap | 0 |
| Action legality violations | 0 (except unknown source) |
| Digest mismatches | 0 |
| Minimum samples per class | > 100 (configurable) |

---

## 9. Performance and Resource Constraints

### 9.1 Bounded-Memory Processing

| Component | Bound | Strategy |
|-----------|-------|----------|
| Chunk loading | 1 chunk at a time | Stream decode; never hold all chunks |
| Transition extraction | Session-level | Process one session directory at a time |
| Outcome events | HashMap per session | ~4096 max (bounded queue capacity) |
| Sample output | Chunked writes | Write `DATASETv2` chunks (1000 samples/chunk) |
| Manifest | Incremental | Append to CSV; periodic sync |

### 9.2 Complexity

| Operation | Time | Space |
|-----------|------|-------|
| Session validation | O(chunks + outcomes) | O(1) streaming |
| Transition extraction | O(transitions + outcomes) | O(outcomes) for lookup maps |
| Sample construction | O(eligible) | O(1) streaming write |
| Validation | O(samples) | O(1) streaming |

### 9.3 Scaling

| Dataset Size | Expected Time | Memory |
|--------------|---------------|--------|
| 10K samples | ~30s | < 100 MB |
| 100K samples | ~3min | < 200 MB |
| 1M samples | ~30min | < 500 MB |

### 9.4 Offline-Only Operation

- **No game integration:** Runs as standalone CLI tool
- **No C++ dependency:** Pure Rust; reads recorded chunks
- **Parallelism:** Session-level parallelism (independent dirs); chunk-level within session
- **I/O bound:** Chunk reading/writing dominates; SSD recommended

### 9.5 Bounded-Memory Architecture (Hardening)

| Parameter | Value | Rationale |
|-----------|-------|-----------|
| `MAX_RECORDS_PER_SESSION` | 1,000,000 | ~96 MB records + overhead; OOM guard |
| `MAX_RECORDS_PER_CHUNK` | 1,000 | Balanced I/O vs metadata |
| `MAX_OBSERVATION_SIZE` | 1 MB | Per-observation bound |
| `MAX_CHUNK_SIZE` | 100 MB | Chunk file size bound |

### 9.5.1 Large Session Handling

- **Streaming extraction:** Process one TRANSL01 chunk at a time; never hold full session in memory
- **Outcome events:** HashMap bounded by `MAX_RECORDS_PER_CHUNK` (256) × chunks
- **Sample output:** Write directly to output chunk; flush every 1000 samples
- **Memory budget:** `< 500 MB` for 1M sample dataset

### 9.5.2 Crash Recovery / Partial Dataset Handling

Following Phase 6 pattern:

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

### 9.5.3 Deterministic Restart Behavior

- Same input sessions + same seed → identical output
- Chunk boundaries deterministic (1000 records)
- Sample ordering deterministic (capture_tick, player_id)
- Hash computations deterministic (canonical serialization)

### 9.5.4 Validation Before Dataset Complete

A dataset is **complete** only when:
1. All sessions processed without error
2. All chunks written and verified (readback matches)
3. Manifest written and verified (readback matches)
4. Provenance sidecar written and verified
5. Final manifest SHA-256 computed and matches all chunks
6. No `.partial` files remain
7. Validation pipeline (Section 8) passes

---

## 10. Implementation Breakdown (Step 8B Onward)

### 10.1 Proposed Steps

| Step | Title | Scope |
|------|-------|-------|
| **8B** | Core extraction pipeline | `extract_eligible_transitions`, session discovery, eligibility rules |
| **8C** | Sample serialization | `DATASETv2` encode/decode, chunked writes, manifest |
| **8D** | Validation suite | Schema, consistency, provenance, distribution, isolation tests |
| **8E** | CLI tooling | `dataset_build`, `dataset_validate`, `dataset_inspect` commands |
| **8F** | Integration tests | End-to-end: recorded session → dataset → validation |
| **8G** | Documentation | Schema spec, CLI reference, reproducibility guide |

### 10.2 New Crate Structure

```
integration/dataset/
├── Cargo.toml
├── src/
│   ├── lib.rs              # Public API: DatasetBuilder, DatasetValidator
│   ├── extract.rs          # Transition extraction & eligibility
│   ├── serialize.rs        # DATASETv2 encode/decode, chunking
│   ├── validate.rs         # Validation pipeline
│   ├── manifest.rs         # Manifest read/write, SHA-256/FNV-1a
│   ├── chunk.rs            # DATASETv2 chunk format (magic, header, records)
│   ├── cli.rs              # CLI commands
│   └── error.rs            # Error types
├── tests/
│   ├── extraction_tests.rs
│   ├── serialization_tests.rs
│   ├── validation_tests.rs
│   └── integration_tests.rs
└── benches/
    └── dataset_build.rs
```

### 10.3 Dependencies

| Crate | Purpose |
|-------|---------|
| `retrocycles-arena-bridge` | Re-export types, reuse `offline_linkage`, recovery |
| `sha2` | SHA-256 for manifests/provenance/link_digest |
| `tempfile` | Test fixtures |
| `clap` | CLI |
| `csv` | Manifest CSV I/O |

---

## 11. Unresolved Questions and Compatibility Risks

### 11.1 Open Design Questions

| Question | Status | Notes |
|----------|--------|-------|
| Reward function design | Deferred | Requires separate Step 8 reward design; dataset stores outcome info for offline reward computation |
| Multi-player sample grouping | Deferred | Current design emits per-player samples; multi-agent samples need separate design |
| Temporal context window | Deferred | Could add `pre_action_tick`/`post_action_tick` history; increases sample size |
| Action source `unknown` handling | Partial | Excluded from action legality check; may need separate treatment |

### 11.2 Compatibility Risks

| Risk | Likelihood | Mitigation |
|------|------------|------------|
| TRANSL01 format change | Low | Versioned magic; dataset records schema_version |
| `OutcomeEvent` canonical serialization change | Low | `canonical_serialize_outcome_event` is stable; dataset stores `outcome_digest` for verification |
| Session ID format change | Low | 32-char hex is stable; dataset stores raw 16 bytes + provenance |
| New outcome event types | Medium | `OutcomeEventType::Unknown` (255) catches unknown; dataset logs unknown types |

### 11.3 Limitations Acknowledged

| Limitation | Impact |
|------------|--------|
| No reward in dataset | Reward computed offline post-construction; dataset provides outcome info |
| Single-player samples | Multi-agent interactions not jointly modeled; future extension |
| Human vs. bot actions mixed | `action_source` field distinguishes; downstream can filter |
| No physics simulation | Dataset is purely observational; no counterfactual queries |

---

## 12. Acceptance Criteria for Step 8A Design

| Criterion | Verification |
|-----------|--------------|
| Architecture covers all 7 objectives | ✅ Sections 3–9 |
| Eligibility rules explicit and exhaustive | ✅ Section 4.2 (E1–E6, exclusion table), Section 4.3 (fallback table) |
| Schema versioned and auditable | ✅ Section 5.1 (`DATASETv2` framed), 5.2 evolution |
| Integrity guarantees specified | ✅ Section 6 (dup detection, isolation, ordering, hashes D6) |
| Leakage prevention analyzed | ✅ Section 7 (session-level split, no fallback D5, deduplication) |
| Validation strategy complete | ✅ Section 8 (schema, consistency, provenance, distributions, isolation) |
| Resource constraints addressed | ✅ Section 9 (bounded memory, streaming, complexity, hardening) |
| Implementation breakdown clear | ✅ Section 10 (Steps 8B–8G, crate structure) |
| Unresolved questions documented | ✅ Section 11 |
| **No implementation code** | ✅ Design-only |
| **All Step 8A-1 defects (D1–D6) resolved** | ✅ D1–D6 addressed above |

---

## 13. Files Inspected

| File | Purpose |
|------|---------|
| `docs/phase7-rl-self-play-plan.md` | Phase 7 goals, constraints, stage progression |
| `ROADMAP.md` | Implementation history, status tracking |
| `docs/phase7-stage3-step7k-independent-final-integration-reaudit.md` | Step 7K acceptance evidence |
| `docs/phase7-stage3-step8a1-independent-design-audit.md` | Step 8A-1 audit findings |
| `integration/bridge/src/transition_link_record.rs` | TRANSL01 format, `TransitionLinkRecord`, `is_verified()` |
| `integration/bridge/src/transition_link_recorder.rs` | `offline_linkage`, soft cap, `finish()` integration |
| `integration/bridge/src/outcome_record.rs` | `OutcomeEvent`, `canonical_serialize_outcome_event` |
| `integration/bridge/src/transition_record.rs` | TRANSV01 format, `TransitionRecord` |
| `integration/bridge/src/observation.rs` | `ArenaObservation`, `ArenaPlayerState`, `ArenaWallSegment` |
| `integration/bridge/src/lib.rs` | FFI exports, `arena_transition_link_*` |
| `integration/include/arena_engine_bridge.h` | C ABI definitions |

---

## 14. Deliverable

**`docs/phase7-stage3-step8a-dataset-construction-design.md`** — this document

**Step 8B implementation remains unauthorized** until this design is independently reviewed and accepted.

---

## Appendix A: Dataset Sample Size Estimate (DATASETv2)

| Component | Bytes |
|-----------|-------|
| Frame header | 16 |
| Fixed header | 88 |
| Pre-observation (avg) | ~400 |
| Post-observation (avg) | ~400 |
| Outcome | 25 |
| Provenance | ~300 |
| **Total per sample** | **~1,313 bytes** |
| **1M samples** | **~1.3 GB** |
| **With chunk overhead (1%)** | **~1.3 GB** |

---

## Appendix B: Proposed CLI Interface

```bash
# Build dataset from one or more capture directories
dataset build \
    --input-dir /path/to/capture_session_1 \
    --input-dir /path/to/capture_session_2 \
    --output-dir /path/to/dataset \
    --train-ratio 0.7 --val-ratio 0.15 --test-ratio 0.15 \
    --seed 42

# Validate existing dataset
dataset validate \
    --dataset-dir /path/to/dataset \
    --strict

# Inspect dataset statistics
dataset inspect \
    --dataset-dir /path/to/dataset \
    --format json
```

---

*End of Design Document*

---

## Step 8B-4 remediation implementation status (2026-12-09)

Step 8B-4 implementation has been completed in the existing modified working tree. It adds production `.outcomv01` loading, verified identity-based outcome matching, samples whose outcome flag requires a real attached payload, canonical sample digest validation, an independent DATASETv2/manifest validator, reconciled rejection accounting and an executable `dataset build` integration with post-write validation. See [`phase7-stage3-step8b4-critical-remediation-report.md`](phase7-stage3-step8b4-critical-remediation-report.md) for exact files and command results.

Focused dataset tests (87), workspace debug/release tests, bridge debug/release tests/builds, i686 MSVC release tests/build, formatting, the CLI end-to-end validation test, and the deterministic planner replay check passed. Strict bridge Clippy with `-D warnings` failed (62 library and 162 test-target lint errors, including existing unrelated bridge warnings and dataset lint findings). This is **implementation status only**, not an independent acceptance decision. The 8B-3 **NOT ACCEPTED** finding remains historical; Step 8B-4 requires independent source-code re-audit before any RL training. No genuine game data was used.
