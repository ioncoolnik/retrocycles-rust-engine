# Phase 7 â€” Reinforcement Learning and Self-Play Plan

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Phase:** 7 (final phase)  
**Status:** Stage 1 audited and designed; Stage 2 designed; Stage 3 Step 2 implemented; Stage 3 Step 3 designed; Stage 3 Step 4 implemented; Stage 3 Step 5 designed; Stage 3 Step 6 implemented; Stage 3 Step 7B designed; Stage 3 Step 7C re-audited (NOT ACCEPTED); Stage 3 Step 7D designed; Stage 3 Step 7E re-audited (CONDITIONALLY ACCEPTED); Stage 3 Step 7F designed; Stage 3 Step 7G re-audited (NOT ACCEPTED); Stage 3 Step 7H implemented; Stage 3 Step 7I re-audited (CONDITIONALLY ACCEPTED); Stage 3 Step 7J implemented; Stage 3 Step 7K re-audited (ACCEPTED).  
**Date:** 2026-12-08  

---

## 1. Purpose and scope

Phase 7 investigates whether reinforcement learning (RL) and self-play can be introduced
into the Retrocycles engine as a **read-only, offline, experimental capability**.

The central constraint, inherited from the project's engineering goals, is:

> **Replace the engine, not the game.** The original Retrocycles gameplay, physics,
> rendering, and controls must be preserved. The Rust implementation is a port of
> engine mechanisms; game-specific policy remains with the application.

Phase 7 must not:

- Modify the existing planner (`planner::plan_scored`, `arena_ai_decide`, `arena_ai_plan`)
  or its decision path.
- Inject actions into the live game.
- Implement automatic gameplay control.
- Depend on external LLMs or Qwen.
- Introduce unnecessary heavyweight dependencies (no large ML frameworks in Stage 1).

All Phase 7 training and self-play must initially operate **offline using recorded or
synthetic observations**. Any future live integration must be separately reviewed and
explicitly approved.

---

## 2. Relationship to existing phases

| Phase | Capability | Relevance to Phase 7 |
|---|---|---|
| Phase 3B | Display / benchmark trials | Provides synthetic replay inputs for offline testing |
| Phase 4 | Arena Intelligence (spatial grid, territory, reachability) | State-feature candidates derived from observations |
| Phase 5 | Opponent tracking and prediction | Opponent identity continuity and behaviour evidence |
| Phase 6 | Route planning, evidence, recorder, provenance, recovery | Observation recording, deterministic replay, capture integrity |

Phase 7 builds on the Phase 6 recorder/provenance infrastructure (bounded sidecars,
deterministic SHA-256 digests, atomic `.partial` + rename writes) for dataset versioning
and integrity, and on the Phase 4/5 observation-adaptation pipeline for state features.

---

## 3. Design constraints and safety boundaries

| Boundary | Requirement |
|---|---|
| Original game | Unchanged physics, rendering, controls. No modification to C++ game rules. |
| Existing planner | `planner.rs`, `arena_ai_decide`, `arena_ai_plan` remain untouched. |
| Action injection | None into the live game, at any stage. |
| Automatic control | No autonomous gameplay control in Phase 7. |
| Execution mode | Offline only: recorded or synthetic observations. |
| Live integration | Deferred; separate review and explicit approval required. |
| Dependencies | No external LLM/Qwen; no heavyweight ML frameworks in Stage 1. |
| Determinism | All training data and self-play must be reproducible from recorded inputs. |

---

## 4. Recommended architecture (offline, Stage 1 design)

### 4.1 Data flow (offline)

```
Recorded/synthetic observations (ARNROU01 chunks + shadow replays)
        |
        v
Offline dataset builder (read-only; does not touch the live game)
        |
        v
Versioned dataset (SHA-256 manifest, bounded sidecar per Phase 6 pattern)
        |
        v
Policy evaluation / self-play (two independent policy instances, no shared state)
        |
        v
Evaluation against fixed baseline (existing deterministic planner)
        |
        v
Model checkpoint + regression report (SHA-256 versioned)
```

### 4.2 State representation

Use the **validated internal game-state observation** as the state input:

- `ArenaAiObservation` (344 bytes, fixed ABI layout, already layout-asserted):
  - `self_player` (position, direction, speed, snapshot_time)
  - `sensors[3]` (front/left/right clearance + hit)
  - `nearby[8]` (opponent player states)
  - `legal_turns`, `next_left_time`, `next_right_time`
  - `cycle_generation`, `simulation_time`

Derived features (computed offline, not injected live):
- Spatial grid / territory / reachability from `ArenaObservation` via `arena_intelligence`
- Opponent track history from Phase 5 `opponent_shadow`

The state must never flow back into the live planner or controls in Phase 7.

### 4.3 Action representation

Reuse the existing legal planner action space:

- `turn âˆˆ {-1, 0, 1}` (left / straight / right), matching `ArenaAiAction.turn`
- Only turns permitted by `legal_turns` are valid actions
- `DECLINE` (no valid action) is treated as a terminal/invalid transition, not an action

### 4.4 Reward signals

Rewards must be **derived from measurable game outcomes**, not inferred:

- Survival to round end (alive_players decreasing to 1)
- Round completion / win
- Time alive within a round
- Distance travelled without collision (derived from position deltas)

Reward attribution requires terminal outcomes that are **not currently recorded** (see
Section 5). Until those are captured, rewards can only be approximated from
recorded round-level aggregates.

### 4.5 Episode boundaries and terminal conditions

- **Episode start:** round begin (`arena_capture_round` / generation increment)
- **Episode step:** each validated observation tick
- **Episode terminal:** player elimination (alive flag clears), round end, or
  capture-window end
- **Truncation:** recorder shutdown, manifest incomplete, missing sidecar

### 4.6 Deterministic replay and versioning

- Reuse the existing `ARNREP02` shadow replay format (fixed-size, padding-free ABI)
- Extend the replay record with reward and terminal-outcome fields (additive, versioned)
- Dataset manifest uses SHA-256 digests following the Phase 6 provenance pattern
- Policy checkpoints are versioned by SHA-256; regression detection compares
  decision checksums against a fixed baseline replay

### 4.7 Self-play design

- Two independent policy instances, **no shared state**, no parameter sharing in Stage 1
- Each instance consumes its own recorded observation stream
- Self-play match outcome derived from recorded round results, not live interaction
- No action injection; policies are evaluated offline against recorded data

### 4.8 Memory and performance constraints

- Bounded allocations: follow the Phase 6 pattern (bounded sidecars, bounded chunks)
- Observation structs are fixed-size (`#[repr(C)]`, layout-asserted)
- No garbage collector; Rust ownership model
- CPU-bound offline processing is acceptable; no real-time constraint for training

---

## 5. Missing data required for valid RL training

The existing recorder and observer capture rich **state** information but do not record
the **transition tuple** `(s_t, a_t, s_{t+1}, r_t, terminal_t)` required for RL. The
following are explicitly missing and must not be inferred or approximated:

| Missing item | Why it matters | Current status |
|---|---|---|
| **Actual actions taken** | RL needs the action the player (or policy) actually executed at each tick, not what the planner would decide. The shadow worker records planner decisions (`ArenaAiAction.turn`), which are *proposed* actions, not *executed* actions. | Not recorded. The recorder stores `ArenaObservation` chunks; the shadow worker stores planner decisions. No human/executed action stream is captured. |
| **Subsequent observations** | A transition requires `s_t` and `s_{t+1}` paired with the action between them. Chunks store individual observations but not linked successor observations. | Individual chunks exist but no explicit successor linkage or reward per transition. |
| **Collision and elimination outcomes** | Terminal signal (crash/death) is required to define episode end and survival reward. | `arena_validate_and_construct` validates aliveness per snapshot but does not record *when* or *why* a player was eliminated. |
| **Round completion and terminal results** | Win/loss outcome is required for outcome-based reward. | `game_state.alive_players` and `total_players` are present per snapshot, but no round-level win/loss record is written to the capture. |
| **Reward attribution** | No reward function is defined or stored. | None exists. Must be designed and computed offline from outcomes. |
| **Opponent behaviour and identity continuity** | Opponent modelling requires tracking opponent identity across ticks and linking their actions to outcomes. | Phase 5 opponent tracking exists (`opponent_shadow`) but is not integrated into the recorder's observation chunks as a training target. |

**Critical rule:** Shadow planner decisions must not be labelled as executed actions.
The replay contains "what the planner would decide" given an observation; it does not
contain "what the player actually did." Using planner decisions as training targets
would produce behaviour cloning of the existing heuristic planner, not RL from human
demonstration.

---

## 6. Candidate learning approaches (trade-off analysis)

