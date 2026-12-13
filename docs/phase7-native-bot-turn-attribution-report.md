# Phase 7 native bot turn attribution — 2026-12-12

Status: **capture-only attribution reproduced; verified action links pending**. No dataset was built or accepted.

## Execution path and correction

`gAIPlayer::Timestep` calls `Think`; `Think` reads live `gAISensor` and cycle state, selects `ThinkData.turn`, and calls `ActOnData`. `ActOnData` previously called `Object()->Turn(data.turn)` without a capture guard. The call reaches `gCycle::DoTurn` and `gCycleMovement::DoTurn`. If the turn is delayed, the native `pendingTurns` queue applies it later in `Timestep`. The actual executed-turn recorder is inside successful `gCycleMovement::DoTurn`; it does not record planner proposals. The unguarded native AI path therefore supplied source 255 and pre-observation tick zero, as seen in all six prior links.

The new guard in `upstream/armagetronad/src/tron/gAIBase.cpp` sets source 2 and the latest successfully admitted ABI v2 route observation key **at request time**. The existing per-cycle sidecar carries that key through delayed turns, without adding a conditional member to `gCycleMovement` or changing native turn logic. The bot's actual sensor reads are not identical to the sampled ABI v2 observation; the recorded key is contextual capture evidence. Missing source observations, absent players, queue-sidecar limits and ambiguous action keys remain unverified rather than guessed.

Changed: `upstream/armagetronad/src/tron/gAIBase.cpp`, `integration/original-source.patch`, `integration/BUILD-WINDOWS.md`, this report, the execution journal and readiness checklist. No original package or historical recording was overwritten. The source patch reverse-apply check passed.

## Candidate and automated validation

Isolated package: `build/phase7-native-bot-identity-package` (135 hashed payload files). Executable SHA-256: `8064F707A043648592060ABB4583BB449EB89C66C7C84B2C677A184F7EF02A2D`. `integration/build_windows.py` linked the i686 GNU client; `integration/validate_integrated_build.py` passed PE32, imports, resources and bridge-symbol checks. Raw outputs: `artifacts/phase7-native-bot-identity-build.log` and `artifacts/phase7-native-bot-identity-package-validation.json`.

Full workspace debug tests, full workspace release tests, i686 MSVC release bridge tests and formatting exited 0; see `artifacts/phase7-native-bot-identity-test-exits.txt` and adjacent logs. Canonical route and opponent replay tests each exited 0 with 229 records and checksum `fa1cec27bebf19f5` after setting `STAGE6_REPLAY_FILE` and `--ignored`; see `artifacts/phase7-native-bot-identity-replay-exits.txt`. Strict Clippy exited 101. Saved and current logs each contained 115 parsed test-target diagnostics with the same 29 file/lint pairs; this is not an exact line-by-line baseline proof. The pre-existing patch whitespace warnings under `git diff --check` remain.

## Genuine Local Game evidence

| Run | Profile | Route records/chunks | Native transitions/outcomes/links | Native bot turns with source tick and both digests | Verified links |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | `artifacts/phase7-native-bot-identity-live-20261212-103125` | 215 / 14 | 6 / 6 / 6 | 3 | 0 |
| 2 | `artifacts/phase7-native-bot-identity-live-20261212-103335` | 217 / 14 | 6 / 6 / 6 | 3 | 0 |

Both sessions used the same hashed candidate and fresh profiles. Both startup traces report successful begin/bind for all four recorders and completed first capture steps. The user played Local Game and closed both clients normally. Both route shutdown receipts report queue drain, joined worker, verified final chunk, complete manifest, zero drops, zero write errors and zero outstanding records. All 14 route chunks in each run passed `route_sequence_check` individually. The route checker still distinguishes geometrically incomplete observations from byte-level recording integrity.

The native transition, outcome and transition-link streams in each run independently passed header/length/count/FNV checksum, manifest row SHA-256, sidecar SHA-256, session ID and executable-hash reconciliation. Raw results: `artifacts/phase7-native-bot-identity-live-{1,2}-reconciliation.txt`. Session IDs are `1ae11b9c6e80efdb29180033bb417a12` and `18ddc5075f0fba9bf26549457cfdf896`. The pre-correction capture also passed this structural reconciliation, but its six links have zero digests.

In both new runs, the three actual bot turn records have action source 2; their link records have nonzero source and successor digests. Run 1 source ticks are 1631, 2523, 2653; run 2 source ticks are 1622, 2532, 2662. Source and execution ticks differ in five of six bot turns, demonstrating retained request-time context through delayed execution. The remaining three transitions per run are turn-zero end-of-round/session records with unknown source and no observation link. The raw per-record inventories are `artifacts/phase7-native-bot-identity-live-{1,2}-records.txt`.

**No action link is verified.** The current outcome matcher can attach a same-round event to a turn even when that event does not occur at the action tick or next tick. The strict promotion gate requires an exact event at the action tick or next tick and consequently rejects all six links in each run. In run 1, the event at tick 2523 is earlier than turns at 2531 and 2670, so its attached digest is not evidence of either turn's resulting outcome. This must remain unverified; broadening the promotion gate would weaken the identity contract. Native outcome records describe collisions, elimination and round outcomes, not a distinct verified result for every ordinary turn. A causally valid nonterminal outcome/evidence contract is still needed before verified training examples can be derived.

A third client was launched at `artifacts/phase7-native-bot-identity-live-20261212-103443` but remained at the menu without starting Local Game. It was closed by normal `CloseMainWindow`, exited, and is **not a capture**. Its profile and `artifacts/phase7-native-bot-identity-live-3-aborted.txt` are preserved.

## Decision and next work

The unguarded native bot call was a proven attribution gap, and the capture-only guard reproducibly corrects source and observation-key propagation. Full native action identity is **not verified** because outcome linkage remains causally insufficient. Do not build or accept an RL dataset from these sessions. Next, specify and implement an additive, causal nonterminal result relationship or narrow outcome association so no earlier round event can be attached to a later turn; test against actual persisted streams before another live capture. Preserve the current record formats and all raw captures.
