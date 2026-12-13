# Phase 7 — Stage 3, Step 4A: Independent Outcome-Capture Correctness Audit

**Audit type:** Read-only correctness, safety, and compatibility audit  
**Date:** 2026-12-06  
**Scope:** Completed Step 4 implementation (`outcome_record.rs`, `outcome_queue.rs`, `outcome_recorder.rs`, C++ hooks, FFI entry points, recorder lifecycle)  
**Boundaries:** Read-only audit only; no source modifications; no instrumentation; no training/policy control/self-play; no successor-observation linkage; no reward calculation

---

## Acceptance Decision

**NOT ACCEPTED** — Three findings are classified as Medium severity and must be addressed before acceptance:

1. **Only 2 of 7 event types are actually emitted** by native hooks (Collision and Elimination). Round winner, round loser, round draw, round ended unknown, and session interruption are defined in the enum but never emitted by any C++ hook.
2. **Killer/opponent attribution is never populated** — `opponent_id`, `opponent_team_id`, and `killer_team_id` are always 0 in all hook implementations, despite `gCycle::KillAt` having access to `enemyInfluence.GetEnemy()`.
3. **Collision attribution error** — In `gCycle.cpp` line ~3638, a collision event for `otherPlayer` is attributed to `this->Player()` instead of `otherPlayer`.

None of these are Critical severity (no crashes, UB, data corruption, or ABI breaks), but they prevent the implementation from fulfilling its stated purpose of capturing authoritative outcomes for the transition tuple.

---

## 1. Scope and Files Inspected

### Rust source files inspected

| File | Purpose |
|------|---------|
| `integration/bridge/src/outcome_record.rs` | `OutcomeEvent` (92-byte packed struct), `OutcomeChunkHeader`, enums, encode/decode, `OutcomeBinding`, `write_outcome_provenance`, unit tests |
| `integration/bridge/src/outcome_queue.rs` | `OutcomeQueue` (bounded 4096 capacity, `try_lock` nonblocking push), unit tests |
| `integration/bridge/src/outcome_recorder.rs` | `OutcomeRecorder` lifecycle, OUTCOMV01 chunk persistence, manifest/write-errors sidecar, `OutcomeRecorderStats` C ABI, recovery functions, unit tests |
| `integration/bridge/src/lib.rs` | `arena_outcome_begin/push/finish/destroy` C ABI entry points, re-exports |

### C/C++ source files inspected

| File | Hook locations |
|------|---------------|
| `upstream/armagetronad/src/tron\gCycleMovement.cpp` | `gCycleMovement::Die` (elimination, line ~3680), `gCycleMovement::TimestepCore` (collision: insufficient space ahead line ~4110, rubber exhausted line ~4298) |
| `upstream/armagetronad/src/tron\gCycle.cpp` | `gCycle::EdgeIsDangerous` (collision: line ~3631 for other player, line ~3668 for own cycle) |
| `upstream/armagetronad/src\ui\uInput.cpp` | No outcome hooks (only transition attribution) |
| `integration/bridge/src/observation.cpp` | `g_outcome_recorder` global lifecycle (created in `arena_capture_begin`, destroyed in `arena_capture_finish`) |

### Header files inspected

| File | Declarations |
|------|-------------|
| `integration/include/arena_engine_bridge.h` | `OutcomeEvent` struct (92 bytes packed), `OutcomeRecorderStats`, `OutcomeRecorder` opaque type, four `arena_outcome_*` declarations |
| `upstream/armagetronad/integration/include/arena_observation.h` | `g_outcome_recorder` extern declaration |

---

## 2. Event Coverage Matrix

| Event Type | Enum Value | Emitted by Native Hook? | Hook Location | Notes |
|------------|-----------|------------------------|---------------|-------|
| Collision | 0 | **YES** | `gCycleMovement::TimestepCore` (insufficient space, rubber exhausted); `gCycle::EdgeIsDangerous` (wall collision, own + other cycle) | `event_source = ObservedDeathCall` (1) |
| Elimination | 1 | **YES** | `gCycleMovement::Die` (`alive_ == 1 → -1` transition) | `event_source = ObservedDeathCall` (1) |
| RoundWon | 2 | **NO** | — | Defined in enum but never emitted |
| RoundLost | 3 | **NO** | — | Defined in enum but never emitted |
| RoundDraw | 4 | **NO** | — | Defined in enum but never emitted |
| RoundEndedUnknown | 5 | **NO** | — | Defined in enum but never emitted |
| SessionInterrupted | 6 | **NO** | — | Defined in enum but never emitted |

