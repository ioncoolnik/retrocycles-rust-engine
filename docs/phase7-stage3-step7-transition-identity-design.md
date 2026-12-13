# Phase 7 — Stage 3, Step 7: Deterministic Transition Identity and Linkage Design

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 7 (Deterministic Transition Identity and Linkage Design)  
**Status:** Complete — read-only design, no implementation changes  
**Date:** 2026-12-06  
**Builds on:** `docs/phase7-stage3-step5-transition-linkage-design.md`, `docs/phase7-stage3-step6c-independent-audit.md`  
**Boundaries:** Read-only architecture investigation and design stage. No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

---

## Acceptance Recommendation

**PROVISIONALLY ACCEPTED AS DESIGN** — This document defines a deterministic identity and causal-linkage architecture that resolves all five Step 6C findings (F1–F5). The design is internally consistent, preserves all existing ABIs and formats, and is implementable within the existing capture infrastructure. However, it depends on adding C++ hook instrumentation (populating `capture_tick`, `episode_id`, `round_number` from native metrics) that does not yet exist. The design must be re-reviewed after implementation to confirm the identity sources are genuinely unique and consistent.

---

## 1. Purpose

This design resolves the three Critical findings (F1–F3) and two High findings (F4–F5) from the Step 6C independent audit:

| Finding | Status in Step 6B | Resolution in Step 7 |
|---------|-------------------|---------------------|
| F1: Missing/uncompiled modules | RESOLVED | N/A — already resolved |
| F2: Zero `capture_tick`, `episode_id`, `round_number` | UNRESOLVED | Native identity sources traced; Rust-side bridge mechanism proposed |
| F3: Missing action-to-outcome linkage | UNRESOLVED | Deterministic matching algorithm designed |
| F4: Missing outcome digest computation | UNRESOLVED | OUTCOMV01-based `outcome_digest` design specified |
| F5: Missing worker/drain/persistence | RESOLVED (Rust-side) | N/A — already resolved |

The design defines how to construct complete, deterministic RL transitions `(s_t, a_t, s_{t+1}, r_t, terminal_t)` by linking:
- **Predecessor observation** (`s_t`, ARNROU01)
- **Executed action** (`a_t`, TRANSV01)
- **Successor observation** (`s_{t+1}`, ARNROU01)
- **Outcome evidence** (`r_t`, `terminal_t`, OUTCOMV01)

via a `(session_id, episode_id, round_number, capture_tick, player_id)` identity key that is genuinely unique and consistent.

---

## 2. Native Identity Investigation

### 2.1 Authoritative Sources

| Field | Authoritative Source | C++ Location | Rust-side Bridge |
|-------|---------------------|--------------|------------------|
| `session_id` | `CaptureStart::now()` SHA-256 prefix | `route_provenance.rs:64` (`route_provenance.rs`) | Passed via `CaptureStart` at recorder `start()` |
| `episode_id` | `metrics.generation` | `observation.cpp:47` (`Metrics` struct), incremented at `arena_capture_round():320` | **Not accessible from C++ hooks** — Rust-side only |
| `round_number` | `metrics.generation` (same as episode) | `observation.cpp:137` (`obs.game_state.round_number = metrics.generation`) | **Not accessible from C++ hooks** — Rust-side only |
| `capture_tick` | `metrics.tick` | `observation.cpp:47` (`Metrics` struct), incremented at `observation.cpp:333` (`++metrics.tick`) | **Not accessible from C++ hooks** — Rust-side only |
| `player_id` | `player->ID()` / `Player()->GetNetID()` | `observation.cpp:173` (`player->ID()`), `gCycleMovement.cpp:3602` (`Player()->GetNetID()`) | Accessible from C++ hooks (native API) |

### 2.2 Identity Lifecycle Through the Native Engine

