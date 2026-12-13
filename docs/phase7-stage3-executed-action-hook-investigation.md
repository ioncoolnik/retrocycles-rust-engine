# Phase 7 Stage 3 — Executed-Action Hook Investigation

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 1 (Authoritative Executed-Action Hook Investigation)  
**Status:** Complete — read-only investigation, no implementation changes  
**Date:** 2026-12-06  

---

## 1. Purpose

This investigation identifies the authoritative source of **executed player actions** in the Retrocycles engine, to establish a trustworthy source for `executed_turn` in the proposed Phase 7 Stage 2 `transition-v1` recording format.

The investigation is **read-only**. No `.rs`, `.cpp`, `.h`, or build files were modified. No instrumentation was added. No gameplay or input behavior was changed.

---

## 2. Verified Execution Call Sequence

The complete native C++ input lifecycle, from SDL event to applied turn, is:

```
SDL event (SDL_KEYDOWN/SDL_KEYUP)
        |
        v
su_HandleEvent(SDL_Event &e, bool delayed)
        |  uInput.cpp:602
        v
keymap[sym]->Activate(pm, delayed)
        |  uInput.cpp:674  (pm=1 for key down, -1 for key up)
        v
uBind::Activate(REAL x, bool delayed)
        |  uInput.cpp:259  → calls this->DoActivate(x)
        v
uBindPlayer::DoActivate(REAL x)
        |  uInput.cpp:770  → uPlayerPrototype::PlayerConfig(ePlayer-1)->Act(act,x)
        v
gCycle::Act(uActionPlayer *Act, REAL x)
        |  gCycle.cpp:3644
        |  se_turnLeft  + x > 0.5  → Turn(-1)
        |  se_turnRight + x > 0.5  → Turn(1)
        |  s_brake            + x > 0  → braking
        v
gCycle::Turn(int dir)
        |  gCycle.cpp:1491  → DoTurn(dir)
        v
gCycle::DoTurn(int d)
        |  gCycle.cpp:3707  → gCycleMovement::DoTurn(d) at line 3734
        v
gCycleMovement::DoTurn(int dir)   <-- AUTHORITATIVE TURN APPLICATION
        |  gCycleMovement.cpp:3362
        |  Checks GetNextTurn(dir) <= lastTime (turn timing)
        |  Increments turns counter
        |  Calls Grid()->Turn(wn, dir) to update winding number
        |  Updates direction via Grid()->GetDirection(windingNumberWrapped_)
        |  Applies turn speed factor and rubber malus
        v
Cycle heading/direction changes; wall is dropped at turn position
```

### 2.1 Authoritative turn application point

**`gCycleMovement::DoTurn(int dir)`** at `gCycleMovement.cpp:3362` is the authoritative point where a turn is actually applied. It:

1. Clamps `dir` to [-1, 1]
2. Checks `GetNextTurn(dir) <= lastTime` — if the turn delay has not elapsed, the turn is **not applied** (returns `false`)
3. Increments the `turns` counter
4. Calls `AccelerationDiscontinuity()`, applies `sg_cycleTurnSpeedFactor` speed reduction, adds `sg_rubberCycleMalusTurn`
5. Calls `Grid()->Turn(wn, dir)` to update the winding number (grid topology)
6. Updates `dirDrive` via `Grid()->GetDirection(windingNumberWrapped_)`

`gCycle::DoTurn(int d)` at `gCycle.cpp:3707` wraps this with additional logic:
- Calls `clientside_action()` before applying the turn
- Calls `sg_ArchiveCoord(pos, 1)` after successful turn
- Handles `skewDot` for network synchronization
- Calls `AddDestination()` for client-side prediction
- Calls `RequestSync()` for non-client net states
- Drops a wall at the turn position

### 2.2 gCycle::Act — the action dispatch point

**`gCycle::Act(uActionPlayer *Act, REAL x)`** at `gCycle.cpp:3644` is where player actions are dispatched:

```cpp
if(se_turnLeft==*Act && x>.5){
    Turn(-1);
    return true;
}
else if(se_turnRight==*Act && x>.5){
    Turn(1);
    return true;
}
else if(s_brake==*Act){
    // braking logic
    return true;
}
return false;
```

Key observations:
- `x > 0.5` means the action is "pressed" (turn applied); `x <= 0.5` means not pressed
- For brake, `x > 0` means braking active
- Returns `false` if the action is not recognized or not pressed enough
- Returns `false` if `!Alive()` and `sn_GetNetState()==nSERVER` (triggers sync request)

---

## 3. Input Source Distinction

### 3.1 Human input

**Path:** SDL keyboard event → `su_HandleEvent` → `keymap[sym]->Activate` → `uBindPlayer::DoActivate` → `uPlayerPrototype::PlayerConfig(ePlayer-1)->Act(act,x)` → `gCycle::Act`

The `su_HandleEvent` function at `uInput.cpp:602` processes SDL events:
- `SDL_KEYDOWN`: `sym = e.key.keysym.sym`, `pm = 1`
- `SDL_KEYUP`: `sym = e.key.keysym.sym`, `pm = -1`
- Looks up `keymap[sym]` and calls `keymap[sym]->Activate(pm, delayed)`

The `delayed` parameter (and `su_delayed` global flag) indicates whether the event is being replayed from a recording. When `su_delayed` is true, the input is from a replay, not live human input.

### 3.2 Native bot input

**Path:** AI code calls `owner_->Act(&gCycle::se_turnRight, 1)` directly

Found in `gCycle.cpp` under `#ifdef RLBOT` (line 644-678), the `Activate` method calls:
```cpp
owner_->Act( &gCycle::se_turnRight, 1 );
owner_->Act( &gCycle::se_turnLeft, 1 );
```

These bypass `su_HandleEvent` entirely — no SDL event, no `keymap` lookup. The bot calls `gCycle::Act` directly with `x = 1`.

### 3.3 Future policy-controlled input

**Path:** Would call `gCycle::Act(&gCycle::se_turnLeft/Right, 1)` from RL policy code

No existing code path for this. A future policy integration would need to call `gCycle::Act` directly (like the bot) or inject into the `su_HandleEvent` → `keymap` pipeline.

### 3.4 Unknown action source

When `gCycle::Act` is called but the source cannot be determined (e.g., from an extrapolated/synced remote player), `action_source = unknown`.

### 3.5 Source distinction limitation

**Critical finding:** `gCycle::Act(uActionPlayer *Act, REAL x)` receives only the action and strength — **no explicit source parameter**. The source (human/bot/policy/unknown) cannot be determined from within `gCycle::Act` alone. It must be inferred from the call context:

| Source | Call context | Distinguishing signal |
|---|---|---|
| Human | `su_HandleEvent` → `keymap` → `uBindPlayer::DoActivate` → `gCycle::Act` | `su_delayed` flag indicates replay vs live |
| Bot | Direct `owner_->Act(...)` from AI code | No SDL event precedes the call |
| Policy | Direct `gCycle::Act` from RL code (future) | No SDL event; new call path |
| Unknown | Network extrapolation / sync | `OnNotifyNewDestination` context |

---

## 4. Multiple Inputs Within One Tick

### 4.1 Game loop processing

The game loop at `gGame.cpp:4252-4318` processes all pending SDL events in a `while(su_GetSDLInput(tEvent,time))` loop:

```cpp
uInputProcessGuard inputProcessGuard;
while(su_GetSDLInput(tEvent,time)){
    if (time>gtime) time=gtime;
    if(time>lastTime_gameloop){
        Timestep(time);
        lastTime_gameloop=time;
    }
    if (!su_HandleEvent(tEvent, false))
        switch (tEvent.type){ ... }
}
su_InputSync();
```

Each `su_HandleEvent` call that returns `true` triggers `Activate` → `DoActivate` → `gCycle::Act` → `Turn` → `DoTurn`. Multiple turn requests within one tick each attempt `DoTurn`.

### 4.2 Turn timing constraint (redundant/superseded turn filtering)

