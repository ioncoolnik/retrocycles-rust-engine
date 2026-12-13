# Phase 7 — Stage 3, Step 3: Outcome Capture Investigation and Design

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 3 (Outcome Capture Investigation and Design)  
**Status:** Complete — read-only design, no implementation changes  
**Date:** 2026-12-06  

---

## 1. Purpose

This design stage investigates how to capture **authoritative outcomes** (collisions, eliminations, round results, wins/losses/draws) and link them to existing TRANSV01 executed-action records from Stage 3 Step 2.

**This is a design and audit stage only. No implementation code changes are authorized.** No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

The design extends the Phase 6 recorder/provenance infrastructure (bounded sidecars, deterministic SHA-256 digests, atomic `.partial` + rename writes) and the Stage 3 Step 2 TRANSV01 transition records to record the full transition tuple `(s_t, a_t, s_{t+1}, r_t, terminal_t)` required for offline reinforcement learning.

---

## 2. Authoritative Outcome Sources Investigation

The following outcome sources were identified by reading native C++ source. All are verified existing behaviour (read-only).

### 2.1 Cycle/Player Collision

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gCycleMovement.cpp` |
| **Function** | `gCycleMovement::TimestepCore(REAL, bool)` |
| **Line** | ~3713 |
| **Authoritative?** | Yes — collision detection is performed by grid/sensor queries during timestep simulation |
| **Before/after mutation?** | Before — `gCycleDeath` is thrown when `space * 1.25 < (currentDestination->gameTime - lastTime) * verletSpeed_` (line 4080), and `gCycleDeath` is caught at line 4150 to kill the cycle |
| **Player/round identity available?** | Player identity via `this->Player()`, round via `metrics.generation` |
| **Observable by Rust bridge?** | No — currently not emitted to Rust. `capture_from_game` only records `alive` flags, not collision events |
| **Multiple per tick?** | Possible — `TimestepCore` can be called recursively (lines 3736, 3813, 3976, 4033) within one tick |

### 2.2 Wall/Trail Collision

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gCycleMovement.cpp` |
| **Function** | `gCycleMovement::TimestepCore` via `GetMaxSpaceAhead()` and sensor queries |
| **Line** | ~3861, 4080 |
| **Authoritative?** | Yes — `GetMaxSpaceAhead()` computes distance to nearest wall; `gCycleDeath` thrown if space insufficient |
| **Before/after mutation?** | Before — death triggered before position update |
| **Player/round identity available?** | Yes via `this->Player()` |
| **Observable by Rust bridge?** | No — not exposed to Rust capture path |
| **Multiple per tick?** | Possible via recursive `TimestepCore` calls |

### 2.3 Player Elimination (Death)

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gCycle.cpp` |
| **Function** | `gCycle::Die(REAL time)` |
| **Line** | ~3216 |
| **Authoritative?** | Yes — sets `alive_ = -1` then `alive_ = 0` in `gCycleMovement::Die` (`gCycleMovement.cpp:3670`) |
| **Before/after mutation?** | State mutation — `alive_` transitions from 1 (alive) to -1 (dying) to 0 (dead) |
| **Player/round identity available?** | Yes — `this->Player()`, `this->DeathTime()`, round via capture context |
| **Observable by Rust bridge?** | Indirectly — `capture_from_game` reads `cycle->Alive()` per snapshot; elimination is detectable as `alive` flag clearing between `s_t` and `s_{t+1}` |
| **Multiple per tick?** | Yes — multiple cycles can die in one tick |

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gCycle.cpp` |
| **Function** | `gCycle::KillAt(const eCoord& deathPos)` |
| **Line** | ~3252 |
| **Authoritative?** | Yes — finds killer from `enemyInfluence.GetEnemy()`, handles suicide vs. frag vs. teamkill |
| **Before/after mutation?** | Before — calls `Kill()` after scoring |
| **Killer identity available?** | Yes — `enemyInfluence.GetEnemy()` provides `ePlayerNetID * hunter` |
| **Observable by Rust bridge?** | No — killer attribution not exposed to Rust |
| **Multiple per tick?** | Yes |

