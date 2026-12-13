# Native executed-action identity contract

Status: **implementation in progress**, 2026-12-12. This contract governs capture evidence only; it does not change movement, turns, collision, or planner decisions. Existing TRANSV01, TRANSL01, OUTCOMV01 and ARNROU01 files retain their bytes and meanings. Older incomplete captures remain diagnostic evidence.

## Causal events

1. Input or native AI may *request* a turn. `uInput.cpp::uBindPlayer::DoActivate` and `gCycle.cpp` supply a call-context source. A request can be queued in `gCycleMovement::pendingTurns`; it is not yet an executed action.
2. `gCycleMovement::DoTurn` returns true only after the native turn state changes. Its hook records the actual executed direction. Delayed turns execute from `Timestep` after the original request guard expires. A parallel diagnostic metadata queue must follow exactly the same append, cancel and pop operations as `pendingTurns`; divergence makes source and predecessor unknown, never guessed from player type.
3. `observation.cpp::arena_capture_step` increments the simulation capture tick on each step but only materializes an ABI v2 observation at its sampling cadence. The source observation identity is the last successfully admitted observation **at the time the turn was requested**, not an inferred observation at the later action tick. Its tick and generation must travel with the request, including through a delayed turn. A zero tick means unavailable. The executed action has a separate current generation/round/tick. If generations differ or the source sample is absent, the link remains unverified.
4. ARNROU01 canonical payload digests are computed only from persisted, readback-verified observations. A source tick supplied by C++ is a key, not a digest or proof of persistence. The successor is the first subsequently persisted observation in the same generation and round containing the same player, within the documented bounded tick gap. Missing, duplicate, ambiguous or out-of-order candidates do not verify.
5. A matching outcome must come from a persisted OUTCOMV01 event with the same measured session and exact event identity. An outcome's event tick remains distinct from the transition execution tick. Outcome presence alone cannot verify a link.

## Key and uniqueness

The capture key is `(session_id, generation, round_number, action_execution_tick, player_id)`, plus a monotonically increasing diagnostic execution sequence where it is carried. Since the existing 96-byte TRANSL01 record has no sequence field, two actions sharing this tuple are **ambiguous and both unverified**. Neither file order nor the selected/proposed turn resolves that ambiguity. A future additive schema would be required to verify both in that case; existing ABI fields must not be silently repurposed. `pre_action_tick` in newly captured transition/link records identifies the recorded source observation; `capture_tick` identifies execution; `post_action_tick` identifies the later observation. Older records with `pre_action_tick == capture_tick` are not automatically promoted without persisted evidence and unique causal matching.

## Verification gates

The recorder must be complete, with exact conservation and no loss gaps, write failures, partial files or ambiguous provenance. Every source and successor record must be structurally valid, in the same measured session/generation/round, with matching player identity and independently recomputed nonzero digest. Geometric route suitability is separate from byte-integrity of a native observation: an unverified polygon is not safe space, but does not alter the canonical bytes recorded by the game. Duplicates, cross-round links, stale source identities, absent action-source metadata, unmatched outcomes and invalid native action evidence remain explicitly unverified. No dataset is built from an unverified link.

## Compatibility and validation

No planner proposal is treated as executed. C++ owns action timing and the native executed-turn hook; Rust owns readback, digest and offline checks. Additive capture metadata must leave existing fixed record layouts intact. Tests must cover immediate/delayed turns, queued cancellation, duplicate action ticks, round reset, missing player, missing/mismatched observation, wrong session, corrupt digest, missing/duplicate outcome, and incomplete recording. A genuine run must demonstrate nonzero matching digests and verified links before this contract is accepted.