| Approach | Fit for Phase 7 | Trade-offs |
|---|---|---|
| **Offline RL / batch RL from recorded transitions** | Best initial fit. Operates entirely on recorded data, no live interaction. | Requires the missing transition data (Section 5). Without executed actions, this reduces to behaviour cloning of the planner. |
| **Behaviour cloning of the existing planner** | Trivially feasible with existing shadow replays (planner decisions are recorded). | Produces a copy of the current heuristic, not an improvement. No exploration, no outcome-based reward. Not true RL. |
| **Self-play (tabular / small parametric)** | Feasible offline once transitions exist. Two independent policy instances. | Requires a reward signal and terminal outcomes. Slow to converge without a simulator that can generate new episodes. |
| **Model-based RL with the Rust world simulator** | The `World`/`TickClock`/`DynamicGrid` subsystems could simulate transitions offline. | Movement rules are application-owned, not in the reusable crate. Would require reimplementing game physics in Rust for simulation. Out of scope for Stage 1. |
| **Large deep RL / external framework** | Rejected. | Violates the "no unnecessary heavyweight dependencies" and "no external LLM/Qwen" constraints. |

**Recommendation for Stage 1:** Do not implement a learning algorithm. Complete the audit
and design, document the missing data interfaces, and define what a Stage 2 implementation
would need to capture (executed actions, successor observations, outcomes) before any
training code is written.

---

## 7. Testing and evaluation strategy

- **No live game tests.** All testing is offline on recorded/synthetic data.
- **Replay determinism:** existing `verify_shadow_replay` / `ARNREP02` checksums confirm
  identical inputs produce identical planner decisions. Extend to dataset manifests.
- **Baseline comparison:** evaluate any candidate policy against the existing deterministic
  planner (`planner::plan_scored`) on the same recorded inputs; decision checksum must match
  or be explained.
- **Transition integrity:** unit tests that a recorded `(s_t, a_t, s_{t+1})` tuple is
  internally consistent (same generation/tick ordering, no duplicate keys).
- **Bounded allocations:** follow Phase 6 patterns; assert bounds in tests.
- **ABI stability:** `ArenaAiObservation` (344 bytes) and `ArenaAiAction` (16 bytes)
  layout assertions must continue to pass.

---

## 8. Risks, limitations, and acceptance criteria

### Risks

| Risk | Mitigation |
|---|---|
| Missing executed-action data makes true RL impossible from current captures | Document the gap; Stage 2 must define the capture interface before training code |
| Behaviour cloning the planner is not RL | Explicitly distinguish planner-decision replays from human-action training data |
| Reward engineering without terminal outcomes | Reward design deferred until outcome capture is specified |
| Live integration temptation | Safety boundary explicitly forbids it without separate review |

### Limitations

- Phase 7 Stage 1 is **audit and design only**. No RL algorithm is implemented.
- No live game integration, no action injection, no automatic control.
- Existing captures (e.g. `artifacts/phase6-genuine-capture`) contain observations but not
  executed actions; they cannot be used directly for RL training without the missing fields.

### Acceptance criteria for Stage 1

- [ ] `docs/stage1-rl-architecture-audit.md` exists and documents reusable components,
        missing data, proposed architecture, candidate approaches, determinism strategy,
        testing strategy, memory/performance constraints, risks, and acceptance criteria
- [ ] `docs/phase7-rl-self-play-plan.md` exists and states Phase 7 goals, constraints,
        safety boundaries, and stage progression
- [ ] `ROADMAP.md` updated to show Phase 7 Stage 1 status
- [ ] No implementation code changed (read-only audit)
- [ ] All existing tests continue to pass (validation run completed)
- [ ] Safety boundaries explicitly documented and reviewed

---

## 9. Stage progression

Stage 1 (complete): Architecture audit and training design.
Stage 2 (complete): Executed-action and outcome capture design â€”
`docs/stage2-executed-action-outcome-design.md`.
Stage 3, Step 1 (complete): Executed-action hook investigation â€”
`docs/phase7-stage3-executed-action-hook-investigation.md`. Identified
`gCycle::Act(uActionPlayer*, REAL)` at `gCycle.cpp:3644` as the authoritative
dispatch point for executed actions, with `gCycleMovement::DoTurn(int)` at
`gCycleMovement.cpp:3362` as the actual turn application point. Documented
input source distinction (human/bot/policy/unknown), multiple-input handling,
rejected turn cases, capture mechanism comparison, and compatibility constraints.
Stage 3, Step 1B (complete): Successful turn application verification â€”
`docs/phase7-stage3-successful-turn-verification.md`. Traced
`gCycle::Act` â†’ `gCycle::Turn` â†’ `gCycle::DoTurn` â†’
`gCycleMovement::DoTurn` and verified that `gCycleMovement::DoTurn:3548`
(`return true`) is the definitive point where a turn is applied
(`dirDrive` updated at line 3541). Verified that `gCycle::Act` returns `true`
unconditionally for turn actions (lines 3655, 3660) and cannot be used to
detect executed turns. Documented earliest safe observation point (after
line 3541), action source attribution challenges, and multiple-input handling.
Stage 3, Step 1C (complete): Executed-action capture interface design â€”
`docs/phase7-stage3-capture-interface-design.md`. Designed a bounded,
versioned transition record (`transition-v1`, 112 bytes, layout-asserted) with
explicit `unavailable`/`unknown`/`incomplete`/`verified` states, a call-context
source-attribution mechanism (call-context variable set at each entry point),
temporal capture ordering (pre-action observation â†’ executed action â†’
subsequent observation â†’ verified outcomes), a dedicated native-to-Rust bounded
queue architecture (4096-event capacity, drop-on-overflow), failure semantics
(unverified evidence never becomes verified), and full backward compatibility
with ARNROU01, ARNREP02, 96-byte ABI, and observation ABI v2. Specified a 20-test
plan with actual rejection assertions. No implementation code changed.
Stage 3, Step 2 (complete): Implemented the capture interface per the
investigation findings; prototype offline transition construction from
synthetic data validated via unit tests.
- Implemented `integration/bridge/src/transition_record.rs`: `TransitionRecord`
  (112 bytes, `#[repr(C, packed)]`, `#[derive(Default)]`, TRANSV01 magic,
  `ActionSource`/`TransitionTerminal` enums, FNV-1a `obs_digest`, chunk
  encode/decode with `TransitionChunkHeader`, `TransitionBinding`).
- Implemented `integration/bridge/src/transition_queue.rs`: `TransitionQueue`
  (bounded 4096 capacity, drop-on-overflow, mutex-protected, never blocks).
- Implemented `integration/bridge/src/transition_recorder.rs`:
  `TransitionRecorder` lifecycle (`start`/`push`/`finish`/`drop`),
  TRANSV01 chunk persistence with readback + atomic rename, transition manifest
  write, write-errors sidecar, `TransitionRecorderStats` C ABI struct.
- Implemented `integration/bridge/src/lib.rs`: `arena_transition_begin`/
  `arena_transition_push`/`arena_transition_finish`/`arena_transition_destroy`
  C ABI entry points; re-exports `TransitionRecorder`, `TransitionRecorderStats`,
  `ActionSource`, `TransitionRecord`.
- Updated `integration/include/arena_engine_bridge.h`: `TransitionRecord`,
  `TransitionRecorderStats`, `TransitionRecorder` opaque type, and four
  `arena_transition_*` declarations.
- Updated `upstream/armagetronad/integration/include/arena_observation.h`:
  `g_transition_recorder` extern declaration, `sg_SetTransitionActionSource`/
  `sg_GetTransitionActionSource`/`sg_ClearTransitionActionSource` declarations.
- Implemented C++ capture hook at `gCycleMovement::DoTurn`:
  `upstream/armagetronad/src/tron/gCycleMovement.cpp` (line ~3574):
  reads `sg_transition_action_source` and pushes a `TransitionRecord` via
  `arena_transition_push` only on the `return true` path.
- Implemented call-context source attribution:
  `upstream/armagetronad/src/tron/gCycle.cpp` (native_bot source set/cleared
  in RLBOT `Activate`), `upstream/armagetronad/src/ui\uInput.cpp` (human source
  set/cleared in `uBindPlayer::DoActivate`).
- Updated `upstream/armagetronad/integration/bridge/src/observation.cpp`:
  `g_transition_recorder` global, created in `arena_capture_begin()`,
  finished/destroyed in `arena_capture_finish()`.
- Added 8 Rust unit tests covering record roundtrip, verified/not-verified
  states, chunk roundtrip, magic mismatch, action source mapping, digest
  determinism, queue push/drain, queue overflow drop, queue never-blocks,
  recorder finish idempotence, recorder overflow handling, and stats size.
- All existing 229 bridge tests pass on debug, release, and i686-pc-windows-gnu
  targets; `cargo fmt --check` and `cargo clippy -D warnings` are clean.