```
Session Start
    │
    ▼
arena_capture_begin()                          observation.cpp:243
    │  metrics = Metrics{}                       (all zeroed)
    │  metrics.generation = 0                    (episode_id base)
    │  metrics.tick = 0                          (capture_tick base)
    │  metrics.round_tick = 0
    │  CaptureStart::now() → session_id          route_provenance.rs:59
    │
    ▼
Round Start (arena_capture_round())            observation.cpp:318
    │  ++metrics.generation                      (episode_id increments)
    │  metrics.round_tick = 0
    │
    ▼
Tick Step (arena_capture_step())               observation.cpp:326
    │  ++metrics.tick                            (capture_tick increments)
    │  ++metrics.round_tick
    │  capture_from_game() → ArenaObservation    observation.cpp:130
    │    obs.generation = metrics.generation
    │    obs.capture_tick = metrics.tick
    │    obs.game_state.round_number = metrics.generation
    │    players[].player_id = player->ID()
    │    players[].round_number = obs.game_state.round_number
    │
    ▼
Turn Applied (gCycleMovement::DoTurn)          gCycleMovement.cpp:3406
    │  dirDrive = nextDirDrive                   (definitive application point)
    │  Capture hook: TransitionRecord created    gCycleMovement.cpp:3594-3621
    │    rec.player_id = Player()->GetNetID()    (native-accessible)
    │    rec.executed_turn = dir                 (native-accessible)
    │    rec.capture_tick = 0                    ← GAP: should be metrics.tick
    │    rec.episode_id = 0                      ← GAP: should be metrics.generation
    │    rec.round_number = 0                    ← GAP: should be metrics.generation
    │
    ▼
Outcome Events (Die, KillAt, TimestepCore, etc.) gCycle.cpp, gCycleMovement.cpp, gGame.cpp
    │  rec.player_id = Player()->GetNetID()      (native-accessible)
    │  rec.capture_tick = 0                      ← GAP: should be metrics.tick
    │  rec.episode_id = 0                        ← GAP: should be metrics.generation
    │    rec.round_number = 0                    ← GAP: should be metrics.generation
    │
    ▼
Session End (arena_capture_finish())           observation.cpp:377
    │  All recorders finished/destroyed
    │  SessionInterrupted outcome event pushed   observation.cpp:397-420
```

### 2.3 Identity Gap Analysis

The C++ hooks cannot read `metrics.tick` or `metrics.generation` because these are **Rust-side variables in `observation.cpp`**. The `Metrics` struct is declared in C++ at `observation.cpp:46-63`, but `arena_capture_step()` (which increments them) is a C++ function — so actually `metrics` is C++-accessible within `observation.cpp`. The gap is that the capture hooks in `gCycleMovement.cpp` and `gCycle.cpp` are in different translation units and do not have access to `observation.cpp`'s `metrics` symbol.

**Required bridge:** A C++ accessor function in `observation.cpp` that exposes `metrics.tick` and `metrics.generation` to the capture hooks:

```cpp
// Proposed addition to observation.cpp (additive only)
uint64_t arena_capture_current_tick() { return metrics.tick; }
uint64_t arena_capture_current_generation() { return metrics.generation; }
```

These would be declared in `arena_observation.h` and called from `gCycleMovement.cpp` / `gCycle.cpp` / `gGame.cpp` to populate `capture_tick`, `episode_id`, and `round_number` in `TransitionRecord` and `OutcomeEvent`.

**session_id** is already available via `CaptureStart` which is Rust-side. The C++ hooks do not currently receive `session_id`. A mechanism to pass `session_id` (16 bytes) from Rust to C++ hooks is needed — either via a global set at `arena_transition_begin()` time, or via the `CaptureStart` being accessible from C++.

### 2.4 Identity Uniqueness Analysis

| Key Component | Uniqueness | Gaps |
|---------------|------------|------|
| `(generation, capture_tick, player_id)` | Unique per observation *when it exists* | Observations may be missing due to validation rejection or sampling gating (`observation.cpp:335`) |
| `(generation, capture_tick, player_id)` in `TransitionRecord` | Would be unique if populated | Currently all zero in C++ hooks |
| `(generation, capture_tick, player_id)` in `OutcomeEvent` | Would be unique if populated | Currently all zero in C++ hooks |

**Critical constraint:** No identity may be inferred from timestamps. All identity must come from explicit counters (`metrics.tick`, `metrics.generation`) and native IDs (`player->ID()`).

---

## 3. Observation-Action Association

### 3.1 Deterministic Association Mechanism

The association follows this sequence:

```
s_t (ARNROU01 observation)
    │  generation = G, capture_tick = T, player_id = P
    ▼
a_t (TRANSV01 executed action)
    │  generation = G, capture_tick = T, player_id = P
    │  executed_turn = dir (-1/0/+1)
    ▼
s_{t+1} (ARNROU01 successor observation)
    │  generation = G, capture_tick = T+1, player_id = P
```