### 2.4 Round Start

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gGame.cpp` |
| **Function** | `arena_capture_round()` (via `init_game_objects`) |
| **Line** | `observation.cpp:311`, `gGame.cpp:1469` |
| **Authoritative?** | Yes — increments `metrics.generation`, resets `metrics.round_tick` |
| **Before/after mutation?** | Boundary marker — generation increment starts new episode |
| **Player/round identity available?** | Yes — generation = round identifier |
| **Observable by Rust bridge?** | Yes — `arena_capture_round` is called from `init_game_objects` |
| **Multiple per tick?** | No — one round boundary per game state transition |

### 2.5 Round Completion / Winner Determination

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gGame.cpp` |
| **Function** | Round-end logic in main game loop (lines ~3702-3970) |
| **Authoritative?** | Yes — `winner` is set when `teams_alive <= 1` (line 3871-3876) or `alive <= 0 && ai_alive <= 0` (line 3899) |
| **Before/after mutation?** | After — `winner` declared after alive-flag deltas are evaluated |
| **Player/round identity available?** | Yes — `winner` is a team ID, `eTeam::teams[winner-1]` provides team name |
| **Observable by Rust bridge?** | No — round winner not currently emitted to Rust capture path |
| **Multiple per tick?** | No — one winner per round |

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gGame.cpp` |
| **Function** | `gCycle::OnRoundEnd()` |
| **Line** | `gCycle.cpp:2503` |
| **Authoritative?** | Yes — calls `Player()->AddScore(score_survive, ...)` for surviving players |
| **Before/after mutation?** | After round end |
| **Player/round identity available?** | Yes |
| **Observable by Rust bridge?** | No |
| **Multiple per tick?** | Yes — one per surviving cycle |

### 2.6 Draw / Tie

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gGame.cpp` |
| **Function** | Round-end logic |
| **Line** | ~3882-3884 |
| **Authoritative?** | Yes — `winner = -1` when `teams_alive < 1` in FREESTYLE mode or all players dead |
| **Before/after mutation?** | After — all alive flags cleared |
| **Player/round identity available?** | N/A (no winner) |
| **Observable by Rust bridge?** | No |
| **Multiple per tick?** | No |

### 2.7 Match / Session Termination

| Aspect | Detail |
|--------|--------|
| **Source file** | `upstream/armagetronad/src/tron/gGame.cpp` |
| **Function** | `own_game(nNetState)` → `arena_capture_finish()` |
| **Line** | `gGame.cpp:1884-1894`, `observation.cpp:370` |
| **Authoritative?** | Yes — session boundary |
| **Before/after mutation?** | Session end |
| **Player/round identity available?** | Session ID from `CaptureStart` |
| **Observable by Rust bridge?** | Yes — `arena_capture_finish` is called and `g_transition_recorder` is destroyed there |
| **Multiple per tick?** | No — one per session |

---

## 3. Outcome Event Record Design

### 3.1 Design Principles

- **Versioned:** Every record carries `schema_version`; the format is additive.
- **Fixed-size:** All fields have fixed byte widths; total size is a compile-time constant with a `#[repr(C)]` layout assertion.
- **Bounded:** Record and chunk sizes are bounded; sidecar follows Phase 6 patterns.
- **Deterministic:** Serialization is pure — identical inputs produce identical bytes.
- **Explicit unknown states:** `unavailable`, `unknown`, `incomplete`, `verified` are distinct states.
- **Observed vs. derived:** Distinguish directly observed events (alive flag cleared) from derived conclusions (win/loss attributed).
- **Additive only:** New format, independently versioned; does not alter TRANSV01, ARNROU01, or ARNREP02.

### 3.2 Outcome Event Record (`outcome-v1`)

An outcome event captures one authoritative game event (collision, elimination, round result) for one player:

| Field | C type | Rust type | Size | Offset | Description |
|-------|--------|-----------|------|--------|-------------|
| `schema_version` | `uint32_t` | `u32` | 4 | 0 | Constant 1 |
| `record_size` | `uint32_t` | `u32` | 4 | 4 | `sizeof(OutcomeEvent)` |
| `session_id` | `uint8_t[16]` | `[u8; 16]` | 16 | 8 | Session identity (SHA-256 prefix, Phase 6 pattern) |
| `episode_id` | `uint64_t` | `u64` | 8 | 24 | Round/generation identifier |
| `round_number` | `uint32_t` | `u32` | 4 | 32 | Round within session |
| `capture_tick` | `uint64_t` | `u64` | 8 | 36 | Tick when event was observed |
| `player_id` | `uint32_t` | `u32` | 4 | 44 | Subject player identity |
| `event_type` | `uint8_t` | `u8` | 1 | 48 | 0=collision, 1=elimination, 2=round_won, 3=round_lost, 4=round_draw, 5=round_ended_unknown, 6=session_interrupted |
| `event_source` | `uint8_t` | `u8` | 1 | 49 | 0=observed_alive_delta, 1=observed_death_call, 2=derived_round_end, 3=unknown |
| `opponent_id` | `uint32_t` | `u32` | 4 | 50 | Killer/opponent player identity, or 0 if none/unknown |
| `opponent_team_id` | `uint32_t` | `u32` | 4 | 54 | Opponent team identity, or 0 if none/unknown |
| `killer_team_id` | `uint32_t` | `uint32_t` | 4 | 58 | Team of the killer, if different from opponent team |
| `death_position_x` | `float` | `f32` | 4 | 62 | X coordinate of death/collision point, or 0 if unknown |
| `death_position_y` | `float` | `f32` | 4 | 66 | Y coordinate of death/collision point, or 0 if unknown |
| `wall_type` | `uint8_t` | `u8` | 1 | 70 | 0=none,1=self,2=teammate,3=enemy,4=rim,5=unknown |
| `validity_flags` | `uint8_t` | `u8` | 1 | 71 | Bitmask: bit0=position_valid, bit1=opponent_valid, bit2=team_valid |
| `reserved1` | `uint8_t` | `u8` | 1 | 72 | Padding |
| `reserved2` | `uint16_t` | `u16` | 2 | 73 | Padding |
| `reserved3` | `uint64_t` | `u64` | 8 | 76 | Reserved for future expansion |
| `reserved4` | `uint64_t` | `u64` | 8 | 84 | Reserved for future expansion |

**Total record size: 92 bytes** (layout-asserted, `#[repr(C, packed)]`, 8-byte aligned).

The outcome event is **not** embedded inline in the TRANSV01 transition record; it is referenced by `(session_id, episode_id, round_number, capture_tick, player_id)` key and stored in separate OUTCOMV01 chunks.

### 3.3 Event Type Encoding

| Value | Meaning |
|-------|---------|
| 0 | `Collision` — cycle collided with a wall/trail/rim |
| 1 | `Elimination` — player was killed (alive flag cleared via `Die()`/`KillAt()`/`Kill()`) |
| 2 | `RoundWon` — player's team won the round |
| 3 | `RoundLost` — player's team lost the round |
| 4 | `RoundDraw` — all players dead, no winner |
| 5 | `RoundEndedUnknown` — round ended but result unknown |
| 6 | `SessionInterrupted` — capture session ended abruptly |

### 3.3.1 Event Source Encoding

| Value | Meaning |
|-------|---------|
| 0 | `ObservedAliveDelta` — detected by `alive` flag clearing between `s_t` and `s_{t+1}` observations |
| 1 | `ObservedDeathCall` — detected via native `Die()`/`KillAt()`/`Kill()` call |
| 2 | `DerivedRoundEnd` — derived from `round_number` increment / `arena_capture_round` |
| 3 | `Unknown` — source cannot be determined |

---

## 4. Linking Outcomes to Executed Actions

### 4.1 Temporal Linkage Design

The transition tuple `(s_t, a_t, s_{t+1}, r_t, terminal_t)` is assembled offline by linking:

1. **Pre-action observation (`s_t`):** ARNROU01 chunk record with `capture_tick = t`
2. **Executed action (`a_t`):** TRANSV01 record with `capture_tick = t`, `executed_turn != i32::MIN`
3. **Post-action observation (`s_{t+1}`):** ARNROU01 chunk record with `capture_tick = t+1`
4. **Outcome events:** OUTCOMV01 records keyed by `(session_id, episode_id, round_number, capture_tick, player_id)` where `capture_tick` is in `[t, t+1]`
5. **Round result:** OUTCOMV01 record with `event_type ∈ {RoundWon, RoundLost, RoundDraw, RoundEndedUnknown}` at round boundary

### 4.2 Linkage Key

Each transition is uniquely keyed by:
```
(session_id, episode_id, round_number, capture_tick, player_id)
```