**Finding 1 (Medium):** Only 2 of 7 event types are implemented. The enum defines `RoundWon`, `RoundLost`, `RoundDraw`, `RoundEndedUnknown`, and `SessionInterrupted`, but no native hook emits any of these. The design document (`docs/phase7-stage3-outcome-capture-design.md`) explicitly lists round winner/draw detection as a desired capability, but it is not implemented.

**Evidence:** Searched all `.cpp` files under `src/tron/` for `round_won`, `round_lost`, `round_draw`, `round_ended`, `session_interrupted`, and `event_type.*=.*[2-6]` — zero matches outside of `outcome_record.rs` enum definitions and tests.

---

## 3. Native Hook Correctness Findings

### 3.1 Elimination Hook — `gCycleMovement::Die` (line ~3680)

**Correctness: Correct**

- **Trigger condition:** `alive_ == 1` transitioning to `alive_ == -1` (the definitive death application point)
- **Player attribution:** `Player()->GetNetID()` — correct, attributes to the cycle that is dying
- **Event source:** `ObservedDeathCall` (1) — correct, this is a direct `Die()` call observation
- **Duplicate prevention:** The `if (alive_ == 1)` guard ensures the hook fires exactly once per death cycle
- **Position:** `pos.x`, `pos.y` — the cycle's position at death time

### 3.2 Collision Hook — `gCycleMovement::TimestepCore` line ~4110 (insufficient space ahead)

**Correctness: Correct**

- **Trigger condition:** `space * 1.25 < (currentDestination->gameTime - lastTime) * verletSpeed_` — the cycle is about to collide with a wall it cannot avoid
- **Position:** `(pos + dirDrive * space).x, .y` — the projected collision point
- **Wall type:** `3` (Enemy) — hardcoded, not dynamically determined
- **Player attribution:** `Player()->GetNetID()` — correct

### 3.3 Collision Hook — `gCycleMovement::TimestepCore` line ~4298 (rubber exhausted)

**Correctness: Correct**

- **Trigger condition:** `rubber > rubber_granted` on non-client — rubber is exhausted
- **Position:** `pos.x, pos.y` — current position
- **Wall type:** `5` (Unknown) — appropriate since the wall type isn't known at this point
- **Player attribution:** `Player()->GetNetID()` — correct

### 3.4 Collision Hook — `gCycle::EdgeIsDangerous` line ~3631 (other player dies)

**Correctness: Medium — attribution bug**

- **Trigger condition:** `!saved && sn_GetNetState() != nCLIENT` — the other player cannot be pushed back and will die
- **Position:** `collPos.x, collPos.y` — correct collision position
- **Wall type:** `3` (Enemy) — hardcoded
- **Player attribution: BUG** — Uses `Player()->GetNetID()` which is `this->Player()` (the cycle whose `EdgeIsDangerous` method is being called), NOT `otherPlayer->GetNetID()` (the cycle that is actually dying)
- **Evidence:** Line 3638: `rec.player_id = Player() ? static_cast<uint32_t>(Player()->GetNetID()) : 0;` — this reads `this` cycle's player ID, but `otherPlayer` is the one being killed via `otherPlayer->KillAt(collPos)` at line 3619.

### 3.5 Collision Hook — `gCycle::EdgeIsDangerous` line ~3668 (player's own cycle dies)

**Correctness: Correct**

- **Trigger condition:** `bool(player) && sn_GetNetState()!=nCLIENT && Alive()` — the player's own cycle is about to die
- **Position:** `collPos.x, collPos.y` — correct collision position
- **Player attribution:** `Player()->GetNetID()` — correct, this is `this` cycle's player

### 3.6 Duplicate Event Prevention

**Correctness: Partially correct**

- `gCycleMovement::Die` has `if (alive_ == 1)` guard — prevents double-counting
- `gCycleMovement::TimestepCore` throws `gCycleDeath` which is caught once per timestep — prevents double-counting within a single timestep
- However, `gCycle::TimestepCore` (line 3025) calls `gCycleMovement::TimestepCore` which can throw `gCycleDeath`, and `gCycleExtrapolator::TimestepCore` (line 1978) also calls `gCycleMovement::TimestepCore`. If both are called for the same cycle in the same frame, the collision could be reported twice. However, these are different cycle types (extrapolator vs. regular), so this is unlikely in practice.

### 3.7 Gameplay Behavior Preservation

**Correctness: Correct**

- All hooks only read state and call `arena_outcome_push`
- No modification to `dirDrive`, `nextDirSpeed`, `pendingTurns`, `turns`, rubber, or any game state
- No change to turn logic, timing, or physics

---

## 4. Packed-Record and ABI Safety Findings

