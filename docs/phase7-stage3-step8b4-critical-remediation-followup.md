# Phase 7 Stage 3 Step 8B-4 — Critical Remediation Follow-up

**Date:** 2026-12-10  
**Status:** Implementation checks complete; **fresh independent source-code re-audit required**.  
**Acceptance:** **NOT ACCEPTED.** No RL training or Step 8C work was started.

This follow-up addresses the critical and high findings in
[`phase7-stage3-step8b4-independent-reaudit.md`](phase7-stage3-step8b4-independent-reaudit.md).
It does not replace that audit decision. The working tree already contained extensive
tracked modifications and untracked project files. These were preserved. No game was
launched and no capture artifacts were edited.

## Findings, fixes, and evidence

| Original audit finding | Remediation | Verification |
|---|---|---|
| F-1, critical: selected event was not bound to transition `outcome_digest`; `has_outcome=0` could still yield a labeled sample. | `matching.rs` now requires the source flag and verified transition, selects candidates according to transition-link precedence, reproduces the production canonical event digest, and accepts only a unique event matching the recorded digest. `TrainingSample::from_link_record` independently checks the flag, verification, identity, allowed event timing, validity and digest before attaching a payload. | Focused tests cover wrong digest, absent flag, missing/unverified/duplicate/ambiguous candidates, identity/tick matching, and actual three-transition/outcome generation. `cargo test -p retrocycles-arena-bridge --offline dataset`: 90 unit tests passed; executable integration test passed. |
| F-2, critical: independent validation could accept a serialized `truncated=1` sample. | `validate_dataset` and chunk-payload validation reject any nonzero `truncated` field after decoding actual serialized samples. Boolean-invalid truncation metadata is rejected during sample decode. | CLI end-to-end regression rewrites real sample bytes with `truncated=1` and `truncated=2`, recomputes sample/chunk/manifest integrity values, then verifies validation fails. |
| F-3, high: no executable command validated an existing dataset. | The dataset CLI parses and executes `dataset validate <directory>` without rebuilding. Validation errors propagate to a nonzero process exit status. | `dataset_cli` integration builds a valid fixture, invokes the standalone command successfully, then invokes it against a corrupted chunk, invalid manifest, inconsistent chunk count, and self-consistent truncated/malformed sample data; each invalid case exits unsuccessfully. |
| Event tick was not preserved independently of the transition tick. | DATASET sample serialization now carries `outcome_capture_tick` separately and validates/reconstructs it with the outcome payload. The transition's `capture_tick` remains unchanged. | Round-trip and end-to-end tests use different transition and event ticks and assert the event tick survives chunk serialization and deserialization. |

The remaining numbered checks from the audit were also reviewed against the current
implementation and exercised by focused tests:

| Audit item | Result | Exact regression evidence |
|---|---|---|
| 1. Production OUTCOMV01 discovery/decoding | Existing production decoders remain in use; no alternate event format was introduced. | `dataset::cli::tests::three_transition_and_outcome_chunks_keep_actual_outcome_fields`, `missing_outcome_is_rejected_and_manifest_counts_reconcile`, and `duplicate_and_truncated_outcome_chunks_are_rejected`. |
| 3. `has_outcome` implies attached payload | Enforced by construction and canonical decode. | `dataset::record::tests::has_outcome_without_payload_is_rejected_after_digest_recomputed`; `training_sample_from_link_record_without_outcome`. |
| 6. Deterministic manifest digest | Existing canonical digest algorithm retained. | `dataset::manifest::tests::manifest_digest_is_deterministic`; CLI test rejects invalid manifest and inconsistent count after integrity fields are recomputed. |
| 7. Byte totals | Existing actual chunk-file byte accounting retained; manifest self-size remains excluded as documented by the existing format. | `dataset::writer` tests and independent valid/corrupt dataset checks in `dataset_binary_builds_and_independently_validates_cli_output`. |
| 8. Chunk/sample/integrity reconciliation | Existing independent reconciliation retained. | `dataset::manifest::tests::validate_chunk_integrity_*`, `dataset::crash_safe::tests::validate_all_chunks`, plus CLI corruption and count-mismatch cases. |
| 9. Rejection accounting | Accepted/rejected reconciliation remains enforced; verified digest mismatch now cannot be mislabeled as accepted. | `missing_outcome_is_rejected_and_manifest_counts_reconcile`; `ambiguous_outcomes_are_rejected_not_tiebroken`; dataset eligibility and matching suites. |
| 11. TRANSL01 ABI and versions | No transition-link struct or decoder changed. | `transition_link_record_is_96_bytes` (pass), `v1_decode` (4 pass), and `v2_decode` (4 pass). |
| 12. DATASETv2 framing / 1 MiB cap | Frame encoding and cap unchanged. | `dataset::serialize::tests::frame_header_rejects_payload_too_large`, `frame_header_accepts_exact_max_payload`, malformed/truncated chunk tests, and the end-to-end CLI validator test. |

### Compatibility and deterministic behavior

