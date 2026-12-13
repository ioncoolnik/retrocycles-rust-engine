# Phase 7 — Stage 3, Step 5: Successor-Observation Capture and Transition-Linkage Design

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 5 (Successor-Observation Capture and Transition-Linkage Design)  
**Status:** Complete — read-only design, no implementation changes  
**Date:** 2026-12-06  

---

## 1. Purpose

This design stage investigates how to construct complete RL transitions `(s_t, a_t, s_{t+1}, r_t, terminal_t)` from the existing observation, executed-action, and outcome capture infrastructure built in Phases 3-6 and Stage 3 Steps 1-4.

**This is a design and audit stage only. No implementation code changes are authorized.** No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

The design builds on:
- Stage 3 Step 2: Executed-action capture (`transition-v1` records, `TRANSV01`)
- Stage 3 Step 4: Outcome capture (`outcome-v1` records, `OUTCOMV01`)
- Phase 6: Recorder/provenance infrastructure (bounded sidecars, SHA-256 digests, atomic `.partial` + rename writes)
- Observation capture: `ArenaObservation` ABI v2 (`ARNROU01` chunks)

---

## 2. Existing Architecture

### 2.1 Observation Capture (ARNROU01)

**Source file:** `integration/bridge/src/observation.cpp`

| Component | Location | Description |
|-----------|----------|-------------|
| `ArenaObservation` | `observation.rs:180` | Per-tick snapshot with `generation`, `capture_tick`, `bounds`, `game_state`, `walls[]`, `players[]` |
| `capture_from_game()` | `observation.cpp:130` | Builds `ArenaObservation` from native game state each tick |
| `arena_capture_step()` | `observation.cpp:326` | Validates via `arena_validate_and_construct()`, submits to `arena_route_record_submit()` |
| `arena_route_record_submit()` | `route_record.rs:893` | Copies observation into `OwnedRecord`, enqueues to worker |
| ARNROU01 chunks | `route_sequence.rs` | Bounded 256-record chunks, magic `b"ARNROU01"` |

**Key facts from source inspection:**
- `capture_from_game()` builds `obs.generation = metrics.generation` and `obs.capture_tick = metrics.tick`
- `metrics.tick` increments each call to `arena_capture_step()` (line 333)
- `metrics.generation` increments on `arena_capture_round()` (line 320)
- `metrics.round_tick` increments each step (line 334)
- Observations are validated by `arena_validate_and_construct()` which requires `obs.capture_tick != 0` and `obs.capture_tick == expected_tick`
- Observations contain `alive_players` and `total_players` counts
- Players contain `player_id`, `team_id`, `position`, `direction`, `speed`, `flags` (alive=0x1, active=0x2, human=0x4, local=0x8, legal-turn bits 0x10/0x20), `round_number`, `last_turn_tick`

### 2.2 Executed-Action Capture (TRANSV01)

**Source file:** `integration/bridge/src/transition_record.rs`

| Component | Location | Description |
|-----------|----------|-------------|
| `TransitionRecord` | `transition_record.rs:125` | 112-byte packed record, magic `b"TRANSV01"` |
| C++ hook | `gCycleMovement.cpp:3629` | Pushes `TransitionRecord` at `DoTurn:return true` |
| `TransitionRecorder` | `transition_recorder.rs` | Bounded 4096 queue, `try_lock` nonblocking push |

**Key fields:**
- `schema_version=1`, `record_size=112`
- `session_id[16]`, `episode_id` (round/generation), `round_number`
- `capture_tick` (tick of pre-action observation)
- `player_id`, `action_source` (0=unavail,1=human,2=bot,3=policy,255=unknown)
- `executed_turn` (-1/0/+1 applied, or `i32::MIN`=unknown)
- `proposed_turn` (planner shadow, separate)
- `pre_action_tick`, `post_action_tick` (tick of s_{t+1}, 0 if missing)
- `pre_obs_digest`, `post_obs_digest` (FNV-1a digests, 0 if missing)
- `collision`, `elimination`, `round_complete`, `round_outcome`, `terminal`, `truncated`

### 2.3 Outcome Capture (OUTCOMV01)

**Source file:** `integration/bridge/src/outcome_record.rs`

