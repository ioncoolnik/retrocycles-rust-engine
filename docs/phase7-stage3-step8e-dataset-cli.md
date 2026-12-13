# Phase 7 Stage 3 Step 8E — Dataset CLI

The roadmap’s build, validate and inspect operations are subcommands of the
existing `dataset` executable. Migration retains the existing verified schema-2
copy path. The commands use the approved DATASET format without a format revision.

```powershell
cargo build -p retrocycles-arena-bridge --release --bin dataset
./target/release/dataset --help
./target/release/dataset build "capture inputs" "prepared dataset" --seed 24229 --validate
./target/release/dataset inspect "prepared dataset"
./target/release/dataset validate "prepared dataset" --json --min-class-samples 101
./target/release/dataset migrate "prepared dataset" "verified copy"
```

Use `dataset help migrate` or `dataset migrate --help` for command help. Inspect
and validate read existing files. Inspect prints the manifest digest, frame and
sample schema versions, reconciled totals, and individual verification states.
Successful inspection means the files were readable through the inspection
contract. A readable record may still be INVALID or UNVERIFIABLE.

| Exit | Meaning |
|---:|---|
| 0 | Command completed, including help or successful validation. |
| 1 | Validation rejected the dataset, including missing required files, corrupt data, an empty dataset, or an experimental leaky split. |
| 2 | Invalid arguments, an operational error, or a failed build, inspect, or migration command. |

JSON validation writes one report object to stdout using Step 8D report version 1,
even when dataset validation fails. Read stderr for diagnostics and check the exit
code before using the report in automation. Class coverage is a separate report field.
Legacy UNVERIFIABLE and INVALID records fail verified dataset validation. Migration
requires a new destination and retains the source and any pre-existing destination.

The genuine dataset assessment from Step 8D still applies. Genuine class coverage,
provenance, native action legality and split isolation remain NOT EVALUATED.
Step 8C functional serialization checks passed. Formal dataset acceptance and full
Step 8D acceptance remain pending. The next roadmap milestone is Step 8F, recorded
session to dataset integration tests.

## Verification commands

Run from the repository root. Logs are under `artifacts/phase7-step8e-20261211/`.

```powershell
cargo test -p retrocycles-arena-bridge --offline --test dataset_cli
cargo test --workspace --offline -- --test-threads=1
cargo test --workspace --release --offline -- --test-threads=1
cargo test -p retrocycles-arena-bridge --offline -- --test-threads=1
cargo test -p retrocycles-arena-bridge --release --offline -- --test-threads=1
cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline -- --test-threads=1
cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline
cargo fmt --all -- --check
cargo clippy --locked -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings
$env:STAGE6_REPLAY_FILE=(Resolve-Path 'artifacts/phase3a-live-profile/var/arena-shadow.csv.replay').Path
cargo test -p retrocycles-arena-bridge --release --offline canonical_planner_replay_unchanged_with_route_worker -- --ignored --nocapture
cargo test -p retrocycles-arena-bridge --release --offline canonical_planner_checksum_unchanged_with_opponent_worker -- --ignored --nocapture
cargo test -p retrocycles-arena-bridge --release --offline synthetic_validation_report_benchmark -- --ignored --nocapture
```

## Regression results

The focused integration suite passed all three executable tests. The workspace
debug and release suites and the i686 MSVC release suite each passed 443 bridge
unit tests with 28 ignored and all three CLI tests. The i686 release build and
format check passed. Strict Clippy exited 101 with 176 diagnostics. Comparing
the diagnostic code, message and primary source text against the saved Step 8D
baseline found zero additions or removals. This comparison ignores line shifts.

The full suites used one test thread. Step 8D recorded a parallel-only failure
in the recorder FFI test that sleeps 5 ms between submissions to a capacity-one
queue. Its serial pass does not establish the exact cause of the prior failure.
The Step 8E changes leave recorder code untouched.

Both canonical replay regressions passed with 229 records and checksum
`fa1cec27bebf19f5`. The existing release validation benchmark processed
10,000 synthetic verified records in two chunks totaling 1,800,080 bytes.
Five report construction runs measured 99.051, 43.155, 35.651, 37.238 and
34.720 ms. The median was 37.238 ms. Timing includes file validation and
report aggregation, excluding CLI process startup and JSON formatting.