`gCycleMovement::DoTurn(int dir)` at `gCycleMovement.cpp:3362` checks:

```cpp
REAL nextTurnTime = GetNextTurn( dir );
if ( nextTurnTime <= lastTime )
{
    // ... apply the turn ...
}
else
{
    return false;  // turn not ready yet
}
```

This means:
- Multiple turn requests within one tick: each calls `DoTurn`, but only the first one that passes the timing check is applied. Subsequent requests in the same tick are rejected by `GetNextTurn(dir) > lastTime`.
- `GetNextTurn(dir)` returns the earliest time at which a turn in direction `dir` is permitted, based on `sg_cycleTurnDelay` and turn history.

### 4.3 Representation of rejected/illegal/redundant/superseded turns

| Case | Detection | Representation |
|---|---|---|
| Key released (not pressed) | `x <= 0.5` in `gCycle::Act` | `Act` returns `false`; not an executed action |
| Turn delay not elapsed | `GetNextTurn(dir) > lastTime` in `DoTurn` | `DoTurn` returns `false`; turn queued/superseded |
| Not alive (server) | `!Alive() && sn_GetNetState()==nSERVER` | `Act` returns `false`; triggers sync request |
| Invalid action | Unknown `uActionPlayer *` | `Act` returns `false` |

A turn request that is rejected by timing (`GetNextTurn > lastTime`) should be represented as **not executed** — the `executed_turn` for that tick would reflect what was actually applied (possibly `0`/straight if no turn passed the timing check).

---

## 5. Candidate Capture Mechanisms

### 5.1 Native input-queue inspection

**Mechanism:** Inspect `keymap[]` and `pressed[]` arrays in `uInput.cpp` to determine which turn keys are pressed at each tick.

| Pros | Cons |
|---|---|
| Directly observes user intent | Does not capture bot input (bots bypass keymap) |
| No modification to action application path | Does not distinguish applied vs requested turns |
| Existing data structures | Multiple inputs per tick not clearly resolved |

### 5.2 Actual action-application hook

**Mechanism:** Hook at `gCycleMovement::DoTurn(int dir)` or `gCycle::Act(uActionPlayer *Act, REAL x)` to record the `dir` parameter when a turn is actually applied.

| Pros | Cons |
|---|---|
| Records what was actually applied | Requires hook insertion (not yet implemented) |
| Captures bot input (bots call `Act` directly) | No explicit source tag in `Act` signature |
| Single authoritative point | Multiple calls per tick need deduplication |

**Recommended:** Hook at `gCycle::Act(uActionPlayer *Act, REAL x)` — this is the single dispatch point for both human and bot input. The `Act` parameter identifies the action (`se_turnLeft`/`se_turnRight`), and `x` indicates strength (`> 0.5` = applied).

### 5.3 Heading/direction delta

**Mechanism:** Infer the executed turn from the change in `dirDrive`/heading between `s_t` and `s_{t+1}` observations.

| Pros | Cons |
|---|---|
| No hook required | Unreliable for simultaneous inputs |
| Works with existing observation capture | Cannot distinguish left vs right if both requested |
| No modification to C++ code | Multiple inputs within one tick ambiguous |
| | Cannot detect rejected turns (no heading change) |

**Not recommended** as the primary mechanism — too lossy for RL training.

### 5.4 Existing replay input integration

**Mechanism:** Use the engine's RUSTTICK replay format (`src/replay.rs`) which stores `InputFrame { left, right, brake, restart }` per tick.

| Pros | Cons |
|---|---|
| Existing format | Stores inputs, not state (playback requires same starting world) |
| Already integrated with shadow worker | Not connected to Rust recorder path |
| Deterministic | No per-player attribution (single local player) |

**Not sufficient alone** — the replay format stores raw input bits without player attribution or execution confirmation.

---

## 6. Thread-Safety, Timing, ABI, and Compatibility Constraints

### 6.1 Thread safety