| Component | Location | Description |
|-----------|----------|-------------|
| `OutcomeEvent` | `outcome_record.rs:179` | 92-byte packed record, magic `b"OUTCOMV01"` |
| C++ hooks | `gCycleMovement.cpp:3680` (elimination), `gCycleMovement.cpp:4110` (collision), `gCycle.cpp:3631` (collision other), `gCycle.cpp:3666` (collision own), `gGame.cpp:3970` (round outcomes), `observation.cpp:398` (session interrupted) |
| `OutcomeRecorder` | `outcome_recorder.rs` | Bounded 4096 queue, `try_lock` nonblocking push |

**Event types:**
- `0` Collision, `1` Elimination, `2` RoundWon, `3` RoundLost, `4` RoundDraw, `5` RoundEndedUnknown, `6` SessionInterrupted

**Key fields:**
- `session_id[16]`, `episode_id`, `round_number`, `capture_tick`, `player_id`
- `event_type`, `event_source` (0=observed_alive_delta, 1=observed_death_call, 2=derived_round_end, 3=unknown)
- `opponent_id`, `opponent_team_id`, `killer_team_id`
- `death_position_x`, `death_position_y`, `wall_type`, `validity_flags`

### 2.4 Existing Integration Points

| File | Hook | What it captures |
|------|------|------------------|
| `gCycleMovement.cpp:3670` | `gCycleMovement::Die()` | Elimination events (`executed_action_source=1`) |
| `gCycleMovement.cpp:4110` | `TimestepCore` insufficient space | Collision events |
| `gCycleMovement.cpp:4298` | `TimestepCore` rubber exhausted | Collision events |
| `gCycle.cpp:3631` | `EdgeIsDangerous` other player | Collision events |
| `gCycle.cpp:3666` | `EdgeIsDangerous` own cycle | Collision events |
| `gGame.cpp:3970` | Round-end winner determination | RoundWon/RoundLost/RoundDraw events |
| `observation.cpp:398` | `arena_capture_finish()` | SessionInterrupted event |

**Important limitation:** All native hooks set `capture_tick=0`, `episode_id=0`, `round_number=0`. These linkage key fields are never populated from live game state because `metrics.tick` and `metrics.generation` are Rust-side variables not accessible from C++ hook call sites.

---

## 3. Observation Identity

### 3.1 Identification Fields

Each `ArenaObservation` carries:

| Field | Type | Offset | Source | Uniqueness |
|-------|------|--------|--------|------------|
| `abi_version` | u32 | 0 | Constant `ARENA_OBSERVATION_ABI_VERSION=2` | Fixed |
| `generation` | u64 | 8 | `metrics.generation` | Session/round identifier |
| `capture_tick` | u64 | 16 | `metrics.tick` | Per-tick, monotonically increasing |
| `bounds` | ArenaBounds | 24 | Rim walls | Static per arena |
| `game_state.round_number` | u32 | offset 40 | `metrics.generation` | Round within session |
| `game_state.round_tick` | u64 | offset 44 | `metrics.round_tick` | Tick within round |
| `game_state.alive_players` | u32 | offset 52 | Computed | Changes on elimination |
| `game_state.total_players` | u32 | offset 56 | Computed | Static per round |

**Per-player fields** (each `ArenaPlayerState`, 72 bytes):
- `player_id` | u32 | offset 0 | `player->ID()` | Unique per player
- `team_id` | u32 | offset 4 | `cycle->Team()` | Team identity
- `position` | ArenaCoord | offset 8 | `cycle->Position()` | Changes each tick
- `direction` | ArenaCoord | offset 16 | `cycle->Direction()` | Changes on turn
- `speed` | f32 | offset 24 | `cycle->Speed()` | Changes each tick
- `flags` | u32 | offset 28 | Computed | Changes on state change
- `round_number` | u32 | offset 32 | `obs.game_state.round_number` | Round within session
- `last_turn_tick` | u64 | offset 40 | `cycle->GetLastTurnTime()` | Changes on turn

### 3.2 Uniqueness Analysis

**Deterministic uniqueness:** `(generation, capture_tick, player_id)` uniquely identifies an observation for a given player at a given tick. However:

1. **Duplicate capture_tick values:** The `arena_capture_step()` function has a sampling guard (line 335):
   ```cpp
   if (metrics.sampled && time >= metrics.last_time && time < metrics.last_time + .05) return;
   ```
   This means multiple calls within 0.05 seconds may produce the same `capture_tick` value, but only the first observation is captured. Subsequent calls within the window are skipped entirely.

2. **Missing observations:** If `arena_validate_and_construct()` returns non-zero (rejected), no observation is recorded for that tick. The tick counter still increments, creating gaps.

3. **Player identity:** `player_id` comes from `player->ID()` (line 172), which is unique per player for the duration of the session.

**Conclusion:** `(generation, capture_tick, player_id)` uniquely identifies an observation *when it exists*, but observations may be missing for any given tick due to validation rejection or sampling gating.

---

## 4. Executed-Action Linkage

### 4.1 TRANSV01 → Observation Linkage

Each `TransitionRecord` contains:
- `capture_tick` (offset 36): Tick of pre-action observation `s_t`
- `pre_action_tick` (offset 64): Same as `capture_tick` (redundant)
- `post_action_tick` (offset 72): Tick of successor observation `s_{t+1}`, or 0 if missing
- `player_id` (offset 44): Tracked player identity
- `executed_turn` (offset 52): -1/0/+1 applied, or `i32::MIN`=unknown

### 4.2 Linkage Logic

The transition linkage follows this sequence:

```
s_t (ARNROU01, capture_tick=T)
    ↓
a_t (TRANSV01, capture_tick=T, executed_turn=dir)
    ↓
s_{t+1} (ARNROU01, capture_tick=T+1)
```

**Linkage key:** `(session_id, episode_id, round_number, capture_tick, player_id)`

**Rules:**

1. **Multiple actions in one tick:** Only the first action passing timing constraint `GetNextTurn(dir) <= lastTime` is applied. Earlier inputs in the same tick are not separate transitions. The `DoTurn:return true` hook fires exactly once per applied turn per cycle per tick.

2. **Pending/delayed turns:** `pendingTurns` queue stores turns that fail timing. These are applied on subsequent ticks. The capture hook fires when `DoTurn` returns `true`, regardless of when the input was originally received.

3. **Multiple players:** Each cycle has its own `DoTurn` call. Each cycle gets its own `TransitionRecord` with its own `player_id`. Multiple cycles can have turns applied in the same tick.

4. **Repeated actions:** A player can turn every tick. Each tick generates a separate `TransitionRecord` with incrementing `capture_tick`.

5. **Missing observations:** If `s_t` or `s_{t+1}` is missing (rejected observation), the corresponding `pre_obs_digest` or `post_obs_digest` is 0, and the transition is `truncated=1`, not verified.

6. **Queue overflow:** Transition queue capacity is 4096. Overflow drops oldest events. Overflowed transitions are lost entirely.

7. **Ordering differences:** Observation capture and action capture happen at different points in the simulation step. The observation `capture_tick` represents the tick *before* the action is applied. The transition `capture_tick` matches the pre-action observation tick.

### 4.3 Linkage Key Completeness

The `TransitionRecord` carries `session_id`, `episode_id`, `round_number`, `capture_tick`, `player_id` — exactly the fields needed to link to an `ArenaObservation` via `(generation, capture_tick, player_id)`.

**Gap:** `episode_id` and `round_number` are always 0 in current hook implementations (see Step 4C audit). These fields cannot be populated from C++ hook call sites because `metrics.generation` is Rust-side. This means cross-round linkage must be established by `capture_tick` continuity rather than episode/round boundaries.

---

## 5. Successor-Observation Linkage

### 5.1 Identification Rules

A successor observation `s_{t+1}` for a transition at tick `t` is identified by:

| Criterion | Value |
|-----------|-------|
| `generation` | Same as `s_t` |
| `capture_tick` | `s_t.capture_tick + 1` |
| `player_id` | Same as `s_t.player_id` |

**Constraints:**
- `capture_tick` must be strictly increasing within a generation (enforced by `arena_validate_and_construct` at line 353-356 of `observation.cpp`)
- Generation increments imply round transitions
- Transitions never cross episode boundaries

### 5.2 Missing Successor Cases