**Linkage key:** `(session_id, generation, capture_tick, player_id)`

### 3.2 Association Rules

| Rule | Description | Enforcement |
|------|-------------|-------------|
| Same generation | `s_t.generation == s_{t+1}.generation == a_t.episode_id` | Hard rejection if mismatch |
| Tick continuity | `s_{t+1}.capture_tick == s_t.capture_tick + 1` | Hard rejection if gap |
| Same player | `s_t.player_id == s_{t+1}.player_id == a_t.player_id` | Hard rejection if mismatch |
| Action source known | `a_t.action_source != Unknown(255)` | Verification condition |
| Executed turn known | `a_t.executed_turn != i32::MIN` | Verification condition |

### 3.3 Proposed vs Executed Action Distinction

| Field | Meaning | Source | Can be conflated? |
|-------|---------|--------|-------------------|
| `proposed_turn` | Planner's shadow decision | Set by `sg_SetTransitionActionSource(Policy)` | NO — separate field in TRANSV01 |
| `executed_turn` | Actually applied turn | `dir` at `DoTurn:return true` | NO — only set at definitive application point |

**Critical rule:** `proposed_turn` is never used as `executed_turn`. The `action_source` field distinguishes:
- `Human = 1`: SDL event via `su_HandleEvent` → `uBindPlayer::DoActivate`
- `NativeBot = 2`: Direct `owner_->Act()` calls
- `Policy = 3`: Planner shadow decision (never conflated with executed)
- `Unknown = 255`: Source cannot be determined

---

## 4. Outcome Association

### 4.1 Outcome Types and Linkage Confidence

| Event Type | Value | Source Hook | Linkage Key | Confidence |
|------------|-------|-------------|-------------|------------|
| Collision | 0 | `gCycleMovement::TimestepCore` (insufficient space, rubber exhausted) | `(tick, player_id)` | High — direct collision detection |
| Collision | 0 | `gCycle::EdgeIsDangerous` (wall collision throw sites) | `(tick, player_id)` | High — direct collision detection |
| Elimination | 1 | `gCycleMovement::Die` | `(tick, player_id)` | High — `KillAt` with enemy influence |
| Elimination | 1 | `gCycle::KillAt` | `(tick, player_id)` | High — killer attribution available |
| RoundWon | 2 | `gGame.cpp` round-end logic | `(round_number, player_id)` | High — deterministic team result |
| RoundLost | 3 | `gGame.cpp` round-end logic | `(round_number, player_id)` | High — deterministic team result |
| RoundDraw | 4 | `gGame.cpp` round-end logic | `(round_number, player_id)` | High — all alive players |
| RoundEndedUnknown | 5 | `gGame.cpp` round-end logic | `(round_number, player_id)` | Low — winner undetermined |
| SessionInterrupted | 6 | `observation.cpp:398` (`arena_capture_finish`) | `(tick, player_id=0)` | Low — session-level event |

### 4.2 Outcome-to-Transition Matching Algorithm

For each `OutcomeEvent` with `(generation=G, capture_tick=T, player_id=P)`:

1. **Exact tick match:** Find `TransitionRecord` with `(generation=G, capture_tick=T, player_id=P)`. If found, link outcome to that transition. Confidence: High.

2. **Tick range match:** If no exact match, find `TransitionRecord` with `(generation=G, player_id=P, capture_tick in [T-1, T])`. This handles cases where the outcome event fires slightly after the transition tick. Confidence: Medium.

3. **Round outcome match:** For `RoundWon`/`RoundLost`/`RoundDraw`/`RoundEndedUnknown`, match by `(generation=G, round_number=R, player_id=P)` to all transitions in that round for that player. Confidence: High for team-based results.

4. **No match:** Outcome event is recorded but not linked. Transition remains without outcome evidence (`outcome_digest=0`, `terminal=Unknown`).

**Rule:** Approximate timestamp matching alone is NEVER sufficient to mark a transition verified. All five verification conditions must be met independently.

### 4.3 Killer Attribution

