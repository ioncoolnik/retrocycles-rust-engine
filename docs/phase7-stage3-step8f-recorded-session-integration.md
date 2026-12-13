# Step 8F recorded-session integration

The Step 8A implementation table defines 8F as recorded session to dataset to
validation. The integration test starts from synthetic session records encoded
by the production TRANSL01 and OUTCOMV01 codecs. The dataset command discovers
and decodes the files, checks identities and record integrity, matches the
outcome and verifies its source digest, constructs an eligible sample, splits
by session, writes framed chunks and the manifest, and independently inspects
and validates the result.

The production codec exposed a source header regression. The recorder writes
TRANSL01 header version 1 and the builder previously decoded it using the
version-2-only dataset chunk parser. Source ingestion now uses the recorder
header decoder, checks the magic and supports source versions 1 and 2. Dataset
frame and sample identifiers are unchanged. Recognized partial source chunk
files now abort conversion before output is written.

The fixture proves preservation of session, episode, round, player and source
schema, and verifies transition tick 100, event tick 101, canonical event digest
and sample digest. Five runs compare deterministic chunk bytes and manifest
identity at the same input and output paths. The negative cases cover missing
or mismatched outcome evidence, bad ticks, duplicate transition keys and
outcomes, reversed tick bounds, damaged files, invalid session identity,
partial captures, and a blocked output path. Existing CLI integration tests
exercise corrupt manifests, INVALID records and inspection-only UNVERIFIABLE
legacy records.

The repository search found no TRANSL01 or OUTCOMV01 chunks. Capture-side
provenance is not attested by this test. The builder carries source identity and
digest linkage, but it does not authenticate recording sidecars or discover
every possible loss from the chunk files alone. The fixture also does not
simulate a process crash during an actual write. A partial input and a blocked
destination exercise different, observable failure paths.

Step 8E CLI functionality remains verified. Step 8D genuine provenance, real
class coverage, native legality and split isolation remain NOT EVALUATED.
Step 8F synthetic integration is implemented. Real-session integration remains
pending genuine source captures. The next roadmap milestone is 8G documentation.

## Verification

Logs are under `artifacts/phase7-step8f-20261211/`. The first focused and
workspace debug invocations exited 101 while compiling three assertions that
borrowed packed fields. Copying those fields to locals resolved the compiler
errors. The corrected focused run and workspace debug retry exited 0.

```powershell
cargo test -p retrocycles-arena-bridge --offline --test recorded_session_dataset --test dataset_cli -- --nocapture --test-threads=1
cargo test -p retrocycles-arena-bridge --release --offline --test recorded_session_dataset -- --nocapture --test-threads=1
cargo test --workspace --offline
cargo test --workspace --release --offline -- --test-threads=1
cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline -- --test-threads=1
cargo build -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline
cargo fmt --all -- --check
cargo clippy --locked -p retrocycles-arena-bridge --all-targets --offline --message-format=json -- -D warnings
$env:STAGE6_REPLAY_FILE=(Resolve-Path 'artifacts/phase3a-live-profile/var/arena-shadow.csv.replay').Path
cargo test -p retrocycles-arena-bridge --release --offline canonical_planner_replay_unchanged_with_route_worker -- --ignored --nocapture
cargo test -p retrocycles-arena-bridge --release --offline canonical_planner_checksum_unchanged_with_opponent_worker -- --ignored --nocapture
```

Synthetic release conversion times were 51.975, 51.410, 43.201, 36.429 and
45.144 ms. Median was 45.144 ms. Timing includes CLI startup, input reads,
matching, file writes and the build command's validation for three single-record
sessions. Fixture creation and the subsequent test assertions are outside the
timer. No genuine-session throughput was measured.

The workspace debug and release and i686 release suites each passed 443 bridge
unit tests with 28 ignored, three recorded-session integration tests and three
CLI integration tests. The i686 build and formatting passed. Strict Clippy
exited 101 with the same 176 diagnostics as Step 8E by lint code, message and
primary source text. Both canonical regression commands exited 0 with 229
records and checksum `fa1cec27bebf19f5`.