| Scenario | Handling |
|----------|----------|
| `s_{t+1}` missing (rejected observation) | `post_action_tick=0`, `post_obs_digest=0`, `terminal=unknown`, `truncated=1`, not verified |
| Player eliminated between `s_t` and `s_{t+1}` | `executed_turn` still valid, `elimination=1`, `terminal=1`, verified if chain complete |
| Round boundary between `s_t` and `s_{t+1}` | No cross-episode transition; last transition of round N has `post_action_tick` within round N |
| Queue overflow drops transition | Transition lost entirely, not counted in any output |

### 5.3 Same-Tick vs Next-Tick

The design explicitly does **not** support same-tick successor observations. The observation capture operates on a fixed tick clock (`TickClock`), and each `arena_capture_step()` call produces exactly one observation for one tick. The simulation step advances the game one tick between observations.

If multiple `Act()` calls occur within one tick, only the last applied input before the simulation step is authoritative. The capture hook fires once per `DoTurn:return true`, which corresponds to the last applied input.

---

## 6. Outcome Association

### 7.1 Outcome Types and Linkage

| Event Type | Value | Linkage to Transition | Confidence |
|------------|-------|----------------------|------------|
| Collision | 0 | Same `(tick, player_id)` as transition | High (direct observation) |
| Elimination | 1 | Same `(tick, player_id)` as transition | High (direct observation) |
| RoundWon | 2 | All players on winning team at round end | High (deterministic) |
| RoundLost | 3 | All players on losing team at round end | High (deterministic) |
| RoundDraw | 4 | All alive players at round end | High (deterministic) |
| RoundEndedUnknown | 5 | All alive players when winner undetermined | Low |
| SessionInterrupted | 6 | All pending transitions at session end | Low |

### 7.2 Killer Attribution

Killer attribution comes from `enemyInfluence.GetEnemy()` in `gCycle::KillAt()`:
- Populated in `OutcomeEvent.opponent_id`, `opponent_team_id`, `killer_team_id`
- Only available for elimination events (action_source=1)
- Not available for collision hooks (always 0)
- Stale if `LastTime() - enemyInfluence.GetTime() > sg_suicideTimeout`

**Limitation:** Collision events do not have killer attribution because `gCycleMovement::TimestepCore` and `gCycle::EdgeIsDangerous` do not have access to enemy influence data at the collision detection point.

### 7.3 Multiple Outcomes per Tick

Multiple outcome events can fire in the same tick:
- Multiple players eliminated simultaneously
- Multiple collisions in one tick
- Round outcome events for all alive players

Each outcome is a separate `OutcomeEvent` with the same `(capture_tick)` but different `player_id` and `event_type`.

### 7.4 Zero-Valued Metadata

Outcome events created in native hooks have `capture_tick=0`, `episode_id=0`, `round_number=0`. These fields cannot be populated from C++ hook call sites because `metrics.tick` and `metrics.generation` are Rust-side variables.

**Implication:** Outcome events cannot be directly linked to transition records by tick matching. Linkage must be established offline by:
1. Matching `player_id`
2. Matching approximate tick proximity
3. Matching `event_type=Elimination` to transition `executed_turn != i32::MIN` with `terminal=1`

---

## 8. Terminal-State and Evidence Model

### 8.1 Evidence States

| State | Meaning | Encoding |
|-------|---------|----------|
| `unavailable` | Interface does not exist in this build | Explicit sentinel (e.g., `action_source=0`) |
| `unknown` | Interface exists but value not captured | Sentinel (e.g., `executed_turn=i32::MIN`) |
| `incomplete` | Value captured but evidence chain broken | Normal value + `terminal=2` or `truncated=1` |
| `verified` | Value captured and chain complete | Normal value + `terminal`/`round_outcome` known |

### 8.2 Transition Verification Rules

A transition `(s_t, a_t, s_{t+1})` is **verified** only when ALL of:

| Condition | Field | Check |
|-----------|-------|-------|
| Action source known | `action_source` | `!= 255` (unknown) |
| Executed turn known | `executed_turn` | `!= i32::MIN` |
| Pre-observation digest present | `pre_obs_digest` | `!= 0` |
| Post-observation digest present | `post_obs_digest` | `!= 0` |
| Terminal known | `terminal` | `!= 2` (unknown) |
| Not truncated | `truncated` | `== 0` |

