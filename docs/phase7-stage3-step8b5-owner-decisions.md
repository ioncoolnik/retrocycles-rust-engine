# Step 8B-5 — DATASET Format Owner Decision Record

**Decision state:** All four decisions **PENDING** explicit project-owner approval.  
**Implementation:** Blocked.  
**Step 8B-4:** **NOT ACCEPTED.** RL training and Step 8C remain unauthorized.

> **PROJECT-OWNER PROPOSAL — NOT APPROVED**  
> The four choices below are proposed for owner review only. Their status remains
> **PENDING**. They do not authorize implementation, establish historical facts, or
> assign format/version identifiers.

This record is based on the format-design proposal and repository evidence. It does not
assert undocumented historical behavior or assign version identifiers.

## Decision 1 — Authoritative legacy DATASETv2 sample layout

**Status: PENDING**

**Repository evidence:**

- `docs/phase7-stage3-step8a-dataset-construction-design.md`,
  `docs/phase7-stage3-step8b-dataset-construction-implementation-report.md`, and
  `ROADMAP.md` describe a 156-byte DATASETv2 sample.
- Current `integration/bridge/src/dataset/record.rs` defines a 164-byte sample and places
  `outcome_capture_tick` at offset 156. `writer.rs` writes the fixed size;
  `crash_safe.rs` requires it.
- Dataset source files are untracked relative to the current Git HEAD; no historical
  156-byte fixture or old-reader executable has been established from Git history.

**PROJECT-OWNER PROPOSAL:** Treat 156 bytes as the proposed legacy DATASETv2 contract,
subject to explicit owner authorization because historical implementation evidence is
unavailable. Keep the current 164-byte layout out of DATASETv2 unless it receives a
separate approved schema identity.

**Compatibility consequences:** Choosing 156 preserves the documented intended legacy
layout, but the current decoder/writer must become version-aware. Choosing 164 as legacy
would conflict with available design/roadmap documentation and could make old readers
reject or misread data. Treating DATASETv2 payloads as arbitrarily variable-sized has no
support in current readers, which enforce an exact fixed length.

**Required tests:** Archived 156-byte byte-for-byte fixture; old-reader validation of the
fixture; new-reader legacy decode and semantic validation; exact size/offset assertions;
legacy manifest/chunk/sample count and digest verification.

**Unresolved:** Owner must authorize the 156-byte contract and provide or approve the
legacy fixture/source evidence. Until then, 156 bytes remains a proposal, not a verified
historical implementation fact.

## Decision 2 — Version identity

**Status: PENDING**

**Repository evidence:** Current code has distinct manifest `format_version`,
`generation_version`, and `schema_version`; frame `FRAME_VERSION`; and sample
`schema_version`. However, sample schema is copied from TRANSL01 and accepts 1/2, while
the manifest and frame each independently say version 2. The docs do not specify a
normative mapping.

**PROJECT-OWNER PROPOSAL:** Make frame version and sample schema version independently
identifiable. Keep frame version scoped to frame-header semantics; use an explicit dataset
sample schema identity for the sample layout. Do not reuse the TRANSL01 source schema field
as the dataset sample schema identifier.

**Compatibility consequences:** Independent identifiers allow unchanged frame bytes to
remain frame v2 while the manifest/sample schema explicitly selects the changed sample
layout. A new container version that selects all subordinate layouts is simpler to
dispatch but requires all readers and tooling to treat that container version as the
compatibility boundary. Either design must reject inconsistent combinations. No numeric
version value is selected here.

**Required tests:** Version dispatch table tests; each unknown version rejected; all
inconsistent manifest/frame/sample combinations rejected; old-reader rejection of the
approved new identity; no fallback based only on payload length.

**Unresolved:** Owner must approve the versioning model and define how the dataset
manifest identifies the selected sample schema. Exact numeric identifiers remain
unassigned pending approval.

## Decision 3 — Legacy and new reader behavior

**Status: PENDING**

**Repository evidence:** The current reader accepts only the current fixed sample size and
frame version. No old reader source/binary is available in the reviewed checkout to prove
its behavior for a 164-byte payload. The format-design document already identifies this
gap.

**PROJECT-OWNER PROPOSAL:** New readers support explicitly approved legacy and new sample
schemas, selecting the decoder from approved version metadata. Legacy readers reject
unsupported schemas safely before interpreting sample bytes. Unknown or contradictory
metadata fails closed. Legacy outcome event ticks are unavailable and must never be
inferred.

**Compatibility consequences:** New readers can preserve access to legacy data without
pretending legacy records contain event ticks. Old readers are not forward-compatible;
they should not silently parse the prefix of a new record. If actual old-reader behavior
cannot be made safe, distribution of new datasets must require updated readers.

**Required tests:** Run the approved legacy reader against a legacy fixture and new-format
fixture; run the new reader against both fixtures; verify exact outcomes for unsupported,
malformed, truncated, and mixed-version data; ensure all invalid CLI cases return nonzero.

**Unresolved:** The legacy reader source/binary is not currently available to establish
its behavior. Owner must approve the compatibility guarantee and identify the legacy
reader/version to test.

## Decision 4 — Migration and loss policy

**Status: PENDING**

**Repository evidence:** Legacy 156-byte records, as documented, have no separate event
tick field. The 164-byte implementation adds one. Therefore legacy-to-new conversion
cannot reconstruct that missing fact from the sample alone. New-to-legacy conversion
would discard the event tick.

**PROJECT-OWNER PROPOSAL:** Preserve source datasets unchanged and require lossless
conversion by default. Any lossy conversion requires separate explicit owner
authorization, a distinct operation, and explicit reporting of discarded/unavailable
information; it must not be represented as a lossless migration.

**Compatibility consequences:** Legacy-to-new conversion must either use separately
verified source outcome records to recover the exact event tick, or mark the tick
unavailable and not claim a complete conversion. New-to-legacy conversion cannot preserve
the added tick and is therefore lossy. No in-place rewrite or guessed timestamp is
acceptable.

**Required tests:** Lossless conversion round-trip over a fixture with source outcomes;
conversion rejection when provenance is missing; explicit lossy-export test only if
approved; recomputation and verification of sample digests, chunk hashes, byte/sample
totals, and manifest digest; source directory remains unchanged.

**Unresolved:** Owner must approve whether lossy conversion is prohibited entirely or may
be offered as a separately authorized export. No migration command or conversion behavior
is authorized yet.

## Approval gate

### Exact approvals required before implementation

The project owner must explicitly approve or replace each proposal independently:

1. **Legacy contract:** authorize 156 bytes as DATASETv2 legacy and provide/approve the
   historical fixture or other evidence supporting it.
2. **Version identity:** approve independent frame/sample-schema identity and specify how
   manifest metadata selects the sample schema. Numeric identifiers remain undecided.
3. **Reader behavior:** approve new-reader support for the two approved schemas and safe
   legacy-reader rejection of unsupported schemas; identify the legacy reader used for
   compatibility tests.
4. **Migration policy:** approve lossless-only default conversion and decide whether a
   separately authorized lossy-export path is allowed.

Until all four decisions and the required legacy evidence are explicitly approved, all
format implementation and migration work remains blocked. Every decision above remains
**PENDING**. This proposal does not accept Step 8B-4.