This matches the `RouteEvidenceKey` used by ARNROU01 plus `player_id`, ensuring cross-format referential integrity.

### 4.3 Handling Ambiguous Cases

| Situation | Handling |
|-----------|----------|
| Several actions before one outcome | Each action gets its own TRANSV01 record; outcome events link to the action at the same `(tick, player_id)` |
| Several outcomes in one tick | Multiple OUTCOMV01 records with same `(tick, player_id)` but different `event_type` |
| Multiple players eliminated in one tick | One OUTCOMV01 record per eliminated player |
| Missing observations | Transition remains `truncated=1`, not verified; outcome event recorded independently |
| Missing event records | Transition marked `incomplete`; not verified |
| Duplicate events | Rejected by chronology validation; counted as duplicate |
| Out-of-order events | Rejected by `validate_next` chronology enforcement |
| Round transitions | No cross-episode transitions; last transition of round N has `post_action_tick` within round N |
| Interrupted sessions | All in-flight transitions `truncated=1`; outcome events marked `truncated=1` |

**Critical rule:** Do not arbitrarily assign an outcome to the most recent action. Outcomes are linked by exact `(session_id, episode_id, round_number, capture_tick, player_id)` key match only.

---

## 5. Evidence and Reward Integrity

### 5.1 Evidence States

| State | Meaning | Encoding |
|-------|---------|----------|
| `unavailable` | Interface does not exist in this build | Explicit sentinel |
| `unknown` | Interface exists but value not captured | Sentinel value |
| `incomplete` | Value captured but evidence chain broken | Normal value + `terminal=2` or `truncated=1` |
| `verified` | Value captured and chain complete | All evidence present and chronology-valid |

### 5.2 Verification Requirements

A transition `(s_t, a_t, s_{t+1})` is **verified** only when all of:
1. `action_source != unknown` (not 255)
2. `executed_turn != i32::MIN` (not unknown)
3. Both observation digests present (`pre_obs_digest != 0`, `post_obs_digest != 0`)
4. Chronology valid (`capture_tick` strictly increasing within generation)
5. `terminal != unknown` (not 2)
6. `truncated == 0`

An outcome event is **verified** only when all of:
1. `event_source != unknown` (not 3)
2. `event_type` is a recognized value (not 255)
3. `capture_tick` is present and non-zero
4. `player_id` is present and non-zero
5. Chronology valid within the generation

### 5.3 Reward Signals (Future Stage Only)

Reward signals that **could eventually** be derived from authoritative outcomes (not implemented in this stage):

| Reward Signal | Derived From | Requires |
|---------------|--------------|----------|
| Survival reward | `post_action_tick - pre_action_tick` while alive | Verified `s_t`, `s_{t+1}`, player alive in both |
| Completion reward | `round_outcome == win` | Verified round outcome |
| Collision penalty | `collision == 1` | Verified collision event |
| Distance travelled | Position delta between `s_t` and `s_{t+1}` | Both observations verified |

**Constraint:** Reward values are **not invented** and **not inferred** from incomplete observations. If any required evidence is `unknown`, no outcome-based reward is computed for that transition. Reward computation is deferred to a future offline stage.

---

## 6. Bounded Capture and Persistence

### 6.1 Queue Architecture Recommendation

**Recommended: Separate bounded queue for outcome events**

| Criterion | Existing Transition Queue | Separate Outcome Queue | Unified Queue |
|-----------|------------------------|------------------------|---------------|
| Separation of concerns | Actions and outcomes have different lifecycles | ✅ Clear separation | ❌ Coupled |
| Independent overflow | Action overflow and outcome overflow tracked separately | ✅ Independent counters | ❌ Shared counter |
| Memory bounds | 4096 events each | ✅ Fixed, configurable | ⚠️ Shared budget |
| Simulation-thread overhead | Minimal (try_lock) | ✅ Minimal (try_lock) | ✅ Minimal |
| Shutdown handling | Drain independently | ✅ Drain independently | ⚠️ Combined drain |
| Complexity | Existing | ✅ New but simple | ❌ Higher |

**Justification:** Outcome events have different frequency (rarer than actions) and different persistence requirements (linked to transitions, not standalone). A separate bounded queue with `try_lock` nonblocking push follows the same pattern as `TransitionQueue` from Stage 3 Step 2.

