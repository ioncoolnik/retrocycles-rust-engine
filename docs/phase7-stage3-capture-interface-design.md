# Phase 7 Stage 3 — Step 1C: Executed-Action Capture Interface Design

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 1C (Executed-Action Capture Interface Design)  
**Status:** Complete — read-only design, no implementation changes  
**Date:** 2026-12-06  

---

## 1. Purpose

Design a reliable, bounded, versioned native-to-Rust capture interface for recording
**successfully applied player turns** as `transition-v1` records (the `a_t` component of
the `(s_t, a_t, s_{t+1}, r_t, terminal_t)` transition tuple).

This is a design and audit stage only. **No implementation code changes are authorized.**
No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

The design builds on the Stage 3 Step 1B investigation finding that
`gCycleMovement::DoTurn(int)` at `gCycleMovement.cpp:3548` (`return true`) is the
definitive point where a turn is applied, with `dirDrive = nextDirDrive` committed at
line 3541.

---

## 2. Action Event Schema

### 2.1 Design Principles

- **Versioned:** Every record carries `schema_version`; the format is additive.
- **Fixed-size:** All fields have fixed byte widths; total size is a compile-time
  constant with a `#[repr(C)]` layout assertion (matching existing ABI patterns).
- **Bounded:** Record and chunk sizes are bounded; sidecar follows Phase 6 patterns.
- **Deterministic:** Serialization is pure — identical inputs produce identical bytes.
- **Explicit unknown states:** `unavailable`, `unknown`, `incomplete`, `verified` are
  distinct states, never silently coalesced.
- **No planner-as-action:** `proposed_turn` (planner decision) is a separate field from
  `executed_turn`; they may differ and must never be conflated.

### 2.2 Transition Record (`transition-v1`)

A transition record captures one applied turn event for one player:

| Field | C type | Rust type | Size | Offset | Description |
|---|---|---|---|---|---|
| `schema_version` | `uint32_t` | `u32` | 4 | 0 | Constant 1 |
| `record_size` | `uint32_t` | `u32` | 4 | 4 | `sizeof(TransitionRecord)` |
| `session_id` | `uint8_t[16]` | `[u8; 16]` | 16 | 8 | Session identity (SHA-256 prefix, Phase 6 pattern) |
| `episode_id` | `uint64_t` | `u64` | 8 | 24 | Round/generation identifier |
| `round_number` | `uint32_t` | `u32` | 4 | 32 | Round within session |
| `capture_tick` | `uint64_t` | `u64` | 8 | 36 | Tick of the pre-action observation (`s_t`) |
| `player_id` | `uint32_t` | `u32` | 4 | 44 | Tracked player identity |
| `action_source` | `uint8_t` | `u8` | 1 | 48 | Source: 0=unavailable, 1=human, 2=native_bot, 3=policy, 255=unknown |
| `executed_turn` | `int32_t` | `i32` | 4 | 52 | Action actually applied: -1/0/+1, or `i32::MIN` = unknown |
| `proposed_turn` | `int32_t` | `i32` | 4 | 56 | Planner's proposed decision (shadow), separate from executed |
| `legal_turns` | `uint32_t` | `u32` | 4 | 60 | Bitmask of permitted turns at `s_t` |
| `pre_action_tick` | `uint64_t` | `u64` | 8 | 64 | Tick of `s_t` observation |
| `post_action_tick` | `uint64_t` | `u64` | 8 | 72 | Tick of `s_{t+1}` observation, or 0 if missing |
| `pre_obs_digest` | `uint64_t` | `u64` | 8 | 80 | FNV-1a digest of serialized `s_t` |
| `post_obs_digest` | `uint64_t` | `u64` | 8 | 88 | FNV-1a digest of serialized `s_{t+1}`, or 0 if missing |
| `collision` | `uint8_t` | `u8` | 1 | 96 | 0=no, 1=yes, 2=unknown |
| `elimination` | `uint8_t` | `u8` | 1 | 97 | 0=no, 1=yes, 2=unknown |
| `round_complete` | `uint8_t` | `u8` | 1 | 98 | 0=no, 1=yes, 2=unknown |
| `round_outcome` | `uint8_t` | `u8` | 1 | 99 | 0=none, 1=win, 2=loss, 3=draw, 255=unknown |
| `terminal` | `uint8_t` | `u8` | 1 | 100 | 0=not terminal, 1=terminal, 2=unknown |
| `truncated` | `uint8_t` | `u8` | 1 | 101 | 0=not truncated, 1=truncated |
| `padding` | `uint8_t[2]` | `[u8; 2]` | 2 | 102 | Zero-padded for 8-byte alignment |
| `reserved` | `uint64_t` | `u64` | 8 | 104 | Reserved for future expansion |