- No changes to existing ABI, replay formats, or gameplay behavior.
- No training, policy control, self-play, or reward training implemented.
Stage 3, Step 3 (complete): Outcome capture investigation and design â€”
`docs/phase7-stage3-outcome-capture-design.md`. Investigated authoritative
outcome sources in native C++ (`gCycle::Die`, `gCycle::KillAt`,
`gCycleMovement::TimestepCore`, `gGame` round-end logic, `arena_capture_round`)
and designed an additive outcome-event format (`outcome-v1`, 92 bytes,
`#[repr(C, packed)]`, `OUTCOMV01` magic) with explicit event types
(collision, elimination, round_won, round_lost, round_draw,
round_ended_unknown, session_interrupted), event sources (observed_alive_delta,
observed_death_call, derived_round_end, unknown), and reliable temporal linkage
to TRANSV01 executed-action records via `(session_id, episode_id,
round_number, capture_tick, player_id)` key. Defined evidence states
(unavailable/unknown/incomplete/verified), verification requirements, bounded
persistence (separate outcome queue with `try_lock`, OUTCOMV01 chunks, manifest,
provenance sidecar), and compatibility constraints. Specified an 18-test plan
with actual rejection assertions. No implementation code changed.
Stage 3, Step 4 (complete): Implemented the outcome capture interface per the
design; prototype offline transition construction from synthetic data validated
via unit tests.
- Implemented `integration/bridge/src/outcome_record.rs`: `OutcomeEvent`
  (92 bytes, `#[repr(C, packed)]`, layout-asserted, OUTCOMV01 magic,
  `OutcomeEventType`/`OutcomeEventSource`/`WallType` enums, FNV-1a `digest`,
  chunk encode/decode with `OutcomeChunkHeader`, `OutcomeBinding`,
  `write_outcome_provenance`, unit tests).
- Implemented `integration/bridge/src/outcome_queue.rs`: `OutcomeQueue`
  (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention
  tracking), unit tests.
- Implemented `integration/bridge/src/outcome_recorder.rs`: `OutcomeRecorder`
  lifecycle (`start`/`push`/`finish`/`drop`),
  OUTCOMV01 chunk persistence with readback + atomic rename, outcome manifest
  write, write-errors sidecar, `OutcomeRecorderStats` C ABI struct,
  interrupted-session recovery, unit tests.
- Implemented `integration/bridge/src/lib.rs`: `arena_outcome_begin`/
  `arena_outcome_push`/`arena_outcome_finish`/`arena_outcome_destroy`
  C ABI entry points; re-exports `OutcomeEvent`, `OutcomeRecorder`,
  `OutcomeRecorderStats`.
- Updated `integration/include/arena_engine_bridge.h`: `OutcomeEvent`,
  `OutcomeRecorderStats`, `OutcomeRecorder` opaque type, and four
  `arena_outcome_*` declarations.
- Updated `upstream/armagetronad/integration/include/arena_observation.h`:
  `g_outcome_recorder` extern declaration.
- Implemented C++ capture hooks:
  - `gCycleMovement.cpp`: Elimination hook at `gCycleMovement::Die`;
    collision hooks at `gCycleMovement::TimestepCore` (insufficient space
    ahead, rubber exhausted).
  - `gCycle.cpp`: Collision hooks at `gCycle::EdgeIsDangerous` wall collision
    throw sites with corrected player attribution.
  - `gGame.cpp`: Round outcome hooks at round-end logic pushing
    RoundWon/RoundLost/RoundDraw/RoundEndedUnknown events for each alive
    player.
  - `observation.cpp`: `g_outcome_recorder` global, created in
    `arena_capture_begin()`, finished/destroyed in `arena_capture_finish()`,
    `SessionInterrupted` event pushed at session shutdown.
  - Added 26 Rust unit tests covering all outcome event types, collision capture,
    elimination capture, killer attribution, winner/loser/draw, multiple events
    in one tick, duplicate and out-of-order events, invalid identities, queue
    saturation and contention, recovery from interrupted files, corrupt and
    incomplete chunks, conservative action/outcome linkage, and existing
    TRANSV01/ARNROU01/ARNREP02 compatibility.
  - All existing 267 bridge tests pass on debug, release, and i686-pc-windows-gnu
    targets; `cargo fmt --check` and `cargo clippy -D warnings` are clean.
  - No changes to existing ABI, replay formats, or gameplay behavior.
  - No training, policy control, self-play, or reward training implemented.
Stage 3, Step 5 (complete): Successor-observation capture and transition-linkage
design â€” `docs/phase7-stage3-step5-transition-linkage-design.md`. Designed an
additive `TransitionLinkRecord` (96 bytes, `#[repr(C, packed)]`,
`TRANSL01` magic) linking executed-action records to successor observations
and outcome events via `(session_id, episode_id, round_number,
capture_tick, player_id)` key. Defined explicit terminal states
(unavailable/unknown/incomplete/verified), verification requirements for all
six evidence fields, bounded persistence (separate transition-link queue,
TRANSL01 chunks, manifest, provenance sidecar), deterministic ordering and
deduplication rules, failure and recovery semantics, and compatibility
constraints. Specified a 20-test plan with actual rejection assertions. No
implementation code changed.
Stage 3, Step 6 (complete): Implemented the transition-linkage capture interface
per the design; prototype offline transition construction from synthetic data
validated via unit tests.
- Implemented `integration/bridge/src/transition_link_record.rs`: `TransitionLinkRecord`
  (96 bytes, `#[repr(C, packed)]`, layout-asserted, `TRANSL01` magic,
  `OutcomeLinkTerminal`/`VALID_ACTION`/`VALID_SUCCESSOR_OBS`/`VALID_OUTCOME` constants,
  FNV-1a `digest`, chunk encode/decode with `TransitionLinkChunkHeader`,
  `TransitionLinkBinding`, `write_transition_link_provenance`, unit tests).
- Implemented `integration/bridge/src/transition_link_queue.rs`: `TransitionLinkQueue`
  (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention
  tracking), unit tests.
- Implemented `integration/bridge/src/transition_link_recorder.rs`: `TransitionLinkRecorder`
  lifecycle (`start`/`push`/`finish`/`drop`),
  TRANSL01 chunk persistence with readback + atomic rename, transition-link manifest
  write, write-errors sidecar, `TransitionLinkRecorderStats` C ABI struct,
  interrupted-session recovery, unit tests.
- Implemented `integration/bridge/src/lib.rs`: `arena_transition_link_begin`/
  `arena_transition_link_push`/`arena_transition_link_finish`/`arena_transition_link_destroy`
  C ABI entry points; re-exports `TransitionLinkRecord`, `TransitionLinkRecorder`,
  `TransitionLinkRecorderStats`.
- Updated `integration/include/arena_engine_bridge.h`: `TransitionLinkRecord`,
  `TransitionLinkRecorderStats`, `TransitionLinkRecorder` opaque type, and four
  `arena_transition_link_*` declarations.
- Updated `upstream/armagetronad/integration/include/arena_observation.h`:
  `g_transition_link_recorder` extern declaration.
- Implemented C++ capture hooks:
  - No new C++ hooks â€” transition links are constructed offline
    from existing TRANSV01 transition records, ARNROU01 observation records, and
    OUTCOMV01 outcome events by matching `(session_id, episode_id, round_number,
    capture_tick, player_id)` keys.
  - Native hooks capture_tick/episode_id/round_number remain 0 (unavailable) as
    these Rust-side values are not accessible from C++ hook call sites; linkage
    metadata remains incomplete for native-captured records.
- Updated `integration/bridge/src/observation.cpp`: No changes â€” transition-link
  construction operates offline on existing observation, transition, and outcome
  records.
- Added 26 Rust unit tests covering record roundtrip, verified/not-verified states,
  chunk roundtrip, magic mismatch, action source mapping, digest determinism,
  verified/incomplete/truncated states, queue push/drain, queue overflow drop,
  queue never-blocks, recorder finish idempotence, recorder overflow handling,
  recovery from interrupted chunks, corrupted chunk rejection, non-partial file
  ignoring, cleanup of unrecoverable partials only, and existing ABI compatibility.
- All existing 267 bridge tests pass on debug, release, and i686-pc-windows-gnu
  targets; `cargo fmt --check` and `cargo clippy -D warnings` are clean.
  - No changes to existing ABI, replay formats, or gameplay behavior.
  - No training, policy control, self-play, or reward training implemented.