### 4.1 `OutcomeEvent` Layout (92 bytes, packed)

**Finding: Correct**

| Field | Offset | Size | C Header Match | Rust Match |
|-------|--------|------|----------------|------------|
| `schema_version` | 0 | 4 | Yes | Yes |
| `record_size` | 4 | 4 | Yes | Yes |
| `session_id` | 8 | 16 | Yes | Yes |
| `episode_id` | 24 | 8 | Yes | Yes |
| `round_number` | 32 | 4 | Yes | Yes |
| `capture_tick` | 36 | 8 | Yes | Yes |
| `player_id` | 44 | 4 | Yes | Yes |
| `event_type` | 48 | 1 | Yes | Yes |
| `event_source` | 49 | 1 | Yes | Yes |
| `opponent_id` | 50 | 4 | Yes | Yes |
| `opponent_team_id` | 54 | 4 | Yes | Yes |
| `killer_team_id` | 58 | 4 | Yes | Yes |
| `death_position_x` | 62 | 4 | Yes | Yes |
| `death_position_y` | 66 | 4 | Yes | Yes |
| `wall_type` | 70 | 1 | Yes | Yes |
| `validity_flags` | 71 | 1 | Yes | Yes |
| `reserved1` | 72 | 1 | Yes | Yes |
| `reserved2` | 73 | 3 | Yes | Yes |
| `reserved3` | 76 | 8 | Yes | Yes |
| `reserved4` | 84 | 8 | Yes | Yes |
| **Total** | | **92** | Yes | Yes |

### 4.2 Packed-Field Access Safety

**Finding: Correct — no undefined behavior**

All multi-byte field reads in `OutcomeEvent` and `OutcomeChunkHeader` use `std::ptr::read_unaligned()`:
- `read_u32()` (line ~244): uses `read_unaligned` with `*const u32`
- `read_u64()` (line ~253): uses `read_unaligned` with `*const u64`
- `read_f32()` (line ~262): uses `read_unaligned` with `*const f32`
- `read_u8()` (line ~271): uses `read_unaligned` with `*const u8`

Serialization (`encode()`) uses `slice::from_raw_parts` for byte-level copy — safe.
Deserialization (`decode()`) uses `copy_nonoverlapping` for byte-level copy — safe.

### 4.3 Chunk Header Layout

**Finding: Correct**

| Field | Offset | Size |
|-------|--------|------|
| `magic` | 0 | 9 |
| `version` | 9 | 4 |
| `record_count` | 13 | 4 |
| `first_tick` | 17 | 8 |
| `last_tick` | 25 | 8 |
| `gap_before` | 33 | 1 |
| `reserved` | 34 | 7 |
| **Total** | | **41** |

Both Rust (`#[repr(C, packed)]`) and C (`#pragma pack(push, 1)`) use the same packed layout.

### 4.4 FFI Compatibility

**Finding: Correct**

| Rust Function | C Declaration | Match |
|--------------|--------------|-------|
| `arena_outcome_begin(path, status) -> *mut OutcomeRecorder` | `OutcomeRecorder *arena_outcome_begin(const char *, int *)` | Yes |
| `arena_outcome_push(session, record) -> i32` | `int arena_outcome_push(OutcomeRecorder *, const OutcomeEvent *)` | Yes |
| `arena_outcome_finish(session, output)` | `void arena_outcome_finish(OutcomeRecorder *, OutcomeRecorderStats *)` | Yes |
| `arena_outcome_destroy(session)` | `void arena_outcome_destroy(OutcomeRecorder *)` | Yes |

All existing C ABI entry points are unchanged. New `arena_outcome_*` entry points are additive.

### 4.5 Existing ABI Preservation

**Finding: Correct**

| Component | Status |
|-----------|--------|
| `ArenaRouteRecordStats` (96 bytes, offsets 8/88) | Unchanged |
| Observation ABI v2 (`ARENA_OBSERVATION_ABI_VERSION == 2`) | Unchanged |
| `ArenaAiObservation` (344 bytes) | Unchanged |
| `ArenaAiAction` (16 bytes) | Unchanged |
| `ArenaAiLookahead` (72 bytes) | Unchanged |
| ARNROU01 (`b"ARNROU01"`) | Unchanged |
| ARNREP02 (`b"ARNREP02"`) | Unchanged |
| TRANSV01 (112 bytes packed) | Unchanged |
| Existing capture files under `artifacts/` | Untouched |

---

## 5. Queue and Concurrency Findings

### 5.1 Capacity and Bounding

**Finding: Correct**

