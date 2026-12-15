# C01 native validation handoff (Windows)

Status: **Windows runtime acceptance PERFORMED 2026-12-14** on the operator's Windows machine at
`C:\rc-handoff-73fe`, fast-forwarded to `194de69bb2abce525c948502663b0eb667c2e675`, by the operator
(operator-reported: launcher exit 0; START → READY → CHILD_FINAL; DPAPI
`dpapi-current-user-session-v1`; evidence schema v2 with verified launcher receipt; native event
artifact decoded; verifier status VERIFIED with zero findings; 38 launcher and 57 verifier tests
passed). Phase 2A's one remaining gap is genuine **Job Object kill-on-close / orphan-process
runtime proof**. Dataset acceptance still has not passed; RL remains NOT READY until it does. A
passing preflight is a diagnostic gate, not dataset acceptance, and `capture_status=complete` is
not dataset acceptance. Sections below retain the original per-step commands as the record of what
was executed.

What the Linux side has already established (2026-12-13, re-measured on this exact tree):

| Check | Result |
| --- | --- |
| Bridge lib suite `cargo test -p retrocycles-arena-bridge --lib` | 514 passed, 0 failed, 27 ignored, exit 0 |
| Workspace suite `cargo test --workspace` | 581 passed, 0 failed, 27 ignored across 15 result blocks, exit 0 (per-target counts in `docs/phase7-rl-readiness-execution-checklist.md`) |
| `cargo fmt -p retrocycles-arena-bridge -- --check` | clean, exit 0 |
| C++ window/gate test (`cpp_tests/c01_measurement_window_test.cpp`) | passed, built with `-Wall -Wextra -Werror` |
| Host ABI probe against the real staticlib | layouts 80/16 bytes and every field offset as declared; export callable; left/right/cadence/centred semantics as expected |
| Patch reproducibility | all seven patches apply to a fresh extraction of the archive in the section 1 order and reproduce the final tree byte-for-byte (`diff -rq` clean apart from build outputs and two Linux audit-host shims) |
| Engine API contract | `gCycle::Act(uActionPlayer*, REAL)` at `upstream/armagetronad/src/tron/gCycle.h:308`; `eGameObject::se_turnLeft/se_turnRight` at `src/engine/eGameObject.h:106`; reason codes 6-9 are the only acting codes |

Not verifiable on Linux and therefore the purpose of this handoff: compiling `observation.cpp`
against the engine with i686 MinGW, linking the i686 GNU staticlib, and observing the live window
and steering counters in the game process.

## 1. Required source and patch files

Tree in use: the transfer source extracted from the archive with SHA-256
`A0D6B369504DC70EFED590E28B3F1090DA1200B143700D277C0B317E89554DB4`, plus the ten patches below.
The archive alone is not sufficient — the checkout carries capture work beyond
`integration/original-source.patch` (see `integration/BUILD-WINDOWS.md`), so the Windows machine
must be given the same tree, not just the archive.

Rows 1-9 apply to the extracted tree in this exact order. Rows 1-2 are sequential (the test patch
edits code the first one adds); row 4 edits the file row 3 creates, so **`c01-steering-module` must
be applied before `c01-steering-abi`** — the ABI patch's first hunk has no context to match without
it. Rows 1-5 and row 9 are required for the client build; rows 6-8 carry documentation, the Linux
headless build, the ML interface and the audit corrections, and are needed to reproduce the whole
validated tree. Row 9 ships in this repository at `integration/patches/`, so a machine that only
received the transfer set can still reproduce the tree.

Row 10 is the native integration. The archive already carries it inside
`upstream/armagetronad`, which ships no reset point, so row 9 is not applied to the extraction —
the tree is checked *against* it instead, by reversing it out of `upstream/armagetronad` with
`git apply -R --ignore-whitespace --check`. A clean reverse match means the archived native source
is pristine upstream `c8489cf5` plus that patch, in every file the patch declares.