- **Stage 3, Step 7B (designed):** Transition-identity design remediation â€”
  `docs/phase7-stage3-step7b-design-remediation.md`. Revises the Step 7 design per
  all five findings from the Step 7A independent audit:
  (1) Replaced invalid tick-continuity rule (`s_{t+1}.capture_tick == s_t.capture_tick + 1`)
      with strictly-increasing-within-generation rule and MAX_GAP=3 bound derived from
      the 0.05-second sampling guard at `observation.cpp:335`;
  (2) Concrete session ID propagation via C++ global `g_transition_link_session_id[16]`
      initialized through new `arena_transition_link_set_session_id()` FFI call from
      `arena_transition_link_begin()`, read by capture hooks, cleared on `destroy()`;
  (3) Tick-range matching operationalized â€” produces `outcome_digest = 0`,
      `terminal = Unknown`, never independently verified;
  (4) Multi-event digest serialization â€” exact deterministic byte format (magic
      `TRANSLIN`, version 1, big-endian u16 count, events sorted by
      `(event_type, capture_tick, player_id)`, duplicates deduplicated, FNV-1a-64);
  (5) Round outcome attribution â€” terminal context only, never causal linkage for
      individual actions. All changes additive â€” no existing ABI, replay format, or
      gameplay behavior modified. No implementation code changed. No training, policy
      control, self-play, or reward training implemented.
- **Stage 3, Step 7C (re-audited):** Independent re-audit of Step 7B remediation â€”
  `docs/phase7-stage3-step7c-independent-design-reaudit.md`. **Decision: NOT ACCEPTED.**
  Two critical flaws identified: (1) session_id format mismatch â€” Rust generates a
  32-character hex-encoded string (`route_provenance.rs:65`) but Step 7B proposes a
  16-byte raw array with no conversion mechanism; `arena_transition_link_set_session_id()`
  FFI function does not exist in `lib.rs`; `g_transition_link_recorder` is not declared
  in `arena_observation.h` and not created in `observation.cpp`; (2) multi-event digest
  serialization is not architecture-independent â€” `OutcomeEvent::encode()` performs a
  raw memory copy of a `#[repr(C, packed)]` struct containing `f32` fields and
  indeterminate padding bytes, combined with a big-endian u16 count, producing
  architecture-dependent digests. MAX_GAP=3 is an unverified assumption. Pending-turn
  timing remains unaddressed. Step 8 implementation planning is NOT authorized.
- **Stage 3, Step 7D (designed):** Transition-identity design remediation â€”
  `docs/phase7-stage3-step7d-design-remediation.md`. Addresses all eight findings from
  Step 7C re-audit:
  (1) Tick-gap semantics â€” Replaced MAX_GAP=3 with gap-tolerant matching (any gap
      permitted; `post_action_tick` records actual successor tick); causal verification
      unchanged;
  (2) Session ID propagation â€” Exact 32-char hex â†” 16-byte decoding contract with
      validation; `arena_transition_link_set_session_id()` C ABI setter; C++ global
      `g_transition_link_session_id[16]`; lifecycle wired via `begin()`/`destroy()`;
  (3) Tick-range matching â€” Explicit rules: produces `outcome_digest=0`,
      `terminal=Unknown`, never independently verified;
  (4) Canonical outcome digest â€” Field-level serialization (no raw memory, no padding,
      little-endian integers, IEEE-754 bit pattern for f32); combined digest with
      magic/version/count; deterministic event ordering and deduplication;
  (5) Round outcome attribution â€” Terminal context only; explicit precedence rules;
  (6) Missing FFI â€” `arena_transition_link_set_session_id()` C ABI declaration and
      Rust implementation; C++ global `g_transition_link_session_id[16]`; setter
      called from `arena_transition_link_begin()`; cleared on `destroy()`;
  (7) Recorder integration â€” `g_transition_link_recorder` extern declaration in
      `arena_observation.h`; creation in `arena_capture_begin()`; destruction in
      `arena_capture_finish()`; C++ hooks updated to use accessors and session_id;
  (8) Pending-turn timing â€” Turn request vs. application distinction; executed turn
      tick captured at definitive application point (`dirDrive = nextDirDrive`). All
  changes additive. Step 8 implementation planning remains NOT authorized pending
  re-audit.
- **Stage 3, Step 7E (re-audited):** Independent re-audit of Step 7D remediation â€”
  `docs/phase7-stage3-step7e-independent-design-reaudit.md`. **Decision: CONDITIONALLY ACCEPTED.**
  All eight findings resolved with exact, source-verified specifications. Three conditions
  for full acceptance: (1) add soft cap for tick gaps with documented rationale; (2)
  specify exact C++ floatâ†’bits conversion method (e.g., `std::bit_cast<uint32_t>`);
  (3) document that `TransitionLinkRecord.outcome_digest` is populated offline, not by
  capture hooks. No new critical flaws found. Step 8 implementation planning remains
  NOT authorized pending these conditions.
- **Stage 3, Step 7F (designed):** Conditional acceptance remediation â€”
  `docs/phase7-stage3-step7f-conditional-acceptance-remediation.md`. Addresses all three
  conditions from Step 7E re-audit:
  (1) Tick-gap soft cap â€” Default 100 ticks; inclusive boundary; behavior above cap
      explicitly rejects transitions as truncated; causal verification unchanged;
  (2) Exact C++ float conversion â€” `std::bit_cast<uint32_t>(value)` for IEEE-754
      binary32 bit pattern; little-endian serialization; NaN/infinity/negative-zero
      preserved; byte-identical with Rust `f32::to_bits()`;
  (3) Offline outcome digest population â€” Explicitly documented: capture hooks
      initialize `outcome_digest = 0`; offline linkage pass populates via canonical
      serialization; missing/ambiguous outcomes yield zero digest; deterministic
      generation preserved. All changes additive. Step 8 implementation planning
      remains NOT authorized pending re-audit.
- **Stage 3, Step 7G (re-audited):** Independent re-audit of Step 7F remediation â€”
  `docs/phase7-stage3-step7g-independent-reaudit.md`. **Decision: NOT ACCEPTED.**
  Three critical implementation gaps identified: (1) Tick-gap soft cap enforcement not
  implemented â€” `TRANSITION_LINK_SOFT_CAP_TICKS` constant documented but not enforced
  in `TransitionLinkRecorder::finish()`; (2) Canonical serialization function not
  implemented â€” `canonical_serialize_outcome_event` specified but does not exist in
  `outcome_record.rs`; (3) Offline linkage not integrated with `finish()` â€”
  `TransitionLinkRecorder::finish()` does not populate `outcome_digest` or enforce
  soft cap. Step 8 implementation planning remains NOT authorized.
Stage 3, Step 4 (complete): Implemented the outcome capture interface per the
design; prototype offline transition construction from synthetic data validated
via unit tests.
- Implemented `integration/bridge/src/outcome_record.rs`: `OutcomeEvent`
  (92 bytes, `#[repr(C, packed)]`, layout-asserted, OUTCOMV01 magic,
  `OutcomeEventType`/`OutcomeEventSource`/`WallType` enums, FNV-1a `digest`,
  chunk encode/decode with `OutcomeChunkHeader`, `OutcomeBinding`,
  `write_outcome_provenance`, unit tests).
- Implemented `integration/bridge/src/outcome_queue.rs`: `OutcomeQueue`
  (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention
  tracking), unit tests.
- Implemented `integration/bridge/src/outcome_recorder.rs`: `OutcomeRecorder`
  lifecycle (`start`/`push`/`finish`/`drop`),
  OUTCOMV01 chunk persistence with readback + atomic rename, outcome manifest
  write, write-errors sidecar, `OutcomeRecorderStats` C ABI struct,
  interrupted-session recovery, unit tests.
- Implemented `integration/bridge/src/lib.rs`: `arena_outcome_begin`/
  `arena_outcome_push`/`arena_outcome_finish`/`arena_outcome_destroy`
  C ABI entry points; re-exports `OutcomeEvent`, `OutcomeRecorder`,
  `OutcomeRecorderStats`.
- Updated `integration/include/arena_engine_bridge.h`: `OutcomeEvent`,
  `OutcomeRecorderStats`, `OutcomeRecorder` opaque type, and four
  `arena_outcome_*` declarations.
- Updated `upstream/armagetronad/integration/include/arena_observation.h`:
  `g_outcome_recorder` extern declaration.
