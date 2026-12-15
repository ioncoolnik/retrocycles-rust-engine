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

That acceptance belongs to the tree at `194de69b`. Since then the tree has moved to the ten-row
model (learned-seat row 9, native row 10 verified by reverse check), the C01 seam was compiled and
tested on Linux for the first time, and the package became this published tree (section 11). **No
Windows execution has been performed on this tree**, so its Windows acceptance status is
NOT TESTED.

What the Linux side has already established (2026-12-13, re-measured on this tree; the 2026-12-15
rows are in section 8):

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

Tree in use: the **published repository tree** as a source archive (zip). It contains the whole
validated tree — the crate, `integration/`, the docs, the patch set and the native engine at
`upstream/armagetronad` — so no patch is applied on the Windows machine and nothing has to be
reconstructed there. The archive's SHA-256 is stated in the transfer note that ships with it and is
passed to the validation script as `-ExpectedArchiveSha256`; the script refuses an archive that does
not match before it extracts anything.

The ten patches below therefore ship as **provenance, not as build inputs**. They are the record of
how this tree was reconstructed from the 2026-12-13 audit archive
(`A0D6B369504DC70EFED590E28B3F1090DA1200B143700D277C0B317E89554DB4`), and they are the only
material that reproduces it from that archive. Their ordering is: rows 1-2 sequential (the test patch
edits code the first one adds); row 4 edits the file row 3 creates, so **`c01-steering-module` must
be applied before `c01-steering-abi`** — the ABI patch's first hunk has no context to match without
it; row 9 must follow row 8, and on the pristine archive it cannot be applied at all, because it
assumes the learned-policy and capture commits that the audit archive predates (see section 9).
Rows 1-5 and row 9 are what the client build depends on; rows 6-8 carry documentation, the Linux
headless build, the ML interface and the audit corrections.

What the Windows machine must verify is therefore content, not application: the twelve file hashes
below, taken from the shipped tree, are the gate. Rehearsed on Linux on 2026-12-15: rows 1-8 apply
forward to a fresh extraction of the audit archive (`git apply --check` and `git apply` rc=0 for all
eight), and the shipped tree carries every row.

Row 10 is the native integration. The archive already carries it inside
`upstream/armagetronad`, which ships no reset point, so row 10 is not applied to the extraction —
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
| 9 | `integration/patches/c01-learned-seat-seam.patch` | provenance only on the shipped tree (9 files, 1316 insertions, 0 deletions: seat header, seam in `observation.cpp`, steering C ABI in `arena_engine_bridge.h`, size asserts, `lib.rs` export, three native tests) | `cede684c1f72ff84d2f46ada818fe26da49c59988bcceb749cfbb959ce77f6a8` |
| 10 | `patches/c01-native-integration-reconstructed.patch` | yes — already inside the archive; verified by reverse check, not applied | `a328edf4f1c86f307c75f05dbd68a70afca8f9fa1925ae087ead7beeb7e071b2` |

Rows 6-8 are deliberately unpinned. `c01-docs.patch` contains this file,
`phase7-headless-and-ml.patch` contains the status documents and `c01-audit-corrections.patch`
contains all of them, so none of the three can carry its own digest without that digest becoming
wrong the moment the patch is written. Pin them from the file hashes instead: on the shipped tree,
check that the twelve file hashes below match. Those twelve values, with the rows 1-5, row 9 and
row 10 patch hashes, are the gate.

Row 8 is the 2026-12-13 audit incremental patch: F1 reproducibility scoping, F2 notebook-execution
evidence and Gate I, F3 encoding, the E402 import cleanup, and this document's script flow. It
touches documentation, one import block and the recorded notebook evidence only — no compiled file,
so it changes none of the rows 1-5 digests and none of the twelve file hashes. Apply it after row 7
to reach the validated tree exactly.

Row 10 is a reconstruction, not the original: it was rebuilt from pristine upstream `c8489cf5` to
reproduce the native integration the archive already contains, so it is named
`c01-native-integration-reconstructed.patch` and carries no claim of being the lost original. It
adds the preflight call at `src/tron/gGame.cpp:2960`, route-segment identity tracking in
`gParser`/`gWall`, the C01 steering wire and capture hooks, and 17 files in total. It applies to a
pristine `c8489cf5` checkout as well, which is how it is regenerated if that is ever needed.