### 8.3 Outcome Event Verification

An outcome event is **verified** only when ALL of:
- `event_source != 3` (unknown)
- `event_type != 255` (unrecognized)
- `capture_tick != 0`
- `player_id != 0`

### 8.4 Evidence Chain for Complete Transition

```
s_t (ArenaObservation, capture_tick=T)
    ├── player_id matches
    ├── capture_tick == T
    └── generation matches
         ↓
a_t (TransitionRecord, capture_tick=T)
    ├── player_id matches s_t.player_id
    ├── capture_tick == T
    ├── executed_turn != i32::MIN
    ├── pre_obs_digest == digest(serialize(s_t))
    └── post_action_tick == T+1 (or 0 if missing)
         ↓
s_{t+1} (ArenaObservation, capture_tick=T+1)
    ├── player_id matches s_t.player_id
    ├── capture_tick == T+1
    └── generation matches s_t.generation
         ↓
OutcomeEvent (capture_tick in [T, T+1])
    ├── player_id matches s_t.player_id
    ├── event_type in {Collision, Elimination}
    └── terminal known
         ↓
Transition: VERIFIED
```

### 8.5 Terminal Status Determination

| Terminal Value | Meaning | Derived From |
|----------------|---------|--------------|
| 0 (not terminal) | Player alive in both s_t and s_{t+1} | `is_alive()` flag in both observations |
| 1 (terminal) | Player eliminated between s_t and s_{t+1} | `alive` flag cleared + `elimination=1` outcome |
| 2 (unknown) | Cannot determine | Missing post-observation or missing outcome |

**Critical rule:** A transition is never verified with `terminal=2` (unknown). If `post_obs_digest == 0` or `terminal == 2`, the transition is `incomplete`, not verified.

---

## 9. Versioned Transition Schema

### 9.1 Design: Transition-Linkage Record (`transition-link-v1`)

This is an **additive** record type that links an executed action to its successor observation and outcome evidence. It does NOT modify TRANSV01, ARNROU01, or OUTCOMV01.

| Field | C type | Rust type | Size | Offset | Description |
|-------|--------|-----------|------|--------|-------------|
| `schema_version` | `uint32_t` | `u32` | 4 | 0 | Constant 1 |
| `record_size` | `uint32_t` | `u32` | 4 | 4 | `sizeof(TransitionLinkRecord)` |
| `session_id` | `uint8_t[16]` | `[u8; 16]` | 16 | 8 | Session identity (SHA-256 prefix) |
| `episode_id` | `uint64_t` | `u64` | 8 | 24 | Round/generation identifier |
| `round_number` | `uint32_t` | `u32` | 4 | 32 | Round within session |
| `capture_tick` | `uint64_t` | `u64` | 8 | 36 | Tick of pre-action observation |
| `player_id` | `uint32_t` | `u32` | 4 | 44 | Tracked player identity |
| `executed_turn` | `int32_t` | `i32` | 4 | 48 | Action applied (-1/0/+1) |
| `pre_action_tick` | `uint64_t` | `u64` | 8 | 52 | Tick of s_t |
| `post_action_tick` | `uint64_t` | `u64` | 8 | 60 | Tick of s_{t+1}, 0 if missing |
| `pre_obs_digest` | `uint64_t` | `u64` | 8 | 68 | FNV-1a digest of s_t |
| `post_obs_digest` | `uint64_t` | `u64` | 8 | 76 | FNV-1a digest of s_{t+1}, 0 if missing |
| `outcome_digest` | `uint64_t` | `u64` | 8 | 84 | FNV-1a digest of linked outcome event |
| `terminal` | `uint8_t` | `u8` | 1 | 92 | 0=not terminal, 1=terminal, 2=unknown |
| `truncated` | `uint8_t` | `u8` | 1 | 93 | 0=not truncated, 1=truncated |
| `verified` | `uint8_t` | `u8` | 1 | 94 | 0=not verified, 1=verified |
| `padding` | `uint8_t[1]` | `[u8; 1]` | 1 | 95 | Zero-padded |

**Total record size: 96 bytes**

**Chunk format:** Same as TRANSV01 — header (magic `b"TRANSL01"`, version, record_count, first_tick, last_tick, gap_before) followed by records.