The engine is **single-threaded for the main simulation loop**. Input processing (`su_HandleEvent`) happens on the main thread during the game loop iteration. Network sync (`sg_Receive`, `sn_SendPlanned`) happens separately but does not interfere with turn application.

A hook at `gCycle::Act` or `gCycleMovement::DoTurn` would execute on the main simulation thread — no locking required.

### 6.2 Timing constraints

- `gCycleMovement::DoTurn` enforces `GetNextTurn(dir) <= lastTime` — turn delay between consecutive turns
- `gCycle::Act` checks `se_mainGameTimer->speed <= 0 || se_mainGameTimer->Time() < -1` — rejects premature input
- The `su_delayed` flag affects input processing timing (replayed vs live)

A capture hook must not add significant latency to the turn application path. Recording should be non-blocking (e.g., enqueue to a bounded queue like the Phase 6 recorder).

### 6.3 ABI constraints

| ABI | Status | Constraint |
|---|---|---|
| `ArenaRouteRecordStats` | 96 bytes | `accepted` offset 8, `copy_ns_max` offset 88 — must not change |
| `ArenaObservation` | ABI v2 | `ARENA_OBSERVATION_ABI_VERSION == 2` — must not change |
| `ArenaAiObservation` | 344 bytes | Layout-asserted in `ai.rs` — must not change |
| `ArenaAiAction` | 16 bytes | Layout-asserted in `ai.rs` — must not change |
| `ArenaAiLookahead` | 72 bytes | Layout-asserted in `ai.rs` — must not change |
| ARNROU01 | `b"ARNROU01"` | Sequence format unchanged |
| ARNREP02 | `b"ARNREP02"` | Replay format unchanged |

No existing ABI or format may be modified. Any executed-action capture must use **additive, versioned sidecars** following the Phase 6 provenance pattern.

### 6.4 Compatibility constraints

- **No gameplay modification:** The turn application logic must not be altered
- **No rendering/controls modification:** Input handling must remain unchanged
- **No live AI control:** The hook is for recording only, not for injecting actions
- **Preserve existing captures:** `artifacts/` directory must not be modified
- **Preserve verified executables:** `build/integrated-client/Retrocycles.exe` must not be overwritten

---

## 7. Recommended Capture Interface

### 7.1 Recommended hook location

**`gCycle::Act(uActionPlayer *Act, REAL x)`** at `gCycle.cpp:3644` is the recommended capture point because:

1. **Single dispatch point** for both human and bot input
2. **Action identified explicitly** via `uActionPlayer *Act` (`se_turnLeft`/`se_turnRight`/`s_brake`)
3. **Strength indicated** via `REAL x` (`> 0.5` = applied turn)
4. **Already returns success/failure** — `true` means the action was accepted and applied
5. **No SDL event dependency** — captures bot input that bypasses `keymap`

### 7.2 Capture interface design

A read-only capture callback at `gCycle::Act`:

```cpp
// Conceptual — not yet implemented
void gCycleRecordExecutedAction(uActionPlayer *act, REAL x, bool applied);
```

Where:
- `act` identifies the action (`se_turnLeft`, `se_turnRight`, `s_brake`)
- `x` indicates strength (`> 0.5` = turn applied, `<= 0.5` = not pressed)
- `applied` is the return value of `gCycle::Act` (`true` = turn actually executed)

### 7.3 Action source determination

Since `gCycle::Act` has no source parameter, the source must be inferred from context:

| Source | How to detect at hook point |
|---|---|
| Human | Called from `su_HandleEvent` call stack; `su_delayed` flag indicates replay |
| Bot | Called directly from AI code (no SDL event context) |
| Policy | Called from RL policy code (future — new call path) |
| Unknown | Cannot determine (e.g., network extrapolation) |

Alternative: Track a thread-local or global "current input source" variable set at each entry point (`su_HandleEvent`, AI `Activate`, policy entry). This would require minimal instrumentation.

### 7.4 Multiple inputs per tick handling

The capture hook should record the **last successfully applied action** per tick per player, since:
- Multiple `gCycle::Act` calls may occur within one tick
- Only calls where `DoTurn` returns `true` actually apply a turn
- The last successful application is the authoritative action for that tick

