# Step 8B-4 — Final Targeted Remediation Report

- **Date:** 2026-12-10
- **Implementation status:** Three audit findings remediated and independently audited.
- **Independent audit:** Completed by a fresh reviewer; decision **ACCEPTED** for the three targeted correctness findings.
- **Step 8B-4:** **ACCEPTED** for this final remediation scope, subject to the limitations below.
- **RL training / Step 8C:** Blocked.

This report records the final targeted fixes and the evidence available from the current
working tree. It does not claim that the approved 156-byte policy contract is proven by
historical data. No original dataset, capture, or replay was edited.

## Findings addressed

### 1. DS4V frame reserved bytes

`integration/bridge/src/dataset/serialize.rs:61-78` now requires bytes 12 through 15
of the 16-byte frame envelope to be zero and returns `InvalidData` otherwise. The check
is performed by `FrameHeader::decode`, before the decoded frame can contribute a record.
Four individual tests mutate offsets 12, 13, 14, and 15; a separate test accepts all-zero
reserved bytes. The validator regression test confirms a frame with a nonzero reserved
byte is rejected for that reason before a sample is accepted.

### 2. Verification states and training eligibility

`integration/bridge/src/dataset/record.rs:52-60` defines the three explicit states and
allows only `Verified` into verified training. `inspect_legacy_sample` at lines 102-220
decodes the designated 156-byte policy layout without fabricating an event tick. A
structurally consistent legacy row lacking the event tick is `Unverifiable`; malformed
fields, contradictory payload/flags, or a digest mismatch are `Invalid`.

The current 164-byte schema uses `TrainingSample::inspect_canonical` at lines 545-566.
It reports structurally decodable integrity/consistency failures as `Invalid` and keeps
wrong-length records as parsing errors. `verification_state` at lines 758-767 returns
`Verified` only when the full canonical integrity validation succeeds and required
outcome, verified, and non-truncated flags are present. `integration/bridge/src/dataset/
eligibility.rs:118-126` independently rejects non-eligible verification states with
`InvalidSampleIntegrity`. The dataset inspection path exposes the row state and issue;
strict validation and migration do not admit invalid or unverifiable records.

Regression coverage includes legacy valid/unverifiable and digest-invalid transitions,
current verified/invalid transitions, inspection of a decodable invalid current record,
and exclusion from training and migration. Structural parse errors remain errors rather
than being relabeled `Unverifiable`.

### 3. Migration staging and cleanup

`integration/bridge/src/dataset/cli.rs:204-385` validates the source before staging,
refuses schema-1 migration without authoritative event-tick recovery, writes to a unique
adjacent staging directory using create-new files, flushes and synchronizes each file,
validates the completed staging dataset, and publishes only after validation. Publication
uses `rename_directory_no_replace` rather than a check-then-rename sequence: Windows calls
`MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`, Linux uses `rustix::fs::renameat_with`
with `RenameFlags::NOREPLACE`, and unsupported targets fail closed. This closes the race
where a destination could appear after the preflight check and be replaced by ordinary
rename semantics. Ordinary failure paths attempt cleanup; cleanup failure is returned as
an error containing the exact absolute leftover staging path. Failure injection is
compiled only under `cfg(test)`.

Failure tests cover staging creation, partial file write, flush, synchronization, final
publication, staging cleanup, and a destination created between preflight and publish.
The race test confirms the atomic operation fails with the raced-in empty destination and
source bytes preserved and staging cleaned. Static pre-existing destination tests remain
in place. Cleanup-failure coverage verifies the staging path remains and is reported.
These tests cover reported process-level failures; they do not establish power-loss or
filesystem-corruption guarantees.

## Files edited for this remediation

- `integration/bridge/src/dataset/serialize.rs`
- `integration/bridge/src/dataset/record.rs`
- `integration/bridge/src/dataset/eligibility.rs`
- `integration/bridge/src/dataset/crash_safe.rs`
- `integration/bridge/src/dataset/cli.rs`
- `integration/bridge/Cargo.toml` (target-specific no-replace publication dependencies)
- `Cargo.lock` (locked target-specific dependency graph; the lockfile was already dirty,
  so review its complete current content)