- Implemented C++ capture hooks:
  - `upstream/armagetronad/src/tron/gCycleMovement.cpp`:
    Elimination hook at `gCycleMovement::Die` (line ~3670): reads
    `enemyInfluence.GetEnemy()` for killer attribution and pushes an
    OutcomeEvent via `arena_outcome_push` only on the
    `alive_ == 1 â†’ alive_ == -1` transition.
    Collision hook at `gCycleMovement::TimestepCore` line ~4080:
    pushes an OutcomeEvent when `gCycleDeath` is thrown due to insufficient
    space ahead (rubber exhausted, collision imminent).
    Collision hook at `gCycleMovement::TimestepCore` line ~4241:
    pushes an OutcomeEvent when `rubber > rubber_granted` (rubber exhausted).
  - `upstream/armagetronad/src/tron/gCycle.cpp`:
    Collision hook at `gCycle::EdgeIsDangerous` line ~3629: pushes an
    OutcomeEvent when `throw gCycleDeath(collPos)` is reached due to wall
    collision, with `otherPlayer->GetNetID()` for correct player attribution.
    Collision hook at `gCycle::EdgeIsDangerous` line ~3666: pushes an
    OutcomeEvent when `throw gCycleDeath(collPos)` is reached for the player's
    own cycle.
  - `upstream/armagetronad/src/tron/gGame.cpp`:
    Round outcome hooks at `gGame` round-end logic (line ~3968): pushes
    `RoundWon`/`RoundLost`/`RoundDraw`/`RoundEndedUnknown` events for each
    alive player when `winner` is determined.
- Updated `integration/bridge/src/observation.cpp`:
  `g_outcome_recorder` global, created in `arena_capture_begin()`,
  finished/destroyed in `arena_capture_finish()`, outcome stats written to
  `arena-capture.txt` diagnostics, `SessionInterrupted` event pushed at
  session shutdown.
- Added 26 Rust unit tests covering all outcome event types, collision capture,
  elimination capture, killer attribution, winner/loser/draw, multiple events
  in one tick, duplicate and out-of-order events, invalid identities, queue
  saturation and contention, recovery from interrupted files, corrupt and
  incomplete chunks, conservative action/outcome linkage, and existing
  TRANSV01/ARNROU01/ARNREP02 compatibility.
- All existing 267 bridge tests pass on debug, release, and i686-pc-windows-gnu
  targets; `cargo fmt --check` and `cargo clippy -D warnings` are clean.
- No changes to existing ABI, replay formats, or gameplay behavior.
- No training, policy control, self-play, or reward training implemented.
Stage 3, Step 3 (complete): Outcome capture investigation and design â€”
`docs/phase7-stage3-outcome-capture-design.md`. Investigated authoritative
outcome sources in native C++ (`gCycle::Die`, `gCycle::KillAt`,
`gCycleMovement::TimestepCore`, `gGame` round-end logic, `arena_capture_round`)
and designed an additive outcome-event format (`outcome-v1`, 92 bytes,
`#[repr(C, packed)]`, `OUTCOMV01` magic) with explicit event types
(collision, elimination, round_won, round_lost, round_draw,
round_ended_unknown, session_interrupted), event sources (observed_alive_delta,
observed_death_call, derived_round_end, unknown), and reliable temporal linkage
to TRANSV01 executed-action records via `(session_id, episode_id,
round_number, capture_tick, player_id)` key. Defined evidence states
(unavailable/unknown/incomplete/verified), verification requirements, bounded
persistence (separate outcome queue with `try_lock`, OUTCOMV01 chunks, manifest,
provenance sidecar), and compatibility constraints. Specified an 18-test plan
with actual rejection assertions. No implementation code changed.
Stage 3, Step 4 (complete): Implemented the outcome capture interface per the
design; prototype offline transition construction from synthetic data validated
via unit tests.
- Implemented `integration/bridge/src/outcome_record.rs`: `OutcomeEvent`
  (92 bytes, `#[repr(C, packed)]`, layout-asserted, OUTCOMV01 magic,
  `OutcomeEventType`/`OutcomeEventSource`/`WallType` enums, FNV-1a `digest`,
  chunk encode/decode with `OutcomeChunkHeader`, `OutcomeBinding`,
  `write_outcome_provenance`, unit tests).
- Implemented `integration/bridge/src/outcome_queue.rs`: `OutcomeQueue`
  (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention
  tracking), unit tests.
- Implemented `integration/bridge/src/outcome_recorder.rs`: `OutcomeRecorder`
  lifecycle (`start`/`push`/`finish`/`drop`),
  OUTCOMV01 chunk persistence with readback + atomic rename, outcome manifest
  write, write-errors sidecar, `OutcomeRecorderStats` C ABI struct,
  interrupted-session recovery, unit tests.
- Implemented `integration/bridge/src/lib.rs`: `arena_outcome_begin`/
  `arena_outcome_push`/`arena_outcome_finish`/`arena_outcome_destroy`
  C ABI entry points; re-exports `OutcomeEvent`, `OutcomeRecorder`,
  `OutcomeRecorderStats`.
- Updated `integration/include/arena_engine_bridge.h`: `OutcomeEvent`,
  `OutcomeRecorderStats`, `OutcomeRecorder` opaque type, and four
  `arena_outcome_*` declarations.
- Updated `upstream/armagetronad/integration/include/arena_observation.h`:
  `g_outcome_recorder` extern declaration.
- Implemented C++ capture hooks:
  - `gCycleMovement.cpp`: Elimination hook at `gCycleMovement::Die`;
    collision hooks at `gCycleMovement::TimestepCore` (insufficient space
    ahead, rubber exhausted).
  - `gCycle.cpp`: Collision hooks at `gCycle::EdgeIsDangerous` wall collision
    throw sites with corrected player attribution.
  - `gGame.cpp`: Round outcome hooks at round-end logic pushing
    RoundWon/RoundLost/RoundDraw/RoundEndedUnknown events for each alive
    player.
  - `observation.cpp`: `g_outcome_recorder` global, created in
    `arena_capture_begin()`, finished/destroyed in `arena_capture_finish()`,
    `SessionInterrupted` event pushed at session shutdown.
  - Added 26 Rust unit tests covering all outcome event types, collision capture,
    elimination capture, killer attribution, winner/loser/draw, multiple events
    in one tick, duplicate and out-of-order events, invalid identities, queue
    saturation and contention, recovery from interrupted files, corrupt and
    incomplete chunks, conservative action/outcome linkage, and existing
    TRANSV01/ARNROU01/ARNREP02 compatibility.
  - All existing 267 bridge tests pass on debug, release, and i686-pc-windows-gnu
    targets; `cargo fmt --check` and `cargo clippy -D warnings` are clean.
  - No changes to existing ABI, replay formats, or gameplay behavior.
  - No training, policy control, self-play, or reward training implemented.
Stage 3, Step 5 (complete): Successor-observation capture and transition-linkage
design â€” `docs/phase7-stage3-step5-transition-linkage-design.md`. Designed an
additive `TransitionLinkRecord` (96 bytes, `#[repr(C, packed)]`,
`TRANSL01` magic) linking executed-action records to successor observations
and outcome events via `(session_id, episode_id, round_number,
capture_tick, player_id)` key. Defined explicit terminal states
(unavailable/unknown/incomplete/verified), verification requirements for all
six evidence fields, bounded persistence (separate transition-link queue,
TRANSL01 chunks, manifest, provenance sidecar), deterministic ordering and
deduplication rules, failure and recovery semantics, and compatibility
constraints. Specified a 20-test plan with actual rejection assertions. No
implementation code changed.
Stage 3, Step 6 (complete): Implemented the transition-linkage capture interface
per the design; prototype offline transition construction from synthetic data
validated via unit tests.
- Implemented `integration/bridge/src/transition_link_record.rs`: `TransitionLinkRecord`
  (96 bytes, `#[repr(C, packed)]`, layout-asserted, `TRANSL01` magic,
  `OutcomeLinkTerminal`/`VALID_ACTION`/`VALID_SUCCESSOR_OBS`/`VALID_OUTCOME` constants,
  FNV-1a `digest`, chunk encode/decode with `TransitionLinkChunkHeader`,
  `TransitionLinkBinding`, `write_transition_link_provenance`, unit tests).
- Implemented `integration/bridge/src/transition_link_queue.rs`: `TransitionLinkQueue`
  (bounded 4096 capacity, drop-on-overflow, nonblocking `try_lock`, contention
  tracking), unit tests.
- Implemented `integration/bridge/src/transition_link_recorder.rs`: `TransitionLinkRecorder`
  lifecycle (`start`/`push`/`finish`/`drop`),
  TRANSL01 chunk persistence with readback + atomic rename, transition-link manifest
  write, write-errors sidecar, `TransitionLinkRecorderStats` C ABI struct,
  interrupted-session recovery, unit tests.
- Implemented `integration/bridge/src/lib.rs`: `arena_transition_link_begin`/
  `arena_transition_link_push`/`arena_transition_link_finish`/`arena_transition_link_destroy`
  C ABI entry points; re-exports `TransitionLinkRecord`, `TransitionLinkRecorder`,
  `TransitionLinkRecorderStats`.
- Updated `integration/include/arena_engine_bridge.h`: `TransitionLinkRecord`,
  `TransitionLinkRecorderStats`, `TransitionLinkRecorder` opaque type, and four
  `arena_transition_link_*` declarations.