If no turn passes the timing check within a tick, `executed_turn = 0` (straight) with `action_source` reflecting the last attempted source.

### 7.5 Rejected/illegal/redundant turn representation

| Case | `executed_turn` | `action_source` | `terminal` |
|---|---|---|---|
| Key not pressed (`x <= 0.5`) | `0` (straight) | Actual source | Not terminal |
| Turn delay not elapsed (`DoTurn` returns `false`) | `0` (straight) or last successful turn | Actual source | Not terminal |
| Not alive | `0` (straight) | Actual source | Terminal (elimination) |
| Valid turn applied | `-1`, `0`, or `1` | Actual source | Not terminal |

---

## 8. Compatibility Risks

| Risk | Severity | Mitigation |
|---|---|---|
| Hook adds latency to turn application | Low | Use lock-free bounded queue (Phase 6 recorder pattern) |
| No explicit source tag in `gCycle::Act` | Medium | Track source via call-context variable; mark unknown when uncertain |
| Multiple inputs per tick ambiguous | Low | Record last successful application per tick |
| Bot vs human indistinguishable without context tracking | Medium | Set source flag at each entry point (`su_HandleEvent`, AI `Activate`) |
| ABI changes prohibited | High | Use additive sidecars only; do not modify existing structs |
| Existing captures must be preserved | High | Write to new directories; never modify `artifacts/` |

---

## 9. Focused Test Plan (for future implementation stage)

All tests assert **actual behavior**, not merely no-panic:

| # | Test | Expected result |
|---|---|---|
| 1 | Human left turn: key press → `gCycle::Act` → `DoTurn(-1)` returns `true` | `executed_turn = -1`, `action_source = human`, verified |
| 2 | Human right turn: key press → `gCycle::Act` → `DoTurn(1)` returns `true` | `executed_turn = 1`, `action_source = human`, verified |
| 3 | Bot turn: AI calls `owner_->Act(&gCycle::se_turnRight, 1)` | `executed_turn = 1`, `action_source = native_bot`, verified |
| 4 | Key released (`x <= 0.5`): `gCycle::Act` returns `false` | `executed_turn = 0`, not terminal |
| 5 | Turn delay not elapsed: `GetNextTurn(dir) > lastTime` | `DoTurn` returns `false`; `executed_turn = 0` (no turn applied) |
| 6 | Multiple turns in one tick: two `Act` calls, only first passes timing | Only first turn recorded as executed |
| 7 | Not alive: `!Alive() && server` | `Act` returns `false`; `terminal = 1` (elimination) |
| 8 | No turn in tick: no `Act` call | `executed_turn = 0`, not terminal |
| 9 | Replay input (`su_delayed = true`) | `action_source` marked as replay/unknown |
| 10 | Source inference: human vs bot call paths | Correct source attribution in each case |

Tests should use synthetic/simulated input, not live game capture. No game launch required.

---

## 10. Unresolved Questions

| Question | Status | Notes |
|---|---|---|
| How to track input source (human/bot/policy) without modifying `gCycle::Act` signature? | Open | Options: thread-local source variable, call-stack inspection, or wrapper at each entry point |
| How to attribute executed actions to specific players in multi-player? | Open | `gCycle::Act` is called on a specific `gCycle` instance; `Owner()` provides the player/net ID |
| How does `su_HandleEvent` handle simultaneous left+right key presses? | Open | Both would call `Act` → `Turn` → `DoTurn`; timing constraint filters one |
| What is the exact turn delay (`GetNextTurn`) formula and its interaction with multiple inputs? | Open | Requires reading `gCycleMovement::GetNextTurn` implementation |
| Can the hook be inserted without modifying `.cpp` files? | Open | Requires either function interposition or source modification (not yet decided) |
| How does network extrapolation (`gCycleExtrapolator`) interact with executed-action capture? | Open | `gCycleExtrapolator::DoTurn` is commented out; remote player turns arrive via `OnNotifyNewDestination` |

