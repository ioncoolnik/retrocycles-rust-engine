# Step 8B-4 — Final Source-Code Audit Report

**Audit date:** 2026-12-10  
**Audit decision:** **AUDIT INCOMPLETE**  
**Step 8B-4 status:** **NOT ACCEPTED**  
**RL training / Step 8C:** **BLOCKED**

## 1. Scope and reviewer independence

I performed a fresh read-through of the current dataset implementation and reran the
listed checks without relying on the implementation report as a test result. However,
this review was performed by the same assistant that implemented the latest remediation.
It therefore does **not** satisfy the requested genuinely independent reviewer condition.
I will not label this review independent or use it to accept Step 8B-4.

The repository was at `269a3fe4764d27bfa1140d4ca1bf8423a3171364`. The current dataset
modules, dataset binary, and CLI integration test are untracked at that commit
(`git ls-tree -r HEAD -- integration/bridge/src/dataset integration/bridge/src/bin/dataset.rs integration/bridge/tests/dataset_cli.rs`
returned no paths). I reviewed their current contents; an authoritative Git diff against
the implementation baseline cannot be reconstructed from this checkout. The working
tree contains extensive other pre-existing dirty/untracked work, which was preserved.

No finalized dataset manifest or `.ds4v` file was found under `artifacts`. CLI tests use
temporary generated datasets. No historical 156-byte dataset fixture or legacy reader
source/executable was found in the repository search.

## 2. Files and paths inspected

- Dataset implementation: `integration/bridge/src/dataset/{record,crash_safe,manifest,serialize,chunk,writer,eligibility,matching,splitter,cli,mod}.rs`
- CLI entry and integration test: `integration/bridge/src/bin/dataset.rs`, `integration/bridge/tests/dataset_cli.rs`
- Source outcome and transition evidence paths: `integration/bridge/src/outcome_record.rs`, `outcome_recorder.rs`, `transition_link_record.rs`, `transition_link_recorder.rs`
- Current version policy and approvals: `docs/phase7-stage3-step8b5-dataset-format-normative-spec.md`, `docs/phase7-stage3-step8b5-final-owner-approval.md`
- Audit handoff and implementation claims were read as navigation/evidence only: `docs/phase7-stage3-step8b4-fresh-audit-package.md`, `docs/phase7-stage3-step8b4-legacy-inspection-implementation.md`
- Canonical replay input: `artifacts/phase3a-live-profile/var/arena-shadow.csv.replay`

## 3. Findings

### F-01 — MEDIUM: Nonzero frame-header padding is accepted

**Location:** `integration/bridge/src/dataset/serialize.rs:23,45-55,58-94`; consumed by
`integration/bridge/src/dataset/crash_safe.rs:423-429`.

`FRAME_HEADER_SIZE` is 16, while `FrameHeader` contains and decodes only the first 12
bytes (magic, version, flags, payload length). `encode` initializes the remaining four
bytes to zero, but `decode` does not inspect bytes 12–15. The normative specification
identifies those bytes as reserved/padding and says nonzero reserved bytes are rejected.

**Reproduction:** take a valid 16-byte frame header and set `bytes[12] = 0xA5`.
`FrameHeader::decode` reads bytes 0–11 and returns a header without checking byte 12.
In a full dataset, a changed chunk hash and recomputed manifest digest are needed to get
past outer integrity checks; once those are consistent, the frame decoder still accepts
the nonzero reserved byte. Existing frame tests cover magic, version, length and cap,
but not the reserved bytes.

**Impact:** malformed frame headers can be accepted contrary to the approved framing
rules. The current writer emits zero bytes, so this does not show that writer output is
malformed, and normal single-byte corruption without refreshed hashes is caught by the
chunk checksum.

**Correction:** explicitly require bytes 12–15 to be zero in `FrameHeader::decode`; add a
unit test and a dataset-level test with refreshed chunk/manifest hashes.

### F-02 — MEDIUM: `INVALID` verification state is unreachable

**Location:** `integration/bridge/src/dataset/record.rs:50-56`; schema-2 decoding is
propagated at `integration/bridge/src/dataset/crash_safe.rs:476`; CLI formatting includes
the unreachable arm at `integration/bridge/src/dataset/cli.rs:161-165`.

`VerificationState::Invalid` is declared and the CLI has an `INVALID` display string, but
no code constructs that variant. Both legacy sample digest mismatch
(`record.rs:184-197`) and schema-2 parse/digest failures return `io::Error`; the shared
inspection pipeline propagates that error and returns no `DatasetInspection`. Thus the
dataset is safely rejected, but the approved per-record `INVALID` state is never reported.

**Reproduction:** run `dataset inspect` on a record with an invalid link or outcome
digest. `inspect_legacy_sample` or `TrainingSample::canonical_deserialize` returns an
error; the `?` in `validate_dataset_internal` exits before building an inspection row.
The CLI exits nonzero instead of reporting an `INVALID` record.