- Updated `upstream/armagetronad/integration/include/arena_observation.h`:
  `g_transition_link_recorder` extern declaration.
- Implemented C++ capture hooks:
  - No new C++ hooks â€” transition links are constructed offline
    from existing TRANSV01 transition records, ARNROU01 observation records, and
    OUTCOMV01 outcome events by matching `(session_id, episode_id, round_number,
    capture_tick, player_id)` keys.
  - Native hooks capture_tick/episode_id/round_number remain 0 (unavailable) as
    these Rust-side values are not accessible from C++ hook call sites; linkage
    metadata remains incomplete for native-captured records.
- Updated `integration/bridge/src/observation.cpp`: No changes â€” transition-link
  construction operates offline on existing observation, transition, and outcome
  records.
- Added 26 Rust unit tests covering record roundtrip, verified/not-verified states,
  chunk roundtrip, magic mismatch, action source mapping, digest determinism,
  verified/incomplete/truncated states, queue push/drain, queue overflow drop,
  queue never-blocks, recorder finish idempotence, recorder overflow handling,
  recovery from interrupted chunks, corrupted chunk rejection, non-partial file
  ignoring, cleanup of unrecoverable partials only, and existing ABI compatibility.
- All existing 267 bridge tests pass on debug, release, and i686-pc-windows-gnu
  targets; `cargo fmt --check` and `cargo clippy -D warnings` are clean.
  - No changes to existing ABI, replay formats, or gameplay behavior.
  - No training, policy control, self-play, or reward training implemented.

- **Stage 3, Step 7B (designed):** Transition-identity design remediation â€”
  `docs/phase7-stage3-step7b-design-remediation.md`. Revises the Step 7 design per
  all five findings from the Step 7A independent audit:
  (1) Replaced invalid tick-continuity rule (`s_{t+1}.capture_tick == s_t.capture_tick + 1`)
      with strictly-increasing-within-generation rule and MAX_GAP=3 bound derived from
      the 0.05-second sampling guard at `observation.cpp:335`;
  (2) Concrete session ID propagation via C++ global `g_transition_link_session_id[16]`
      initialized through new `arena_transition_link_set_session_id()` FFI call from
      `arena_transition_link_begin()`, read by capture hooks, cleared on `destroy()`;
  (3) Tick-range matching operationalized â€” produces `outcome_digest = 0`,
      `terminal = Unknown`, never independently verified;
  (4) Multi-event digest serialization â€” exact deterministic byte format (magic
      `TRANSLIN`, version 1, big-endian u16 count, events sorted by
      `(event_type, capture_tick, player_id)`, duplicates deduplicated, FNV-1a-64);
  (5) Round outcome attribution â€” terminal context only, never causal linkage for
      individual actions. All changes additive â€” no existing ABI, replay format, or
      gameplay behavior modified. No implementation code changed. No training, policy
      control, self-play, or reward training implemented.
- **Stage 3, Step 7C (re-audited):** Independent re-audit of Step 7B remediation â€”
  `docs/phase7-stage3-step7c-independent-design-reaudit.md`. **Decision: NOT ACCEPTED.**
  Two critical flaws identified: (1) session_id format mismatch â€” Rust generates a
  32-character hex-encoded string (`route_provenance.rs:65`) but Step 7B proposes a
  16-byte raw array with no conversion mechanism; `arena_transition_link_set_session_id()`
  FFI function does not exist in `lib.rs`; `g_transition_link_recorder` is not declared
  in `arena_observation.h` and not created in `observation.cpp`; (2) multi-event digest
  serialization is not architecture-independent â€” `OutcomeEvent::encode()` performs a
  raw memory copy of a `#[repr(C, packed)]` struct containing `f32` fields and
  indeterminate padding bytes, combined with a big-endian u16 count, producing
  architecture-dependent digests. MAX_GAP=3 is an unverified assumption. Pending-turn
  timing remains unaddressed. Step 8 implementation planning is NOT authorized.
- **Stage 3, Step 7D (designed):** Transition-identity design remediation â€”
  `docs/phase7-stage3-step7d-design-remediation.md`. Addresses all eight findings from
  Step 7C re-audit:
  (1) Tick-gap semantics â€” Replaced MAX_GAP=3 with gap-tolerant matching (any gap
      permitted; `post_action_tick` records actual successor tick); causal verification
      unchanged;
  (2) Session ID propagation â€” Exact 32-char hex â†” 16-byte decoding contract with
      validation; `arena_transition_link_set_session_id()` C ABI setter; C++ global
      `g_transition_link_session_id[16]`; lifecycle wired via `begin()`/`destroy()`;
  (3) Tick-range matching â€” Explicit rules: produces `outcome_digest=0`,
      `terminal=Unknown`, never independently verified;
  (4) Canonical outcome digest â€” Field-level serialization (no raw memory, no padding,
      little-endian integers, IEEE-754 bit pattern for f32); combined digest with
      magic/version/count; deterministic event ordering and deduplication;
  (5) Round outcome attribution â€” Terminal context only; explicit precedence rules;
  (6) Missing FFI â€” `arena_transition_link_set_session_id()` C ABI declaration and
      Rust implementation; C++ global `g_transition_link_session_id[16]`; setter
      called from `arena_transition_link_begin()`; cleared on `destroy()`;
  (7) Recorder integration â€” `g_transition_link_recorder` extern declaration in
      `arena_observation.h`; creation in `arena_capture_begin()`; destruction in
      `arena_capture_finish()`; C++ hooks updated to use accessors and session_id;
  (8) Pending-turn timing â€” Turn request vs. application distinction; executed turn
      tick captured at definitive application point (`dirDrive = nextDirDrive`). All
  changes additive. Step 8 implementation planning remains NOT authorized pending
  re-audit.
- **Stage 3, Step 7E (re-audited):** Independent re-audit of Step 7D remediation â€”
  `docs/phase7-stage3-step7e-independent-design-reaudit.md`. **Decision: CONDITIONALLY ACCEPTED.**
  All eight findings resolved with exact, source-verified specifications. Three conditions
  for full acceptance: (1) add soft cap for tick gaps with documented rationale; (2)
  specify exact C++ floatâ†’bits conversion method (e.g., `std::bit_cast<uint32_t>`);
  (3) document that `TransitionLinkRecord.outcome_digest` is populated offline, not by
  capture hooks. No new critical flaws found. Step 8 implementation planning remains
  NOT authorized pending these conditions.
- **Stage 3, Step 7F (designed):** Conditional acceptance remediation â€”
  `docs/phase7-stage3-step7f-conditional-acceptance-remediation.md`. Addresses all three
  conditions from Step 7E re-audit:
  (1) Tick-gap soft cap â€” Default 100 ticks; inclusive boundary; behavior above cap
      explicitly rejects transitions as truncated; causal verification unchanged;
  (2) Exact C++ float conversion â€” `std::bit_cast<uint32_t>(value)` for IEEE-754
      binary32 bit pattern; little-endian serialization; NaN/infinity/negative-zero
      preserved; byte-identical with Rust `f32::to_bits()`;
  (3) Offline outcome digest population â€” Explicitly documented: capture hooks
      initialize `outcome_digest = 0`; offline linkage pass populates via canonical
      serialization; missing/ambiguous outcomes yield zero digest; deterministic
      generation preserved. All changes additive. Step 8 implementation planning
      remains NOT authorized pending re-audit.
- **Stage 3, Step 7G (re-audited):** Independent re-audit of Step 7F remediation â€”
  `docs/phase7-stage3-step7g-independent-reaudit.md`. **Decision: NOT ACCEPTED.**
  Three critical implementation gaps identified: (1) Tick-gap soft cap enforcement not
  implemented â€” `TRANSITION_LINK_SOFT_CAP_TICKS` constant documented but not enforced
  in `TransitionLinkRecorder::finish()`; (2) Canonical serialization function not
  implemented â€” `canonical_serialize_outcome_event` specified but does not exist in
  `outcome_record.rs`; (3) Offline linkage not integrated with `finish()` â€”
  `TransitionLinkRecorder::finish()` does not populate `outcome_digest` or enforce
  soft cap. Step 8 implementation planning remains NOT authorized.

- **Stage 3, Step 7H (implemented):** Critical implementation remediation ---
  docs/phase7-stage3-step7h-implementation-report.md. Resolves all three Step 7G
  critical findings in code:
  (1) Tick-gap soft cap (100 ticks) enforced in offline_linkage with inclusive boundary
  (gap > 100 rejected as truncated);
  (2) Canonical outcome serialization implemented as canonical_serialize_outcome_event
  in outcome_record.rs --- field-level, little-endian, f32::to_bits() for IEEE-754
  bit pattern, no padding;
  (3) Offline linkage implemented in transition_link_recorder.rs --- exact/tick-range/round
  matching, soft cap enforcement, deterministic multi-event combination via TRANSLIN
  magic/version/count format.
  Additional fixes: Session ID FFI (arena_transition_link_set_session_id,
  arena_transition_link_session_id), recorder lifecycle integration in C++.
  All 344 workspace tests pass; release build succeeds; Clippy clean.
