# Step 8B-4 — Fresh Independent Audit Package

- **Prepared:** 2026-12-10
- **Audit state:** Completed by a fresh reviewer.
- **Decision:** **ACCEPTED** for the three targeted correctness findings; see the final audit report.
- **Training / Step 8C:** Blocked.

This package was prepared for a reviewer who did not implement the current changes. It
identified source paths, evidence, reproduction commands, and audit questions. The
independent reviewer has completed the review and recorded the decision in the final audit
report; implementation tests remain supporting evidence, not the basis for independence.

## Scope files

Inspect the complete current versions of:

- `integration/bridge/src/dataset/record.rs`
- `integration/bridge/src/dataset/crash_safe.rs`
- `integration/bridge/src/dataset/manifest.rs`
- `integration/bridge/src/dataset/serialize.rs`
- `integration/bridge/src/dataset/chunk.rs`
- `integration/bridge/src/dataset/writer.rs`
- `integration/bridge/src/dataset/eligibility.rs`
- `integration/bridge/src/dataset/cli.rs`
- `integration/bridge/src/route_provenance.rs` (test-only temporary-directory uniqueness
  regression following an observed i686 test collision)
- `integration/bridge/src/bin/dataset.rs`
- `integration/bridge/tests/dataset_cli.rs`
- `docs/phase7-stage3-step8b5-dataset-format-normative-spec.md`
- `docs/phase7-stage3-step8b5-final-owner-approval.md`

The working tree contains extensive pre-existing uncommitted and untracked project work.
Do not reset, clean, or discard it. The implementation report identifies the narrower
files changed for this task.

## Independent review checklist

1. Confirm manifest dispatch reads both explicit fields and rejects missing, malformed,
   unsupported, duplicate, reordered, or contradictory identities before payload decode.
2. Confirm every frame uses DS4V frame version 2 and that sample payload length is checked
   only after manifest-selected schema dispatch.
3. Verify the 156-byte offsets against the approved policy and confirm the report does
   not represent this as proven historical behavior. Validate that legacy inspection
   preserves source-transition schema metadata, exposes no invented event tick, and
   cannot return `VERIFIED`.
4. Confirm schema 1 is rejected by verified training validation and cannot be written by
   the current dataset writer.
5. Verify schema-2 `canonical_deserialize` reconstructs the exact canonical outcome event,
   checks source `has_outcome`/verified state, compares digest, validates the separate
   outcome capture tick, verifies the sample link digest, and rejects truncated or
   malformed samples.
6. Confirm no reader or training entry point bypasses `validate_dataset` or the eligibility
   boundary. Search all `TrainingSample`, `canonical_deserialize`, and dataset-loader
   callers.
7. Exercise `dataset inspect`, `dataset validate`, and `dataset migrate` as child
   processes. Verify nonzero exits for corrupt inputs, schema-1 validation/migration,
   missing version fields, bad payload lengths, and inconsistent integrity metadata.
8. Verify schema-2 migration refuses existing destinations, preserves the source, stages
   beside the destination, validates before final publication, and uses atomic no-replace
   publication to close the destination-creation race. Windows uses `MoveFileExW` without
   replacement; Linux uses `renameat_with(NOREPLACE)`; unsupported targets fail closed.
   Reproduce the injected race test. Distinguish process failure cleanup from power-loss
   guarantees.
9. Reconfirm TRANSL01 remains 96 bytes and its v1/v2 decoding is unchanged.
10. Review all diffs and the Clippy comparison. A recoverable strict-Clippy JSONL with
    224 diagnostics is now available at
    `artifacts/phase7-stage3-step8b4-legacy-dispatch-validation/20261210/clippy-final-after-tests.jsonl`.
    It is an immediate pre-final-remediation comparator, not an original
    pre-implementation baseline. The original pre-implementation diagnostic JSONL remains
    unavailable.
11. Re-run the canonical replay checks and independently compare the record count and
    checksum.

## Reproduction commands

Run from `C:\projects\retrocycles-rust-engine`:

```powershell
cargo test -p retrocycles-arena-bridge --offline dataset --no-fail-fast
cargo test -p retrocycles-arena-bridge --offline --release dataset --no-fail-fast
cargo test -p retrocycles-arena-bridge --test dataset_cli --offline -- --nocapture
cargo test -p retrocycles-arena-bridge --test dataset_cli --release --offline -- --nocapture
cargo test -p retrocycles-arena-bridge --offline
cargo test -p retrocycles-arena-bridge --release --offline
cargo test --workspace --offline
cargo test --workspace --release --offline
cargo build --workspace --offline
cargo build --workspace --release --offline
cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --offline
cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline
cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline
cargo fmt --all -- --check
cargo clippy -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings
```

Canonical replay:

```powershell
$env:STAGE6_REPLAY_FILE = (Resolve-Path 'artifacts\phase3a-live-profile\var\arena-shadow.csv.replay').Path
cargo test -p retrocycles-arena-bridge --lib --release --offline canonical_planner_replay_unchanged_with_route_worker -- --ignored --nocapture
cargo test -p retrocycles-arena-bridge --lib --release --offline canonical_planner_checksum_unchanged_with_opponent_worker -- --ignored --nocapture
```

Expected replay evidence is 229 records and checksum
`fa1cec27bebf19f5`. The replay file is preserved at
`artifacts/phase3a-live-profile/var/arena-shadow.csv.replay`.

## Evidence inventory

- Implementation test/build results: `docs/phase7-stage3-step8b4-legacy-inspection-implementation.md`.
- Final Clippy JSONL: `artifacts/phase7-stage3-step8b4-legacy-dispatch-validation/20261210/clippy-final.jsonl`.
- Final post-test Clippy JSONL:
  `artifacts/phase7-stage3-step8b4-legacy-dispatch-validation/20261210/clippy-final-after-tests.jsonl`.