- `integration/bridge/src/route_provenance.rs` (test-only temporary-directory collision
  handling after the first i686 release run exposed a collision)
- `docs/phase7-stage3-step8b4-critical-remediation-report.md`
- `docs/phase7-stage3-step8b4-fresh-audit-package.md`
- This report.

The Rust dataset sources and most project files were already untracked or modified in
the working tree before this remediation. A Git-tracked historical diff for those files
is unavailable; the reviewer must inspect the complete current files. The existing dirty
`integration/original-source.patch` was preserved and not edited by this work.

## Verification results

All commands below ran from `C:\projects\retrocycles-rust-engine`; `--offline` was used.
Each command's raw output is preserved under
`artifacts/phase7-stage3-step8b4-final-remediation-20261210/`.

| Command | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge --offline dataset --no-fail-fast` | Pass after atomic publication fix: 123 dataset tests. |
| `cargo test -p retrocycles-arena-bridge --test dataset_cli --offline -- --nocapture` | Pass: 1 CLI integration test. |
| `cargo test -p retrocycles-arena-bridge --offline --release dataset --no-fail-fast` | Pass: 123 dataset tests. |
| `cargo test -p retrocycles-arena-bridge --test dataset_cli --release --offline -- --nocapture` | Pass: 1 CLI integration test. |
| `cargo test -p retrocycles-arena-bridge --offline` | Pass: 433 library tests, 26 ignored; CLI integration test passed. |
| `cargo test --workspace --offline` | Pass: all workspace targets; bridge 433 passed / 26 ignored; CLI and doctests passed. |
| `cargo test -p retrocycles-arena-bridge --release --offline` | Pass: 433 library tests, 26 ignored; CLI integration test passed. |
| `cargo test --workspace --release --offline` | Pass: all workspace targets; bridge 433 passed / 26 ignored; CLI and doctests passed. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --offline` | Pass: 433 library tests, 26 ignored; CLI integration test passed. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | Pass: 433 library tests, 26 ignored; CLI integration test passed. |
| `cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | Pass. |
| `cargo check -p retrocycles-arena-bridge --target x86_64-unknown-linux-gnu --offline` | Pass; Linux `NOREPLACE` branch compiled. Existing unrelated cfg-dependent warnings were emitted. |
| `cargo fmt --all -- --check` | Pass. |
| `git diff --check -- . ':(exclude)integration/original-source.patch'` | Pass. |
| `git diff --check` | Fails only on 10 trailing-whitespace lines already present in the dirty `integration/original-source.patch` (lines 164, 167, 174, 180, 188, 191, 203, 215, 228, 232). That user file was not changed to make the check pass. |

A final focused rerun after report updates used the `final-audit-*` logs in the same
artifact directory: focused dataset debug and release each passed 123 tests; dataset CLI
debug and release each passed its one integration test; `cargo fmt --all -- --check`
passed; full `git diff --check` reproduced only the ten preserved-patch whitespace
findings; the scoped check excluding that untouched patch passed.

After the first i686 release-suite attempt exposed a test-helper collision in
`route_provenance::tests::architecture_pair_mismatch_is_invalid_not_accepted`: its
timestamp/PID-based temporary directory already existed. The helper now adds a per-process
atomic sequence and retries `AlreadyExists`; a uniqueness regression test was added. The
isolated test and full i686 release suite passed after this fix. The subsequent
destination-publication race was separately reproduced and fixed with the atomic
no-replace primitive; the race regression passed in debug/release focused tests and in the
full bridge/workspace matrix. Raw results are retained
in `i686-release-tests.log`, `i686-provenance-isolated.log`, `i686-release-tests-rerun.log`,
and the final `racefix-i686-release-tests.log`. The final full rerun reports 433 bridge
unit tests passed (26 ignored) for both i686 configurations.

### Replay and ABI regression

With `STAGE6_REPLAY_FILE` set to
`artifacts/phase3a-live-profile/var/arena-shadow.csv.replay`, both ignored replay tests
passed:

- Route worker: 229 records, checksum `fa1cec27bebf19f5`.
- Opponent worker comparison: 229 records; baseline and enabled checksums both
  `fa1cec27bebf19f5`.

The full bridge and i686 suites also passed the TRANSL01 `96`-byte layout and v1/v2
decode tests. No changes were made to that ABI or its encoding.

The first replay invocation omitted `STAGE6_REPLAY_FILE` and failed with the test's
explicit `NotPresent` precondition; the corrected invocation above passed. Both logs are
preserved.

### Strict Clippy comparison

The final strict invocation was:

```powershell
cargo clippy -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings
```

It exits 101 with 178 diagnostics. The raw JSONL is
`artifacts/phase7-stage3-step8b4-final-remediation-20261210/clippy-final-cleaned.jsonl`.
The five edited dataset files and the test-only `route_provenance.rs` change have zero
current Clippy diagnostics.

The available comparison is
`artifacts/phase7-stage3-step8b4-legacy-dispatch-validation/20261210/clippy-final-after-tests.jsonl`:
224 diagnostics from rustc 1.99.1 / Clippy 0.1.99 under the same command and lint
flags. Set comparison by lint code, file, primary line, and message found zero new and 36
removed unique locations. Normalized set comparison by lint code, file, and message found
zero new and 13 removed unique identities. The diagnostic-occurrence count fell by 46,
from 224 to 178; this occurrence delta is not the number of unique identities or locations
removed. The original pre-implementation baseline JSONL is unavailable, so the remaining
178 findings cannot all be attributed as pre-existing relative to the original Step 8B-4
implementation. Comparison details are in `clippy-comparison.txt`.
The comparator's saved toolchain record pins rustc to the same version; it does not
separately record `cargo clippy --version`. The current Clippy version is saved locally,
but an identical Clippy binary version for the comparator cannot be independently
verified from that JSONL alone.

The independent reviewer also ran
`cargo clippy --locked -p retrocycles-arena-bridge --all-targets --message-format=short -- -D warnings`
(exit 1; the audit report records 126 denied diagnostics/errors). That command and output
format differ from the JSONL invocation above, so these counts are not a direct one-to-one
reconciliation. The reviewer found remaining lints in existing dataset modules outside
the targeted remediation files. Strict Clippy remains a failing project gate; the source
correctness audit accepted the three requested findings separately.

## Preserved facts and limits

- Frame format version 2 and sample schema versions 1/2 were not changed by this
  remediation.
- The 156-byte schema remains an approved project policy. Historical compatibility is
  unproven because no authoritative legacy reader or historical fixture is available.
- No original dataset, capture, or replay artifact was rewritten or migrated.
- The test-only uniqueness fix in `integration/bridge/src/route_provenance.rs` addresses
  the observed test temp-directory collision. The production migration publication helper
  is limited to preserving no-replace semantics atomically across supported Windows and
  Linux targets; unsupported targets fail closed.
- The current strict-Clippy gate still fails overall with 178 diagnostics. The five
  edited dataset files and the modified test-only `route_provenance.rs` have no current
  diagnostics. No lint was suppressed.
- No live game was launched; no RL training or Step 8C work was performed.
- The fresh reviewer independently accepted the three targeted correctness findings;
  see [`phase7-stage3-step8b4-final-independent-audit.md`](phase7-stage3-step8b4-final-independent-audit.md).
  This does not prove historical 156-byte compatibility, make strict Clippy pass, or
  establish power-loss durability or Linux runtime behavior.

## Independent audit completion

The requested fresh independent re-audit is complete. The reviewer inspected the actual
decoder, verification/training boundary, migration pipeline, and no-replace publication;
independently ran the focused dataset and CLI suites in debug/release, explicit reserved
byte and state tests, migration race/cleanup tests, and the 96-byte TRANSL01 v1/v2 tests.
The reviewer decision is **ACCEPTED** for the requested Step 8B-4 findings. The remaining
Clippy and platform/evidence limits are recorded above and in the audit report.