`QUEUE_CAPACITY = 4096` (line 15 of `outcome_queue.rs`), matching the shadow worker's `LOG_LIMIT`. The `VecDeque` is pre-allocated with this capacity. On overflow, `pop_front()` removes the oldest record before `push_back()` adds the new one, keeping the queue at exactly 4096 records.

### 5.2 Nonblocking Push

**Finding: Correct**

`push()` uses `Mutex::try_lock()` (line 54). On contention, it immediately returns 0 without waiting. The documentation states "The simulation-thread `push` path uses `Mutex::try_lock` and never waits on the mutex."

### 5.3 Drop Accounting

**Finding: Correct**

| Counter | When incremented |
|---------|-----------------|
| `capacity_drops` | When `inner.len() >= QUEUE_CAPACITY` before push (line 64-67) |
| `contention_drops` | When `try_lock()` fails (line 57-58) |
| `dropped` | Sum of both above (line 58, 66) |
| `pushed` | Only when `!full` (line 69) |

Invariant: `accepted == pushed + dropped` holds in `OutcomeRecorder::push()` (line 89-97): `accepted` counts all attempts, `pushed` counts net successful additions, `dropped` counts all drops.

Drain does NOT increment `dropped` — drained records are successfully transferred, not lost.

### 5.4 Finish/Drain Safety

**Finding: Mostly correct, one limitation**

`finish()` retries `drain()` up to 100 times with `yield_now()` between attempts (lines 114-123). If drain never succeeds, `records` remains empty and those events stay in the queue — they are NOT counted as dropped and NOT lost. On `Drop`, `finish()` is called again (idempotent due to `final_stats` cache).

Limitation: If the mutex is permanently held by another thread, events remain in the queue and are lost when the `OutcomeRecorder` is dropped without a successful drain. This is unlikely in practice but theoretically possible.

---

## 6. Persistence and Recovery Findings

### 6.1 Chunk Persistence (finish path)

**Finding: Correct**

1. Records are written in chunks of `MAX_RECORDS` (256)
2. Each chunk: write `.partial` → `sync_all()` → readback verify → check final name doesn't exist → `rename()` to final
3. On write error: increments `write_errors`, cleans up `.partial`, continues to next chunk
4. Manifest written with same `.partial` → readback → rename pattern
5. `finish()` is idempotent (caches `final_stats`)

### 6.2 Recovery

**Finding: Correct**

`recover_outcome_chunks()`:
- Only processes `.partial` OUTCOMV01 chunks (skips all other files)
- Validates header size (≥ 41 bytes)
- Validates magic (`OUTCOMV01`)
- Validates record count vs. byte length consistency
- Validates every record decodes to exactly `RECORD_SIZE` bytes
- Corrupt records mark the whole chunk as unrecoverable
- Never modifies original files
- Never promotes incomplete data to verified

`cleanup_unrecoverable_partials()` removes only files reported as unrecoverable.

### 6.3 Missing: Round Outcome and Session Interruption Persistence

**Finding: Medium — not implemented**

No native hook emits `RoundWon`, `RoundLost`, `RoundDraw`, `RoundEndedUnknown`, or `SessionInterrupted` events. The persistence infrastructure exists but has no source events for these types.

---

## 7. Action/Outcome Linkage Findings

### 7.1 Structural Linkage Key

**Finding: Partially implemented**

Outcome events carry `(session_id, episode_id, round_number, capture_tick, player_id)` which matches the TRANSV01 key plus `player_id`. However:

1. **No linkage code exists** — there is no function that associates an outcome event with a specific TRANSV01 transition record
2. **`capture_tick` is always 0** in all native hooks (lines ~3686, ~4116, ~4304) — the capture tick is never populated from the actual game tick
3. **`episode_id` and `round_number` are always 0** in all native hooks — these are never populated from the current game state
4. **Killer attribution always 0** — `opponent_id`, `opponent_team_id`, `killer_team_id` are never populated from `enemyInfluence.GetEnemy()` despite `gCycle::KillAt` having access to it

### 7.2 Many-to-One Ambiguity

**Finding: Medium — not addressed**

- Multiple actions in one tick: Each action gets its own TRANSV01 record, but outcome events link by `(tick, player_id)` only. If a player executes multiple actions in one tick, the outcome cannot be attributed to a specific action.
- Multiple outcomes in one tick: Multiple `OutcomeEvent` records with the same `(tick, player_id)` but different `event_type` values would exist, but there's no code to associate them with specific actions.

### 7.3 Causal Attribution

**Finding: Medium — not implemented**

The design document states "Do not arbitrarily assign an outcome to the most recent action." However, no linkage code exists at all, so this rule is vacuously satisfied but also not achievable. The shared key fields exist in the record schema but are never populated from live game state (`capture_tick`, `episode_id`, `round_number` are all 0).

