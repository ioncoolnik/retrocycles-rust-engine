# Step 8B-5 — DATASET Format Normative Specification

**Specification status:** Normative policy and version identifiers approved 2026-12-10; implementation and automated verification are complete in the current working tree. The final independent audit accepted the remaining Step 8B-4 correctness findings on 2026-12-10.

**Step 8B-4:** **ACCEPTED** for the audited final remediation scope.

**Step 8C:** Authorized and implemented for the roadmap's serialization scope on 2026-12-11. RL training remains outside that scope.

This document turns the four approved owner decisions into a format contract. Approval of
the 156-byte layout is a compatibility policy. **Historical implementation compatibility
has not been independently proven:** no authoritative historical binary fixture or
legacy reader implementation was found in the available repository evidence. This
specification does not claim otherwise.

Status labels:

- **APPROVED POLICY** — explicitly approved by the project owner on 2026-12-10.
- **IMPLEMENTATION FACT** — behavior observed in the current source; not necessarily the
  approved future wire contract.
- **UNRESOLVED** — exact value or behavior still needs source evidence or a separate
  technical decision; implementation must not guess.

## 1. Approved identity model

**APPROVED POLICY:** Frame-format version and sample-schema version are independently
identifiable. Dataset metadata must identify the sample schema used by its chunks. The
source transition/TRANSL01 schema is not the dataset sample-schema identifier.

The normative dispatch tuple is:

```text
(dataset/container identity, frame-format identity, sample-schema identity)
```

Readers select a decoder only from this tuple. Payload length is a consistency check, not
a version-discovery mechanism. A tuple not explicitly supported, or a contradictory
manifest/chunk/frame/sample tuple, is rejected before sample interpretation.

**APPROVED VERSION CONTRACT:**

- `frame_format_version = 2` identifies the existing DS4V 16-byte frame envelope.
- `sample_schema_version = 1` identifies the designated 156-byte legacy sample.
- `sample_schema_version = 2` identifies the current 164-byte sample.
- Both values are explicit top-level manifest fields and are validated independently.
- Existing `schema_version` remains the dataset-generation/source metadata field with its
  established meaning. It is not used as sample-schema identity.
- Missing, malformed, unsupported, or contradictory fields are rejected. Existing
  manifests that omit either explicit field are ambiguous and rejected; payload length is
  never used to infer a missing version.

The implementation dispatches to the sample decoder only after checking the frame and
sample schema identities. Each frame's own DS4V version is then validated independently.

## 2. Frame and chunk envelope

### 2.1 Current implementation facts

`integration/bridge/src/dataset/serialize.rs` currently implements a 16-byte frame header.
All multi-byte values are little-endian:

| Offset | Size | Current field | Current rule |
|---:|---:|---|---|
| 0 | 4 | magic `DS4V` (`0x44535432`) | exact match |
| 4 | 2 | frame version | current implementation accepts 2 |
| 6 | 2 | flags | must be zero |
| 8 | 4 | payload length | at most 1,048,576 bytes |
| 12 | 4 | reserved/padding | emitted zero; decoder rejects any nonzero byte |

The current `dataset/chunk.rs` has a 40-byte chunk header: 8-byte magic, 32-bit version,
32-bit record count, 64-bit first tick, 64-bit last tick, one-byte gap flag and seven
reserved bytes. Current code uses version 2, `gap_before` in {0,1}, zero reserved bytes,
and rejects empty chunks. These are implementation observations; whether chunk identity
is bound to frame or sample versions remains part of the approved version-dispatch
contract.

The existing 1 MiB frame payload cap remains in force for every supported schema.
Arithmetic for frame ends and chunk sizes must be checked. Incomplete headers, incomplete
payloads, trailing bytes, invalid flags/reserved bytes, bad magic, unsupported versions,
and over-limit lengths are errors; no resynchronization or partial sample acceptance.

## 3. Legacy sample schema: 156 bytes

**APPROVED POLICY:** Schema designated as the legacy DATASETv2 sample contract: exactly
156 bytes. Historical binary compatibility is unproven. A supported legacy decoder must
be an explicit decoder selected by version metadata and enforce exactly 156 bytes.

The field sequence below is established by the original 156-byte sample description in
`docs/phase7-stage3-step8b-dataset-construction-implementation-report.md` and by the
first 156 bytes of the current serializer. Because no historical fixture was found, the
owner-approved designation is the basis for adopting this field sequence as policy; it
is not evidence that a historical reader was tested.