| # | Patch | Build-required | SHA-256 |
| --- | --- | --- | --- |
| 1 | `patches/provenance-executable-machine.patch` | yes (`route_provenance.rs`) | `aea054d031de791783027bfac3a6104fef008055fd8875acb882e579d0ba68d6` |
| 2 | `patches/provenance-header-tests.patch` | yes (same file) | `acb8fdf7a0fff199b8dd0a8e7726bc1a638254a2cd74f51f48ccb7ba95a821cd` |
| 3 | `patches/c01-steering-module.patch` | yes (creates `c01_steering.rs`, wires `lib.rs`) | `5e1fca9a1cef47cc015d457fc6e7b5d1410032f71792f182fcb5814d247d4def` |
| 4 | `patches/c01-steering-abi.patch` | yes (ABI view, C header, static asserts) | `d33531b004f44fa7a785e6aaa6e2f29d3c4a2ab077b2efcc7e2d527286e5c216` |
| 5 | `patches/c01-measurement-window.patch` | yes (`observation.cpp`, window header, C++ test) | `cdc2df5b96e617b1f5caa03840543a9a3b0f81f975040eebd96eae025445fa7f` |
| 6 | `patches/c01-docs.patch` | no (docs only) | not pinnable — see the note below |
| 7 | `patches/phase7-headless-and-ml.patch` | no (docs, `integration/headless`, `integration/ml`, `integration/kaggle`) | not pinnable — see the note below |
| 8 | `patches/c01-audit-corrections.patch` | no (docs, one import block, notebook evidence) | not pinnable — see the note below |
| 9 | `integration/patches/c01-learned-seat-seam.patch` | yes (learned seat wiring, seat header, two native tests) | `9fe1bdd3f5ace5080e7c21357951d67936728e9a75c7d4d370b7e4c415e074fc` |
| 10 | `patches/c01-native-integration-reconstructed.patch` | yes — already inside the archive; verified by reverse check, not applied | `a328edf4f1c86f307c75f05dbd68a70afca8f9fa1925ae087ead7beeb7e071b2` |

Rows 6-8 are deliberately unpinned. `c01-docs.patch` contains this file,
`phase7-headless-and-ml.patch` contains the status documents and `c01-audit-corrections.patch`
contains all of them, so none of the three can carry its own digest without that digest becoming
wrong the moment the patch is written. Pin them from the file hashes instead: apply rows 6-8 and
check that the twelve file hashes below match. Those twelve values, with the rows 1-5, row 9 and row 10
patch hashes, are the gate.

Row 8 is the 2026-12-13 audit incremental patch: F1 reproducibility scoping, F2 notebook-execution
evidence and Gate I, F3 encoding, the E402 import cleanup, and this document's nine-patch flow. It
touches documentation, one import block and the recorded notebook evidence only — no compiled file,
so none of the rows 1-5 digests and none of the twelve file hashes below change besides the four row 9 adds. Apply it after row 7
to reach the validated tree exactly.

Row 10 is a reconstruction, not the original: it was rebuilt from pristine upstream `c8489cf5` to
reproduce the native integration the archive already contains, so it is named
`c01-native-integration-reconstructed.patch` and carries no claim of being the lost original. It
adds the preflight call at `src/tron/gGame.cpp:2960`, route-segment identity tracking in
`gParser`/`gWall`, the C01 steering wire and capture hooks, and 17 files in total. It applies to a
pristine `c8489cf5` checkout as well, which is how it is regenerated if that is ever needed.

```powershell
# from the extracted tree root, in order
foreach ($p in 'provenance-executable-machine','provenance-header-tests','c01-steering-module',
               'c01-steering-abi','c01-measurement-window','c01-docs','phase7-headless-and-ml',
               'c01-audit-corrections') {
    git apply --check "patches/$p.patch"; git apply "patches/$p.patch"
}
# row 9 ships with the repository, not with the transfer set
git apply --check "integration/patches/c01-learned-seat-seam.patch"
git apply "integration/patches/c01-learned-seat-seam.patch"
```

`patch -p1 < patches/<name>.patch` is the Linux-verified equivalent for rows 1-8 (all eight report
`rc=0`, 2026-12-13 run). Row 9 is checked and applied with `git apply` (rc=0 on the eight-patch tree,
2026-12-15); its Linux `patch -p1` path was not separately re-verified.
Without patch 3 the Rust crate never declares `mod c01_steering`, so `arena_c01_steering_decide`
is not compiled or exported and the client link fails on the `observation.cpp` call — a build that
somehow succeeds without it is not the validated build.

Row 9 is verified, not applied, because the archive already carries it:

```powershell
git -C upstream/armagetronad apply -R --ignore-whitespace --check patches/c01-native-integration-reconstructed.patch
```

`--ignore-whitespace` is required here, not cosmetic: the archive stores the upstream tree with
CRLF line endings while the patch is LF, so without it the reverse check fails on identical content.
The cost of that flag is that a whitespace-only difference inside a declared hunk is not detected;
every non-whitespace difference in those hunks is.