Killer attribution comes from `enemyInfluence.GetEnemy()` in `gCycle::KillAt()`:
- Populated in `OutcomeEvent.opponent_id`, `opponent_team_id`, `killer_team_id`
- Only available for elimination events (`event_source = ObservedDeathCall`)
- Not available for collision hooks (always 0)
- Stale if `LastTime() - enemyInfluence.GetTime() > sg_suicideTimeout`

**Limitation:** Collision events do not have killer attribution because `gCycleMovement::TimestepCore` and `gCycle::EdgeIsDangerous` do not have access to enemy influence data at the collision detection point.

---

## 5. Outcome Digest Design

### 5.1 Digest Computation

`outcome_digest` is computed as FNV-1a-64 over the serialized `OutcomeEvent` bytes:

```rust
pub fn compute_outcome_digest(event: &OutcomeEvent) -> u64 {
    let bytes = event.encode();  // 92-byte packed serialization
    digest(&bytes)              // FNV-1a-64
}
```

The `digest()` function already exists at `transition_link_record.rs:252-260`.

### 5.2 Digest Storage

The `outcome_digest` field (byte 84 of `TransitionLinkRecord`) is populated when linking:
- **Exact match:** `outcome_digest = compute_outcome_digest(matched_event)`
- **Multiple matches:** `outcome_digest = compute_outcome_digest(combined_bytes_of_all_matched_events)` — all matching outcomes are serialized in deterministic order (event_type ascending, then capture_tick ascending, then player_id ascending) and hashed together.
- **No match:** `outcome_digest = 0` (transition remains incomplete, not verified)

### 5.3 Edge Case Handling

| Scenario | Handling | Digest Value |
|----------|----------|--------------|
| Missing outcome event | Transition created without outcome | 0 |
| Ambiguous outcome (multiple candidates) | All matched, combined digest | Combined FNV-1a |
| Duplicate outcome event | First match wins; duplicates counted separately | First event's digest |
| Invalid outcome (`event_type=255`, `event_source=3`) | Not linked; transition remains incomplete | 0 |
| `capture_tick=0` in outcome event | Cannot exact-match; fall to tick range match | 0 if no match |
| SessionInterrupted outcome | Links to all pending transitions | 0 (session-level, not per-transition) |

### 5.4 Digest Verification

A digest is considered valid only when:
- `outcome_digest != 0`
- The linked outcome event passes its own verification: `event_source != Unknown(3)` AND `event_type != Unknown(255)`

---

## 6. Data-Flow Diagrams

### 6.1 Capture-Time Data Flow (Native C++)

```
┌─────────────────────────────────────────────────────────────────┐
│                    Native C++ Engine                            │
│                                                                 │
│  arena_capture_begin()                                          │
│    ├─ CaptureStart::now() → session_id                          │
│    ├─ metrics = Metrics{}                                       │
│    └─ Recorders created (transition, outcome, transition-link)  │
│                                                                 │
│  arena_capture_step(grid, time, mode)  [per tick]               │
│    ├─ ++metrics.tick                                            │
│    ├─ capture_from_game() → ArenaObservation                    │
│    │   ├─ obs.generation = metrics.generation                  │
│    │   ├─ obs.capture_tick = metrics.tick                      │
│    │   └─ players[].player_id = player->ID()                   │
│    ├─ arena_validate_and_construct()                            │
│    └─ arena_route_record_submit() → ARNROU01 chunk              │
│                                                                 │
│  gCycleMovement::DoTurn(dir)  [turn applied]                    │
│    ├─ dirDrive = nextDirDrive                                   │
│    ├─ TransitionRecord created:                                 │
│    │   ├─ session_id ← (needs bridge from Rust)                │
│    │   ├─ episode_id ← metrics.generation (needs bridge)       │
│    │   ├─ round_number ← metrics.generation (needs bridge)     │
│    │   ├─ capture_tick ← metrics.tick (needs bridge)           │
│    │   ├─ player_id ← Player()->GetNetID()                     │
│    │   └─ executed_turn ← dir                                  │
│    └─ arena_transition_push() → TRANSV01 chunk                  │
│                                                                 │
│  Outcome hooks (Die, KillAt, TimestepCore, gGame round-end)     │
│    ├─ OutcomeEvent created:                                     │
│    │   ├─ session_id ← (needs bridge)                          │
│    │   ├─ episode_id ← metrics.generation (needs bridge)       │
│    │   ├─ round_number ← metrics.generation (needs bridge)     │
│    │   ├─ capture_tick ← metrics.tick (needs bridge)           │
│    │   ├─ player_id ← Player()->GetNetID()                     │
│    │   └─ event_type, event_source, opponent_id, ...           │
│    └─ arena_outcome_push() → OUTCOMV01 chunk                    │
│                                                                 │
│  arena_capture_finish()                                         │
│    ├─ All recorders finished/destroyed                          │
│    └─ SessionInterrupted outcome pushed                         │
└─────────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────────┐
│                    Offline Linkage (Rust)                       │
│                                                                 │
│  Load TRANSV01 chunks, ARNROU01 chunks, OUTCOMV01 chunks        │
│                                                                 │
│  For each TransitionRecord:                                     │
│    ├─ Find matching s_t observation by (gen, tick, player_id)   │
│    ├─ Find matching s_{t+1} by (gen, tick+1, player_id)         │
│    ├─ Find matching outcome by (gen, tick, player_id)           │
│    ├─ Compute pre_obs_digest = FNV-1a(serialize(s_t))           │
│    ├─ Compute post_obs_digest = FNV-1a(serialize(s_{t+1}))      │
│    ├─ Compute outcome_digest = FNV-1a(serialize(outcome))       │
│    ├─ Set terminal from observation/outcome                     │
│    ├─ Set truncated from missing evidence                       │
│    └─ Write TransitionLinkRecord → TRANSL01 chunk               │
│                                                                 │
│  Verify: is_verified() checks all 5 conditions                  │
│                                                                 │
└─────────────────────────────────────────────────────────────────┘
```