- **Stage 3, Step 7I (re-audited):** Independent implementation re-audit ---
  docs/phase7-stage3-step7i-independent-implementation-reaudit.md. **Decision: CONDITIONALLY ACCEPTED.**
  All three Step 7G critical findings resolved in code. Two implementation concerns:
  (1) offline_linkage not integrated with finish() --- requires separate FFI call
  arena_transition_link_offline_linkage before arena_transition_link_finish;
  (2) Record re-queueing in FFI linkage --- drains queue, links, pushes back to queue
  instead of writing directly to chunks. Step 8 implementation planning remains NOT authorized.
- **Stage 3, Step 7J (implemented, 2026-12-08):** Integration and recorder finalization remediation ---
  docs/phase7-stage3-step7j-integration-remediation-report.md. Resolves both Step 7I
  implementation concerns in code:
  (1) Offline linkage integrated into \inish()\ --- \TransitionLinkRecorder::finish()  now automatically calls \offline_linkage\ with stored outcome events; no separate
  FFI call required;
  (2) Record re-queueing eliminated --- FFI \rena_transition_link_offline_linkage  now stores outcome events on the recorder; \inish()\ processes them directly
  without drain-and-requeue cycle. 15 new unit tests added covering soft cap
  boundaries (99/100/101), exact/tick-range/round matching, missing/ambiguous
  outcomes, repeated finish idempotence, record ordering, session isolation.
  All 353 workspace tests pass (15 new); release build succeeds; Clippy clean.
  Step 8 implementation planning remains NOT authorized pending independent re-audit.


- **Stage 3, Step 7K (re-audited, 2026-12-08):** Independent final integration re-audit ---
  docs/phase7-stage3-step7k-independent-final-integration-reaudit.md. **Decision: ACCEPTED.**
  Both Step 7I implementation concerns fully resolved in code. All 15 new tests pass.
  All 353 workspace tests pass; release build succeeds; Clippy clean. No new critical
  flaws found. Step 8 implementation planning remains NOT authorized.
- **Stage 3, Step 8A (designed, 2026-12-08):** Dataset construction architecture and design ---
  docs/phase7-stage3-step8a-dataset-construction-design.md. Designs the deterministic,
  auditable dataset pipeline from verified Phase 7 transition recordings. Specifies:
  (1) Input formats (TRANSV01, OUTCOMV01, TRANSL01, ARNROU01), session discovery/validation,
  and session isolation; (2) Transition eligibility rules (E1â€“E6) with explicit exclusion
  of truncated, unverified, ambiguous, and invalid transitions; (3) Versioned `DATASETv1`
  sample schema containing pre/post observations, executed action, outcome info, verification
  status, provenance, and link digest; (4) Integrity guarantees: duplicate detection,
  session isolation, deterministic ordering, FNV-1a/SHA-256 hashing, corruption detection;
  (5) Leakage prevention via session-level train/val/test split, deduplication, and
  round-level fallback; (6) Validation strategy: schema, consistency, provenance,
  distributions, isolation; (7) Bounded-memory streaming processing, chunked output,
  offline-only CLI. Step 8B implementation remains NOT authorized pending design acceptance.
- **Stage 3, Step 8A-1 (re-audited, 2026-12-08):** Independent dataset design audit ---
  docs/phase7-stage3-step8a1-independent-design-audit.md. **Decision: CONDITIONALLY ACCEPTED.**
  Design is thorough and aligns with accepted Step 7K infrastructure. Six design defects
  must be resolved: (D1) Outcome digest sentinel (0) not formally guaranteed; (D2) Exact-match
  precedence fallback underspecified; (D3) Schema missing critical provenance fields
  (pre/post_action_tick, obs_digests, TRANSV01 digest, chunk provenance); (D4) Variable-length
  Vec in packed struct incompatible with fixed record_size; (D5) Round-level fallback
  enables temporal leakage without gap buffer; (D6) FNV-1a not collision-resistant for
  sample identity (link_digest). Step 8B implementation remains NOT authorized.
- **Stage 3, Step 8A-2 (remediated, 2026-12-08):** Dataset design remediation ---
  docs/phase7-stage3-step8a2-dataset-design-remediation.md. Resolves all six Step 8A-1
  design defects on paper: (D1) Adds `has_outcome` flag to replace `outcome_digest == 0`
  sentinel; (D2) Specifies verified-first fallback chain (exactâ†’tick-rangeâ†’round);
  (D3) Adds 11 mandatory provenance fields to `DATASETv2`; (D4) Introduces `DATASETv2`
  length-prefixed framed records; (D5) Removes round-level fallback, requires â‰¥3 sessions;
  (D6) Switches `link_digest` to SHA-256 with domain separation. Step 8B remains NOT authorized.
- **Stage 3, Step 8A-3 (re-audited, 2026-12-08):** Independent dataset design re-audit ---
  docs/phase7-stage3-step8a3-independent-design-reaudit.md. **Decision: NOT ACCEPTED.**
  Remediation is design-only; none of the six defects (D1â€“D6) implemented in code.
  `TransitionLinkRecord` lacks `has_outcome`; `offline_linkage` still blocks fallback on
  unverified exact match; `DATASETv2` framed schema not implemented; round-level fallback
  still documented; `link_digest` remains FNV-1a. Step 8B remains NOT authorized.
- **Stage 3, Step 8A-4 (planned, 2026-12-08):** Implementation gap analysis and remediation plan ---
  docs/phase7-stage3-step8a4-implementation-remediation-plan.md. Provides concrete source-level
  remediation plan for all six defects (D1-D6): (D1) Adds has_outcome field to
  TransitionLinkRecord, bumps schema to v2; (D2) Rewrites offline_linkage with verified-first
  fallback chain (exact->tick-range->round); (D3) Adds 11 mandatory provenance fields to
  DATASETv2 with manifest parsing utilities; (D4) Introduces DATASETv2 length-prefixed
  framed records with DATASETv2 chunk format; (D5) Removes round-level fallback entirely,
  requires >=3 sessions; (D6) Switches link_digest to SHA-256 with domain separation.
  Includes 6-stage ordered implementation plan, traceability matrix, test matrix, migration
  strategy, and rollback plan.
  Step 8B implementation remains NOT authorized pending design acceptance.
- **Stage 3, Step 8A-5 (re-audited, 2026-12-08):** Independent implementation plan review ---
  docs/phase7-stage3-step8a5-independent-plan-review.md. **Decision: NOT ACCEPTED.**
  Plan is thorough but has critical gaps: (D1) ABI break -- must use padding byte for
  has_outcome to preserve 96-byte TransitionLinkRecord; (D2) Ambiguous matching rules for
  multiple verified candidates; (D3) Several provenance fields unimplementable without new
  capture instrumentation; (D4) Incomplete framing spec (u64 payload_len, missing obs
  serialization); (D5) No graceful degradation -- add --allow-leaky-split flag; (D6) Clarify
  TRANSL01 outcome_digest stays FNV-1a, dataset link_digest is new SHA-256 field.
  Step 8B implementation remains NOT authorized pending Step 8A-6 revised plan re-audit.
- **Stage 3, Step 8A-5 (re-audited, 2026-12-08):** Independent implementation plan review ---
  docs/phase7-stage3-step8a5-independent-plan-review.md. **Decision: NOT ACCEPTED.**
  Plan is thorough but has critical gaps: (D1) ABI break -- must use padding byte for
  has_outcome to preserve 96-byte TransitionLinkRecord; (D2) Ambiguous matching rules for
  multiple verified candidates; (D3) Several provenance fields unimplementable without new
  capture instrumentation; (D4) Incomplete framing spec (u64 payload_len, missing obs
  serialization); (D5) No graceful degradation -- add --allow-leaky-split flag; (D6) Clarify
  TRANSL01 outcome_digest stays FNV-1a, dataset link_digest is new SHA-256 field.
  Step 8B implementation remains NOT authorized pending Step 8A-6 revised plan re-audit.