```powershell
# Reproduction against the 2026-12-13 audit archive (not needed on the shipped tree)
# from the extracted audit tree root, in order
foreach ($p in 'provenance-executable-machine','provenance-header-tests','c01-steering-module',
               'c01-steering-abi','c01-measurement-window','c01-docs','phase7-headless-and-ml',
               'c01-audit-corrections') {
    git apply --check "patches/$p.patch"; git apply "patches/$p.patch"
}
# rows 9 and 10 are already inside the shipped tree; see section 9
```

`patch -p1 < patches/<name>.patch` is the Linux-verified equivalent for rows 1-8 (all eight report
`rc=0`, 2026-12-13 run; `git apply` re-verified 2026-12-15 on a fresh extraction of the audit
archive, 8/8 `APPLIED`). Row 9 cannot follow them on that archive: it edits the learned-seat seam
of `observation.cpp` and the crate at the milestone head, and the audit archive predates the
learned-policy and capture commits it assumes. On the shipped tree none of this runs — the content
is already there and the twelve hashes below prove it.
Without patch 3 the Rust crate never declares `mod c01_steering`, so `arena_c01_steering_decide`
is not compiled or exported and the client link fails on the `observation.cpp` call — a build that
somehow succeeds without it is not the validated build.

Row 10 is verified, not applied, because the archive already carries it:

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
| `integration/bridge/src/observation.cpp` | `e12ef0b7882d6160962896e4d284f2623777406dbb9a8595b52aeb3f9ba4ae09` |
| `integration/include/arena_observation.h` | `84b7a06ec42d199a857a1f8ff38caea5765536e53d7d471e3b561af7f3b72a45` |
| `integration/include/c01_measurement_window.hpp` | `bdcf061c672355cdff0c30723e5e3209829facb8b8fceb17a3fef707a2942ebc` |
| `integration/include/arena_engine_bridge.h` | `7c517fe929ba64d6a908cd841a739130f537083f50aed251c6cf562f0130fade` |
| `integration/include/arena_abi_assertions.hpp` | `3803c09c403729da8a53ee6cf6121c6732a8ebfd04e9f64ff1ddfae2529c822a` |
| `integration/bridge/src/c01_steering.rs` | `1dbe4a444c8a9b2a4ce5d328a92a809824ac3fffeaf0b3bf89660dd7c91e3809` |
| `integration/bridge/src/lib.rs` | `b0afed373b3a39d3026eca5ec82402995915e8c467b07d65cef81ba3781ff776` |
| `integration/bridge/src/route_provenance.rs` | `265344ddae10303425543a937a8431c2fec282706199e848113f52d1d280dfef` |
| `integration/bridge/cpp_tests/c01_measurement_window_test.cpp` | `7d6f17b864435a2ed79f9aaab253300e6ac4105b5a8a05eca8b1c902d1b7d43e` |
| `integration/include/c01_learned_seat.h` | `82318f44e89168766489c053147399acd04e3cec57c106c518e1543ce354252f` |
| `integration/bridge/cpp_tests/c01_learned_seat_test.cpp` | `4d9924c7890dd466b160d03a65077f3941a18eb51bf399276305533a4d425b47` |
| `integration/bridge/cpp_tests/c01_learned_seat_link_test.cpp` | `27531ca94d7e19d555f5871b720abfe6d8d8734b387975114203248b5753ef89` |

These twelve values are identical to the pinned table in `integration/c01-windows-validation.ps1`
(`$fileHashes`), which compares a CRLF-normalised hash so an archive unpacked with Windows line
endings still matches; re-measured on the published tree 2026-12-15.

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
native state with the row 10 reverse check of section 1, then stage the bridge headers:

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

The packager stages the package in `dist/Retrocycles-Rust-Integration-Preview-eca770e-win32`
(and writes `dist/<PackageName>.zip`); `Retrocycles.exe` lives in the staged directory.
`licenses/SDL-1.2.14-LGPL-2.1.txt` is copied from `integration/licenses/SDL-1.2.14-COPYING.txt`,
which ships inside the repository and the acceptance archive with its provenance recorded in
`integration/licenses/SDL-1.2.14-PROVENANCE.txt`; the extracted SDL source tree is only used if
that file is missing. `-ThirdPartySourceRoot` is still required for the other six third-party
licenses (`SDL_image`, `SDL_mixer`, `libiconv`, `libxml2`, `zlib`, `jpeg`), which the archive
does not carry either.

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
    -Package 'dist/Retrocycles-Rust-Integration-Preview-eca770e-win32' -ExpectedExecutableSha256 '<SHA-256 of Retrocycles.exe>'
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