### 6.2 Identity Bridge (Proposed Additive Interface)

```
Rust Side                                    C++ Side
─────────                                    ────────
CaptureStart::now()                          arena_capture_current_tick()
  session_id (16 bytes)  ───────────────────→  uint64_t (observation.cpp)
                                                         │
                                                         ▼
                                              gCycleMovement::DoTurn()
                                              rec.capture_tick = arena_capture_current_tick()
                                              rec.episode_id = arena_capture_current_generation()
                                              rec.round_number = arena_capture_current_generation()
                                                         │
                                                         ▼
                                              gGame.cpp round-end()
                                              rec.capture_tick = arena_capture_current_tick()
                                              rec.episode_id = arena_capture_current_generation()
                                              rec.round_number = arena_capture_current_generation()
```

---

## 7. Required Interface Changes

### 7.1 C++ Header Additions (Additive Only)

**`integration/include/arena_engine_bridge.h`:**
- `TransitionLinkRecord` struct (96 bytes, packed, matches Rust layout)
- `TransitionLinkRecorderStats` struct
- `TransitionLinkRecorder` opaque type
- `arena_transition_link_begin/push/finish/destroy` declarations

**`upstream/armagetronad/integration/include/arena_observation.h`:**
- `g_transition_link_recorder` extern declaration
- `arena_capture_current_tick()` declaration
- `arena_capture_current_generation()` declaration

### 7.2 C++ Source Additions (Additive Only)

**`integration/bridge/src/observation.cpp`:**
- `uint64_t arena_capture_current_tick()` returning `metrics.tick`
- `uint64_t arena_capture_current_generation()` returning `metrics.generation`
- `g_transition_link_recorder` global (created in `arena_capture_begin()`, destroyed in `arena_capture_finish()`)
- `arena_transition_link_begin/push/finish/destroy` calls at lifecycle points

**`upstream/armagetronad/src/tron/gCycleMovement.cpp`:**
- `DoTurn` hook: populate `rec.capture_tick`, `rec.episode_id`, `rec.round_number` from new accessors
- `DoTurn` hook: populate `rec.session_id` from bridged session_id
- `TimestepCore` collision hooks: populate `rec.capture_tick`, `rec.episode_id`, `rec.round_number`

**`upstream/armagetronad/src/tron/gCycle.cpp`:**
- `EdgeIsDangerous` collision hooks: populate `rec.capture_tick`, `rec.episode_id`, `rec.round_number`

**`upstream/armagetronad/src/tron/gGame.cpp`:**
- Round-end hooks: populate `rec.capture_tick`, `rec.episode_id`, `rec.round_number`

### 7.3 ABI Compatibility

