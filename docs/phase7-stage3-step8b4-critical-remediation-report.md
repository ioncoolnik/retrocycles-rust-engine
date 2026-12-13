# Phase 7 Stage 3 Step 8B-4 — Critical Dataset Remediation

**Date:** 2026-12-09  
**Baseline HEAD:** `269a3fe4764d27bfa1140d4ca1bf8423a3171364`  
**Final status:** **STEP 8B-4 IMPLEMENTED — INDEPENDENT SOURCE-CODE RE-AUDIT REQUIRED**

**2026-12-10 follow-up:** The blockers from the independent NOT ACCEPTED audit have
implementation fixes and a fresh validation attempt recorded in
[`phase7-stage3-step8b4-critical-remediation-followup.md`](phase7-stage3-step8b4-critical-remediation-followup.md).
The final targeted remediation and verification are recorded in
[`phase7-stage3-step8b4-final-remediation-report.md`](phase7-stage3-step8b4-final-remediation-report.md).
Strict Clippy currently fails with 178 diagnostic occurrences, down from the recoverable
immediate 224-occurrence comparator. Set comparison found zero new and 13 removed
normalized identities, and zero new and 36 removed exact source locations; the occurrence
delta is 46.
The original pre-implementation Clippy JSONL is unavailable, and the remaining findings
cannot all be certified as pre-existing against that unavailable baseline. Step 8B-4
remains **NOT ACCEPTED pending a fresh independent source-code re-audit**; this
historical report does not grant acceptance or authorize training.

This report describes the existing modified working tree and the Step 8B-4 completion work. The repository was already extensively modified and contained many untracked files. Those changes and all artifacts were preserved; no commit, push, game launch, or RL training was performed.

## Failure diagnosis

The original 13-failure console transcript was not present in the repository or retained temporary logs, so its complete stack traces cannot be independently reproduced now. The handoff identified these 13 tests:

- Eligibility group (11): `batch_evaluation`, `e2_truncated_rejected`, `e3_invalid_tick_range_rejected`, `e3_zero_player_id_rejected`, `e3_unknown_executed_turn_rejected`, `e3_zero_session_id_rejected`, `e5_missing_observation_digest_rejected`, `e5_post_obs_digest_zero_rejected`, `e6_invalid_schema_version_rejected`, `e6_invalid_terminal_rejected`, and `eligible_sample_passes_all_rules`.
- Outcome/sample group (2): `training_sample_canonical_roundtrip` and `three_transition_and_outcome_chunks_keep_actual_outcome_fields`.

The failure assertions from the handoff grouped the eligibility cases under an observed `NoVerifiedOutcome` where their expected result varied by test (specific rejection or eligible baseline); the two sample cases reported link-digest mismatch / missing outcome payload preservation. The raw 13-test assertion and backtrace transcript was not retained, so exact per-test assertion text cannot be safely reconstructed. Available local intermediate logs independently captured these failures:

| Captured test | Assertion / location | Diagnosis |
|---|---|---|
| `dataset::record::tests::training_sample_from_link_record_without_outcome` | `record.rs:626`, left `1`, right `0` | The fixture supplied `Some(event)` despite asserting the no-outcome case. It now supplies `None`; the implementation continues deriving the flag from the real attached payload. |
| `dataset::crash_safe::tests::check_status_complete` | `crash_safe.rs:638`, left `Incomplete`, right `Complete` | Old fixture lacked a complete valid manifest/framed dataset; fixture was rebuilt to exercise true completion. |
| `dataset::crash_safe::tests::check_status_corrupt_chunk` | `crash_safe.rs:646`, left `Incomplete`, right `Corrupt` | Test chunk was too incomplete to classify as a structurally corrupt complete dataset; test now checks the precise status for valid corruption. |
| `dataset::crash_safe::tests::validate_all_chunks` | `crash_safe.rs:688`, `is_ok()` was false | Legacy raw bytes were not valid framed samples; fixture now uses valid encoded chunk content. |

Root-cause groups for the supplied 13 failures were:

1. Eligibility fixtures and sample construction treated `has_outcome` as sufficient evidence even when the matched payload was absent or invalid. This affected the eligibility baseline and individual rejection-reason tests. The baseline now carries a real valid event; no-outcome tests remain no-outcome tests.
2. Dataset serialization/deserialization did not maintain a consistent canonical link digest over the final serialized sample. Round-trip and generated-outcome fixtures exposed the mismatch. The digest is now calculated over canonical bytes with its own digest field zeroed, and decoding verifies it.
3. The prior partial validator and CLI had incomplete source loading, accounting and integrity validation, as detailed below.

The captured intermediate failures above were resolved by correcting the fixtures and replacing shallow status expectations with structurally valid/incomplete/corrupt cases. The final focused run passes.

## Implementation completed

### Outcome ingestion and matching

- `dataset::cli::load_source_records` deterministically discovers and decodes both `.transl01` and `.outcomv01` files using their production record/header decoders.
- It checks bounded file sizes, exact chunk lengths, versions, reserved fields, record validity, header tick ranges, duplicates and canonical identities. Malformed or ambiguous source chunks fail closed instead of being silently skipped.
- Matching accepts only a unique verified outcome with matching transition identity/provenance. Missing, ambiguous, unverified, or incompatible matches do not produce a training sample.
- `TrainingSample::from_link_record` derives `has_outcome` from an attached, validated payload. The actual event fields and digest survive serialization and decoding.

### Independent DATASETv2 validation

`dataset::crash_safe::validate_dataset` independently parses the manifest, every chunk header, every frame and every sample. It verifies exact frame/sample sizes, flags, payload limits, sample semantic fields and link digests, outcome presence/verification, chunk SHA-256, tick ranges, byte and record totals, split totals, source/rejection reconciliation, session membership, unique chunk/sample identities, exact chunk references, and absence of partial/unreferenced files. The manifest digest is recomputed over the canonical manifest representation (excluding only timestamp and the digest field itself). `check_status` reports `Complete` only after that independent validation succeeds.

`DatasetWriter` accounts for the 40-byte chunk header in actual bytes and refuses to overwrite final or partial outputs. Previous `.partial` files are no longer automatically removed by dataset build.

### Rejections and executable CLI

- The build derives a per-transition rejection reason from actual eligibility or outcome matching results. It verifies `eligible + rejected == source transitions` and stores both totals and the rejection histogram in manifest generation version 2.
- The `dataset` executable is registered in the bridge manifest and calls the dataset CLI parser/executor. `build ... --validate` invokes the independent validator after writing.
- An end-to-end executable test builds from three synthetic transition/outcome pairs, checks that the emitted outcomes and manifest counts are present, and exercises post-write validation. These are synthetic fixtures, not live game records.

## Files in the Step 8B-4 implementation

- `integration/bridge/Cargo.toml`
- `integration/bridge/src/lib.rs`
- `integration/bridge/src/bin/dataset.rs`
- `integration/bridge/src/dataset/chunk.rs`
- `integration/bridge/src/dataset/cli.rs`
- `integration/bridge/src/dataset/crash_safe.rs`
- `integration/bridge/src/dataset/eligibility.rs`
- `integration/bridge/src/dataset/manifest.rs`
- `integration/bridge/src/dataset/matching.rs`
- `integration/bridge/src/dataset/mod.rs`
- `integration/bridge/src/dataset/record.rs`
- `integration/bridge/src/dataset/serialize.rs`
- `integration/bridge/src/dataset/splitter.rs`
- `integration/bridge/src/dataset/writer.rs`
- `integration/bridge/tests/dataset_cli.rs`

Documentation updates made after the implementation/validation attempt:

- `docs/phase7-stage3-step8a-dataset-construction-design.md`
- `ROADMAP.md`
- this report

## Validation performed

Commands were run from the repository root with `--offline` where shown.