1. The archive matched `-ExpectedArchiveSha256`; all twelve file hashes in section 1 match the
   extracted tree; all nine patch rows and row 10 are present with their SHA-256 recorded in
   `patch-hashes.txt`; row 10's reverse check against `upstream/armagetronad` reports `rc=0`.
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
hash gate, fresh extraction, the nine patch rows recorded as provenance with their SHA-256 and an
apply-state classification (nothing is applied: the shipped tree already carries every row), the
row 10 native-integration reverse check, the twelve file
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
| Static structure (braces, quotes, legal step states) | PASS | `119/119` braces, `301/301` parens, `49/49` brackets, ASCII-only, LF-only, no BOM, 584 lines, 36,016 bytes; states = PASS/FAIL/NOT TESTED (2026-12-15, current file) |
| PowerShell parse (`Parser::ParseFile`) | NOT TESTED on the current file | the 2026-12-13 file parsed clean under PS 7.7.1 (0 errors, 2265 tokens); no `pwsh` exists in this workspace and step 3 was rewritten on 2026-12-15, so the parse has to be rerun on the Windows host |
| Patch rows 1-8 on a fresh extraction of `a0d6b369…54db4` | PASS | 2026-12-15 re-run: `git apply --check` + `git apply` 8/8 `APPLIED` on a fresh extraction (2,089 files); `patch -p1 --fuzz=0` 8/8 rc=0 on 2026-12-13 |
| Row 9 on the audit archive | BLOCKED by design | `git apply --check` rc=1 ("already exists in working directory", "patch does not apply"): row 9 edits the learned-seat seam and the crate at the milestone head, and the 2026-12-13 archive predates the learned-policy and capture commits. Its content ships inside the published tree instead |
| Row 9 patch against the milestone head | PASS | `git apply --check` rc=0; after applying, all nine files it writes are byte-identical to the authored files (`cmp`); run 2026-12-15 |
| Twelve build-critical file hashes of section 1 on the published tree | PASS | recomputed 2026-12-15 with `sha256sum`; identical to `$fileHashes` in the script and to the table above |
| Capture test binaries on this workspace | PASS | `cargo test -p retrocycles-arena-bridge --features c01-capture-launcher --test capture_launcher` → 33 passed, 0 failed, exit 0; `--features c01-capture-verify --test capture_attestation` → 57 passed, 0 failed, exit 0 (2026-12-15, Linux) |
| Capture verifier CLI | PASS | builds with `--features c01-capture-verify` (without it cargo exits 101); `--help` exit 0; empty capture directory exit 3 with `verdict: INCOMPLETE` |
| C++ learned-seat seam test (`c01_learned_seat_test.cpp`) | PASS | fake seat ABI; `g++ -std=c++11` and `-std=c++17`, `-Wall -Wextra -Werror`, run exit 0, "c01 learned seat tests passed" |
| C++ learned-seat link test against the real bridge library | PASS | links the release staticlib; 2026-12-15 run exit 0: "c01 learned seat link test passed" — model blob 48,672 bytes opens in auto mode, mismatched observation ABI refused with status 1 and planner retained, no-local-player falls back, invalid mode refused, corrupted model refused with status 3 and planner retained, closed and reopened cleanly |
| `cargo fmt --all -- --check` | PASS | rc=0, rustfmt 1.11.0-stable |
| `cargo test -p retrocycles-arena-bridge --lib` on the published tree | 504 passed, 17 failed, 27 ignored of 548 | 2026-12-15, `TMPDIR=/dev/shm`, `CARGO_TARGET_DIR=/tmp/rc05/target`; all 17 failure names are in `integration/rust-lib-known-failures.txt` and none is new. The two `dataset::cli::tests::migrate_*` entries in that list pass here and fail under `TMPDIR=/tmp` only, because `migrate_dataset` uses `rustix::fs::renameat_with(RENAME_EXCHANGE)` and this workspace's 9p `/tmp` mount returns EINVAL for it — a portability defect that predates this milestone and is left unchanged |
| Python ML suites (`test_native_sim.py`, `test_arena_env.py`, `test_rl_pipeline.py`) | PASS | 36 passed in 43.51 s, exit 0, against `build/headless/libc01sim.so` and the release cdylib |
| Phase-3 learned-seat gameplay validation (`phase3_seat_validation.py`) | PASS | exit 0, integration seeds 9401-9405, cycles 2-5: wins 5/5, 4/5, 5/5, 3/5 against the deterministic planner; enable → planner → restore differs by exactly the 91 overridden decisions; fallback clean (0 fallbacks, 0 enter/exit cycles); decision latency p50 69-93 µs, p95 ≤197 µs |
| C++ window/gate test (`c01_measurement_window_test.cpp`) | PASS | `g++ -std=c++11 -Wall -Wextra -Werror`, run exit 0, "c01 measurement window tests passed" |
| Documentation regression tests (`integration/docs/test_doc_claims.py`) | PASS | 9 passed, exit 0 |
| Script execution under PowerShell on Windows | NOT TESTED | no Windows host in this workspace |
| Native `build_windows.py` compile/link | NOT TESTED | Windows-only (32-bit MinGW, SDL/i686 toolchain) |
| Packaging, positive control, negative control | NOT TESTED | require the Windows client and a human player |