### 6.2 Queue Design

| Property | Value |
|----------|-------|
| Max queue capacity | 4096 events (matches shadow worker `LOG_LIMIT`) |
| Overflow behavior | Drop oldest event, increment `queue_dropped` counter |
| Overflow reporting | `write-errors-v1.csv` sidecar (Phase 6 pattern) |
| Write path | Native: push to bounded queue; Rust: drain on shutdown |
| Sync | `Mutex::try_lock`; atomic counters for overflow |
| Memory | Pre-allocated ring buffer or bounded `VecDeque` |

### 6.3 Chunk Persistence

Outcome events are persisted in OUTCOMV01 chunks following the same pattern as TRANSV01:
- Header: magic `b"OUTCOMV01"`, version, record count, first/last tick, gap_before
- Records: 92 bytes each, `#[repr(C, packed)]`
- Max records per chunk: 256
- Write path: `.partial` → `sync_all()` → readback → atomic `rename` (Phase 6 pattern)
- Manifest: `outcome-manifest-v1.csv` (new file, additive)
- Provenance: `outcome-provenance-v1.txt` (new file, additive)

### 6.4 Recovery

`recover_outcome_chunks(directory)` — scans `.partial` OUTCOMV01 chunks, validates header, magic, record count, length, and per-record decode. Never modifies originals. Never promotes incomplete data to verified.

---

## 7. Compatibility Constraints

### 7.1 Preserved (Verified Existing Behavior)

| Component | Status | Constraint |
|-----------|--------|------------|
| `ArenaRouteRecordStats` | 96 bytes | `accepted` offset 8, `copy_ns_max` offset 88 — must not change |
| Observation ABI v2 | `ARENA_OBSERVATION_ABI_VERSION == 2` | Must not change |
| `ArenaAiObservation` | 344 bytes | Layout-asserted in `ai.rs` — must not change |
| `ArenaAiAction` | 16 bytes | Layout-asserted in `ai.rs` — must not change |
| `ArenaAiLookahead` | 72 bytes | Layout-asserted in `ai.rs` — must not change |
| ARNROU01 | `b"ARNROU01"` | Sequence format unchanged |
| ARNREP02 | `b"ARNREP02"` | Replay format unchanged |
| TRANSV01 | 112 bytes packed | Transition record format unchanged |
| Existing C ABI entry points | Signatures unchanged | `arena_route_record_*`, `arena_transition_*` untouched |
| Existing capture files | `artifacts/` | Must not be modified |
| Verified executable | `build/integrated-client/Retrocycles.exe` | Must not be overwritten |

### 7.2 Extended (Additive Only)

| Addition | Description |
|----------|-------------|
| `OUTCOMV01` outcome chunks | New file type, does not alter TRANSV01 or ARNROU01 |
| Outcome manifest | New file name: `outcome-manifest-v1.csv` |
| Outcome provenance | New sidecar: `outcome-provenance-v1.txt` |
| Outcome write-errors | New sidecar: `outcome-write-errors-v1.csv` |

### 7.3 Not Modified

- `planner::plan_scored`, `arena_ai_decide`, `arena_ai_plan` — untouched
- `arena_capture_step`, `capture_from_game` — untouched
- Game physics, rendering, controls — untouched
- Existing capture files under `artifacts/` — untouched
- Previously verified executable — untouched
- Accepted Stage 3 Step 2 implementation — untouched

---

## 8. Testing Design

All tests must assert **actual behavior**, not merely no-panic. Tests use temporary directories (system temp), clean up after themselves, and never write to `artifacts/`.

