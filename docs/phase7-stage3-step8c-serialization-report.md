# Phase 7 Stage 3 Step 8C — Sample Serialization

- **Date:** 2026-12-11
- **Status:** Roadmap serialization scope implemented and verified. A genuine training dataset has not been accepted; the roadmap does not publish separate Step 8C acceptance criteria.
- **Next roadmap step:** 8D, dataset validation suite.

## Scope and prerequisites

The only explicit Step 8C definition is the Step 8A implementation table:
`DATASETv2` encode/decode, chunked writes, and manifest. The accepted Step 8B-4 work
already provided the 164-byte current sample schema, explicit frame/schema dispatch,
16-byte DS4V framing, 40-byte chunk headers, the 1 MiB payload limit, manifest
serialization and digest, and independent dataset validation. This step did not add an
RL trainer or alter any dataset wire layout.

The final Step 8B-4 independent audit is **ACCEPTED** in
`docs/phase7-stage3-step8b4-final-independent-audit.md`. Current schema-2 records become
`VERIFIED` only after the matched event tick and canonical outcome digest pass. Legacy
schema-1 rows without the event tick are `UNVERIFIABLE` and cannot enter verified
training; readable integrity contradictions are `INVALID`. The CLI build path applies
eligibility rules, and `dataset build ... --validate` performs independent validation.

## Implementation

`integration/bridge/src/dataset/writer.rs` now checks `verification_state()` before
buffering a sample. An unverified, truncated, or digest-corrupt sample returns
`InvalidData` and does not increment writer counts. Test fixtures now include an actual
matched outcome event and digest. A new deterministic test writes 6,000 identical
verified samples to two isolated directories and compares both chunk files byte-for-byte.
The existing manifest carries the explicit frame/sample versions, split seed and ratios,
source sessions, chunk SHA-256 values, counts, byte totals, and canonical manifest digest.

No C++ gameplay, physics, control, planner, TRANSL01 ABI, DATASET frame, sample layout,
or replay encoding was changed. The source datasets, captures, and replays were not
overwritten.

## Verification

All commands ran from `C:\projects\retrocycles-rust-engine`; raw outputs are under
`artifacts/phase7-step8c-20261211/`.

| Command | Exit | Result |
|---|---:|---|
| `cargo test -p retrocycles-arena-bridge --offline dataset --no-fail-fast` | 0 | 125 passed, 1 ignored synthetic benchmark. |
| Same command with `--release` | 0 | 125 passed, 1 ignored. |
| `cargo test -p retrocycles-arena-bridge --test dataset_cli --offline` | 0 | 1 passed. |
| Same command with `--release` | 0 | 1 passed. |
| `cargo test -p retrocycles-arena-bridge --offline` | 0 | 435 passed, 27 ignored; CLI integration passed. |
| Same command with `--release` | 0 | 435 passed, 27 ignored; CLI integration passed. |
| `cargo test --workspace --offline` | 0 | All workspace targets passed; bridge 435 passed, 27 ignored. |
| `cargo test --workspace --release --offline` | 0 | All workspace targets passed; bridge 435 passed, 27 ignored. |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --offline` | 0 | 435 passed, 27 ignored. |
| Same command with `--release` | 0 | 435 passed, 27 ignored. |
| `cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline` | 0 | Build passed. |
| `cargo build --workspace --offline` and `cargo build --workspace --release --offline` | 0 each | Builds passed. |
| `cargo fmt --all -- --check` | 0 | Passed. |
| Two ignored canonical replay regressions with `STAGE6_REPLAY_FILE` set | 0 each | 229 records and checksum `fa1cec27bebf19f5` in both; opponent enabled/baseline match. |

After the final test-fixture cleanup, both focused writer suites passed again (7 tests
each). Strict Clippy with `-D warnings` exits 101 with 176 current diagnostics; none
are in `dataset/writer.rs`. Against the saved Step 8B-4 JSONL, normalized identities
and exact locations have zero additions and two removals each. The original historical
baseline is unavailable, so the remaining diagnostics are not all attributable.
`git diff --check` excluding the untouched, already-dirty
`integration/original-source.patch` passes. The full check still reports ten trailing
whitespace lines in that preserved patch.

## Synthetic release performance

An opt-in ignored test wrote and independently decoded 10,000 deterministic verified
samples per run, producing two chunks and 1,800,080 bytes each time. This includes two
40-byte chunk headers; each frame is 16 + 164 bytes. Five release runs produced:

| Run | Write, verify, sync (ms) | Read and validate (ms) |
|---:|---:|---:|
| 1 | 12.603 | 8.851 |
| 2 | 12.312 | 14.375 |
| 3 | 11.372 | 13.376 |
| 4 | 12.810 | 12.332 |
| 5 | 14.021 | 16.648 |
| Median | 12.603 | 13.376 |
| Range | 11.372–14.021 | 8.851–16.648 |

The fixture construction occurred before the timer. Write timing includes sample
verification, framing, chunk writes and file synchronization. Read timing includes file
reads, frame parsing and canonical sample validation. These are synthetic offline host
measurements with filesystem cache and scheduling variation. They are not game frame
times, real-capture throughput, training speed, or a dataset quality result.

## Acceptance and limits

The stated Step 8C serialization scope is implemented and its applicable functional
checks pass. The roadmap supplies no separate formal Step 8C acceptance checklist, so
formal acceptance is **pending** rather than inferred from passing tests. The broader
dataset acceptance thresholds in Step 8A Section 8.3, including real class coverage,
were not evaluated with a genuine dataset. No RL training ran.

Historical 156-byte compatibility remains unproven. Strict all-target Clippy remains
failing on documented diagnostics outside the Step 8C writer. Linux atomic no-replace
behavior was compile-checked in Step 8B-4 but has not been runtime-tested; it is not on
the Step 8C serialization path. The direct `DatasetWriter` produces chunks, while the
CLI builder supplies the manifest and validator; verified training must continue to use
the independent dataset validator. Step 8D is the next planned validation milestone.
