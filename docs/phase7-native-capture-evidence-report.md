# Phase 7 native capture evidence chain (2026-12-11)

## Status

**Implementation and offline checks passed; genuine gameplay evidence remains pending.** The isolated Win32 package starts at its menu and exits normally. No Local Game was played with this build, so recorder initialization during play, normal post-match flushing, and genuine DATASET construction are not verified. Phase 7's genuine-recording acceptance gate remains open.

## Chain and corrections

The native turn-application hook in `gCycleMovement.cpp` emits the applied action, not a planner proposal. The Rust bridge binds the route, transition, outcome, and transition-link recorders to one measured `CaptureStart` session. The native outcome hooks in `gCycle.cpp`, `gCycleMovement.cpp`, and `gGame.cpp` pass an event to both the outcome recorder and the bounded link cache. Normal game shutdown finishes route, transition, outcome, then link recording. The link finish reads persisted outcome chunks and a fully reconciled route sequence, checks exact session/generation/round/tick/player identity, and grants `verified=1` only for one matching valid outcome with matching canonical digest and both observation digests. Missing, duplicate, mismatched, or incomplete evidence stays unverified. Native collision notices without an executed turn no longer emit misleading transition links.

Each native stream now writes a versioned provenance sidecar and manifest after all admitted records were read back and no queue or write error occurred. Failed chunks retain their partial or final files for investigation; the stream does not publish a successful manifest. Normal sequential chunk rotation is recorded without a loss gap. Existing ABI layouts and chunk encodings were not changed. Route, transition, outcome, and link chunks have distinct extensions and can share `var/arena-route`.

The tracked `integration/original-source.patch` now includes the native turn/outcome hooks and all other currently overlaid upstream source edits. The prior patch bytes are preserved at `artifacts/phase7-native-original-source-patch-before-sync.patch`. `git apply --reverse --check` against the modified upstream checkout passed. `git apply --check` also passed on a separate directory populated with the seven relevant files from upstream `HEAD`. These checks establish patch applicability; a full clean-checkout integrated build has not been run.

## Package and executed checks

- Isolated package: `build/phase7-native-package-final2/` (136 files including manifest); executable SHA-256 **`E0A7E2A81E61491ECF8840CA273B08C06145D1C4C689F9B1A92ADC7697F18A99`**. `integration/validate_integrated_build.py` passed i386 PE imports, DLL/resource presence and bridge symbols; output is `artifacts/phase7-native-final2-package-validation.log`.
- `cargo build --manifest-path integration/bridge/Cargo.toml --release --target i686-pc-windows-gnu --lib --offline --locked` and `ninja -C build/phase7-final-native-check3` passed. The linker still prints the pre-existing nonfatal `.rsrc merge failure: multiple non-default manifests` warning. Build logs are `artifacts/phase7-native-final2-{rust,client}-build.log`.
- A menu-only isolated-profile smoke test stayed running for eight seconds, showed `Armagetron Advanced`, accepted a normal close, and exited 0. Raw result: `artifacts/phase7-native-final2-smoke-20261211-202259/smoke.json`. This checks startup only.
- Debug and release `cargo test --workspace --offline` passed after the native changes, including the shared-directory exact-link test and 257-record rotation test; logs are `artifacts/phase7-native-final2-{debug,release}-tests.log`.
- `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-msvc --release --offline --lib` passed **453 tests**, 28 ignored; log `artifacts/phase7-native-final2-msvc-tests.log`. `cargo fmt --all -- --check` and `git diff --check` excluding the pre-existing whitespace in `integration/original-source.patch` passed.
- Strict bridge Clippy remains baseline-blocked: the exact diagnostic comparison shows 159 current versus 176 saved baseline errors, **zero added** and 17 removed. See `artifacts/phase7-native-final2-clippy-diff.txt`. This does not count as a strict-Clippy pass.
- Canonical route-worker and opponent-worker replay on the 229-record planner input passed with unchanged decision checksum `fa1cec27bebf19f5`; logs are `artifacts/phase7-native-final2-{route,opponent}-replay.log`. The direct `shadow_replay` CLI reports a distinct checksum algorithm (`c95d4a0d564e7ec5`) for that same input and must not be compared as if it used the worker tests' checksum definition.

## Evidence limits

An outcome occurring many ticks after a turn cannot be assigned to that turn merely because the player and round match. The current exact-link rule intentionally leaves it unverified. A normal menu smoke produces no native recording; no genuine `TRANSL01`, `OUTCOMV01`, or verified DATASET from this build has been inspected. Recorded executable SHA-256 is capture metadata, not cryptographic authenticity; independently compare it with the package hash. Never treat synthetic tests or the old route-only capture as native action/outcome validation.

## One genuine operator run

Run in a normal PowerShell window from the repository root. Use a new profile path for every attempt and keep the package untouched:

```powershell
$package = (Resolve-Path 'build/phase7-native-package-final2').Path
$exe = Join-Path $package 'Retrocycles.exe'
if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne 'E0A7E2A81E61491ECF8840CA273B08C06145D1C4C689F9B1A92ADC7697F18A99') { throw 'Executable identity mismatch' }
$profile = Join-Path (Resolve-Path 'artifacts').Path ('phase7-genuine-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path (Join-Path $profile 'var') | Out-Null
@('FIRST_USE 0','LANGUAGE_FIRST American\ English','LANGUAGE_SECOND American\ English') | Set-Content -Encoding ascii (Join-Path $profile 'var/user.cfg')
$env:RETROCYCLES_ARENA_ROUTE_RECORD = '1'
$env:RETROCYCLES_ARENA_DIAGNOSTICS = '1'
$arguments = '--datadir "' + $package + '" --configdir "' + (Join-Path $package 'config') + '" --userdatadir "' + $profile + '"'
$game = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory $package -PassThru
"PID=$($game.Id) PROFILE=$profile"
```

Manually select **Play Game → Local Game**, perform at least one real turn and finish at least one round, then close the game normally. Do not force terminate. Preserve the whole profile. Expect `var/arena-capture.txt` and, beneath `var/arena-route`, `manifest-v1.csv`, `recorder-shutdown-v1.csv`, route provenance, `chunk-*.arnrou01`, plus transition/outcome/link manifests, provenance sidecars and their chunk files. Missing files, partial files, loss gaps, nonzero queue drops or write errors, session mismatches, or unverified transition links require investigation; do not build a verified training dataset from them. Run `route_sequence_check` on the route directory and each route chunk, inspect all four manifest/sidecar session IDs and hashes against the executable above, then use `dataset build <capture-directory> <new-output-directory> --seed 24229 --validate` followed by `dataset validate <new-output-directory> --json`. Keep source and output directories distinct. The dataset CLI must report verified samples and no invalid or unverifiable samples before training eligibility is considered; a game session may legitimately yield zero eligible samples.
