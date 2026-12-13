# Phase 7 Stage 3 Step 8B-5 — DATASET Format Specification and Migration Design

**Status:** Design proposal only. No source, test, capture, or dataset files were changed.  
**Step 8B-4:** **NOT ACCEPTED**; format contract approval, implementation, and independent re-audit remain required.  
**RL training / Step 8C:** Not authorized or started.

## 1. Scope and evidence reviewed

This design records behavior observed in the current checkout; it does not treat prior
implementation reports as a specification. Files inspected:

- `integration/bridge/src/dataset/record.rs` — `DATASET_SCHEMA_VERSION`, `TRAINING_SAMPLE_SIZE`, packed sample, canonical serializer/deserializer, digest checks.
- `integration/bridge/src/dataset/serialize.rs` — 16-byte `DS4V` frame header, `FRAME_VERSION`, payload-length cap.
- `integration/bridge/src/dataset/chunk.rs` — dataset chunk header and frame traversal.
- `integration/bridge/src/dataset/writer.rs` — record framing, fixed sample writing, chunk buffering.
- `integration/bridge/src/dataset/crash_safe.rs` — chunk and directory validation, fixed-size frame payload enforcement.
- `integration/bridge/src/dataset/manifest.rs` and `cli.rs` — manifest version fields, serialization/digest, build and standalone validation.
- `integration/bridge/src/bin/dataset.rs` — CLI executable dispatch and exit codes.
- `integration/bridge/tests/dataset_cli.rs` and unit tests in `record.rs`, `serialize.rs`, `chunk.rs`, `manifest.rs`, and `crash_safe.rs`.
- `docs/phase7-stage3-step8a-dataset-construction-design.md`, `docs/phase7-stage3-step8b-dataset-construction-implementation-report.md`, the Step 8B-4 reports, and `ROADMAP.md`.
- Git history for the current branch. HEAD is `269a3fe` (SDL symbol extraction); the DATASET implementation files are untracked in this working tree, so Git history at HEAD does not define their byte-level contract.

The earlier Step 8B-4 independent audit report is available. The referenced
`docs/phase7-stage3-step8b4-independent-reaudit-followup.md` is **not present** in this
checkout. The latest available follow-up report identifies the 156-to-164-byte issue but
is not adopted as format authority.

## 2. Established format facts

### 2.1 Outer frame and chunk

**CONFIRMED:** `serialize.rs` currently defines a 16-byte little-endian frame header:

| Field | Width |
|---|---:|
| magic `DS4V` (`0x44535432`) | 4 bytes |
| frame version (`2`) | 2 bytes |
| flags | 2 bytes |
| payload length | 4 bytes |
| reserved/padding | 4 bytes |

The frame payload length is capped at 1,048,576 bytes. `FrameHeader::decode` rejects an
unsupported magic/version, nonzero flags/reserved fields, and lengths above the cap.
`chunk.rs` defines a 40-byte chunk header; `writer.rs` appends frames to chunk files.
The writer emits one fixed-size `TrainingSample` payload per frame. The validator
requires each frame payload length to equal `TRAINING_SAMPLE_SIZE` and consumes the exact
file content. Evidence: `serialize.rs`, `chunk.rs`, `writer.rs`, `crash_safe.rs` and
tests `frame_header_rejects_payload_too_large`, `frame_header_accepts_exact_max_payload`,
`decode_frame_rejects_truncated_payload`, `decode_frame_validates_length_before_allocation`.

### 2.2 Sample and manifest identity

**CONFIRMED:** Current code calls the format DATASETv2. `record.rs` currently declares
`DATASET_SCHEMA_VERSION = 2`, but `TrainingSample.schema_version` is populated from the
source transition-link record and accepts values 1 or 2. The manifest separately writes
`format_version=2`, `generation_version=2`, and `schema_version=2`. The frame header has
its own `FRAME_VERSION=2`. These fields exist, but the code does not document a normative
relationship among them.

**CONFIRMED:** The earlier dataset design document describes a 156-byte training sample
and a DATASETv2 framed/chunked format. `ROADMAP.md` and the Step 8B implementation report
also record 156 bytes. This is evidence that 156 bytes was the intended original sample
shape, but it is not a complete normative compatibility specification and does not
establish what historical released readers accept.

**CONFIRMED:** The current `record.rs` declares 164 bytes and serializes
`outcome_capture_tick` at offset 156. The writer uses that constant; validator and
payload decoder require it. Thus current code does not read a 156-byte sample as a
current sample, and it does not distinguish the two layouts using an independent sample
schema identifier.

### 2.3 Historical compatibility evidence

**UNRESOLVED:** The working tree has extensive pre-existing changes and all dataset
implementation files are untracked relative to current HEAD. The available Git history
does not contain the relevant original dataset implementation as committed source. No
historical DATASETv2 binary fixture or old-reader executable was found during this design
pass. Therefore the exact deployed 156-byte contract and actual historical reader behavior
must be confirmed from an accepted design/specification, archived source revision, or
fixture before promising compatibility.