- Earlier diagnostic captures, preserved for comparison:
  - `artifacts/phase7-stage3-step8b4-legacy-dispatch-validation/20261210/clippy-current.jsonl`
  - `artifacts/phase7-stage3-step8b4-legacy-dispatch-validation/20261210/clippy-after-local-fixes.jsonl`
- Rust compiler identity: `artifacts/phase7-stage3-step8b4-legacy-dispatch-validation/20261210/rustc-version.txt`.
- Historical 156-byte fixtures: none found. The tests construct synthetic policy fixtures;
  do not treat them as historical evidence.
- Historical dataset directories: do not modify or retrofit any capture/dataset during
  audit.

## Required independent conclusion

The reviewer was required to produce a fresh audit decision of **ACCEPTED**,
**CONDITIONALLY ACCEPTED**, or **NOT ACCEPTED**, backed by independently reproduced
source inspection and tests. The completed report is
[`phase7-stage3-step8b4-final-independent-audit.md`](phase7-stage3-step8b4-final-independent-audit.md).

## Final targeted remediation evidence — 2026-12-10

The three findings from the previous audit now have targeted fixes in the current
working tree. The implementation summary and current test outcomes are in
[`phase7-stage3-step8b4-final-remediation-report.md`](phase7-stage3-step8b4-final-remediation-report.md).
The approved version contract remains unchanged. The 156-byte layout is still an
approved project-policy contract, not proven historical compatibility.

### Additional source review points

- Reserved bytes and per-byte regression tests:
  `integration/bridge/src/dataset/serialize.rs:61-78,194-227`.
- Explicit verification states and schema inspection:
  `integration/bridge/src/dataset/record.rs:52-220,545-566,758-767`.
- Training eligibility boundary:
  `integration/bridge/src/dataset/eligibility.rs:118-126`.
- Dataset schema dispatch and inspection state:
  `integration/bridge/src/dataset/crash_safe.rs:449-497`.
- Source validation, adjacent staging, staged validation, atomic no-replace publication,
  and cleanup error reporting: `integration/bridge/src/dataset/cli.rs:204-385`.
- Failure-injection tests, including the destination race:
  `integration/bridge/src/dataset/cli.rs:1312-1405`.
- The i686 temporary-directory regression:
  `integration/bridge/src/route_provenance.rs:566-605`.
- Validator regressions for invalid rows and reserved frame bytes:
  `integration/bridge/src/dataset/crash_safe.rs:1180-1317`.

### Final result logs

Post-race-fix raw logs are saved under
`artifacts/phase7-stage3-step8b4-final-remediation-20261210/`. Key files:

- `noreplace-focused-dataset-debug.log` and
  `noreplace-focused-dataset-release.log` (123 focused dataset tests each);
- final post-documentation focused reruns: `final-audit-focused-dataset-debug.log`,
  `final-audit-focused-dataset-release.log`, `final-audit-dataset-cli-debug.log`,
  `final-audit-dataset-cli-release.log`, and `final-audit-format-check.log`;
- `final-audit-git-diff-check.log` and
  `final-audit-git-diff-check-excluding-preserved-patch.log`;
- `racefix-dataset-cli-debug.log` and `racefix-dataset-cli-release.log`;
- `racefix-bridge-debug.log`, `racefix-bridge-release.log`;
- `racefix-workspace-debug.log`, `racefix-workspace-release.log`;
- `racefix-i686-debug-tests.log`, `racefix-i686-release-tests.log`,
  `racefix-i686-release-build.log`;
- `racefix-canonical-route-replay.log`, `racefix-canonical-opponent-replay.log`;
- `linux-atomic-publication-check.log` (Linux no-replace branch compiled);
- `clippy-final-cleaned.jsonl`, `clippy-comparison.txt`;
- `final-format-check.log`, `final-git-diff-check-full.log`,
  `final-git-diff-check-excluding-patch.log`.

The bridge/workspace debug and release runs passed; each bridge library run reports 433
passed and 26 ignored. The CLI integration test passed. i686 MSVC debug/release bridge
tests passed and the release bridge build passed. Both canonical replays report 229
records and `fa1cec27bebf19f5`; planner outputs match with the opponent worker enabled
and disabled.

Strict Clippy exits 101 with 178 diagnostic occurrences. The five edited dataset files
and the test-only `route_provenance.rs` change have zero current diagnostics. The
recoverable immediate comparator has 224 occurrences. Set comparison found zero new and
13 removed normalized identities, and zero new and 36 removed exact source locations; 46
is only the occurrence delta. The original pre-implementation JSONL is unavailable, so
the remaining findings cannot all be attributed as pre-existing. The comparator records
the same rustc version but not its Clippy executable version; identical Clippy binary
version is not independently verified.

The first i686 release-suite attempt exposed a temporary-directory collision in a test
helper. A per-process sequence and `AlreadyExists` retry plus regression test were added;
the final complete matrix passed. The initial canonical replay invocation omitted
`STAGE6_REPLAY_FILE`; the corrected invocations passed. Earlier failures remain in raw
logs. Full `git diff --check` reports only ten pre-existing trailing-whitespace lines in
the already-dirty `integration/original-source.patch`; the check excluding that untouched
file passes.

The dataset modules are untracked at the current Git HEAD, and much unrelated work is
already modified/untracked. Review the complete working tree, not just `git diff`. No
original dataset, capture, or replay was changed. The 156-byte schema remains policy
designated; historical compatibility is unproven. The fresh audit accepts the three
targeted correctness findings, with the scope and remaining limitations documented in
the audit report. Strict Clippy remains failing, and the audit does not certify full
power-loss durability or Linux runtime behavior.