Files that must match these hashes before building — this is the gate that proves the Windows
machine is building the validated code:

| File | SHA-256 |
| --- | --- |
| `integration/bridge/src/observation.cpp` | `3add0fae868f9dc4aa56b592f24b4ead32c1eef4598d9cbd965abfe834f063df` |
| `integration/include/arena_observation.h` | `84b7a06ec42d199a857a1f8ff38caea5765536e53d7d471e3b561af7f3b72a45` |
| `integration/include/c01_measurement_window.hpp` | `bdcf061c672355cdff0c30723e5e3209829facb8b8fceb17a3fef707a2942ebc` |
| `integration/include/arena_engine_bridge.h` | `c235ff6eb9e72dc2e2bac9bda1c102a0075dd2363db912edf69dd685a70179ef` |
| `integration/include/arena_abi_assertions.hpp` | `3803c09c403729da8a53ee6cf6121c6732a8ebfd04e9f64ff1ddfae2529c822a` |
| `integration/bridge/src/c01_steering.rs` | `1dbe4a444c8a9b2a4ce5d328a92a809824ac3fffeaf0b3bf89660dd7c91e3809` |
| `integration/bridge/src/lib.rs` | `dc66f292714d494f22a743bb657759487164a67dccf25e5dbe40e574d89fbd62` |
| `integration/bridge/src/route_provenance.rs` | `8e547d59fd2625cad2dca1264ce4f9578466dd535ca88ae129d2e9b57ac3a8ae` |
| `integration/bridge/cpp_tests/c01_measurement_window_test.cpp` | `7d6f17b864435a2ed79f9aaab253300e6ac4105b5a8a05eca8b1c902d1b7d43e` |
| `integration/include/c01_learned_seat.h` | `ec5e6da1ee7824e432f9bdc4cfa90799b716230c19a16f1d60dc1318627af438` |
| `integration/bridge/cpp_tests/c01_learned_seat_test.cpp` | `4d9924c7890dd466b160d03a65077f3941a18eb51bf399276305533a4d425b47` |
| `integration/bridge/cpp_tests/c01_learned_seat_link_test.cpp` | `27531ca94d7e19d555f5871b720abfe6d8d8734b387975114203248b5753ef89` |

```powershell
Get-FileHash integration\bridge\src\observation.cpp, integration\include\c01_measurement_window.hpp -Algorithm SHA256
```

Toolchain prerequisites (unchanged, from `integration/BUILD-WINDOWS.md`): Python 3.9+, MSYS2
`mingw-w64-i686-gcc` (`C:/msys64/mingw32/bin`), Ninja, Rust with `i686-pc-windows-gnu`, pinned
`upstream/armagetronad` at `c8489cf5cf43316ec04b55cddb2cfe5165e02ba3`, `upstream/build-codeblocks`
at `c633fa6599c888d92156648a882d76f3ca15b610`, `upstream/winlibs` at
`d03e20bf8973a6cbd1e0ecb47dd8333c5614b139`, and `upstream/runtime`.

## 2. Exact build command

The archive's `upstream/armagetronad` already contains the native integration, and
`integration/original-source.patch` is stale — it ships inside the archive as already-applied, so
forward-applying it fails and it does not reproduce the preflight call. Do not apply it. Verify the
native state with the row 9 reverse check of section 1, then stage the bridge headers:

```powershell
git -C upstream/armagetronad apply -R --ignore-whitespace --check patches/c01-native-integration-reconstructed.patch
python -B integration/stage_bridge_headers.py --source upstream/armagetronad
```

Rebuild the security-critical Rust side (this is what makes the new ABI export real):

```powershell
rustup target add i686-pc-windows-gnu
cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --locked
```

Then the client:

```powershell
$mingw = "C:/msys64/mingw32/bin"
$env:PATH = "$mingw;$env:PATH"
$buildArgs = @(
    '--source', 'upstream/armagetronad'
    '--build', 'build/integrated-client'
    '--codeblocks', 'upstream/build-codeblocks'
    '--winlibs', 'upstream/winlibs'
    '--runtime', 'upstream/runtime'
    '--mingw', $mingw
    '--ninja', (Join-Path $mingw 'ninja.exe')
    '--output', 'Retrocycles.exe'
    '--overlay-source', 'upstream/armagetronad'
    '--overlay', 'src/engine/eGrid.cpp'
    '--overlay', 'src/tron/gGame.cpp'
    '--overlay', 'src/tron/gAIBase.cpp'
    '--overlay', 'src/tron/gCycle.cpp'
    '--overlay', 'src/tron/gCycleMovement.cpp'
    '--overlay', 'src/ui/uInput.cpp'
    '--include', 'integration/include'
    '--compile', 'integration/bridge/src/observation.cpp'
    '--define', 'HAVE_ARENA_ENGINE_BRIDGE=1'
    '--cxx-flag=-msse2', '--cxx-flag=-mfpmath=sse'
    '--link', 'target/i686-pc-windows-gnu/release/libretrocycles_arena_bridge.a'
    '--link-flag=-lwinmm', '--link-flag=-lgdiplus', '--link-flag=-luserenv'
    '--link-flag=-lws2_32', '--link-flag=-lntdll'
)
python integration/build_windows.py @buildArgs

python -B integration/capture_bridge_inventory.py `
    --build build/integrated-client `
    --ninja (Join-Path $mingw 'ninja.exe') `
    --exe build/integrated-client/Retrocycles.exe `
    --objdump (Join-Path $mingw 'objdump.exe') `
    --output build/integrated-client/bridge-source-inventory.json
```

Notes that matter for *this* change: `--include integration/include` is what resolves
`#include "c01_measurement_window.hpp"`, so the new header must be present at that exact path, and
`--compile integration/bridge/src/observation.cpp` must remain in the list. The C++ window test is
host-side only and is not part of the client build; it is compiled separately (see section 6).

Then package as usual:

```powershell
./integration/package_windows_preview.ps1 `
    -ClientExe build/integrated-client/Retrocycles.exe `
    -RuntimeRoot upstream/runtime `
    -OriginalSourceRoot upstream/armagetronad `
    -WinlibsRoot upstream/winlibs `
    -ThirdPartySourceRoot upstream/third-party/extracted `
    -OutputDirectory dist
```

## 3. Required environment variables

| Variable | Value | Purpose |
| --- | --- | --- |
| `RETROCYCLES_ARENA_STEERING` | `1` (or `on`/`enabled`/`positive`) | Positive control: window opens, decisions issued, fresh turns act |
| `RETROCYCLES_ARENA_STEERING` | `negative-control` | Negative control: window opens, no decide call, no act |
| `RETROCYCLES_ARENA_STEERING` | unset | Regression control: the C01 block is skipped entirely, behaviour identical to the pre-change client |

`RETROCYCLES_ARENA_ROUTE_RECORD=0`, `RETROCYCLES_ARENA_DIAGNOSTICS=1`,
`RETROCYCLES_ARENA_PREFLIGHT=1`, `RETROCYCLES_ARENA_BENCH_SECONDS=300` and
`RETROCYCLES_ARENA_BENCH_MODE=capture-only` are set by the preflight script itself and restored
afterwards. `RETROCYCLES_ARENA_STEERING` is **not** in that restore list, so export it in the same
PowerShell session before invoking the script and the game inherits it:

```powershell
$env:RETROCYCLES_ARENA_STEERING = '1'
./integration/run_c01_local_game_preflight.ps1 `
    -Package 'dist' -ExpectedExecutableSha256 '<SHA-256 of Retrocycles.exe>'