## 3. Version identity decision

### Decision 1 — Independent version dimensions

**PROPOSED:** Treat these as distinct version identifiers with separate scopes:

1. **Dataset/container format version** in the manifest: selects the dataset-level
   contract and compatible chunk/sample interpretation.
2. **Frame version** in each frame header: selects only the frame header and framing
   semantics unless a future approved specification explicitly binds it to payload
   schema.
3. **Sample schema version**: selects the fixed sample layout, field meanings, and
   validation rules.
4. **Source transition schema version**: remains the TRANSL01/transition version and
   must not be overloaded to identify the dataset sample layout.

**Evidence:** The current code already has separate manifest `format_version`, manifest
`schema_version`, frame `FRAME_VERSION`, and sample `schema_version` fields, but their
relationship is ambiguous and sample schema is copied from TRANSL01. The DATASETv2 design
document's use of “schema version” does not specify whether it covers frame, sample, or
both.

**UNRESOLVED / owner decision:** Decide whether one approved container-format version
selects both frame and sample schema, or whether the existing frame version remains stable
while manifest/sample schema versions distinguish layouts. The recommended option is a
new dataset-level identity plus explicit sample schema, while preserving frame v2 where
the 16-byte frame layout itself is unchanged. A single frame-version bump is simpler but
would needlessly change framing identity and requires defining new frame bytes.

## 4. Legacy 156-byte DATASETv2 contract

**PROPOSED, pending evidence/approval:** If the existing design/report and historical
fixtures are confirmed authoritative, define legacy DATASETv2 samples as exactly 156
bytes, with the field offsets and meanings documented by the original sample serializer.
Do not append the new tick, reinterpret reserved bytes, or infer the tick from transition
time. A legacy sample has no independently recoverable outcome event tick. Preserve this
absence as “unavailable”; do not synthesize it.

**UNRESOLVED:** The current 164-byte serializer is labeled DATASETv2 and uses an inherited
sample `schema_version` of 1 or 2. It is not safe to call the 156-byte sample contract
immutable until the project owner confirms the source of truth and an archived 156-byte
fixture is found or approved.

**Consequence of alternatives:**

- Declaring 156 bytes canonical preserves stated original design and permits old readers
  to continue reading genuine legacy datasets.
- Declaring variable-sized samples within DATASETv2 would require evidence that old
  readers dispatch by per-sample record size and safely skip or reject unknown records.
  Current code instead has a fixed constant and validator equality check; no such
  compatibility behavior is established.
- Treating 164 bytes as DATASETv2 risks old readers consuming fields at old offsets or
  rejecting every new record, and risks new code misclassifying old records if the
  parser assumes 164 bytes. Do not choose this without a written contract.

## 5. Outcome event tick representation

**CONFIRMED:** The 92-byte OUTCOMV01 canonical event contains its own `capture_tick` at
offset 36 (`outcome_record.rs`). The transition link has a separate capture tick. The
current 164-byte sample stores the event tick at sample offset 156; the legacy 156-byte
layout has no such field according to current code/history evidence.

**PROPOSED:** Store the event tick only in a new, explicitly identified sample schema.
Keep the transition tick field unchanged. New readers must validate the outcome event's
canonical digest against the transition link digest using the event tick and all other
canonical event fields. Legacy reads report event tick unavailable. Never derive it from
the transition tick.

**UNRESOLVED:** Choose exact schema/version identifiers and whether the new sample layout
is exactly the current 164-byte field sequence or needs a new envelope/TLV. No numeric
identifier is assigned in this document.

## 6. Reader/writer compatibility contract

| Reader / input | Required behavior | Status |
|---|---|---|
| Legacy reader / legacy 156-byte dataset | Continue current legacy behavior exactly. | **PROPOSED**, requires old-reader fixture or source confirmation. |
| Legacy reader / new dataset version | Reject clearly as unsupported before consuming sample payloads. No silent truncation or partial read. | **PROPOSED**; old implementation's actual rejection behavior is unverified. |
| New reader / legacy dataset | Use the explicit legacy decoder and validate old digest/manifest rules. Event tick remains unavailable. | **PROPOSED**. |
| New reader / new dataset version | Use only the matching new decoder; validate digest, event tick, truncation and manifest. | **PROPOSED**. |
| Any reader / unknown version or ambiguous version combination | Reject before allocating/reading records; report unsupported version. | **PROPOSED**. |

**UNRESOLVED:** Whether the legacy reader validates the payload length before parsing,
rejects unknown versions, or could read a prefix of 164-byte samples. Current repository
contains only the new source reader and no separately built old reader. Must test against
the approved legacy implementation before compatibility can be claimed.

## 7. Migration and conversion rules

**PROPOSED:** Provide an explicit offline converter only after both schemas are approved.
It must validate the entire source dataset first, preserve every recoverable field,
recompute per-sample digest, chunk hashes, byte/sample totals and manifest digest, and
write to a new output directory without overwriting input. It must produce a conversion
report with source version, destination version, counts, rejected records and digests.