**Impact:** fail-closed behavior is preserved and the record cannot become VERIFIED, but
the requested distinction between `INVALID` and a general dataset/read error is not
implemented. This contradicts the approved verification-state contract.

**Correction:** provide structured per-record invalid diagnostics while keeping whole-
dataset validation nonzero, or obtain an explicit policy clarification that invalid
records are only represented as dataset-level errors and remove the unreachable status.
Do not allow an invalid row into a verified training dataset.

### F-03 — MEDIUM: Migration cleanup is best-effort, not guaranteed

**Location:** `integration/bridge/src/dataset/cli.rs:271-297,306-315`.

The migrator stages files under a `.partial` directory and validates before rename. On
normal returned errors, `MigrationStagingGuard::drop` attempts cleanup, but discards any
`remove_dir_all` error (`let _ = ...`). There is no injectable failure coverage for copy,
write, sync, staged validation, rename, or cleanup failures. The existing test for a
legacy migration rejection exits before staging is created; successful schema-2 copy and
existing-destination refusal are tested.

**Reproduction:** if a copy/sync/validation/rename error occurs after staging is created
and removal of that staging directory also fails, the CLI returns the original error and
leaves a `.partial` directory. The source and final destination remain protected, but
the assertion that failed migration cannot leave partial output is not established.

**Impact:** incomplete staging data can remain after a failed operation. It is named as
partial and is not promoted to the final destination, so this is not evidence of source
data loss or a falsely validated destination.

**Correction:** make cleanup outcome observable and test injected failures at each stage;
if cleanup itself fails, report the retained path explicitly. Preserve the no-overwrite
and source-immutability checks.

## 4. Version dispatch and record integrity

The current code selects from explicit manifest fields before reading chunk payloads:
`frame_format_version` must be `2`; `sample_schema_version` must be `1` or `2`; only then
does the loop require exactly 156 or 164 payload bytes. Missing, duplicate, malformed,
unsupported and reordered manifest fields are rejected. The source-transition
`schema_version` remains a separate field. No dispatch by payload length was found.

The 156-byte path is read-only inspection. It checks exact size, approved policy fields,
reserved bytes, booleans/enums, coordinates and the designated link digest; preserves
the raw bytes and source-transition schema; returns no event tick; and always reports
`UNVERIFIABLE`. It does not load `.outcomv01`, so a structurally valid outcome file cannot
promote a legacy sample. This confirms the safe policy behavior, not historical 156-byte
compatibility: the test fixture is synthetic and no authoritative historical fixture or
legacy reader exists.

The 164-byte path validates the sample link digest, requires a valid embedded outcome
when `has_outcome` is set, reconstructs the canonical OUTCOMV01 event including the
separate event tick, and compares its canonical digest with the transition digest stored
in the sample. Dataset validation independently reads chunks and checks version, length,
truncation/verified flags, duplicate sample keys, frame/chunk counts, tick ranges, chunk
hashes, byte/sample totals, source sessions and manifest digest. The transition tick and
event tick remain separate in the 164-byte serializer. The schema-2 inspection result
reports `VERIFIED` only after that validation path succeeds.

These are unkeyed integrity digests, not cryptographic proof of origin. The validator
checks internal consistency of the stored transition digest and event fields; it cannot
authenticate who created a dataset if an actor rewrites the sample and recomputes all
unkeyed hashes. The normative documents do not claim authenticity, and no signature or
trusted provenance key exists here.

## 5. Training eligibility, CLI and migration

The CLI build path loads `.transl01` and `.outcomv01` records in
`dataset/cli.rs:547-750`, validates framing and semantic fields, rejects duplicate
transition/outcome records, then calls `match_batch` and `match_result_to_sample`.
Matching requires source `has_outcome` and `verified`, checks unique evidence and the
transition's recorded digest; sample construction rechecks those conditions. The build
path then applies `evaluate_eligibility`. `validate_dataset` separately rejects schema 1,
requires schema-2 `has_outcome=1`, `verified=1`, `truncated=0`, and runs the actual sample
digest checks. No RL trainer or alternate dataset loader was found in the repository.

The lower-level public `evaluate_eligibility` and `DatasetWriter::write_sample` operate on
in-memory records and are not standalone authenticity validators; callers must use the
validated dataset path before treating chunk bytes as verified training data. No
in-repository trainer bypass was found, but no downstream consumer was available to
audit.

The executable-level integration test invokes `dataset build`, `validate`, `inspect`,
and `migrate` as child processes against temporary fixtures. It verifies successful
schema-2 build/inspection/copy, original source byte preservation for the chunk and
manifest, schema-1 `UNVERIFIABLE` inspection and migration refusal, nonzero validation
for corruption/truncation/malformed manifest and count inconsistency. No real historical
dataset directory was available. Migration refuses schema 1 before creating output and
copies schema 2 bytes into a new destination, then validates the staged copy. Cleanup
limitations are in F-03.

The actual legacy-reader behavior cannot be tested because no legacy reader source or
executable exists. The approved policy requires legacy readers to reject unsupported
schemas; distribution to legacy readers remains unverified.

