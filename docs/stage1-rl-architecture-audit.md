# Phase 7 Stage 1 — RL Architecture Audit

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 1 (Architecture Audit and Training Design)  
**Status:** Complete — read-only audit, no implementation changes  
**Date:** 2026-12-06  

---

## 1. Existing reusable components

The following components from Phases 3B–6 are available for Phase 7 to build on:

### 4. AI / planner (bridge)
| Component | File | Role |
|---|---|---|
| `arena_ai_decide` | `integration/bridge/src/ai.rs:162` | C ABI: validate observation, decide turn {-1,0,1}, write `ArenaAiAction` |
| `arena_ai_plan` | `integration/bridge/src/ai/planner.rs:133` | C ABI: score turns with lookahead, return `(turn, score_margin)` |
| `planner::plan_scored` | `integration/bridge/src/ai/planner.rs:62` | Deterministic scored planner: safe_time + space + options − threats |
| `ArenaAiObservation` | `integration/bridge/src/ai.rs:35` | 344-byte fixed ABI observation: self_player, sensors[3], nearby[8], legal_turns |
| `ArenaAiAction` | `integration/bridge/src/ai.rs:51` | 16-byte fixed ABI action: version, size, cycle_generation, turn |
| `ArenaAiLookahead` | `integration/bridge/src/ai.rs:209` | 72-byte lookahead: horizon, headings[3], exits[3][3] |
| Shadow worker | `integration/bridge/src/ai/shadow.rs` | Background worker that consumes observations, logs planner decisions |
| Shadow replay (ARNREP02) | `integration/bridge/src/ai/shadow/replay.rs` | Fixed-size replay log of (obs, look, status, turn, margin); deterministic `verify` |

### 4. Observation / recorder (bridge)
| Component | File | Role |
|---|---|---|
| `ArenaObservation` (ABI v2) | `integration/bridge/src/observation.rs:180` | Full game observation: bounds, game_state, walls, players |
| `arena_validate_and_construct` | `integration/bridge/src/observation.rs:315` | Validates observation, produces `ArenaCaptureSummary` |
| `OwnedRecord` / `write_sequence` / `read_sequence` | `integration/bridge/src/route_sequence.rs` | ARNROU01 observation sequence, integrity-checked |
| Recorder + provenance | `route_record.rs`, `route_provenance.rs` | Bounded sidecar, SHA-256 digests, atomic `.partial`+rename writes |
| Reconciliation | `route_reconcile.rs` | Manifest validation, completeness, fully_verified status |
| Recovery | `route_recovery.rs` | Verified-chunk recovery into new incomplete output (source unchanged) |

### 4. Spatial intelligence / opponent tracking (bridge + engine)
| Component | File | Role |
|---|---|---|
| `arena_intelligence` | `src/arena_intelligence/mod.rs` | Spatial grid, territory, reachability from `ArenaObservation` |
| `opponent_shadow` | `integration/bridge/src/ai/shadow/opponent_shadow.rs` | Phase 5 opponent tracking |
| `route_candidates` / `route_escape` / `route_score` | `route_*.rs` | Phase 6 route evidence and scoring terms |

### 4. Engine replay (library)
| Component | File | Role |
|---|---|---|
| `ReplayWriter` / `ReplayReader` | `src/replay.rs` | RUSTTICK input-frame stream (left/right/brake/restart per tick) |
| `World` / `TickClock` / `DigitalInput` | `src/world.rs`, `src/clock.rs`, `src/input.rs` | Fixed-tick simulation, input queue |

### 4. C++ bridge
| Component | File | Role |
|---|---|---|
| `observation.cpp` | `integration/bridge/src/observation.cpp` | Native capture hook: `arena_capture_step` submits observations to recorder/shadow |
| `arena_observation.h` | `integration/include/arena_observation.h` | C ABI: `ArenaRouteRecordStats` (96 bytes), recorder begin/submit/shutdown/destroy |

---

## 2. Missing data and interfaces

The existing recorder and observer capture rich **state** information but do not record
the **transition tuple** `(s_t, a_t, s_{t+1}, r_t, terminal_t)` required for RL. The
following are explicitly missing and must not be inferred or approximated:

| # | Missing item | Why it is required | Current status |
|---|---|---|---|
| 1 | **Actual actions taken** | RL needs the action actually executed at each tick. The shadow worker records *planner decisions* (what the planner would do), not executed actions. | Not recorded. Recorder stores `ArenaObservation` chunks; shadow stores planner decisions. No human/executed action stream is captured. |
| 2 | **Subsequent observations** | A transition requires `s_t` and `s_{t+1}` paired with the intervening action. | Individual ARNROU01 chunks exist but no explicit successor linkage. |
| 3 | **Collision and elimination outcomes** | Terminal signal (crash/death) defines episode end and survival reward. | `arena_validate_and_construct` validates aliveness per snapshot but does not record *when* or *why* a player was eliminated. |
| 4 | **Round completion and terminal results** | Win/loss outcome required for outcome-based reward. | `game_state.alive_players` / `total_players` present per snapshot; no round-level win/loss record written to capture. |
| 5 | **Reward attribution** | No reward function is defined or stored. | None exists. Must be designed and computed offline from outcomes. |
| 6 | **Opponent behaviour and identity continuity** | Opponent modelling needs opponent identity across ticks linked to actions/outcomes. | Phase 5 opponent tracking exists (`opponent_shadow`) but not integrated into recorder chunks as a training target. |

**Critical rule documented:** Shadow planner decisions must not be labelled as executed
actions. The replay contains "what the planner would decide" given an observation; it
does not contain "what the player actually did." Using planner decisions as training
targets produces behaviour cloning of the existing heuristic, not RL from human
demonstration.

### 2.1 Missing interfaces (to be defined in Stage 2)

- A capture interface that records the executed player action alongside each observation
- A successor-observation linkage (chunk-to-chunk transition table)
- A round-level outcome record (win/loss, elimination tick, surviving player)
- A reward computation interface (offline, derived from outcomes)
- A dataset schema with versioned manifest and SHA-256 integrity (extending Phase 6 provenance)

---

## 3. Proposed architecture and data flow

All components below are **offline-only** and **read-only with respect to the live game**:

```
Recorded/synthetic observations (ARNROU01 chunks + shadow replays)
        |
        v
[Stage 2] Dataset builder: attach executed actions, successor obs, outcomes, rewards
        |
        v
Versioned dataset (SHA-256 manifest, bounded sidecar per Phase 6 pattern)
        |
        v
Offline policy evaluation / self-play (two independent instances, no shared state)
        |
        v
Evaluation vs. fixed baseline (existing deterministic planner, decision checksum)
        |
        v
Versioned policy checkpoint + regression report (SHA-256)
```

### 3.1 State
Use `ArenaAiObservation` as the state input (validated, 344 bytes, layout-asserted).
Derived features (spatial grid, territory, reachability, opponent tracks) computed
offline from `ArenaObservation` via `arena_intelligence` and Phase 5 opponent tracking.
State never flows back into the live planner or controls in Phase 7.

### 3.2 Action
Reuse `turn ∈ {-1, 0, 1}` from `ArenaAiAction`, constrained by `legal_turns`. `DECLINE`
is terminal/invalid, not an action.

### 3.3 Reward
Derived from measurable outcomes: survival to round end, round completion/win, time
alive, distance travelled without collision. Requires the missing terminal data (Section 2).

### 3.4 Episode
- Start: round begin (generation increment)
- Step: each validated observation tick
- Terminal: player elimination, round end, capture-window end
- Truncation: recorder shutdown, manifest incomplete, missing sidecar

### 3.5 Determinism and reproducibility
- Reuse `ARNREP02` shadow replay format (fixed-size, padding-free ABI)
- Extend replay record additively with reward/terminal fields (versioned)
- Dataset manifest: SHA-256 digests following Phase 6 provenance pattern
- Policy checkpoints: versioned by SHA-256; regression detection via decision checksum
  against a fixed baseline replay

### 3.6 Self-play
- Two independent policy instances, no shared state, no parameter sharing in Stage 1
- Each consumes its own recorded observation stream
- Match outcome derived from recorded round results, not live interaction
- No action injection

### 3.7 Memory and performance
- Bounded allocations (Phase 6 pattern: bounded sidecars, bounded chunks)
- Fixed-size `#[repr(C)]` structs with layout assertions
- No garbage collector; Rust ownership model
- CPU-bound offline processing acceptable; no real-time constraint for training

---

## 4. Candidate learning approaches (trade-off analysis)

| Approach | Fit | Trade-offs |
|---|---|---|
| Offline RL / batch RL from recorded transitions | Best initial fit; no live interaction | Requires missing transition data (Section 2). Without executed actions, reduces to behaviour cloning of the planner. |
| Behaviour cloning of the existing planner | Trivially feasible from shadow replays | Copies the heuristic, not an improvement. No exploration, no outcome reward. Not true RL. |
| Self-play (tabular / small parametric) | Feasible offline once transitions exist | Requires reward signal and terminal outcomes. Slow without a simulator to generate new episodes. |
| Model-based RL with Rust world simulator | `World`/`TickClock`/`DynamicGrid` could simulate | Movement rules are application-owned, not in reusable crate. Out of scope for Stage 1. |
| Large deep RL / external framework | Rejected | Violates "no unnecessary heavyweight dependencies" and "no external LLM/Qwen". |