**Total record size: 112 bytes** (layout-asserted, `#[repr(C)]`, 8-byte aligned).

The `pre_action_observation` and `post_action_observation` are **not** embedded inline
in the transition record; they are referenced by digest and stored in the associated
ARNROU01 chunks. This keeps transitions bounded and avoids duplicating large
observation payloads.

### 2.3 Validity States

Each evidence field carries one of four explicit states:

| State | Meaning | Encoding |
|---|---|---|
| `unavailable` | Interface does not exist in this build | Explicit sentinel (e.g. `action_source=0`) |
| `unknown` | Interface exists but value not captured | Sentinel (e.g. `executed_turn=i32::MIN`) |
| `incomplete` | Value captured but evidence chain broken | Normal value + `terminal=2` or `truncated=1` |
| `verified` | Value captured and chain complete | Normal value + `terminal`/`round_outcome` known |

A transition is **verified** only when all of: `action_source != unknown`,
`executed_turn != unknown`, both observation digests present and chronology-valid,
and `terminal` known.

---

## 3. Source Attribution

### 3.1 Call-Context Propagation

`gCycle::Act(uActionPlayer *Act, REAL x)` at `gCycle.cpp:3644` has **no source parameter**.
The source (human / native bot / policy / unknown) must be inferred from the call
context or tracked via a side channel.

**Recommended mechanism:** A call-context source variable (thread-local or
engine-global) set at each entry point before calling `gCycle::Act`, and cleared
after:

| Entry point | Source value | Where set |
|---|---|---|
| `su_HandleEvent` (`uInput.cpp:602`) | `human` | Before `keymap[sym]->Activate` |
| AI `Activate` (`gCycle.cpp:644`) | `native_bot` | Before `owner_->Act(...)` |
| Future policy entry | `policy` | Before calling `gCycle::Act` |
| Network extrapolation / sync | `unknown` | `OnNotifyNewDestination` context |
| Default / unclassified | `unknown` | Any other call path |

The capture hook at `gCycleMovement::DoTurn:3548` reads this variable to populate
`action_source` in the transition record.

### 3.2 Nested Calls and Cleanup

- **Nested calls:** `gCycle::Act` does not call itself recursively; nested call
  tracking is not required for the basic design.
- **Early returns:** The source variable must be cleared in all return paths,
  including error returns from `gCycle::Act` (lines 3646-3647, 3682).
- **Exceptions:** C++ exceptions are not used in this codebase (no `throw` in the
  relevant paths); no exception-safety concerns for source cleanup.
- **Source never inferred from timing or turn direction:** Unknown attribution
  remains explicitly unknown (`action_source=255`).

### 3.3 Attribution Options

| Option | Mechanism | Pros | Cons |
|---|---|---|---|
| Call-context tracking | Thread-local/global set at each entry point | Reliable, explicit | Requires setting/clearing at each entry point |
| Call-stack inspection | Walk stack to detect `su_HandleEvent` vs AI `Activate` | No per-call state | Fragile, compiler-dependent, slow |
| Wrapper functions | Wrapper around `Act` that records source before calling | Explicit, type-safe | Requires modifying all call sites |
| Entry-point differentiation | Hook at `su_HandleEvent` (human) and AI `Activate` (bot) separately | Clean separation | Misses direct `Act` calls from other code |

**Recommended:** A call-context source variable (thread-local or engine-global) set
at each entry point before calling `gCycle::Act`, and cleared after. This gives
explicit source attribution with minimal per-call overhead.

---

## 4. Temporal Ordering

### 4.1 Capture Ordering (Per Tick)

The following sequence defines the correct ordering for building a transition record:

1. **Capture pre-action observation (`s_t`):** `arena_capture_step` builds
   `ArenaObservation` and validates via `arena_validate_and_construct`. The recorder
   copies it into an `OwnedRecord` (ARNROU01 chunk). At this point the action for
   tick `t` has **not yet been applied**.

2. **Observe the authoritative action actually applied:** The game applies the
   player's input and advances the simulation one tick. `gCycleMovement::DoTurn`
   returns `true` at line 3548 — this is the executed turn. The `dir` parameter
   (-1/0/+1) is the `executed_turn`.