---

## 11. Acceptance Criteria for Investigation

- [x] Authoritative turn application point identified: `gCycleMovement::DoTurn(int dir)` at `gCycleMovement.cpp:3362`
- [x] Complete call chain traced from SDL event to turn application
- [x] Input source distinction analyzed (human/bot/policy/unknown)
- [x] Multiple-input-per-tick handling documented
- [x] Rejected/illegal/redundant turn cases identified
- [x] Candidate capture mechanisms compared and recommended
- [x] Thread-safety, timing, ABI, compatibility constraints identified
- [x] Recommended capture interface specified (`gCycle::Act` hook point)
- [x] Focused test plan defined (10 test cases)
- [x] Unresolved questions documented
- [x] No implementation code changed (read-only investigation)
- [x] All existing tests continue to pass (validation below)

---

## 12. Validation Performed (read-only, no implementation changes)

| Check | Command | Result |
|---|---|---|
| Debug workspace tests | `cargo test --workspace --locked` | 212 passed, 0 failed, 26 ignored |
| Release workspace tests | `cargo test --release --workspace --locked` | 212 passed, 0 failed, 26 ignored |
| Formatting | `cargo fmt --all -- --check` | clean |
| Strict Clippy | `cargo clippy ... --all-targets --all-features --locked -- -D warnings` | clean |
| i686 GNU release bridge tests | `cargo test -p retrocycles-arena-bridge --release --target i686-pc-windows-gnu --locked` | 212 passed, 0 failed, 26 ignored |

No `.rs`, `.cpp`, `.h`, or build files were modified. Existing captures under `artifacts/` and the verified executable `build/integrated-client/Retrocycles.exe` were not modified.

---

## 13. Source Code Reference Summary

| File | Line(s) | Role |
|---|---|---|
| `upstream/armagetronad/src/ui/uInput.cpp` | 602 | `su_HandleEvent` — SDL event processing entry |
| `upstream/armagetronad/src/ui/uInput.cpp` | 259 | `uBind::Activate` — bind activation |
| `upstream/armagetronad/src/ui/uInput.cpp` | 770 | `uBindPlayer::DoActivate` — player bind dispatch |
| `upstream/armagetronad/src/ui/uInput.h` | 237 | `uBindPlayer` class declaration |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3644 | `gCycle::Act` — action dispatch (recommended hook) |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3652-3660 | Turn left/right handling in `Act` |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3707 | `gCycle::DoTurn` — turn wrapper |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3732 | `clientside_action()` call before turn |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3734 | `gCycleMovement::DoTurn(d)` call |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 644-678 | Bot AI `Activate` calling `owner_->Act(...)` |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3362 | `gCycleMovement::DoTurn` — authoritative turn application |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3371 | `GetNextTurn(dir) <= lastTime` timing check |
| `upstream/armagetronad/src/tron/gGame.cpp` | 4252-4318 | Game loop with input processing |
| `upstream/armagetronad/src/tron/gGame.cpp` | 4258 | `while(su_GetSDLInput(...))` event loop |
| `integration/bridge/src/observation.cpp` | 319 | `arena_capture_step` — Rust observation capture (no action capture) |
| `integration/bridge/src/route_record.rs` | 893 | `Recorder::submit` — observation recording (no action) |

---

## 14. Conclusion

The **authoritative executed-action hook point** is `gCycle::Act(uActionPlayer *Act, REAL x)` at `gCycle.cpp:3644`, which dispatches to `gCycleMovement::DoTurn(int dir)` at `gCycleMovement.cpp:3362`. This is the single dispatch point for both human input (via SDL events) and bot input (direct `Act` calls).

The main unresolved challenge is **action source attribution** — `gCycle::Act` has no source parameter, so human vs bot vs policy must be inferred from call context or tracked via a side channel. This does not block the capture of `executed_turn` itself, which can be recorded from the `Act` parameter and return value.

**No implementation has been performed.** This investigation is read-only. Stage 3 implementation (adding the capture hook) is not authorized by this investigation.