## 6. Clippy and repository checks

Toolchain: `rustc 1.99.1 (58cf8f9c3 2026-10-13)` and `clippy 0.1.99`.

Command:

```powershell
cargo clippy -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings
```

Result: exit 101; 224 lint diagnostics promoted to errors. Category totals:

| Lint | Count |
|---|---:|
| `field_reassign_with_default` | 90 |
| `single_char_add_str` | 52 |
| `collapsible_if` | 14 |
| `clone_on_copy` | 13 |
| `needless_borrows_for_generic_args` | 11 |
| `io_other_error` | 10 |
| `unused_imports` | 9 |
| `unnecessary_map_or` | 5 |
| Other listed lint codes | 20 |

The current 224 diagnostic fingerprints (lint code, primary path/line and message) exactly
match the saved `clippy-final-after-tests.jsonl` post-implementation capture. That file
is not a pre-change baseline. No raw pre-implementation diagnostic JSONL is present, and
the dataset files themselves are untracked at HEAD, so exact introduced-versus-preexisting
classification cannot be independently reconstructed. No current lint primary span was
found in `inspect_legacy_sample`, the manifest-selected legacy dispatch, or the migration
implementation ranges. This does not turn strict Clippy into a pass.

`cargo fmt --all -- --check` passed. `git diff --check` reports ten trailing-whitespace
lines in the already-dirty `integration/original-source.patch` (lines 164, 167, 174, 180,
188, 191, 203, 215, 228, 232). That file was modified in the initial working-tree status
and was not changed during this audit. `git diff --cached --check -- integration/original-source.patch`
passed; `git diff --check -- . ':(exclude)integration/original-source.patch'` passed.

## 7. Commands executed and results

| Command | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge --offline dataset --no-fail-fast` | Pass: 105 dataset unit tests and 1 executable-level CLI integration test. |
| `cargo test -p retrocycles-arena-bridge --offline` | Pass: 414 passed, 26 ignored; CLI integration 1 passed. |
| `cargo test -p retrocycles-arena-bridge --release --offline` | Pass: 414 passed, 26 ignored; CLI integration 1 passed. |
| `cargo test --workspace --offline` | Pass: engine 42 passed; bridge 414 passed, 26 ignored; CLI integration 1 passed; doctest 1 passed. |
| `cargo test --workspace --release --offline` | Pass: engine 42 passed; bridge 414 passed, 26 ignored; CLI integration 1 passed; doctest 1 passed. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --offline` | Pass: 414 passed, 26 ignored; CLI integration 1 passed. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | Pass: 414 passed, 26 ignored; CLI integration 1 passed. |
| `cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | Pass. |
| `cargo fmt --all -- --check` | Pass. |
| `cargo clippy -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings` | Fail: 224 promoted lint diagnostics; classification limitation above. |
| `cargo test -p retrocycles-arena-bridge --offline transition_link_record_is_96_bytes` | Pass: ABI layout test, 1 passed. |
| `cargo test -p retrocycles-arena-bridge --offline v1_decode` | Pass: 4 TRANSL01 v1 decode tests. |
| `cargo test -p retrocycles-arena-bridge --offline v2_decode` | Pass: 4 TRANSL01 v2 decode tests. |
| `cargo test -p retrocycles-arena-bridge --lib --release --offline canonical_planner_replay_unchanged_with_route_worker -- --ignored --nocapture` with absolute `STAGE6_REPLAY_FILE` | Pass: 229 records, checksum `fa1cec27bebf19f5`. |
| `cargo test -p retrocycles-arena-bridge --lib --release --offline canonical_planner_checksum_unchanged_with_opponent_worker -- --ignored --nocapture` with absolute `STAGE6_REPLAY_FILE` | Pass: 229 records; disabled and enabled checksums both `fa1cec27bebf19f5`. |

No game was launched. Tests used temporary directories; no historical capture, dataset,
or replay artifact was modified. The replay commands only read the canonical replay.

## 8. Remaining risks and corrective handoff

1. Fix frame padding validation and test nonzero bytes 12–15 at both header and dataset
   level.
2. Implement the approved `INVALID` reporting semantics without allowing invalid records
   into training validation, or obtain a formal policy change before removing that state.
3. Exercise migration failure/cleanup paths through a test seam; make retained staging
   paths observable when cleanup fails.
4. Supply an authoritative legacy fixture and, if available, the historical reader before
   claiming historical compatibility or legacy-reader rejection behavior.
5. Recover the pre-change Clippy diagnostic baseline if exact source-location comparison
   is required; current post-change capture and count do not prove equality to baseline.
6. Have a reviewer who did not implement the changes perform the independent audit.

## 9. Final decision

**AUDIT INCOMPLETE.** The code and tests were freshly examined, but reviewer independence
was unavailable, and three material conformance/verification gaps are recorded above.
Step 8B-4 remains **NOT ACCEPTED**. RL training and Step 8C remain blocked.