| Offset | Size | Field | Encoding / validation |
|---:|---:|---|---|
| 0 | 4 | source transition schema version | little-endian `u32`; source schema value, not dataset schema identity |
| 4 | 4 | sample record size | little-endian `u32`; exactly 156 for this legacy schema |
| 8 | 16 | session ID | bytes; nonzero for eligible training sample |
| 24 | 8 | episode ID | little-endian `u64` |
| 32 | 4 | round number | little-endian `u32` |
| 36 | 8 | transition capture tick | little-endian `u64`; not outcome event tick |
| 44 | 4 | player ID | little-endian `u32`; nonzero |
| 48 | 4 | executed turn | little-endian `i32`; reject `i32::MIN` |
| 52 | 8 | pre-action tick | little-endian `u64` |
| 60 | 8 | post-action tick | little-endian `u64`; not earlier than pre-action tick |
| 68 | 8 | pre-observation digest | little-endian `u64`; nonzero for eligible sample |
| 76 | 8 | post-observation digest | little-endian `u64`; nonzero for eligible sample |
| 84 | 8 | transition outcome digest | little-endian `u64`; FNV-1a over production canonical outcome bytes |
| 92 | 1 | terminal | `u8`; supported terminal enum only |
| 93 | 1 | truncated | `u8`; exactly 0 or 1; training dataset requires 0 |
| 94 | 1 | verified | `u8`; exactly 0 or 1; training dataset requires 1 |
| 95 | 1 | has outcome | `u8`; exactly 0 or 1; value 1 requires attached validated outcome fields |
| 96 | 1 | outcome event type | `u8`; supported enum only when outcome present |
| 97 | 1 | outcome event source | `u8`; supported enum only when outcome present |
| 98 | 4 | opponent ID | little-endian `u32` |
| 102 | 4 | opponent team ID | little-endian `u32` |
| 106 | 4 | killer team ID | little-endian `u32` |
| 110 | 4 | death position X | IEEE-754 binary32 bits, little-endian |
| 114 | 4 | death position Y | IEEE-754 binary32 bits, little-endian |
| 118 | 1 | wall type | `u8`; supported enum only when outcome present |
| 119 | 1 | validity flags | `u8`; only defined bits allowed |
| 120 | 32 | sample link digest | SHA-256, canonical serialization with this field zeroed and domain tag per implementation contract |
| 152 | 4 | reserved | zero |

**Legacy event tick rule:** the legacy sample has no outcome event tick. It must be
represented by an explicit unavailable/unknown value in the reader's in-memory model.
Readers must not substitute the transition tick or infer a value from event type.

**UNRESOLVED:** The historical acceptance of every enum/flag value and the precise
historical digest canonicalization need a preserved approved 156-byte fixture/source
baseline. Until that baseline exists, tests must characterize the owner-designated
contract without asserting that any recovered historical program implemented it.

## 4. Current 164-byte implementation sample

**IMPLEMENTATION FACT:** Current `dataset/record.rs` declares `TRAINING_SAMPLE_SIZE=164`
and appends `outcome_capture_tick: u64` at offset 156. Offsets 0–155 match the table
above; offsets 156–163 contain the outcome event's own capture tick, little-endian `u64`.
The writer emits this 164-byte payload, and new manifests explicitly identify it with
`sample_schema_version=2`; frame envelopes are independently identified as version 2.

**Normative consequence:** The current 164-byte layout is schema 2 and must not be
treated as the 156-byte legacy schema. It is selected only from explicit manifest
identity; its payload length is checked afterward.

| Offset | Size | Field |
|---:|---:|---|
| 0–155 | 156 | Fields and meanings in the legacy table above |
| 156 | 8 | matched outcome event capture tick, little-endian `u64`; present only in the current 164-byte implementation layout |

For samples with no outcome, the current implementation writes zero for event details and
tick. A future normative schema must specify all no-outcome-field values and validate
them exactly.

## 5. Outcome integrity and tick semantics

`outcome_record.rs` defines OUTCOMV01 `OutcomeEvent` as 92 bytes; its canonical
serialization is field-level little-endian with binary32 values encoded by bit pattern
and reserved fields emitted as zero. The event `capture_tick` is at byte offset 36 of the
OUTCOMV01 record. `TransitionLinkRecord` is 96 bytes and has a distinct transition
capture tick, `has_outcome`, `verified`, and `outcome_digest`.

A versioned dataset reader must require all of the following before a sample is accepted
as outcome-labeled:

1. The source transition's `has_outcome` is exactly 1 and verified is exactly 1.
2. A concrete matched event payload exists and passes OUTCOMV01 semantic validation.
3. Matching is unique and satisfies approved session/episode/round/player/tick rules.
4. Recomputed FNV-1a over the production canonical event bytes equals the source
   transition's recorded `outcome_digest`.