- Legacy 156 → new schema: structurally possible, but the event tick is absent. This
  conversion is **not lossless with respect to full outcome provenance**. Output must mark
  the tick unavailable and may be rejected for training if complete provenance is
  required.
- New schema → legacy 156: dropping the event tick is lossy. Permit only as an explicit
  export profile, label the output as lossy, and do not claim canonical round-trip
  equivalence.
- No in-place upgrade, guessed tick, or silent field truncation.

Whether conversion should be supported at all, and whether lossy exports are allowed,
requires project-owner approval.

## 8. Validation invariants for every approved version

**PROPOSED:** A version-specific validator must:

1. Select a decoder from recognized container/sample identifiers before interpreting a
   payload; reject unsupported or inconsistent combinations.
2. Check exact frame magic/version/flags/reserved bytes, checked length arithmetic,
   payload length ≤ 1 MiB, complete frame boundaries, and version-specific exact sample
   length (unless an explicitly approved extension mechanism is specified).
3. Validate sample record size and all enum/boolean/reserved/numeric values.
4. For new samples with outcomes, require attached outcome, source `has_outcome=1`,
   verified transition and event; reconstruct canonical event bytes and verify the
   transition's outcome digest. Preserve and validate the event tick independently.
5. Reject truncated samples from training datasets; never coerce a nonzero flag to false.
6. Recompute sample digests, chunk SHA-256 values, chunk/sample/byte counts, first/last
   tick keys, split counts, rejection histogram, and canonical manifest digest from the
   actual files.
7. Verify manifest-selected container/sample schema identifiers agree with every chunk;
   reject missing, extra, duplicate, reordered, partial or corrupt data as specified.
8. Count actual chunk bytes including chunk headers and frames. Manifest self-size policy
   must remain explicit because including the manifest in its own total is circular.

The existing frame cap is 1,048,576 bytes. Any new version must retain that cap unless
the owner explicitly approves a separate limit.

## 9. Compatibility test matrix

| Test | Legacy reader | New reader | Expected result |
|---|---|---|---|
| Archived 156-byte DATASETv2 fixture | Read/validate | Legacy decoder validates; event tick unavailable | Exact legacy behavior and stable digest/counts |
| New-version valid sample with event tick distinct from transition tick | Reject unsupported version | Read/write round-trip | Tick remains distinct; digest verifies |
| New version with 156-byte sample or legacy version with 164-byte sample | Reject or use explicit version rule | Reject malformed version/length pairing | No prefix parse or resynchronization |
| Unknown container, frame, and sample version values independently | Reject | Reject | Explicit unsupported version error |
| Invalid mixed manifest/chunk/sample version identifiers | N/A | Reject | No fallback guessing |
| Truncated sample flag 1 and invalid flag >1 | Legacy policy as documented | Reject from trainable dataset | Validation based on serialized bytes |
| Outcome digest mismatch; `has_outcome=0`; unverified event | Existing rules | Reject | No labeled sample |
| Modified sample with recomputed outer chunk and manifest hashes but bad link digest | N/A | Reject | Independent semantic validation |
| Truncated frame, extra bytes, oversized payload, malformed length | Reject per legacy implementation | Reject | 1 MiB cap and exact boundaries enforced |
| Missing/corrupt chunk, byte/count/rejection mismatch, invalid manifest digest | Reject per legacy implementation | Reject | Nonzero standalone validate exit |
| Legacy → new conversion | N/A | Explicit conversion report | Event tick marked unavailable; not lossless |
| New → legacy export | N/A | Explicit opt-in export only if approved | Loss declared; no silent truncation |

**CONFIRMED test coverage in current source:** frame cap and exact-cap tests exist;
dataset CLI tests exercise valid datasets, corrupted chunks/manifests, count mismatch,
serialized truncation flags, and nonzero invalid CLI status. These tests currently target
the 164-byte implementation and do not prove old-reader compatibility.

## 10. Decisions requiring project-owner approval

1. Is the 156-byte sample described in the Step 8A design/ROADMAP the authoritative
   immutable legacy DATASETv2 contract? Provide or approve an archived 156-byte fixture.
2. Should container format version, frame version, and sample schema version be
   independent identifiers? Approve the recommended separation or specify another
   mapping.
3. What exact new dataset/sample version identifiers should identify the 164-byte
   outcome-tick layout? This document deliberately assigns no values.
4. Must legacy readers reject the new version, and can the supported old reader be run in
   CI to verify that behavior?
5. Should new readers support old datasets, and should an explicit migration/export tool
   be implemented?
6. Are lossy conversions permitted when an old sample lacks outcome event tick? If so,
   approve the required metadata and training eligibility policy.
7. Confirm exact per-version manifest, chunk, frame, sample-digest and byte-accounting
   rules before implementation.

Until these decisions are approved, do not modify serializers or validators to guess at
format semantics. Step 8B-4 remains **NOT ACCEPTED**. This is a design proposal only.