```

Silence is not success: the variable is read once per process, its invalid values fall back to
`0` (disabled), and nothing in the summary reports the steering mode. Confirm the mode in the
process (section 5) rather than from the absence of a crash.

## 4. Expected positive-control results

Prerequisite: the 300-second window requires manual **Play Game → Local Game** play with the
packaged 40-gon autoexec, then a normal close. Recording is off; no `arena-route` directory may
appear.

| Observation | Expected |
| --- | --- |
| `arena_c01_steering_mode_value()` | `1` |
| `arena_c01_measurement_window_open()` | `1` after the first valid sample, `0` before it |
| `arena_c01_decisions_taken()` | `> 0`, one per sampled step after the cadence gate |
| `arena_c01_turns_issued()` | `> 0` and `<= decisions_taken` |
| Applied turns | only reasons 6-9; reason 5 (hysteresis hold) never acts; cadence never acts |
| `route_preflight_samples` | `>= 100` |
| `benchmark_window_s` | `>= 299` |
| `route_preflight_local_missing`, `..._rim_unverified`, `..._invalid` | `0` each |
| `route_preflight_status` | `pass` |
| `route_preflight_rim_edges_min`/`..._max`, `..._vertices_min`/`..._max` | `40` in both min and max for edges and vertices |
| `route_preflight_local_marker_one` | equals `route_preflight_samples`; `..._marker_zero` and `..._marker_multiple` are `0` |
| `route_preflight_local_reason_*` (all five summed) | equals `route_preflight_samples` |
| `route_preflight_rim_reason_*` (all nine summed) | equals `route_preflight_samples`; `route_preflight_rim_reason_none` equals `route_preflight_samples` |
| Map identity | `route_preflight_map_identity_seen=1`, `..._map_requested` and `..._map_effective` both `C01/polygon/regular/40-gon-closed-1.0.aamap.xml`, `..._map_fallback=0` |
| `route_preflight_geometry_changed_samples` | `0`, and `arena-preflight-geometry.csv` row count equals `route_preflight_geometry_snapshot_edges` |
| Preflight script exit | `PREFLIGHT=PASS` |

The discriminating requirement is that the cycle survives the whole window while steering: if the
cycle dies, `local_marker_one` falls below the sample count and the preflight throws. That is a
**FAIL** to be reported with its log, not a run to repeat until it passes.

## 5. Expected negative-control results

Same package, same command, `$env:RETROCYCLES_ARENA_STEERING = 'negative-control'`.

| Observation | Expected |
| --- | --- |
| `arena_c01_steering_mode_value()` | `2` |
| `arena_c01_measurement_window_open()` | `1` — the window still opens and resets per session |
| `arena_c01_decisions_taken()` | `0` — `steering_act_allowed` requires mode 1, so `arena_c01_steering_decide` is never called |
| `arena_c01_turns_issued()` | `0` |

Predicted preflight outcome: most likely **not** `pass`, because with no steering the cycle follows
its original straight path, which is the failure this change exists to remove. Both outcomes are
informative and must be reported as observed:

- Preflight fails while the counters are `0/0` — the control worked; it reproduces the pre-change behaviour and the preflight discriminates.
- Preflight passes while the counters are `0/0` — the control worked, but the preflight does **not** discriminate steering from no steering. Record that, and treat the counter values, not the preflight verdict, as the steering evidence.

Either way a negative-control pass is never evidence for C01.

Reading the counters requires no code change: the accessors are exported `extern "C"` symbols, so
`objdump -t` proves they are linked, and gdb can evaluate them in the paused process:

```powershell
& "$mingw/objdump.exe" -t build/integrated-client/Retrocycles.exe |
    Select-String 'arena_c01_steering_decide|arena_c01_turns_issued|arena_c01_measurement_window_open|arena_c01_decisions_taken'