| Component | Status | Constraint |
|-----------|--------|------------|
| Observation ABI v2 | Unchanged | `ARENA_OBSERVATION_ABI_VERSION == 2` |
| TRANSV01 | Unchanged | 112-byte packed record |
| OUTCOMV01 | Unchanged | 92-byte packed record |
| ARNROU01 | Unchanged | `b"ARNROU01"` magic |
| ARNREP02 | Unchanged | `b"ARNREP02"` magic |
| Existing FFI entry points | Unchanged | All signatures preserved |
| TRANSL01 | Additive | New 96-byte packed record type |

### 7.4 No Gameplay Changes

- No modification to `planner.rs`, `arena_ai_decide`, `arena_ai_plan`
- No action injection into the live game
- No automatic gameplay control
- No changes to native physics or collision logic

---

## 8. Failure and Ambiguity Handling

### 8.1 Missing Evidence

| Scenario | Detection | Handling | Verified? |
|----------|-----------|----------|-----------|
| Missing `s_t` observation | No ARNROU01 record for `(gen, tick, player_id)` | Transition not created | N/A |
| Missing `s_{t+1}` observation | `post_obs_digest == 0` | `truncated=1`, not verified | NO |
| Missing executed action | No TRANSV01 record for `(gen, tick, player_id)` | Transition not created | N/A |
| Missing outcome | `outcome_digest == 0` | `terminal=Unknown`, not verified | NO |
| Wrong `action_source` | `action_source == Unknown(255)` | Not verified | NO |
| Wrong `executed_turn` | `executed_turn == i32::MIN` | Not verified | NO |

### 8.2 Ambiguous Associations

| Scenario | Detection | Handling |
|----------|-----------|----------|
| Multiple outcomes same tick/player | Multiple `OutcomeEvent` records with same `(gen, tick, player_id)` | All matched; combined digest |
| Duplicate transition | `(gen, tick, player_id)` already seen | Rejected, counted as duplicate |
| Out-of-order transition | Tick not strictly increasing within generation | Rejected |
| Cross-episode transition | Generation mismatch between `s_t` and `s_{t+1}` | Rejected |
| Tick gap | `s_{t+1}.capture_tick != s_t.capture_tick + 1` | `truncated=1`, not verified |

### 8.3 Invalid Events

| Scenario | Handling |
|----------|----------|
| `event_type == Unknown(255)` | Outcome not linked; transition remains incomplete |
| `event_source == Unknown(3)` | Outcome not linked; transition remains incomplete |
| `capture_tick == 0` in outcome | Fall back to tick range match; if no match, not linked |
| `player_id == 0` in outcome | Not linked (player_id 0 is invalid) |

---

## 9. Test Strategy

### 9.1 Test Categories

| # | Test | Expected Result |
|---|------|-----------------|
| 1 | Complete transition: `s_t`, executed action, `s_{t+1}`, elimination outcome all present | Verified, all 5 conditions met |
| 2 | Missing subsequent observation (`s_{t+1}` absent) | `truncated=1`, not verified |
| 3 | Missing pre-action observation (`s_t` absent) | Transition not created |
| 4 | Missing executed action | No TRANSV01 record for tick |
| 5 | Corrupted transition-link chunk (digest mismatch) | Chunk rejected |
| 6 | Wrong `action_source=Unknown(255)` | Not verified |
| 7 | Wrong session ID in manifest binding | Provenance mismatch |
| 8 | Wrong canonical transition-link digest | Provenance mismatch |
| 9 | Duplicate transition (same tick, same player) | Rejected |
| 10 | Out-of-order transition (tick not increasing) | Rejected |
| 11 | Cross-episode transition (generation mismatch) | Rejected |
| 12 | Truncated transition data | `truncated=1`, not verified |
| 13 | Queue overflow | `queue_dropped++`, conservation equations hold |
| 14 | Interrupted session finalization (`.partial` present) | Provenance partial, not verified |
| 15 | Repeated shutdown | Deterministic, identical bytes |
| 16 | Multiple actions in one tick | Only last applied input creates transition |
| 17 | Multiple outcomes in one tick | Multiple outcome events, same tick |
| 18 | Multiple players eliminated in one tick | One transition per eliminated player |
| 19 | Recovery preserves verified chunks | `recover_transition_link_chunks()` copies only verified |
| 20 | `outcome_digest` from actual `OutcomeEvent` | FNV-1a of serialized outcome bytes matches |
| 21 | `capture_tick` populated from native metrics | Non-zero, matches `metrics.tick` |
| 22 | `episode_id` populated from native metrics | Non-zero after round 1, matches `metrics.generation` |
| 23 | `round_number` populated from native metrics | Matches `metrics.generation` |
| 24 | Identity bridge accessor returns correct values | `arena_capture_current_tick() == metrics.tick` |