- `TransitionLinkRecord` remains 96 bytes; its ABI, v1 decoding and v2 decoding were not
  changed by this remediation.
- DATASETv2 frame magic/version and the 1 MiB frame limit remain unchanged. The training
  sample fixed payload is now 164 bytes to preserve the additional 64-bit event tick;
  old 156-byte sample payloads are not accepted as the new complete sample shape. This
  is a compatibility point for the independent re-auditor to review.
- The planner code and decision path were not changed.
- The canonical replay test processed 229 records and reported the same checksum with the
  route worker disabled and enabled: `fa1cec27bebf19f5`.
- Dataset integration inputs were synthetic. This does not establish correctness against
  a genuine game-generated training dataset.

## Exact implementation files

Dataset source/test files changed for this remediation:

- `integration/bridge/src/dataset/record.rs`
- `integration/bridge/src/dataset/matching.rs`
- `integration/bridge/src/dataset/cli.rs`
- `integration/bridge/src/dataset/crash_safe.rs`
- `integration/bridge/src/dataset/eligibility.rs` (outcome fixtures now carry the
  production-compatible digest)
- `integration/bridge/tests/dataset_cli.rs`

Documentation changed:

- `ROADMAP.md`
- `docs/phase7-stage3-step8b4-critical-remediation-followup.md`
- `docs/phase7-stage3-step8b4-critical-remediation-report.md` (this follow-up is linked
  from the historical implementation report)

No C++ ABI, game, planner, capture, or historical artifact file was changed by this
follow-up.

## Commands run and results

All commands ran from the repository root, offline.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | **Pass.** |
| `cargo test -p retrocycles-arena-bridge --offline dataset` | **Pass:** 90 dataset unit tests; 0 failed; CLI integration test 1 passed. |
| `cargo test -p retrocycles-arena-bridge --test dataset_cli --offline` | **Pass:** 1 end-to-end test; valid dataset accepted, corrupted/inconsistent/truncated datasets rejected by the executable. |
| `cargo test --workspace --offline` | **Pass.** |
| `cargo test --workspace --release --offline` | **Pass.** |
| `cargo test -p retrocycles-arena-bridge --offline` | **Pass:** bridge library suite 399 passed, 26 ignored; CLI integration 1 passed. |
| `cargo test -p retrocycles-arena-bridge --release --offline` | **Pass:** bridge library suite 399 passed, 26 ignored; CLI integration 1 passed. |
| `cargo build --workspace --offline` | **Pass.** |
| `cargo build --workspace --release --offline` | **Pass.** |
| `cargo build -p retrocycles-arena-bridge --offline` | **Pass.** |
| `cargo build -p retrocycles-arena-bridge --release --offline` | **Pass.** |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | **Pass:** 399 passed, 26 ignored; CLI integration 1 passed. |
| `cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | **Pass.** |
| `cargo test -p retrocycles-arena-bridge --offline transition_link_record_is_96_bytes` | **Pass.** |
| `cargo test -p retrocycles-arena-bridge --offline v1_decode` | **Pass:** four v1 compatibility tests. |
| `cargo test -p retrocycles-arena-bridge --offline v2_decode` | **Pass:** four v2 compatibility tests. |
| `STAGE6_REPLAY_FILE=artifacts/phase3a-live-profile/var/arena-shadow.csv.replay cargo test -p retrocycles-arena-bridge --lib --release --offline canonical_planner_replay_unchanged_with_route_worker -- --ignored --nocapture` | **Pass:** 229 replay records; checksum `fa1cec27bebf19f5`; enabled/disabled planner checksums equal. |
| `cargo clippy -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings` | **Fail, exit 101:** 224 lint errors promoted by `-D warnings`. |

### Clippy classification

The strict Clippy baseline captured before this follow-up and the final run both contain
224 diagnostics (62 library and 162 test-target findings in the previous audit's
classification). A normalized comparison by lint code, message and source file found
**zero introduced and zero removed findings**. Thus no new dataset Clippy finding was
introduced by this remediation. The existing lint set remains unresolved; it includes
dataset lints and unrelated bridge warnings. The diagnostics are lint findings under
`rustc 1.99.1`, not identified compiler errors or toolchain incompatibilities. No lint
was suppressed and no unrelated code was changed to force Clippy success.

## Remaining limitations and requested re-audit

1. Strict bridge Clippy remains failing with 224 baseline findings.
2. The additional sample field changes the fixed DATASETv2 sample payload length while
   retaining DATASETv2 framing/version. A fresh independent audit should determine
   whether the repository's dataset compatibility contract requires an explicit sample
   schema bump or a legacy decode path.
3. Validation tests use generated synthetic sources; no genuine live-game dataset was
   built or validated.
4. Matching and hashing are now checked at construction and decode time, but this report
   is not an independent verification of the production transition-link matching
   semantics.

**Decision:** implementation checks are complete, but Step 8B-4 remains **NOT ACCEPTED**.
Request a fresh independent source-code re-audit of the changed implementation. Do not
start RL training or Step 8C until that audit accepts the dataset.