Every NOT TESTED row is exactly what running the script on the Windows machine settles.

## 9. Patch flow verification (nine-patch flow 2026-12-13, row 9 learned-seat patch 2026-12-15 UTC)

The flow above replaced the earlier eight-patch flow on 2026-12-13 after the native integration was
reconstructed. What changed:

- Row 10 (row 9 in that flow's numbering), `patches/c01-native-integration-reconstructed.patch` (69,979 bytes, SHA-256
  `a328edf4f1c86f307c75f05dbd68a70afca8f9fa1925ae087ead7beeb7e071b2`, 17 files, +1120/-25), is new.
  It is a reconstruction from pristine upstream `c8489cf5`, not the recovered original.
- Section 2 no longer applies `integration/original-source.patch`, which ships inside the archive
  already applied and cannot reproduce the preflight call. The script's old step for it is gone.
- Row 8, `patches/c01-audit-corrections.patch`, was regenerated in the same step to carry the
  nine-patch text of this document, the status documents and the headless README. It carries these
  documents, so it is unpinnable by design: its earlier revision was `7f556573…`, its eight
  non-document files are byte-identical to that revision, and it still applies with `patch -p1
  --fuzz=0` and `git apply` after rows 1-7. Pin it by the nine file hashes of section 1.
| The script (36,016 bytes, SHA-256
`a803239837e8e93054f3d481e080ec4075e3eb7294804eb1eb0a68ff504b644b`, 584 lines) verifies the
  archived native state by reverse check, records it as row 10, and now records the nine patch rows
  as provenance (SHA-256 plus an apply-state classification) because the shipped tree already
  carries them. It fails closed: a row that neither applies forward nor reverse-checks is reported,
  and the twelve file hashes are the gate.

Row 9, `integration/patches/c01-learned-seat-seam.patch` (58,886 bytes, SHA-256
`cede684c1f72ff84d2f46ada818fe26da49c59988bcceb749cfbb959ce77f6a8`, 9 files, +1316/-0), is new on
2026-12-15 and ships in this repository rather than in the transfer set. It wires the learned seat
into the client steering seam: `arena_c01::SeatWindow` in `integration/include/c01_learned_seat.h`
(open once per capture window, decide per frame, close on session reset, runtime mode switch,
fallback and fault accounting), the call site in `observation.cpp` that lets only a decision the
seat reports as the policy's steer the cycle, `RETROCYCLES_ARENA_SEAT_MODE` (planner/learned/auto,
auto by default), the capture accessors the verifier reads, the steering C ABI declarations in
`arena_engine_bridge.h` with their static size assertions, and the three native tests above.
It takes the tree at `48cd4a0` to the shipped tree: applying it reproduces all nine files
byte-for-byte. It does not apply to the audit archive, which lacks the learned-policy and capture
commits the seam calls into.

Compiling the seam for the first time on Linux, rather than hashing the patch file, found three
defects the Windows gate could never report, all fixed in this row:

1. `arena_engine_bridge.h` never declared the C01 steering C ABI (`ArenaSteeringInput`,
   `ArenaSteeringDecision`, `arena_c01_steering_decide`, its reason codes) that `observation.cpp`
   calls, so nothing could link. Declarations and their size assertions are now part of the row.