3. **Capture subsequent observation (`s_{t+1}`):** The next `arena_capture_step`
   invocation produces the post-action observation, copied into a subsequent
   ARNROU01 record with `capture_tick = t+1`.

4. **Associate verified events and outcomes:** Collision/elimination is detected
   when a player's `alive` flag clears between `s_t` and `s_{t+1}`. Round completion
   is detected when `round_number` increments or `alive_players` reaches 1.

5. **Finalize the transition only when all required evidence is available:** A
   transition record is emitted only when `s_t`, `s_{t+1}`, and the executed action
   are all present. If any piece is missing, the transition is recorded with the
   appropriate `unknown`/`incomplete` state and **not** promoted to verified.

### 4.2 Fixed-Tick Boundaries

- The recorder operates on the fixed 120 Hz tick clock (`TickClock`).
- Each transition is keyed by `(generation, round_number, capture_tick)` — the same
  `RouteEvidenceKey` used by ARNROU01.
- `validate_next` (route_sequence.rs) enforces chronology: ticks must be strictly
  increasing within a generation; generation increments imply round transitions.
- A round boundary (`arena_capture_round`, generation increment) starts a new
  episode. Transitions never cross episode boundaries.

### 4.3 Multiple Inputs Within One Tick

- If multiple input frames arrive for one tick, the **last applied input** before
  the simulation step is authoritative. Earlier inputs in the same tick are not
  separate transitions.
- If no input is applied (player idle), `executed_turn=0` (straight) with
  `action_source` reflecting the source.
- `gCycleMovement::DoTurn` enforces timing via `GetNextTurn(dir) <= lastTime`.
  Multiple requests within one tick: only the first to pass timing is applied;
  subsequent requests are queued in `pendingTurns`.

### 4.4 Missing Observations and Player Elimination

- If `s_{t+1}` is missing (recorder gap, rejected observation), the transition for
  tick `t` records `post_action_tick=0`, `post_obs_digest=0`, `terminal=unknown`,
  `truncated=1`. It is **not** verified.
- If a player is eliminated between `s_t` and `s_{t+1}`, `elimination=1`,
  `terminal=1`. The transition is verified if the elimination is detectable from
  the alive-flag delta.
- No false transitions are created across episode boundaries.

### 4.5 Interrupted Recording

- Recorder shutdown, manifest incomplete, missing sidecar → all in-flight transitions
  are `truncated=1`, never verified.
- Partial `.transition-v1` files are preserved (Phase 6 pattern) and never promoted
  automatically.

---

## 5. Bounded Transfer Architecture

### 5.1 Candidate Architectures

| Architecture | Description |
|---|---|
| **A: Fixed-size native event ring buffer** | Pre-allocated ring buffer in native memory; Rust reads via bounded polling |
| **B: Existing observation capture queue** | Reuse the Recorder's `mpsc::sync_channel` queue for transition events |
| **C: Dedicated native-to-Rust bounded queue** | Separate bounded queue for transition events, independent of observation queue |

### 5.2 Evaluation

| Criterion | A: Ring buffer | B: Existing queue | C: Dedicated queue |
|---|---|---|---|
| Thread safety | Requires external locking | Existing channel locking | New locking needed |
| Ownership | Native owns buffer | Shared ownership | Clear native→Rust handoff |
| Memory bounds | Fixed, pre-allocated | Bounded by channel capacity | Fixed, configurable |
| Simulation-thread overhead | Minimal (write-only) | Minimal (existing path) | Minimal (new path) |
| Overflow behavior | Drop oldest / block | Drop / block (existing) | Drop / block (configurable) |
| Shutdown handling | Drain buffer | Drain queue (existing) | Drain queue (new) |
| Complexity | High (custom ring buffer) | Low (reuse existing) | Medium (new but simple) |

### 5.3 Recommended Architecture: C — Dedicated Native-to-Rust Bounded Queue

**Justification:**

1. **Clear separation of concerns:** Observation recording and action recording have
   different lifecycles and failure modes. Mixing them in one queue couples
   unrelated concerns.

2. **Independent overflow handling:** Observation overflow (queue_full) and action
   overflow should be tracked independently. A dedicated queue allows separate
   counters and different overflow policies.

