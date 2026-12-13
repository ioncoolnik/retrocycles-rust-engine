# Phase 7 Stage 3 Step 8D — Dataset validation suite

Date: 2026-12-11. **File-native validation implemented; full roadmap acceptance pending evidence that the DATASET format does not contain.** No training, game run, dataset migration, or Step 8E work occurred.

## Scope and implementation

The Step 8A roadmap defines Step 8D as schema, consistency, provenance, distribution, and isolation tests. Section 8.3 requires zero duplicates, schema violations, provenance gaps, session overlap, illegal actions except unknown source, and digest mismatches, plus **more than 100 samples per class (configurable)**. The existing independent `crash_safe::inspect_dataset` remains the single file-reading path. It checks canonical manifest fields/order/digest, independent frame and sample schema identifiers, chunk SHA-256, frame/payload bounds, count and byte reconciliation, duplicate sample identity, partial/unreferenced chunks, and sample integrity. `validate_dataset` remains the strict VERIFIED-only training-data gate. The writer retains its own VERIFIED-only check.

Step 8D extends each inspection row with the source action, terminal category, and outcome category. The new `dataset::validation::ValidationReport` aggregates only VERIFIED rows into action, outcome and terminal distributions; reports counts of VERIFIED, UNVERIFIABLE and INVALID rows; reports session and round balance; and retains at most 32 actionable row issues. All supported classes are reported with explicit zero counts. `missing_classes` lists supported classes with no observations. An absent field is different: action source is `MISSING_FROM_SAMPLE_SCHEMA`, not a fabricated `unknown` count.

`dataset validate <directory> --json [--min-class-samples N]` prints a versioned JSON report. The default minimum is 101, implementing the roadmap's `>100` threshold; `N` must be positive. The threshold is applied to the roadmap's three known action classes, five named outcome classes, and two known terminal classes. Unknown/other categories are reported but are not required classes. The command exits nonzero if file integrity or VERIFIED-only eligibility fails. Class coverage is reported separately: a valid small file is not corrupt merely because its classes are scarce. On a structural failure, `counts_complete=false`, coverage is `NOT_EVALUATED`, and `missing_classes=null`; zero placeholders are not presented as measurements. `training_readiness` remains `NOT_ESTABLISHED_WITHOUT_GENUINE_PROVENANCE`; the CLI does not certify a dataset as genuine. Plain `dataset validate` retains its existing strict sample/format validation interface.

The report labels manifest rejection counts `MANIFEST_ONLY`. The validator checks their arithmetic and canonical digest, but it cannot independently recover rejected upstream transitions from the dataset alone. It also labels native action legality `NOT_EVALUATED`, because neither the native legal-turn mask nor action source is in a DATASET sample. Per-session split membership is absent from the manifest, so split isolation is `NOT_EVALUATED`; the writer groups train, validation and test samples, but that implementation order is not an approved persisted split-membership contract. Genuine capture provenance is not established from a path or a self-reported manifest.

## Checks and reproducible commands

All commands ran at the repository root. Raw logs are in `artifacts/phase7-step8d-20261211/`.

