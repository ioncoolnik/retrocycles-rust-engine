# Step 8B-5 — Final Project-Owner Approval Record

**Record type:** Project-owner approval record.
**Approval date:** 2026-12-10.  
**Overall status:** All four decisions **APPROVED** by explicit project-owner instruction dated 2026-12-10.  
**Step 8B-4:** **NOT ACCEPTED.**  
**RL training / Step 8C:** **BLOCKED.**

This record formalizes the four proposals in
[`phase7-stage3-step8b5-owner-decisions.md`](phase7-stage3-step8b5-owner-decisions.md).
It does not establish undocumented history, assign version identifiers, change a format,
or authorize implementation or migration.

## Decision 1 — Designated legacy DATASETv2 sample layout

**Status: APPROVED**

**Approved decision:** Adopt the 156-byte DATASETv2 sample layout as the designated legacy
compatibility contract. Explicitly document that historical implementation evidence is
unavailable; this designation is a project compatibility policy, not a claim that an old
reader or deployed dataset has been recovered and verified.

**Compatibility consequences:** The current 164-byte sample must not be silently treated
as legacy DATASETv2. A version-aware new reader must route legacy inputs to a 156-byte
decoder and reject a conflicting length/version pair. Legacy samples do not contain the
separate outcome event tick; readers must represent it as unavailable rather than infer it.

**Required acceptance tests:**

- Approved 156-byte fixture has byte-exact offsets, endianness, record size, digest and
  manifest/chunk totals.
- New reader validates the fixture through a dedicated legacy decoder.
- Legacy reader behavior is tested against the fixture where the reader is available.
- 156-byte sample under a new-schema identity and 164-byte sample under legacy identity
  are rejected; no prefix parsing or size-based schema guessing occurs.
- Legacy dataset byte totals, sample/chunk counts, checksums and manifest digest reconcile.

## Decision 2 — Independent frame and sample-schema identities

**Status: APPROVED**

**Approved decision:** Make frame version and sample-schema version independently identifiable.
The frame identifier governs frame-header/framing semantics; the sample-schema identifier
governs sample layout and field validation. Dataset manifest metadata must explicitly
identify which sample schema its chunks contain. The source TRANSL01 schema must not be
used as the dataset sample-schema identifier.

**Compatibility consequences:** Framing may remain unchanged when only sample fields
change, while readers can dispatch to a schema-specific decoder. This requires consistent
manifest/frame/sample identity checks. Unknown or contradictory identities must fail
closed. **No numeric version identifiers are assigned by this record.**

**Required acceptance tests:**

- Each supported frame/sample-schema combination dispatches to exactly one decoder.
- Unknown frame or sample-schema values are rejected.
- Every invalid manifest/chunk/frame/sample version combination is rejected before
  interpreting sample bytes.
- Payload size alone never selects or guesses a schema.
- Old-reader and new-reader behavior is tested against approved fixtures for each
  identity.

## Decision 3 — Reader compatibility requirements

**Status: APPROVED**

**Approved decision:** New readers support explicitly approved legacy and new schemas. Legacy
readers must safely reject unsupported schemas before interpreting sample payloads.
Unknown, contradictory, malformed, truncated, or mixed-version inputs must return an
explicit validation error; they must never be silently reinterpreted.

**Compatibility consequences:** New readers retain access to legacy datasets through an
explicit legacy decoder, but legacy data cannot provide a separate event tick absent from
its layout. Legacy readers are not required to understand future schemas, but must fail
closed. If a legacy reader cannot be shown to reject safely, new-format distribution must
require an updated reader.

**Required acceptance tests:**

- New reader validates both approved legacy and new-format fixtures.
- Legacy reader accepts the legacy fixture and safely rejects the new-format fixture.
- Unsupported versions, mixed versions, malformed frames, incomplete datasets, and
  corrupt samples fail with deterministic errors.
- Standalone CLI validation returns zero for valid datasets and nonzero for each invalid
  fixture, identifying the affected file/record where practical.

## Decision 4 — Dataset preservation and migration policy

**Status: APPROVED**

**Approved decision:** Preserve original datasets unchanged. Require lossless conversion by default.
Prohibit lossy migration unless the project owner gives separate explicit authorization
for a distinct, clearly labeled lossy operation.

**Compatibility consequences:** Legacy-to-new conversion cannot invent a missing outcome
event tick. It may claim lossless conversion only if separately verified source evidence
recovers that exact tick and all other required fields. New-to-legacy conversion discards
the tick and is lossy; it must not be presented as a canonical migration. Conversions
write to a new destination and regenerate version-specific digests, chunk metadata, byte
totals and manifest integrity.

**Required acceptance tests:**

- Source files remain byte-identical after conversion; destination is separate and does
  not overwrite existing data.
- Lossless migration round-trips all supported fields and independently validates output.
- Conversion is rejected when required source provenance or event tick is unavailable.
- Lossy export is unavailable unless separately authorized; if authorized, tests verify
  explicit loss metadata and prohibit representing the result as lossless.
- Output checksums, sample/chunk counts, byte totals and manifest digest are recomputed
  and independently validated.

## Owner response — 2026-12-10

The project owner explicitly approved all four decisions in the instruction dated 2026-12-10. The 156-byte legacy designation remains project policy; historical compatibility is not independently proven.

| Decision | Owner status | Owner response / evidence |
|---|---|---|
| 1. Legacy 156-byte DATASETv2 designation, with historical evidence unavailable | **APPROVED** | Explicit user instruction dated 2026-12-10. |
| 2. Independently identifiable frame and sample-schema versions | **APPROVED** | Explicit user instruction dated 2026-12-10. |
| 3. New-reader support and safe legacy-reader rejection | **APPROVED** | Explicit user instruction dated 2026-12-10. |
| 4. Preserve originals; lossless migration by default; lossy migration requires separate authorization | **APPROVED** | Explicit user instruction dated 2026-12-10. |

These approvals authorize the specified runtime version dispatch, reader behavior, and
lossless-only migration implementation. Implementation and automated verification are
recorded in `docs/phase7-stage3-step8b4-legacy-inspection-implementation.md`; a fresh
independent source-code audit is still required before acceptance. Step 8B-4 remains
**NOT ACCEPTED**; RL training and Step 8C remain blocked.