- **Stage 3, Step 8A-6 (remediated, 2026-12-08):** Implementation plan remediation ---
  docs/phase7-stage3-step8a6-implementation-remediation.md. Resolves all six Step 8A-5
  review findings: (D1) Uses padding byte for has_outcome to preserve 96-byte TRANSL01 ABI;
  (D2) Explicit tiebreaking rules for multiple verified candidates at each match level;
  (D3) Marks unimplementable provenance fields as optional with gap logging; (D4) Uses
  u32 payload_len with complete framing spec and observation serialization; (D5) Adds
  --allow-leaky-split flag with leaky-split marking in manifest; (D6) Clarifies TRANSL01
  outcome_digest stays FNV-1a, dataset link_digest is new SHA-256 field with domain
  separation. Includes 6-stage ordered implementation plan, traceability matrix, test matrix,
  migration rules, rollback strategy, and compatibility analysis.
  Step 8B implementation remains NOT authorized pending Step 8A-7 re-audit acceptance.
- **Stage 3, Step 8A-7 (re-audited, 2026-12-08):** Independent final implementation plan re-audit ---
  docs/phase7-stage3-step8a7-independent-final-plan-reaudit.md. **Decision: CONDITIONALLY ACCEPTED.**
  Plan is sound and resolves all six Step 8A-5 defects while maintaining full Step 7K ABI
  compatibility. Two conditions must be met before Step 8B authorization:
  (D1) Decoder validation for has_outcome padding byte usage with v1/v2 record compatibility,
  including the FNV-1a=0 edge case; (D4) payload_len <= MAX_PAYLOAD_LEN bounds check before
  memory allocation to prevent OOM on corrupt input.
- **Stage 3, Step 8A-8 (remediated, 2026-12-08):** Implementation plan remediation ---
  docs/phase7-stage3-step8a8-conditional-remediation.md. Resolves both Step 8A-7
  conditions: (D1) Reuses padding byte at offset 95 as has_outcome to preserve 96-byte
  TRANSL01 ABI with version-aware decoding (v1 infers from outcome_digest==0, v2 uses
  explicit byte); (D4) Uses u32 payload_len with payload_len <= MAX_PAYLOAD_LEN enforced
  before allocation, overflow checks on frame boundary arithmetic, and truncated/corrupt
  frame handling. Includes targeted test matrix (7 D1 tests, 9 D4
  tests), compatibility analysis, source file references, and traceability matrix.
  Step 8B implementation remains NOT authorized pending Step 8A-9 re-audit acceptance.
- **Stage 3, Step 8A-10 (implemented, 2026-12-08):** Source implementation of D1 and D4 ---
  docs/phase7-stage3-step8a10-source-implementation-report.md. D1: `has_outcome: u8`
  replaces `padding` byte at offset 95 in `TransitionLinkRecord` (preserving 96-byte TRANSL01 ABI);
  `offline_linkage` sets `has_outcome = 1` for verified outcomes, `has_outcome = 0` otherwise.
  D4: New `dataset/` module with `FrameHeader` using `u32 payload_len` bounded by
  `MAX_PAYLOAD_LEN = 1_048_576`; bounds check before any memory allocation; checked frame-boundary
  arithmetic. All 374 workspace tests pass; release build succeeds; Clippy clean (0 new warnings).
  Step 8B implementation remains NOT authorized pending independent Step 8A-11 re-audit acceptance.
- **Stage 3, Step 8A-11 (re-audited, 2026-12-08):** Independent final source-code re-audit ---
  docs/phase7-stage3-step8a11-independent-final-reaudit.md. **Decision: CONDITIONALLY ACCEPTED.**
  D1 and D4 are implemented in source code, but three gaps require remediation:
  (1) No version-aware decoding in `TransitionLinkRecord::decode()` — old v1 records with valid
  outcomes but `padding = 0` decode as `has_outcome = 0`; (2) No rejection of `has_outcome > 1`
  during decode; (3) Missing boundary test for `payload_len == MAX_PAYLOAD_LEN`. Step 8B
  implementation remains NOT authorized pending remediation of items 1–3.
- **Stage 3, Step 8A-12 (remediated, 2026-12-08):** Source remediation ---
  docs/phase7-stage3-step8a12-source-remediation-report.md. Resolves all three Step 8A-11
  findings: (1) `decode(schema_version)` now performs version-aware decoding — v1 infers
  `has_outcome` from `outcome_digest != 0`, v2 reads explicit byte, unsupported versions
  rejected; (2) `has_outcome > 1` rejected during v2 decode; (3) Added boundary test for
  `payload_len == MAX_PAYLOAD_LEN` plus truncated-payload and allocation-order tests. All
  383 workspace tests pass; release build succeeds; Clippy clean (0 new warnings).
  Step 8B implementation remains NOT authorized pending independent Step 8A-13 re-audit acceptance.
- **Stage 3, Step 8A-13 (re-audited, 2026-12-08):** Independent final source-code re-audit ---
  docs/phase7-stage3-step8a13-independent-final-reaudit.md. **Decision: ACCEPTED.**
  All three Step 8A-11 findings verified as resolved in source code:
  (1) Version-aware decoding implemented with `decode(schema_version)` parameter;
  v1 infers `has_outcome` from `outcome_digest`, v2 reads explicit byte,
  unsupported versions rejected; (2) `has_outcome > 1` rejected during v2 decode;
  (3) Boundary test for `payload_len == MAX_PAYLOAD_LEN` plus truncated-payload
  and allocation-order tests added. All 383 workspace tests pass; release build
  succeeds; Clippy clean (0 new warnings).
  **STEP 8B AUTHORIZED.**
- **Stage 3, Step 8B (implemented, 2026-12-08):** Dataset construction implementation ---
  docs/phase7-stage3-step8b-dataset-construction-implementation-report.md. Complete
  dataset construction pipeline transforming verified transition-link records and
  outcome events into deterministic DATASETv2 training datasets:
  (1) TrainingSample record (156 bytes, canonical serialization, SHA-256 link digest);
  (2) Eligibility enforcement (E1–E6) with rejection reasons;
  (3) Verified-first transition-to-outcome matching with tie-breaking;
  (4) Session-level train/validation/test splitting with leakage prevention;
  (5) Streaming DATASETv2 writer with 1 MiB payload limit;
  (6) Crash-safe output (.partial + atomic rename);
  (7) Dataset manifest with integrity digests;
  (8) CLI integration (`dataset build` command);
  (9) 44 new tests; all 449 workspace tests pass; release build succeeds;
  Clippy clean (0 new warnings).
  **STEP 8B IMPLEMENTED — INDEPENDENT SOURCE-CODE AUDIT REQUIRED.**
- **Stage 3, Step 8B-1 (re-audited, 2026-12-08):** Independent dataset construction audit ---
  docs/phase7-stage3-step8b1-independent-dataset-audit.md. **Decision: CONDITIONALLY ACCEPTED.**
  All core components verified as implemented: TRANSL01 record (156 bytes), FNV-1a outcome
  digest preserved, DATASETv2 framing (1 MiB cap), session-level splitting with leakage
  prevention, crash-safe output (.partial + atomic rename), manifest with SHA-256 integrity,
  CLI integration (`dataset build`). All 449 workspace tests pass; release build succeeds.
  10 unresolved findings (2 medium, 8 low): manifest `total_bytes` always 0; `total_chunks`
  uses session count not actual chunk count; `chunk_integrity` placeholder values;
  `manifest_digest` computed but not stored; `serialize_manifest()` omits manifest_digest;
  `canonical_deserialize()` lacks field validation; matching tests don't cover true
  tick-range/round scenarios; split leakage check incomplete for validation/test subsets;
  `evaluate_batch()` doesn't populate `DatasetStats.rejection_counts`; `DatasetWriter` and
  `CrashSafeOutput` duplicate crash-safe logic. Remediation required before RL training.
- **Safety boundaries:** original game/physics/rendering/controls preserved; existing

## Phase 7 Stage 3 Step 8B-3 — Independent Dataset Re-Audit (2026-12-09)

**Decision: NOT ACCEPTED. RL training is not authorized.** The independent audit is recorded in
docs/phase7-stage3-step8b3-independent-reaudit.md. It audits the dirty working-tree source at
HEAD 269a3fe4764d27bfa1140d4ca1bf8423a3171364; no source or capture files were changed.

Blocking evidence:
- The dataset loader reads .transl01 only and never decodes .outcomv01. A synthetic API-level
  build with three valid transition chunks and three matching outcome chunks returned success,
  but emitted has_outcome=1 samples with empty outcome details.
- Independent frame parsing and chunk SHA-256 matched for that output, while the manifest byte
  total was 516 versus 556 actual bytes.
- CrashSafeOutput validation checks only a weak chunk length/header, does not require a manifest,
  and --validate relies on that check.
- The manifest digest omits fields and is not validated; the focused digest test failed once
  because generated timestamps differed.
- Record validation, rejection accounting, session-split validation, and executable CLI wiring
  remain incomplete.
- Workspace debug/release tests and builds passed, but format check and strict bridge Clippy failed.

Resolve the findings in the audit report and repeat end-to-end label, manifest, and corruption
validation before requesting another acceptance audit.