| Check | Result |
|---|---|
| `cargo test -p retrocycles-arena-bridge --offline dataset --no-fail-fast` | Exit 0; final run 133 passed, 2 ignored; CLI integration 1 passed. |
| `cargo test -p retrocycles-arena-bridge --release --offline dataset --no-fail-fast` | Exit 0; final run 133 passed, 2 ignored; CLI integration 1 passed. |
| `cargo test --workspace --offline` | Exit 0; final bridge library 443 passed, 28 ignored; other workspace suites 42, 6, 7 and 6 passed; both integration tests passed. |
| `cargo test --workspace --release --offline` | One early run passed; two later parallel runs failed one existing route-recorder FFI queue timing assertion (439/440 and 442/443 bridge tests passed). The final `-- --test-threads=1` run exited 0: 443 bridge tests passed, 28 ignored; all other suites and integration tests passed. Both failed raw runs are retained. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --offline -- --test-threads=1` | Exit 0; 443 passed, 28 ignored; integration test passed before the final JSON status-label change. The final i686 release suite below includes that change. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline -- --test-threads=1` | Exit 0; final 443 passed, 28 ignored; integration test passed. |
| `cargo build --workspace --offline`; `cargo build --workspace --release --offline`; `cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | Exit 0 for each. |
| `cargo fmt --all -- --check` | Exit 0. |
| `git diff --check -- . ':(exclude)integration/original-source.patch'` | Exit 0. Full diff check still finds 10 trailing-whitespace lines in that pre-existing, untouched patch. |
| `cargo clippy --locked -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings` | Exit 101. The saved Step 8C baseline and current run each contain 176 error diagnostics. Comparison by lint identity and exact primary source spans finds 0 added and 0 removed. These warnings were not suppressed. |
| Canonical route-worker and opponent-worker replay tests, `STAGE6_REPLAY_FILE=artifacts/phase3a-live-profile/var/arena-shadow.csv.replay` | Exit 0 each; 229 records, checksum `fa1cec27bebf19f5` for baseline and enabled modes. |

The existing route-recorder test `e2e_successful_capture_via_ffi_shutdown_destroy_pair` failed twice in a full parallel release run when a submit returned 0 rather than 1. It passed alone and in the final serial full run. The test uses a capacity-one queue and a fixed 5 ms sleep between submissions. That is a credible scheduling sensitivity, not a proven causal diagnosis. Step 8D changed no route-recorder code.

## Dataset and class evidence

The repository search `rg --files -uu -g dataset-manifest-v2.txt -g '*.ds4v' -g '!target/**' -g '!upstream/**'` found **zero** candidate datasets. It does not establish what may exist outside this checkout. No provenance-backed training dataset was assessed; real-data class coverage and training readiness are **NOT EVALUATED**.

The synthetic CLI fixture contains three VERIFIED schema-2 samples from three sessions. Its JSON reports action right 3, outcome round_won 3, terminal 3, and zero for the other required classes; coverage fails the default 101-per-class threshold. This is a validator test, not real-world class evidence. A derived legacy fixture reports three UNVERIFIABLE rows and exits nonzero for verified training. Corrupt chunks and truncated samples likewise exit nonzero. PowerShell `ConvertFrom-Json` parsed the final CLI output and confirmed `status=VALID`, `verified=3`, `counts_complete=true`, and `class_coverage_status=FAIL` on the valid synthetic fixture.

## Synthetic release performance

An ignored benchmark built 10,000 unique, verified synthetic samples across two chunks (1,800,080 chunk bytes) before timing. Five repeated offline `ValidationReport::inspect` calls, including file reads, manifest/chunk/sample checks and distribution aggregation, took 92.938, 41.884, 38.262, 39.280 and 46.709 ms; median 41.884 ms, range 38.262–92.938 ms. The first run was notably slower. These are cached local-host measurements, not genuine dataset throughput, gameplay frame time or training speed. The inspector retains per-sample rows and duplicate keys in memory; its total memory use was not measured here.

## Step 8C acceptance checklist

| Criterion | Evidence | Status |
|---|---|---|
| Schema-2 sample encode/decode and integrity | Existing 164-byte round-trip and digest tests; current full suites | PASS |
| VERIFIED-only direct writer | Step 8C writer test and current full suites | PASS |
| Chunked output, manifest, deterministic writer/readback | Step 8C two-chunk test and current validator/CLI tests | PASS |
| Synthetic performance evidence | Five Step 8C release runs and five Step 8D validation runs | PASS, synthetic only |
| Required real class coverage and genuine provenance | No genuine dataset found in checkout | PENDING |

The roadmap publishes no separate formal Step 8C acceptance gate. Its functional serialization scope is verified, but formal dataset/training acceptance is **pending**. Step 8B-4 remains accepted; its historical 156-byte compatibility caveat remains.

## Step 8D acceptance and next work

**Step 8D is implemented for the file-native checks but is not fully accepted against all roadmap thresholds.** Real class coverage and genuine provenance were not measured. Native action legality and independent train/validation/test session isolation cannot be reconstructed from the current persisted sample/manifest fields. These must remain explicit evidence gaps rather than implicit passes. Strict Clippy remains nonzero on unchanged baseline diagnostics, and one unrelated parallel recorder test is scheduling sensitive. No RL training or Step 8E work began.

The next roadmap milestone after 8D is **Step 8E, CLI tooling** (`dataset_build`, `dataset_validate`, `dataset_inspect`). The existing `dataset` executable already has those subcommands; Step 8E has not been evaluated or started here. A training pipeline is outside that Step 8E definition. Dataset acceptance evidence and the missing isolation/legality validation contract remain open without silently changing the approved DATASET format.