5. The sample's event tick equals the matched event's own tick in schemas that carry it.
6. The sample link digest and enclosing chunk/manifest integrity validate independently.

Missing, duplicate, ambiguous, malformed, unverified, truncated, or digest-mismatched
evidence is rejected; it must not be repaired by inferring flags or ticks. Legacy records
without an event tick can only report it unavailable.

## 6. Manifest and byte accounting

**IMPLEMENTATION FACT:** `manifest.rs` contains `format_version`, `generation_version`,
`schema_version`, counts, chunk integrity rows, total bytes and a SHA-256 manifest digest.
Current dataset chunks record filename, sample count, first/last transition tick and
SHA-256. Current validator recomputes manifest/chunk/sample counts and integrity from
files. Current writer's byte total includes emitted chunk file bytes; manifest bytes are
excluded.

**NORMATIVE REQUIREMENT:** Each manifest must identify the dataset/container and sample
schema supported by the applicable approved specification. It must define frame version
per chunk or dataset unambiguously. The validator independently recomputes frame/sample
counts, byte totals, chunk hashes, sample hashes, link digests, truncation eligibility,
and manifest digest from actual files. Unsupported/mixed versions fail closed. Manifest
self-size exclusion must remain explicit to avoid circular self-digest accounting.

## 7. Reader behavior and compatibility matrix

| Reader | 156-byte legacy identity | New 164-byte schema identity | Unknown/mixed identity |
|---|---|---|---|
| Legacy reader | Historical behavior is unproven; the legacy implementation must be tested against an authoritative fixture | Must safely reject unsupported schema 2 before payload interpretation; no legacy executable/source is present to test | Must reject unsupported/missing manifest identities; old-reader behavior remains unverified |
| New reader | Supports explicit schema-1 inspection; record status is UNVERIFIABLE and event tick unavailable | Supports explicit schema-2 validation; event tick and canonical outcome/link digests are verified | Reject before payload interpretation |

**Reader requirements:** New readers must support approved legacy and new schemas. Legacy
readers must safely reject unsupported schemas rather than parse a prefix. Length is a
post-dispatch check and never the sole dispatch key. Mixed schema within a dataset is
rejected unless a later approved spec explicitly defines a container for mixed schemas.

The dataset CLI exposes `inspect <directory>` for validated per-record status reporting,
`validate <directory>` for training-eligible schema-2 datasets, and `migrate <source>
<destination>` for a byte-preserving copy of an already verified schema-2 dataset. Schema-1
promotion is rejected because no trusted external event-tick recovery interface exists.

**UNRESOLVED:** The repository does not contain a legacy reader executable/source or an
authoritative historical fixture, so actual old-reader rejection and historical 156-byte
behavior cannot be tested independently.

## 8. Migration and preservation

**APPROVED POLICY:** Original datasets are immutable inputs; conversion writes a new
destination and never overwrites the source. Lossless migration is the default. Lossy
conversion is prohibited unless separately and explicitly authorized by the project owner
for a distinct operation.

A conversion may claim lossless only when every required field is preserved or recovered
from independently verified source evidence. The CLI currently supports only a byte-for-
byte copy of validated schema-2 files into a new, non-existing destination. It rejects
schema 1 before creating output because its missing event tick has no authoritative
recovery source. It does not transform schema layouts. Converting 164-byte data to 156
bytes discards the event tick and is lossy; it is prohibited absent separate authorization.

Every conversion must independently validate input and output, preserve originals, report
source/destination identities and all unavailable/rejected records, and recompute
version-specific sample digests, chunk hashes, byte/count totals and manifest digest.

## 9. Malformed, truncated, and unsupported data

- Unknown dataset/frame/sample versions: reject with an unsupported-version error.
- Version tuple mismatch: reject before payload interpretation.
- Length mismatch for selected schema: reject; no prefix decode, padding, or inference.
- Truncated flag nonzero: reject from training-eligible datasets. Invalid boolean values
  are malformed and rejected.
- `has_outcome=1` without validated payload: reject.
- Non-finite coordinates, invalid enum/flag values, nonzero reserved bytes, digest
  mismatch, duplicate key, malformed frame or manifest: reject.
- Truncated header/payload, overflow, trailing unexplained bytes, missing/extra chunks,
  count/byte mismatch: reject dataset validation; do not mark complete.
- Payload/frame size above 1 MiB: reject before allocation or sample decoding.
- CLI `dataset validate <directory>`: zero exit only after independent complete validation;
  nonzero for every invalid or unsupported dataset.

## 10. Compatibility and acceptance tests

### Implemented automated tests (synthetic; not proof of historical compatibility)