# with the game running under gdb:
#   p (unsigned int)arena_c01_steering_mode_value()
#   p (unsigned long long)arena_c01_turns_issued()
```

If gdb cannot call functions in this build, say so and fall back to the behavioural criteria; do not
report counter values that were not read from the process.

## 6. Required logs and hashes

Keep one directory per run; never reuse a profile (the script refuses to).

| Artifact | Where |
| --- | --- |
| Build log of `build_windows.py` | `build/integrated-client/` build output, full stdout |
| Bridge source inventory | `build/integrated-client/bridge-source-inventory.json` |
| Executable hash | `Get-FileHash build/integrated-client/Retrocycles.exe -Algorithm SHA256` — also the value passed to `-ExpectedExecutableSha256` |
| Client links the ABI export | `objdump -t` grep for `arena_c01_steering_decide`, `arena_c01_turns_issued`, `arena_c01_measurement_window_open` |
| Preflight summary | `artifacts/c01-workload-preflight-<stamp>/var/arena-capture.txt` |
| Preflight geometry | `artifacts/c01-workload-preflight-<stamp>/var/arena-preflight-geometry.csv` |
| Script transcript | console output incl. `PREFLIGHT=PASS`, or the full `throw` text on failure |
| C++ window test | `g++ -std=c++11 -Wall -Wextra -Werror -I integration/include integration/bridge/cpp_tests/c01_measurement_window_test.cpp -o cpp-window-test` then `./cpp-window-test` → `c01 measurement window tests passed` |
| ABI layout probe | rebuild with the target's headers and run; expect the 80/16-byte layouts and the left/right/cadence/centred semantics |

Report each of these with the hash of the executable it belongs to, and state which run (positive,
negative, regression) produced it.

## 7. Pass/fail criteria

C01 native validation **passes** only if all of the following hold, each with the log above:

1. All twelve file hashes in section 1 match; rows 1-5, row 9 and row 10 are present with their patch hashes,
   rows 1-5 applied in the section 1 order for the build; rows 6-8 are present and apply cleanly
   (`git apply --check` for each), verified by those same twelve file hashes rather than by a digest;
   row 9's reverse check against `upstream/armagetronad` reports `rc=0`.
2. `cargo build ... --target i686-pc-windows-gnu --locked` succeeds with no warnings promoted to errors and no unresolved symbols at link.
3. `build_windows.py` completes and `Retrocycles.exe` is produced; `objdump -t` shows `arena_c01_steering_decide`, `arena_c01_measurement_window_open`, `arena_c01_decisions_taken` and `arena_c01_turns_issued`.
4. C++ window/gate test passes and the ABI probe reports the declared layouts.
5. Positive control: preflight `PREFLIGHT=PASS` with `samples>=100`, `benchmark_window_s>=299`, `local_missing == rim_unverified == invalid == 0`, `rim_edges_min == rim_edges_max == rim_vertices_min == rim_vertices_max == 40`, `local_marker_one == samples` with `local_marker_zero == local_marker_multiple == 0`, `rim_reason_none == samples`, every `local_reason_*` sum and every `rim_reason_*` sum equal to `samples`, `geometry_changed_samples == 0`, the geometry CSV holding `geometry_snapshot_edges` rows, `map_requested`/`map_effective` both the 40-gon with `map_identity_seen=1` and `map_fallback=0`, no `arena-route` directory, and counters `mode=1`, `window_open=1`, `decisions>0`, `turns>0`, `turns<=decisions`.
6. Negative control: counters `mode=2`, `window_open=1`, `decisions=0`, `turns=0`; preflight outcome recorded as observed with its log.
7. Regression control with the variable unset: the client behaves as the pre-change client (no window, `mode=0`, `decisions=0`, `turns=0`), and the preflight summary is otherwise unchanged from the last accepted recording-disabled run.

Any of these **fails** C01 native validation for this build, with no exceptions: a local-marker miss
in the positive control, a non-zero rim or invalid count, a missing ABI symbol, a hash mismatch, a
counter relation violated, or a negative-control run reported as a C01 success.

Independent of all of the above: **C01 remains INCOMPLETE and RL remains NOT READY** until dataset
acceptance criteria are genuinely met on a full capture session. This handoff does not authorize a
Session-1 capture, and a passing preflight does not either.

## 8. Unattended validation script (2026-12-13 15:45 UTC, native check added 17:10 UTC)

`integration/c01-windows-validation.ps1` chains sections 1-7 into one run: tool check, archive
hash gate, fresh extraction, the eight root patches plus the row 9 learned-seat patch with
`git apply --check` before each apply, the row 10 native-integration reverse check, the twelve file
hashes of section 1, `cargo test -p retrocycles-arena-bridge --lib`, the capture test binaries
(`capture_launcher`, `capture_attestation`, both feature-gated), the capture verifier CLI with its
`--help` and empty-directory controls, the `i686-pc-windows-gnu` release build, the C++ window/gate
test and the two learned-seat seam tests (fake ABI, then linked against the real staticlib), `build_windows.py` with build provenance (executable SHA-256, source archive
SHA-256, UTC timestamp written to `exe-provenance.txt`), the bridge source inventory, the ABI symbol
check, packaging with a hash-equality check against the built executable, the positive and negative
controls of sections 5-6, and artifact preservation with per-file SHA-256s. It ends with a
`validation-summary.json` whose step list carries only PASS, FAIL, BLOCKED and NOT TESTED states,
and exits non-zero on any FAIL. Failures are recorded and stop the run; nothing is retried or
suppressed. Its MSYS2 root is not hardcoded: `-Mingw` defaults to empty and resolves from
`$env:MSYS2_ROOT`, then `<current directory>\build\msys64`, then `C:\msys64`, requiring
`ninja.exe`, `gcc.exe`, `g++.exe` and `objdump.exe`, and recording the resolved root as
`tool:msys2-root`.

```
powershell -ExecutionPolicy Bypass -File integration\c01-windows-validation.ps1 `
  -SourceArchive <path\to\retrocycles-source-audit.zip> `
  -ExpectedArchiveSha256 a0d6b369504dc70efed590e28b3f1090da1200b143700d277c0b317e89554db4