### 9.2 Test Constraints

- All tests use temporary directories, clean up after themselves
- No tests write to `artifacts/`
- No tests depend on wall-clock time for identity
- Tests assert actual behavior, not merely no-panic

---

## 10. Explicit Unresolved Questions

| Question | Status | Notes |
|----------|--------|-------|
| How to pass `session_id` (16 bytes) from Rust `CaptureStart` to C++ hooks? | Open | Need a global or accessor in `observation.cpp` |
| Will `arena_capture_current_tick()` and `arena_capture_current_generation()` be thread-safe? | Open | `metrics` is accessed single-threaded in capture path |
| What happens when `metrics.tick` overflows u64? | Open | Effectively impossible in practice (would require ~584 million years at 60 Hz) |
| Should `outcome_digest` combine multiple outcomes or use only the first? | Open | Design proposes combined digest; needs implementation decision |
| How are pending turns (delayed by timing constraint) linked to observations? | Open | Capture hook fires at `DoTurn:return true`, which may be later than input receipt |
| Memory budget for transition-link sidecars? | Open | Bounded at 16 KiB per sidecar (Phase 6 pattern) |
| Should transition-link chunks use a new manifest file or extend `manifest-v1.csv`? | Open | New file preferred to preserve existing manifest semantics |

---

## 11. Compatibility Impact Summary

| Component | Change | Justification |
|-----------|--------|---------------|
| Observation ABI v2 | None | Additive only |
| TRANSV01 | None | Existing format preserved |
| OUTCOMV01 | None | Existing format preserved |
| ARNROU01 | None | Existing format preserved |
| ARNREP02 | None | Existing format preserved |
| Existing FFI entry points | None | All signatures preserved |
| `arena_engine_bridge.h` | Additive | `TransitionLinkRecord`, `TransitionLinkRecorderStats`, `TransitionLinkRecorder`, `arena_transition_link_*` |
| `arena_observation.h` | Additive | `g_transition_link_recorder`, `arena_capture_current_tick()`, `arena_capture_current_generation()` |
| `observation.cpp` | Additive | `arena_capture_current_tick()`, `arena_capture_current_generation()`, `g_transition_link_recorder` global |
| `gCycleMovement.cpp` | Additive | Populate identity fields in capture hooks |
| `gCycle.cpp` | Additive | Populate identity fields in collision hooks |
| `gGame.cpp` | Additive | Populate identity fields in round-end hooks |

---

## 12. Conclusion

This design resolves all five Step 6C findings by:

1. **F1 (RESOLVED):** All three modules already exist and compile — no changes needed.
2. **F2 (Identity):** Proposes `arena_capture_current_tick()` and `arena_capture_current_generation()` accessors in `observation.cpp` to bridge Rust-side `metrics.tick`/`metrics.generation` to C++ hooks. Also proposes a mechanism to pass `session_id` from Rust to C++.
3. **F3 (Action-to-outcome linkage):** Defines deterministic matching by `(session_id, generation, capture_tick, player_id)` key with exact tick match, tick range match, and round outcome match fallbacks.
4. **F4 (Outcome digest):** Specifies FNV-1a-64 over serialized `OutcomeEvent` bytes, with combined digest for multiple matches and 0 for no match.
5. **F5 (Persistence):** Already resolved in Step 6B — queue, recorder, chunk persistence all implemented and tested.

**The design preserves all existing ABIs, formats, and gameplay behavior.** All changes are additive. No transitions are claimed as verified until all five verification conditions are met from actual data.

**Recommendation:** Proceed to implementation after resolving the open questions in Section 10, particularly the `session_id` bridge mechanism and the `outcome_digest` combining strategy.

---

## 13. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add reference to Stage 3 Step 7 design |
| `ROADMAP.md` | Add Phase 7 Stage 3 Step 7 status entry |