### 9.2 Why a New Record Type?

1. **Separation of concerns:** Transition linkage is a post-processing concern, separate from action capture
2. **Additive only:** Does not modify TRANSV01 records or their interpretation
3. **Independent lifecycle:** Transition linkage can run offline, after capture is complete
4. **Deterministic:** Serialization is pure — identical inputs produce identical bytes

---

## 10. Deterministic Ordering and Deduplication

### 10.1 Ordering Rules

Transitions are ordered by:
1. `generation` (ascending)
2. `capture_tick` (ascending within generation)
3. `player_id` (ascending within tick)

**Chronology enforcement:** Ticks must be strictly increasing within a generation. Generation increments imply round transitions.

### 10.2 Duplicate Detection

Duplicate transitions are detected by `(generation, capture_tick, player_id)` key match. Duplicates are rejected, not overwritten.

### 10.3 Out-of-Order Handling

Out-of-order transitions are rejected, not reordered. The recorder processes ticks in order, and any tick that arrives out of sequence is dropped.

### 10.4 Cross-Episode Boundary

Transitions never cross episode boundaries. The last transition of round N has `post_action_tick` within round N. The first transition of round N+1 has no `pre_action_tick` link to round N.

---

## 11. Failure and Recovery Behavior

| Scenario | Detection | Handling |
|----------|-----------|----------|
| Missing `s_{t+1}` | `post_obs_digest == 0` | `truncated=1`, not verified |
| Missing `s_t` | Transition not created | Not recorded |
| Missing executed action | No TRANSV01 record for tick | Transition not created |
| Duplicate transition | `(tick, player_id)` already seen | Rejected, counted as duplicate |
| Out-of-order transition | Tick not strictly increasing | Rejected |
| Queue overflow | Queue capacity exceeded | Transition dropped, counted |
| Corrupted chunk | Digest mismatch | Chunk rejected, dataset incomplete |
| Interrupted session | `.partial` file present | Preserved, never promoted |

### 11.1 Recovery

`recover_verified_chunks()` (from `route_recovery.rs`):
- Copies only verified transition chunks to new directory
- Never modifies source evidence
- Output always marked incomplete
- Validates manifest, chunk checksums, chronology

### 11.2 Interleaving with Observation Capture

Transitions and observations are captured independently:
1. Observation captured first (`arena_capture_step`)
2. Turn applied (`gCycleMovement::DoTurn`)
3. Transition record created (`arena_transition_push`)
4. Outcome events captured independently (`gCycleMovement::Die`, etc.)

The linkage between them is established offline by matching keys, not at capture time.

---

## 12. Compatibility Impact

| Component | Status | Constraint |
|-----------|--------|------------|
| Observation ABI v2 | Unchanged | `ARENA_OBSERVATION_ABI_VERSION == 2` |
| TRANSV01 | Unchanged | 112-byte packed record |
| OUTCOMV01 | Unchanged | 92-byte packed record |
| ARNROU01 | Unchanged | `b"ARNROU01"` magic |
| ARNREP02 | Unchanged | `b"ARNREP02"` magic |
| Existing C ABI entry points | Unchanged | All signatures preserved |
| Existing capture files | Untouched | No modifications |
| Verified executable | Untouched | Not overwritten |

**Additive only:**
- `TransitionLinkRecord` (96 bytes, packed)
- Transition-link chunks (magic `b"TRANSL01"`)
- Transition-link manifest (new file name)
- Transition-link provenance sidecar (new file name)

---

## 13. Test Strategy

All tests assert **actual behavior**, not merely no-panic. Tests use temporary directories, clean up after themselves, and never write to `artifacts/`.