```

The two gameplay controls need a human at the client: the script prompts, the operator starts
Play Game > Local Game and plays until the client closes. That is the manual execution boundary;
everything before the first prompt is unattended.

Verification states for this script itself (2026-12-13, Linux workspace, no Windows host):

| Item | State | Evidence |
| --- | --- | --- |
| Static structure (braces, quotes, legal step states) | PASS | `82/82` braces, `176/176` parens, `27/27` brackets, ASCII-only, LF-only, no BOM, 382 lines; states = PASS/FAIL/NOT TESTED |
| PowerShell parse (PS 7.7.1 `Parser::ParseFile`) | PASS | 0 parse errors, 2265 tokens; language scan finds no PS 7-only syntax (`??`, `?.`, ternary, `&&`/`\|\|` chains, `-Parallel`, `utf8NoBOM`, `Join-Path` third argument) |
| Nine-patch chain on a fresh extraction of `a0d6b369…54db4` | PASS | `patch -p1 --fuzz=0` 8/8 rc=0; `git apply` check+apply 8/8 rc=0; `diff -r` between the two trees empty; 36/36 declared files identical |
| Row 9 reverse check on the archive's `upstream/armagetronad` | PASS | `git apply -R --ignore-whitespace --check` rc=0 |
| Row 9 fail-closed controls | PASS | pristine `c8489cf5` rc=1; content-tampered copy rc=1 (`src/tron/gGame.cpp:2948`); whitespace-only tamper rc=0 — the documented cost of `--ignore-whitespace` |
| Row 9 forward apply to pristine `c8489cf5` | PASS | `git apply --check` rc=0, apply rc=0; resulting content equals the archive's native tree (one warning: new blank line at EOF, produced by the archive's copy) |
| Twelve build-critical file hashes of section 1 on that extraction | PASS | all twelve match this section's table, `sha256sum -c` rc=0 (re-measured 2026-12-15 with the row 9 files) |
| Row 9 patch on the eight-patch tree | PASS | `git apply --check` rc=0, apply rc=0; the four files it writes equal the authored files byte-for-byte after LF normalisation; `c01_learned_seat_test.cpp` compiles and passes in the applied tree |
| Capture test binaries on this workspace | PASS | `cargo test -p retrocycles-arena-bridge --features c01-capture-launcher --test capture_launcher` → 33 passed, 0 failed, exit 0; `--features c01-capture-verify --test capture_attestation` → 57 passed, 0 failed, exit 0 (2026-12-15, Linux) |
| Capture verifier CLI | PASS | builds with `--features c01-capture-verify` (without it cargo exits 101); `--help` exit 0; empty capture directory exit 3 with `verdict: INCOMPLETE` |
| C++ learned-seat seam test (`c01_learned_seat_test.cpp`) | PASS | fake seat ABI; `g++ -std=c++11` and `-std=c++17`, `-Wall -Wextra -Werror`, run exit 0, "c01 learned seat tests passed" |
| C++ learned-seat link test against the real bridge library | PASS | links `libretrocycles_arena_bridge.a` (Linux: `-lpthread -ldl -lm`), run exit 0: "c01 learned seat link test passed" — open/mode/stats/close and the fallback paths agree with the Rust seat |
| `cargo fmt --all -- --check` | PASS | rc=0, rustfmt 1.11.0-stable |
| `cargo test -p retrocycles-arena-bridge --lib` on that extraction | PASS | 514 passed, 0 failed, 27 ignored (`TMPDIR=/dev/shm`); the same suite under `TMPDIR=/tmp` fails 2 `dataset::cli` migration tests on this workspace's 9p `/tmp` mount — also failing on the pristine unpatched source, so environmental, not a patch regression |
| C++ window/gate test (`c01_measurement_window_test.cpp`) | PASS | `g++ -std=c++11 -Wall -Wextra -Werror`, run exit 0, "c01 measurement window tests passed" |
| Documentation regression tests (`integration/docs/test_doc_claims.py`) | PASS | 9 passed, exit 0 |
| Script execution under PowerShell on Windows | NOT TESTED | no Windows host in this workspace |
| Native `build_windows.py` compile/link | NOT TESTED | Windows-only (32-bit MinGW, SDL/i686 toolchain) |
| Packaging, positive control, negative control | NOT TESTED | require the Windows client and a human player |

Every NOT TESTED row is exactly what running the script on the Windows machine settles.

## 9. Patch flow verification (nine-patch flow 2026-12-13, row 9 learned-seat patch 2026-12-15 UTC)

The flow above replaced the earlier eight-patch flow on 2026-12-13 after the native integration was
reconstructed. What changed:

- Row 9, `patches/c01-native-integration-reconstructed.patch` (69,979 bytes, SHA-256
  `a328edf4f1c86f307c75f05dbd68a70afca8f9fa1925ae087ead7beeb7e071b2`, 17 files, +1120/-25), is new.
  It is a reconstruction from pristine upstream `c8489cf5`, not the recovered original.
- Section 2 no longer applies `integration/original-source.patch`, which ships inside the archive
  already applied and cannot reproduce the preflight call. The script's old step for it is gone.
- Row 8, `patches/c01-audit-corrections.patch`, was regenerated in the same step to carry the
  nine-patch text of this document, the status documents and the headless README. It carries these
  documents, so it is unpinnable by design: its earlier revision was `7f556573…`, its eight
  non-document files are byte-identical to that revision, and it still applies with `patch -p1
  --fuzz=0` and `git apply` after rows 1-7. Pin it by the nine file hashes of section 1.
- The script (22,191 bytes, SHA-256
  `474da28309dc6b81e2263bc747d9541958c210d0a6d2f4d497337ab75c454032`, 382 lines) verifies the
  archived native state by reverse check and records it as the ninth patch, failing closed.

Row 9, `integration/patches/c01-learned-seat-seam.patch` (44,836 bytes, SHA-256
`9fe1bdd3f5ace5080e7c21357951d67936728e9a75c7d4d370b7e4c415e074fc`, 4 files, +991/-5), is new on
2026-12-15 and ships in this repository rather than in the transfer set. It wires the learned seat
into the client steering seam: `arena_c01::SeatWindow` in `integration/include/c01_learned_seat.h`
(open once per capture window, decide per frame, close on session reset, runtime mode switch,
fallback and fault accounting), the call site in `observation.cpp` that lets only a decision the
seat reports as the policy's steer the cycle, `RETROCYCLES_ARENA_SEAT_MODE` (planner/learned/auto,
auto by default) and the capture accessors the verifier reads. It also adds the two native tests
above. It applies to the eight-patch tree, and the `observation.cpp` hash in section 1 changes with
it — the old value `b7b5dc71…` belongs to the eight-patch tree.

Evidence recorded on this workspace for that flow is the table at the end of section 8. Everything
it marks NOT TESTED still needs the Windows machine; nothing in this document is a claim that a
native build, a live capture or C01 acceptance has happened.

## 10. Phase 2B recorder session and job containment (2026-12-14) — commands, not yet run here

Phase 2B adds the child-side recorder session (`recorder_session.rs`), its C ABI
(`recorder_ffi.rs`, `integration/include/c01_recorder_session.h`) and a scripted Windows proof of
the Phase 2A job-containment gap (`tests/capture_launcher.rs`,
`launcher_job_kills_a_child_that_never_receives_a_grant`). Nothing in this section has been
executed on Windows by the Linux side; it is the operator's next acceptance step.

From the Windows checkout, after fast-forwarding to the Phase 2B commit:

```powershell
# 1. Formatting and the Linux-compatible suites also run on Windows
cargo fmt --all -- --check
cargo build -p retrocycles-arena-bridge
cargo test -p retrocycles-arena-bridge --test recorder_session
cargo test -p retrocycles-arena-bridge --features c01-capture-launcher --test capture_launcher
cargo test -p retrocycles-arena-bridge --features c01-capture-verify --test capture_attestation

# 2. The containment proof on its own, with output kept for the record
cargo test -p retrocycles-arena-bridge --features c01-capture-launcher `
  --test capture_launcher containment::kill_on_close_ends_the_child_when_the_launcher_dies `
  -- --nocapture --test-threads=1
```

Acceptance for step 2: the test passes, no `c01-capture-test-child.exe` process survives the test
run (`Get-Process c01-capture-test-child -ErrorAction SilentlyContinue` prints nothing), and the
test does not report `still alive after the job handle was released`.

Acceptance for step 1: `recorder_session` reports 10 tests passed, `capture_launcher` 39 passed,
`capture_attestation` 57 passed, and formatting exits 0. A number lower than these means the
checkout is not at the Phase 2B commit.