---

## 7. Validation Results

| Command | Result |
|---------|--------|
| `cargo test -p retrocycles-arena-bridge` (debug) | 261 passed, 0 failed, 26 ignored |
| `cargo test -p retrocycles-arena-bridge --release` | 261 passed, 0 failed |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-gnu` | 261 passed, 0 failed |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |

All tests pass. No flaky failures observed. The implementation is structurally sound for what it implements.

---

## 8. Findings Summary

| ID | Severity | Description | Location |
|----|----------|-------------|----------|
| F1 | Medium | Only 2 of 7 event types are emitted (Collision, Elimination). RoundWon, RoundLost, RoundDraw, RoundEndedUnknown, SessionInterrupted are defined but never emitted by any native hook. | All hook sites in `gCycleMovement.cpp`, `gCycle.cpp` |
| F2 | Medium | Killer/opponent attribution never populated — `opponent_id`, `opponent_team_id`, `killer_team_id` always 0 | All hook sites; `gCycle::KillAt` has `enemyInfluence.GetEnemy()` but hook is in `Die()` |
| F3 | Medium | Collision attribution bug — `otherPlayer`'s death attributed to `this->Player()` instead of `otherPlayer` | `gCycle.cpp` line ~3638 (`Player()->GetNetID()` instead of `otherPlayer->GetNetID()`) |
| F4 | Low | `OutcomeEventType::from_u8(255)` maps to `SessionInterrupted` instead of a distinct unknown variant — masks data corruption | `outcome_record.rs` line 61 |
| F5 | Low | Default `OutcomeEvent` has `event_type = Collision (0)` — a zero-initialized record looks like a collision | `outcome_record.rs` line 208 |
| I1 | Informational | `capture_tick`, `episode_id`, `round_number` always 0 in all hooks — linkage key cannot be populated from live game state | All hook sites |
| I2 | Informational | No linkage code exists between OutcomeEvent and TRANSV01 records | No linkage function implemented |

---

## 9. Remediation Recommendations

### Narrowly scoped fixes for F1 (Medium):

Implement native hooks for the missing event types:

1. **Round winner/loser/draw**: Add hook in `gGame.cpp` round-end logic (line ~3871-3899 where `winner` is determined) to push `RoundWon`/`RoundLost`/`RoundDraw` events for each player
2. **Round ended unknown**: Push `RoundEndedUnknown` when round boundary is detected but winner cannot be determined
3. **Session interruption**: Push `SessionInterrupted` in `arena_capture_finish()` when capture ends

### Narrowly scoped fixes for F2 (Medium):

Populate `opponent_id` and `killer_team_id` in `gCycle::KillAt` where `enemyInfluence.GetEnemy()` is available. The outcome hook is currently in `gCycleMovement::Die` which doesn't have killer info. Options:
- Move the outcome hook from `Die()` to `KillAt()` where killer info is available, OR
- Pass killer info through to `Die()` via a member variable

### Narrowly scoped fix for F3 (Medium):

Change line ~3638 in `gCycle.cpp` from `Player()->GetNetID()` to `otherPlayer->GetNetID()` so the collision event is attributed to the cycle that is actually dying.

### Out of scope for this audit (not required for acceptance):

- Actual action/outcome linkage code (linking OutcomeEvent to TRANSV01 records)
- Populating `capture_tick`, `episode_id`, `round_number` from live game state
- F4 and F5 (enum mapping and default value issues — cosmetic only)

---

## 10. Final Acceptance Decision

**NOT ACCEPTED** — Finding F1 (only 2 of 7 event types emitted), F2 (killer attribution never populated), and F3 (collision attribution bug) are Medium-severity issues that prevent the implementation from fulfilling its stated purpose of capturing authoritative outcomes for the transition tuple `(s_t, a_t, s_{t+1}, r_t, terminal_t)`.

The implementation is structurally sound (packed struct access, persistence pattern, queue concurrency, ABI compatibility all correct), but the outcome capture is incomplete — it captures collisions and eliminations but cannot capture round outcomes, session interruptions, or killer attribution, and has an attribution bug in one collision hook path.

**Recommendation:** Implement the narrowly scoped remediation items above, then request a follow-up audit.

---

## Validation Environment

- Host: Windows, PowerShell
- Rust toolchain: stable (targets: x86_64-pc-windows-msvc, i686-pc-windows-gnu)
- MSYS2 toolchain at `build/msys64/mingw32` for i686 cross-compilation
- No C++ compilation was performed in this audit (C++ hook correctness verified by source inspection only)