| Command | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge dataset --offline -- --nocapture` | **Pass:** 87 dataset tests; 0 failed. Includes outcome ingestion/matching, payload/digest checks, rejection counts, manifest/frame validation, tamper rejection and dataset build fixtures. |
| `cargo test -p retrocycles-arena-bridge --test dataset_cli --offline -- --nocapture` | **Pass:** 1 executable-level generation plus independent validation test. |
| `cargo test --workspace --offline` | **Pass:** bridge 396 passed, 26 ignored; all other workspace tests and integration targets passed. |
| `cargo test --workspace --release --offline` | **Pass:** bridge 396 passed, 26 ignored; all other workspace tests and integration targets passed. |
| `cargo test -p retrocycles-arena-bridge --offline` | **Pass:** bridge 396 passed, 26 ignored; CLI integration passed. |
| `cargo test -p retrocycles-arena-bridge --release --offline` | **Pass:** bridge 396 passed, 26 ignored; CLI integration passed. |
| `cargo build --workspace --offline` / `cargo build --workspace --release --offline` | **Pass.** |
| `cargo build -p retrocycles-arena-bridge --offline` / `cargo build -p retrocycles-arena-bridge --release --offline` | **Pass.** |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | **Pass:** 396 passed, 26 ignored; CLI integration passed. |
| `cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | **Pass.** |
| `cargo fmt --all -- --check` | **Pass.** |
| `cargo test -p retrocycles-arena-bridge --lib e2e_canonical_planner_replay_checksum_stable --offline -- --nocapture` | **Pass:** deterministic planner replay check passed. It uses the repository’s synthetic test replay; it is not a remeasurement against an external canonical live capture. |
| `cargo clippy -p retrocycles-arena-bridge --all-targets --offline -- -D warnings` | **Fail.** Clippy reports 62 library errors and 162 test-target errors under `-D warnings`. Diagnostics include unused imports and style warnings in existing transition-link/outcome code, as well as lint findings in dataset source/tests. No warnings were suppressed and unrelated code was not mass-refactored. |

Normal builds/tests emit existing unused-import warnings in `transition_link_recorder.rs`. Strict Clippy is therefore an outstanding quality gate, despite compilation/tests passing.

## Compatibility and evidence limits

- Dataset changes do not alter the 96-byte transition-link ABI or original game behavior.
- The canonical planner replay test passed; no planner decision path was modified by dataset construction.
- End-to-end source records are synthetic. No genuine match was launched or used to build a training dataset.
- This completion is not approval to train RL. The independent source-code re-audit remains required, and strict Clippy currently fails.
- The 13-failure transcript named in the task handoff was not saved. The report records the grouped root causes and the intermediate failure names available in captured local logs; it does not fabricate missing stack traces.

## Recommendation

Proceed only to the independent source-code re-audit of Step 8B-4 after the strict-Clippy findings are reviewed. Do not start RL training or Step 8C based on this implementation report alone.

## Final targeted audit remediation — 2026-12-10

The three findings from the later independent audit have now received targeted fixes:

1. DS4V frame decoding rejects any nonzero byte in reserved offsets 12–15. Tests cover
   each offset, all-zero acceptance, and rejection by dataset inspection before records
   are accepted.
2. `VerificationState::Invalid` is now produced for structurally decodable integrity or
   consistency failures. Inspection surfaces `INVALID`; eligibility and migration reject
   it. Legitimate schema-1 rows missing the unavailable outcome event tick remain
   `UNVERIFIABLE`. Parsing errors remain distinct. The 156-byte compatibility designation
   remains policy, not verified historical compatibility.
3. Migration validates the source before staging, validates staged output before
   publication, refuses pre-existing destinations, uses test-only failure injection for
   create/write/flush/sync/publish/cleanup, and reports the exact leftover staging path
   when cleanup fails.

The latest exact verification, Clippy comparison, early retryable test failures, and raw
log locations are recorded in
[`phase7-stage3-step8b4-final-remediation-report.md`](phase7-stage3-step8b4-final-remediation-report.md).
In brief, the final debug/release workspace, bridge, CLI, and i686 MSVC suites passed;
both canonical replays passed with 229 records and checksum `fa1cec27bebf19f5`. Strict
Clippy still exits 101 with 178 diagnostic occurrences; the five edited dataset files
have zero current diagnostics. A saved immediate comparator had 224 occurrences; set
comparison found zero new and 13 removed normalized identities, and zero new and 36
removed exact locations. The occurrence delta is 46. The original pre-implementation
JSONL is unavailable, so the remaining 178 cannot all be certified as pre-existing from
the original implementation baseline.

**Status remains: STEP 8B-4 NOT ACCEPTED — fresh independent source-code re-audit
pending.** The implementation report is not an independent audit and does not authorize
RL training or Step 8C.