- Frame-v2 header round-trip, bad magic/version, exact 1 MiB cap, and oversized payload
  tests in `dataset/serialize.rs`.
- Sample canonical round-trip, outcome digest mismatch, `has_outcome` without payload,
  and event-tick round-trip tests in `dataset/record.rs`.
- CLI integration creates synthetic outcomes with a transition/event tick difference,
  validates a dataset, then rejects corrupted chunks, invalid manifests, inconsistent
  counts, and truncated/malformed sample flags in `tests/dataset_cli.rs`.
- TRANSL01 96-byte layout and v1/v2 decoder tests.
- Explicit schema-1/schema-2 manifest dispatch, crossed payload-size rejection,
  unsupported/missing version rejection, schema-1 UNVERIFIABLE inspection and training
  rejection, and schema-2 VERIFIED inspection.
- CLI inspection and exact schema-2 migration-copy tests, including original-source
  preservation and legacy migration rejection without destination/partial output.

The schema-1 fixture is generated from the approved owner-policy field contract; it is
not an archived historical capture. No verified old reader was found. The legacy decoder
checks the approved 156-byte structure and sample-link SHA-256 policy but cannot verify
the absent event tick or the transition's canonical OUTCOMV01 outcome digest. It therefore
reports UNVERIFIABLE, never VERIFIED.

### Required before Step 8B-4 acceptance

1. Byte-exact 156-byte legacy fixture with each field offset, little-endian encoding,
   record size, digest, reserved bytes, and whole-dataset manifest/chunk metadata.
2. New reader accepts a 156-byte policy fixture through explicit legacy dispatch and
   reports event tick unavailable; an archived authoritative fixture is still needed to
   prove historical compatibility.
3. New 164-byte schema fixture is identified by explicit approved schema metadata; new
   reader round-trips every field, including a differing transition and outcome tick.
4. A legacy reader (if its source or executable is recovered) rejects schema 2 safely
   before consuming sample bytes.
5. Both schema identities reject crossed payload sizes and unknown or mixed version
   tuples; no payload-length guessing.
6. Outcome positives and negatives: valid digest, invalid digest, missing payload,
   `has_outcome=0`, unverified event, duplicate/ambiguous/malformed event, event-tick
   mismatch, and changed event tick with recomputed outer hashes.
7. Truncation/malformed data: flag 1, invalid boolean, partial sample/frame, oversized
   length, extra trailing bytes, bad enums/flags/reserved values.
8. Manifest integrity: valid reconciliation; tampered digest; incorrect byte, chunk,
   sample and rejection totals; missing, duplicate, extra and corrupt chunks.
9. `dataset inspect` reads both supported schemas and reports per-record status;
   `dataset validate` accepts schema 2 as training-eligible and rejects schema 1; all
   malformed cases return nonzero.
10. `dataset migrate` copies schema 2 byte-for-byte and preserves source; reject schema 1
    without creating output. A future legacy-to-new conversion requires an authorized
    external verification mechanism and lossless proof.
11. Preserve TRANSL01 96-byte ABI and v1/v2 tests; preserve canonical planner replay at
    229 records/checksum `fa1cec27bebf19f5`.

## 11. Unresolved technical questions

1. No historical binary fixture or legacy reader proves actual deployed 156-byte behavior;
   the approved 156-byte contract is policy only.
2. No authoritative historical binary fixture or legacy reader proves the actual deployed
   156-byte behavior. The owner-approved layout remains policy, not historical fact.
3. Legacy outcome verification is impossible without the original event tick; no trusted
   external provenance/verification mechanism exists in this repository.
4. Legacy reader safe rejection remains untested until its source or executable is
   available.
5. Genuine historical dataset interoperability and live-generated dataset inspection
   remain unmeasured.

## 12. Authority and status

Owner decisions 1–4 are **APPROVED** in
`docs/phase7-stage3-step8b5-final-owner-approval.md` on 2026-12-10. The approved numeric
identifiers are frame format 2, sample schema 1 for the designated 156-byte legacy
layout, and sample schema 2 for the current 164-byte layout. Approval does not prove
historical 156-byte behavior. The current implementation dispatches from explicit
manifest identity and rejects missing or unsupported identifiers; it does not infer a
schema from payload length.

Automated implementation and regression results are recorded in
`docs/phase7-stage3-step8b4-legacy-inspection-implementation.md`. The final independent
audit in `docs/phase7-stage3-step8b4-final-independent-audit.md` accepted the remaining
Step 8B-4 correctness findings. Step 8C's serialization work is recorded separately in
`docs/phase7-stage3-step8c-serialization-report.md`; no RL training occurred during it.