| # | Test | Expected result |
|---|------|-----------------|
| 1 | Collision event: `event_type=Collision`, `event_source=ObservedAliveDelta` | Verified outcome, `complete && fully_verified` |
| 2 | Elimination event: `alive` flag clears between `s_t` and `s_{t+1}` | `elimination=1`, `terminal=1`, verified if chain complete |
| 3 | Round won: `teams_alive <= 1`, winner team identified | `round_outcome=win`, verified |
| 4 | Round lost: player's team loses | `round_outcome=loss`, verified |
| 5 | Draw: all players dead, no winner | `round_outcome=draw`, verified |
| 6 | Round ended unknown: round boundary but result unclear | `round_outcome=255`, not verified |
| 7 | Multiple events in one tick | Multiple OUTCOMV01 records, all verified |
| 8 | Multiple players eliminated in one tick | One record per eliminated player |
| 9 | Duplicate events | Rejected by chronology, counted as duplicate |
| 10 | Out-of-order events | Rejected by `validate_next`, `incomplete` |
| 11 | Missing event evidence | `incomplete`, not verified |
| 12 | Multiple actions before one outcome | Each action linked by exact key match |
| 13 | Round transition | No cross-episode transition |
| 14 | Queue overflow | `queue_dropped++`, conservation equations hold |
| 15 | Shutdown and recovery | `.partial` preserved, recovery marks incomplete |
| 16 | Existing replay/recorder compatibility | ARNROU01, ARNREP02 unchanged |
| 17 | Killer attribution | `opponent_id` and `opponent_team_id` populated from `enemyInfluence` |
| 18 | Session interrupted | All in-flight transitions `truncated=1`, never verified |

---

## 9. Unresolved Questions

| Question | Status | Notes |
|----------|--------|-------|
| How are collision events exposed to Rust? | Open | `capture_from_game` builds observations but does not report collision/contact events. A new native signal or derived-from-position approach is needed. |
| How is killer/opponent attribution exposed to Rust? | Open | `enemyInfluence.GetEnemy()` is internal to `gCycle::KillAt`; not exposed to the observation capture path. |
| How is `round_outcome` determined at round end? | Open | Derived from `alive_players` at `arena_capture_round`; needs a round-end hook that is not currently recorded. |
| Should outcome events extend `manifest-v1.csv` or use `outcome-manifest-v1.csv`? | Open | New file preferred to preserve existing manifest semantics. |
| What is the memory budget for outcome sidecars on the game thread? | Open | Bounded at 16 KiB per sidecar; per-event allocation rate needs measurement. |
| Can outcome events be linked to TRANSV01 records without a post-processing step? | Open | Linkage requires `(session_id, episode_id, round_number, capture_tick, player_id)` key match; may need offline dataset builder. |

---

## 10. Acceptance Criteria for Stage 3 Step 3

- [x] `docs/phase7-stage3-outcome-capture-design.md` exists (this document)
- [ ] `docs/phase7-rl-self-play-plan.md` updated to reference Stage 3 Step 3 design
- [ ] `ROADMAP.md` updated to show Phase 7 Stage 3 Step 3 status
- [ ] No implementation code changed (design only)
- [ ] All existing tests continue to pass (validation run completed)
- [ ] Safety boundaries explicitly documented (no planner modification, no action injection, no live control)
- [ ] Backward compatibility analyzed (ARNROU01, ARNREP02, 96-byte ABI, observation ABI v2, TRANSV01 all unchanged)
- [ ] `unavailable`/`unknown`/`incomplete`/`verified` states explicitly defined
- [ ] Planner-proposal-never-executed-action rule preserved
- [ ] Fixed-size record schema with exact field sizes, alignment, offsets defined
- [ ] Failure semantics defined for all categories
- [ ] Test plan specified with actual rejection assertions

---

## 11. Stage Progression

- **Stage 1 (complete):** Architecture audit and training design.
- **Stage 2 (complete):** Executed-action and outcome capture design — `docs/stage2-executed-action-outcome-design.md`.
- **Stage 3, Step 1 (complete):** Executed-action hook investigation.
- **Stage 3, Step 1B (complete):** Successful turn application verification.
- **Stage 3, Step 1C (complete):** Executed-action capture interface design.
- **Stage 3, Step 2 (complete):** Implemented the capture interface; validated via unit tests.
- **Stage 3, Step 3 (complete):** Outcome capture investigation and design (this document).
- **Stage 3, Step 4 (not started):** Implement the outcome capture interface; prototype offline transition construction from synthetic data. No implementation beyond Stage 3 Step 3 is authorized by this plan.

---

## Validation Results

| Command | Result |
|---------|--------|
| `cargo test -p retrocycles-arena-bridge` (debug) | 236 passed, 0 failed, 26 ignored |
| `cargo test -p retrocycles-arena-bridge --release` | 236 passed, 0 failed |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-gnu` | 236 passed, 0 failed |

All existing tests continue to pass. No implementation code was modified.