2. `observation.cpp` opened a second anonymous namespace at line 102 and did not close it, so the
   seam's telemetry block had internal linkage and the compiler discarded it — a client including
   `c01_learned_seat.h` got undefined references. The block is now at file scope and the symbols
   are exported.
3. The same file's planner counter was named `arena_capture_c01_learned_planner_turns` where the
   header contract says `arena_capture_c01_planner_turns`; the names now agree.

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

## 11. Acceptance package (2026-12-15)

The package is the published tree plus the transfer note. Its SHA-256 and size are stated in that
note rather than here, because a file cannot contain its own digest.

| Item | Path in the package | Identity |
|---|---|---|
| Source archive | `retrocycles-c01-acceptance-<commit12>.zip` | SHA-256 and size in the transfer note; passed as `-ExpectedArchiveSha256` |
| Validation script | `integration/c01-windows-validation.ps1` | 36,016 bytes, SHA-256 `a803239837e8e93054f3d481e080ec4075e3eb7294804eb1eb0a68ff504b644b`, 584 lines |
| Rows 1-8 | `patches/*.patch` | hashes in the section 1 table; provenance only on this tree |
| Row 9 | `integration/patches/c01-learned-seat-seam.patch` | 58,886 bytes, SHA-256 `cede684c1f72ff84d2f46ada818fe26da49c59988bcceb749cfbb959ce77f6a8` |
| Row 10 | `patches/c01-native-integration-reconstructed.patch` | 69,979 bytes, SHA-256 `a328edf4f1c86f307c75f05dbd68a70afca8f9fa1925ae087ead7beeb7e071b2` (section 1); already inside `upstream/armagetronad`, verified by reverse check |
| This handoff | `docs/c01-windows-validation-handoff.md` | — |

The archive carries the native engine at `upstream/armagetronad` (pristine `c8489cf5` plus row 10),
the Rust crate, `integration/`, the docs and the patch set. It excludes build products
(`target/`, `build/`) and contains no `.git`.

Operator steps:

```powershell
# 1. verify the transfer, then extract once into a fresh directory
Get-FileHash -Algorithm SHA256 C:\transfer\retrocycles-c01-acceptance-<commit12>.zip
# 2. run the gate (it extracts, hashes, builds and tests; it refuses to reuse a directory)
pwsh -File C:\transfer\pkg\integration\c01-windows-validation.ps1 `
     -SourceArchive C:\transfer\retrocycles-c01-acceptance-<commit12>.zip `
     -ExpectedArchiveSha256 <from the transfer note> `
     -PatchRoot C:\transfer\pkg\patches `
     -SkipLiveCapture
# 3. then the capture runs, which need a person at the client: rerun without -SkipLiveCapture
```

`-SkipLiveCapture` proves the build, the twelve file hashes, the row 10 reverse check, the suites
and the unattended preflight; the capture-window rows need a real session and cannot be signed off
by the script alone.

What the package can and cannot claim:

- Verified on Linux against this tree: bridge build with the C01 seam (`compile_failures=0`,
  `link_exit=0`), the three native seam tests, phase-3 seat validation on seeds 9401-9405, 36 Python
  ML tests, the bridge lib suite (at this commit 521 passed, 0 failed, 27 ignored — the earlier
  17 `dataset::cli::tests::migrate_*`/route failures were fixed by `executable_machine()` parsing
  ELF as well as PE), the twelve file hashes, and rows 1-8 applying to a fresh extraction of the
  audit archive.
- **Not verified anywhere yet:** the native Windows compile and link, the client steering gate, the
  measurement-window rows, the capture launcher/attestation rows, the live capture, and packaged
  gameplay. No Windows execution has happened for this tree, so Windows acceptance remains
  **NOT TESTED**.
- The in-engine steering apply is inert in the headless simulator: `c01_steering_apply` runs only
  after a local marker sample that the dedicated sim never produces. Seat behaviour is therefore
  evidenced by the seam tests and `phase3_seat_validation.py`, both of which drive the real C ABI;
  the engine's own gate can only be exercised in the Windows client.
- `integration/docs/test_doc_claims.py` passes 8 of its 9 checks on this tree. The remaining check
  reports a UTF-8 BOM in `docs/phase7-rl-readiness-execution-checklist.md`; that BOM predates this
  work and this workspace preserves it deliberately, so it is an open item for whoever finalises
  the tree, not a claim of a clean gate.