3. **Bounded memory:** A fixed-size ring buffer or bounded channel with a documented
   maximum capacity (e.g., 4096 events, matching the shadow worker's `LOG_LIMIT`)
   provides predictable memory usage.

4. **No simulation-thread blocking:** The native side pushes to a lock-free or
   lightly-locked queue; the Rust side drains asynchronously. If the queue is full,
   the event is dropped and counted (never blocks gameplay).

5. **Phase 6 consistency:** Follows the same bounded-sidecar, atomic-write pattern
   as the existing provenance infrastructure.

### 5.4 Queue Design

| Property | Value |
|---|---|
| Max queue capacity | 4096 events (matches shadow worker `LOG_LIMIT`) |
| Overflow behavior | Drop oldest event, increment `queue_dropped` counter |
| Overflow reporting | `write-errors-v1.csv` sidecar (Phase 6 pattern) |
| Write path | Native: push to bounded queue; Rust: drain on shutdown |
| Sync | Mutex-protected queue; atomic counters for overflow |
| Memory | Pre-allocated ring buffer or bounded `VecDeque` |

---

## 6. Failure Semantics

### 6.1 Failure Categories and Handling

| Failure | Detection | Handling |
|---|---|---|
| Queue overflow | Queue capacity exceeded | Drop event, increment `queue_dropped`, record in `write-errors-v1.csv` |
| Missing observation | `s_t` or `s_{t+1}` absent | `post_action_tick=0`, `post_obs_digest=0`, `terminal=unknown`, `truncated=1`; not verified |
| Unknown action source | `action_source` cannot be determined | `action_source=255` (unknown); transition not verified |
| Invalid player identity | `player_id == 0` or duplicate | Reject transition; count as invalid |
| Duplicate sequence number | Same `(generation, round_number, capture_tick, player_id)` seen twice | Reject duplicate; count as duplicate |
| Interrupted session | Recorder shutdown mid-capture | All in-flight transitions `truncated=1`; partial files preserved |
| Partial transition record | Incomplete field set | Mark fields as `unknown`; transition not verified |

### 6.2 Unverified vs. Verified

Unverified evidence **must never** become verified training data:

- A transition with `action_source=unknown` is **never** verified.
- A transition with `executed_turn=i32::MIN` (unknown) is **never** verified.
- A transition missing `s_{t+1}` is **never** verified.
- A transition with `terminal=unknown` is **never** verified.
- Only transitions where all evidence fields are present and chronology-valid are
  marked `verified`.

### 6.3 Recovery

Recovery (`recover_verified_chunks` pattern) copies only verified transition chunks
into a new incomplete output directory. Source evidence is never modified. Recovered
output is always marked incomplete.

---

## 7. Compatibility

### 7.1 Preserved (Verified Existing Behavior)

| Component | Status | Constraint |
|---|---|---|
| `ArenaRouteRecordStats` | 96 bytes | `accepted` offset 8, `copy_ns_max` offset 88 — must not change |
| Observation ABI v2 | `ARENA_OBSERVATION_ABI_VERSION == 2` | Must not change |
| `ArenaAiObservation` | 344 bytes | Layout-asserted in `ai.rs` — must not change |
| `ArenaAiAction` | 16 bytes | Layout-asserted in `ai.rs` — must not change |
| `ArenaAiLookahead` | 72 bytes | Layout-asserted in `ai.rs` — must not change |
| ARNROU01 | `b"ARNROU01"` | Sequence format unchanged |
| ARNREP02 | `b"ARNREP02"` | Replay format unchanged |
| Existing C ABI entry points | Signatures unchanged | `arena_route_record_begin/submit/shutdown/destroy` |
| Existing capture files | `artifacts/` | Must not be modified |
| Verified executable | `build/integrated-client/Retrocycles.exe` | Must not be overwritten |

### 7.2 Extended (Additive Only)

| Addition | Description |
|---|---|
| `TRANSV01` transition chunks | New file type, does not alter ARNROU01 |
| Transition manifest | New file name or additive columns (additive only) |
| Provenance/shutdown binding | Additive fields for transition manifest |
| `transition-v1.csv` | New sidecar file, bounded |

### 7.3 Not Modified

- `planner::plan_scored`, `arena_ai_decide`, `arena_ai_plan` — untouched
- `arena_capture_step`, `capture_from_game` — untouched
- Game physics, rendering, controls — untouched
- Existing capture files under `artifacts/` — untouched
- Previously verified executable — untouched

---

## 8. Testing Design (Future Implementation Stage)

All tests must assert **actual behavior**, not merely no-panic. Tests use temporary
directories (system temp), clean up after themselves, and never write to `artifacts/`.

| # | Test | Expected result |
|---|---|---|
| 1 | Successful turn: `s_t`, executed action, `s_{t+1}`, elimination outcome all present | Verified, `complete && fully_verified` |
| 2 | Missing subsequent observation (`s_{t+1}` absent) | `truncated=1`, not verified |
| 3 | Corrupted transition chunk (digest mismatch) | Chunk rejected, dataset incomplete |
| 4 | Wrong action source (`action_source=unknown`) | Not verified |
| 5 | Planner decision labelled as executed action | Rejected by test assertion (critical rule) |
| 6 | Wrong session ID in manifest binding | `ProvenanceMismatch`, not verified |
| 7 | Wrong canonical transition digest | `ProvenanceMismatch`, not verified |
| 8 | Incorrect transition record count | `ProvenanceMismatch`, not verified |
| 9 | Missing shutdown receipt | `ShutdownReportMissing`, not complete |
| 10 | Mismatched shutdown receipt binding | `ShutdownReportMalformed`, not complete |
| 11 | Legacy capture without transitions | `complete` but not `fully_verified` (`LegacyProvenanceUnverified`) |
| 12 | Truncated transition data | Invalid, not verified |
| 13 | Duplicate/malformed transition fields | Invalid, not verified |
| 14 | Interrupted transition finalization (`.partial` present) | `ProvenancePartial`, not verified |
| 15 | Repeated shutdown | Deterministic, identical bytes |
| 16 | Cross-episode transition | Rejected, no false transition |
| 17 | Queue overflow | `queue_dropped++`, conservation equations hold |
| 18 | Each of the queue-overflow stages | Error recorded, incomplete, no overwrite |
| 19 | Pending turn (timing check fails) | `DoTurn` returns `false`; not recorded as executed |
| 20 | Human vs bot attribution | Correct source in each case |

---

## 9. Unresolved Questions

| Question | Status | Notes |
|---|---|---|
| How to track input source (human/bot/policy) without modifying `gCycle::Act` signature? | Open | Call-context variable recommended; not implemented |
| How to attribute executed actions to specific players in multi-player? | Open | `Owner()` provides player/net ID; mapping to RL players not investigated |
| How does `su_HandleEvent` handle simultaneous left+right key presses? | Open | Both call `Act` → `Turn` → `DoTurn`; timing constraint filters one |
| Exact `GetNextTurn` timing formula interaction with multiple inputs | Open | Requires reading `GetNextTurn` implementation (not yet read) |
| Hook insertion mechanism without modifying `.cpp` files? | Open | Function interposition or source modification not yet decided |
| Network extrapolation vs executed-action capture? | Open | `gCycleExtrapolator::DoTurn` is commented out; remote turns via `OnNotifyNewDestination` |
| Transition manifest: extend `manifest-v1.csv` or new `transition-manifest-v1.csv`? | Open | New file preferred to preserve existing semantics |
| Memory budget for transition sidecars on game thread? | Open | Bounded at 16 KiB per sidecar; per-transition allocation rate not measured |

---

## 10. Acceptance Criteria for Stage 3 Step 1C

- [x] `docs/phase7-stage3-capture-interface-design.md` exists (this document)
- [x] `docs/phase7-rl-self-play-plan.md` updated to reference Stage 3 Step 1C design
- [x] `ROADMAP.md` updated to show Phase 7 Stage 3 Step 1C status
- [x] No implementation code changed (design only)
- [x] All existing tests continue to pass (validation run completed)
- [x] Safety boundaries explicitly documented (no planner modification, no action injection, no live control)
- [x] Backward compatibility analyzed (ARNROU01, ARNREP02, 96-byte ABI, observation ABI v2 all unchanged)
- [x] `unavailable`/`unknown`/`incomplete`/`verified` states explicitly defined
- [x] Planner-proposal-never-executed-action rule documented
- [x] Fixed-size record schema with exact field sizes, alignment, offsets defined
- [x] Source attribution mechanism defined (call-context variable)
- [x] Bounded queue architecture selected and justified
- [x] Failure semantics defined for all categories
- [x] Test plan specified with actual rejection assertions

---

## 11. Stage Progression

- **Stage 1 (complete):** Architecture audit and training design.
- **Stage 2 (complete):** Executed-action and outcome capture design.
- **Stage 3, Step 1 (complete):** Executed-action hook investigation.
- **Stage 3, Step 1B (complete):** Successful turn application verification.
- **Stage 3, Step 1C (complete):** Executed-action capture interface design (this document).
- **Stage 3, Step 2 (not started):** Implement the capture interface per this design;
  prototype offline transition construction from synthetic data. No implementation
  beyond Stage 3 Step 1C is authorized by this plan.