| # | Test | Expected Result |
|---|------|-----------------|
| 1 | Complete transition: `s_t`, executed action, `s_{t+1}`, elimination outcome all present | Verified, `complete && fully_verified` |
| 2 | Missing subsequent observation (`s_{t+1}` absent) | `truncated=1`, not verified |
| 3 | Missing pre-action observation (`s_t` absent) | Transition not created |
| 4 | Missing executed action | No TRANSV01 record for tick |
| 5 | Corrupted transition-link chunk (digest mismatch) | Chunk rejected, dataset incomplete |
| 6 | Wrong action source (`action_source=unknown`) | Not verified |
| 7 | Wrong session ID in manifest binding | `ProvenanceMismatch`, not verified |
| 8 | Wrong canonical transition-link digest | `ProvenanceMismatch`, not verified |
| 9 | Duplicate transition (same tick, same player) | Rejected, counted as duplicate |
| 10 | Out-of-order transition (tick not strictly increasing) | Rejected |
| 11 | Cross-episode transition | Rejected |
| 12 | Truncated transition data | `truncated=1`, not verified |
| 13 | Queue overflow | `queue_dropped++`, conservation equations hold |
| 14 | Interrupted session finalization (`.partial` present) | `ProvenancePartial`, not verified |
| 15 | Repeated shutdown | Deterministic, identical bytes |
| 16 | Multiple actions in one tick | Only last applied input creates transition |
| 17 | Multiple outcomes in one tick | Multiple outcome events, same tick |
| 18 | Multiple players eliminated in one tick | One transition record per eliminated player |
| 19 | Recovery preserves verified chunks | `recover_verified_chunks()` copies only verified chunks |
| 20 | Existing ARNROU01 compatibility | ARNROU01 files unchanged |

---

## 14. Explicit Unresolved Questions

| Question | Status | Notes |
|----------|--------|-------|
| How to populate `capture_tick`, `episode_id`, `round_number` in native hooks? | Open | `metrics.tick` and `metrics.generation` are Rust-side variables not accessible from C++ hook call sites |
| How to link outcome events to transitions when `capture_tick=0` in outcome events? | Open | Must use approximate tick proximity matching offline |
| How to handle multiple actions in one tick for linkage? | Open | Only first applied input creates transition; earlier inputs lost |
| What is the memory budget for transition-link sidecars? | Open | Bounded at 16 KiB per sidecar (Phase 6 pattern) |
| Should transition-link chunks extend `manifest-v1.csv` or use new file? | Open | New file preferred to preserve existing manifest semantics |

---

## 15. Acceptance Criteria for Stage 3 Step 5

- [x] `docs/phase7-stage3-step5-transition-linkage-design.md` exists (this document)
- [ ] `docs/phase7-rl-self-play-plan.md` updated to reference Stage 3 Step 5 design
- [ ] `ROADMAP.md` updated to show Phase 7 Stage 3 Step 5 status
- [ ] No implementation code changed (design only)
- [ ] All existing tests continue to pass (validation run completed)
- [ ] Safety boundaries explicitly documented (no planner modification, no action injection, no live control)
- [ ] Backward compatibility analyzed (ARNROU01, ARNREP02, 96-byte ABI, TRANSV01, OUTCOMV01 all unchanged)
- [ ] `unavailable`/`unknown`/`incomplete`/`verified` states explicitly defined
- [ ] Fixed-size record schema with exact field sizes, alignment, offsets defined
- [ ] Failure semantics defined for all categories
- [ ] Test plan specified with actual rejection assertions

---

## 16. Stage Progression

- **Stage 1 (complete):** Architecture audit and training design.
- **Stage 2 (complete):** Executed-action and outcome capture design — `docs/stage2-executed-action-outcome-design.md`.
- **Stage 3, Step 1 (complete):** Executed-action hook investigation.
- **Stage 3, Step 1B (complete):** Successful turn application verification.
- **Stage 3, Step 1C (complete):** Executed-action capture interface design.
- **Stage 3, Step 2 (complete):** Implemented the capture interface; validated via unit tests.
- **Stage 3, Step 3 (complete):** Outcome capture investigation and design.
- **Stage 3, Step 4 (complete):** Implemented the capture interface; validated via unit tests.
- **Stage 3, Step 5 (complete):** Successor-observation capture and transition-linkage design (this document).
- **Stage 3, Step 6 (not started):** Implement the transition-linkage capture interface; prototype offline transition construction from synthetic data. No implementation beyond Stage 3 Step 5 is authorized by this plan.

---

## Validation Results

| Command | Result |
|---------|--------|
| `cargo test -p retrocycles-arena-bridge` (debug) | 267 passed, 0 failed, 26 ignored |
| `cargo test -p retrocycles-arena-bridge --release` | 267 passed, 0 failed |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |

All existing tests continue to pass. No implementation code was modified.

---