**Recommendation:** Stage 1 is audit and design only. Do not implement a learning
algorithm. Document the missing capture interfaces; Stage 2 defines them before any
training code is written.

---

## 5. Determinism and reproducibility strategy

- All training data derives from recorded inputs (ARNROU01 chunks + shadow replays)
- `verify_shadow_replay` / `ARNREP02` checksums confirm identical inputs → identical
  planner decisions; extend to dataset manifests
- Dataset manifest: SHA-256 digest of all dataset files (Phase 6 provenance pattern)
- Policy checkpoints versioned by SHA-256
- Regression detection: decision checksum compared against fixed baseline replay on the
  same recorded inputs

---

## 6. Testing and evaluation strategy

| Test type | Approach |
|---|---|
| No live game tests | All testing offline on recorded/synthetic data |
| Replay determinism | Existing `verify_shadow_replay` confirms identical inputs → identical decisions |
| Baseline comparison | Candidate policy vs. existing `planner::plan_scored` on same inputs; checksum must match or be explained |
| Transition integrity | Unit tests: recorded `(s_t, a_t, s_{t+1})` tuples internally consistent (generation/tick ordering, no duplicate keys) |
| Bounded allocations | Assert bounds in tests (Phase 6 pattern) |
| ABI stability | `ArenaAiObservation` (344 B) and `ArenaAiAction` (16 B) layout assertions must pass |

---

## 7. Memory and performance constraints

- Bounded allocations following Phase 6 patterns (bounded sidecars, bounded chunks)
- Fixed-size `#[repr(C)]` observation/action/lookahead structs with layout assertions
- No garbage collector; Rust ownership and borrowing
- Offline CPU-bound processing; no real-time constraint for training
- No heavyweight dependencies; no external ML frameworks in Stage 1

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

- Stage 1 is audit and design only; no RL algorithm is implemented
- No live game integration, no action injection, no automatic control
- Existing captures contain observations but not executed actions; cannot be used directly
  for RL training without the missing fields

### Acceptance criteria for Stage 1

- [x] `docs/stage1-rl-architecture-audit.md` exists (this document)
- [x] `docs/phase7-rl-self-play-plan.md` exists (Phase 7 plan)
- [x] `ROADMAP.md` updated to show Phase 7 Stage 1 status
- [x] No implementation code changed (read-only audit)
- [x] All existing tests continue to pass (validation run completed below)
- [x] Safety boundaries explicitly documented

---

## 9. Validation performed (read-only)

The following existing checks were run with **no implementation changes**:

| Check | Command | Result |
|---|---|---|
| Workspace debug tests | `cargo test --workspace --locked` | 212 passed, 0 failed, 26 ignored |
| Workspace release tests | `cargo test --release --workspace --locked` | 212 passed, 0 failed, 26 ignored |
| Formatting | `cargo fmt --all -- --check` | clean |
| Strict Clippy | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | clean |
| i686 release bridge tests | `cargo test -p retrocycles-arena-bridge --release --target i686-pc-windows-gnu --locked` | 212 passed, 0 failed, 26 ignored |

Existing captures under `artifacts/` and the previously verified executable
`build/integrated-client/Retrocycles.exe` were not modified.

---

## 10. Stage progression

- **Stage 1 (this document): Architecture audit and training design — COMPLETE.**
- **Stage 2 (not started):** Define the capture interface for executed actions and
  outcomes; design the dataset schema; prototype offline transition construction from
  synthetic data. No implementation beyond Stage 1 is authorized by this plan.

## C01 recording-capacity update (2026-12-12)

The route observation recorder supports up to 4,096 submitted observations per capture: five minutes at up to 12.8 observations/second (3,840 expected), with 256 records of headroom. This is a hard bound, not an unlimited-session claim. The recorder preserves its existing ARNROU01 bytes and v1 manifest schema. Any accepted observation beyond the bound is explicitly counted as a capacity drop, and its manifest/shutdown evidence is incomplete; such a capture must be rejected for whole-session use. Capture scope is recorder begin through finish and is measured by submitted observations, including any menu/shutdown observations submitted during that interval. No evidence is inferred for elapsed time where no observation is submitted. The native capture summary exposes capacity, remaining capacity and stream totals.
C01 refinement: route chunks are grouped into four hard-bounded segments of 64 chunks (1,024 observations) each. `segments-v1.csv` uses atomic partial/final writing and readback, explicit chunk and record boundaries, first/last route keys, per-segment manifest-row SHA-256, previous-receipt SHA-256 and a receipt hash. Flat ARNROU01 chunks and manifest rows remain in place. New manifests require segment receipts; legacy manifests without the marker remain readable. Reconciliation rejects missing, partial, or altered receipts. At 1,025 observations, chunk 64 begins segment 1; over 4,096 observations produces capacity drops and an incomplete manifest.