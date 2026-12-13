# Phase 7 Stage 3 — Step 1B: Successful Turn Application Verification

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 1B (Successful Turn Application Verification)  
**Status:** Complete — read-only investigation, no implementation changes  
**Date:** 2026-12-06  

---

## 1. Purpose

Resolve the remaining ambiguity from Stage 3 Step 1: verify exactly where a turn is
successfully applied in the engine, where success/failure is returned, how results
propagate to callers, and the earliest safe observation point after a turn takes effect.

This is a **read-only** investigation. No code was modified, no instrumentation added,
and no gameplay behavior changed.

---

## 2. Complete Call Chain: Verified Execution Path

The complete path from action dispatch to applied turn, with every return value traced:

### Step 1: `gCycle::Act(uActionPlayer *Act, REAL x)` — `gCycle.cpp:3644`

```cpp
bool gCycle::Act(uActionPlayer *Act, REAL x){
    // don't accept premature input
    if (se_mainGameTimer && ( se_mainGameTimer->speed <= 0 || se_mainGameTimer->Time() < -1 ) )
        return false;

    if (!Alive() && sn_GetNetState()==nSERVER)
        RequestSync(false);

    if(se_turnLeft==*Act && x>.5){
        //SendControl(lastTime,&se_turnLeft,1);
        Turn(-1);
        return true;                                    // LINE 3655 — ALWAYS true for turn
    }
    else if(se_turnRight==*Act && x>.5){
        //SendControl(lastTime,&se_turnRight,1);
        Turn(1);
        return true;                                    // LINE 3660 — ALWAYS true for turn
    }
    // ... brake handling ...
    return false;
}
```

**Critical finding:** `gCycle::Act` returns `true` **unconditionally** after calling
`Turn(-1)` or `Turn(1)`, regardless of whether `Turn()` succeeded. The return value
of `Turn()` is **discarded**. This means `Act`'s return value is **not a reliable
indicator** of whether a turn was actually applied.

`Turn` here resolves to `gCycleMovement::Turn(int dir)` (inherited; `gCycle` derives
from `gCycleMovement`), not `gCycle::DoTurn`.

---

### Step 2: `gCycleMovement::Turn(int dir)` — `gCycleMovement.cpp:1491-1494`

```cpp
bool gCycleMovement::Turn( int dir )
{
    return DoTurn( dir );
}
```

Passes through directly to `gCycleMovement::DoTurn(dir)`. Returns `true` iff the turn
was applied, `false` if it was queued/suppressed by timing.

---

### Step 3: `gCycle::DoTurn(int d)` — `gCycle.cpp:3707-3766`

```cpp
bool gCycle::DoTurn(int d)
{
    // ... debug code ...
    if (d >  1) d =  1;
    if (d < -1) d = -1;

    if (Alive()){
        if ( turning )
            turning->Reset();

        clientside_action();                          // timestamp only, see eNetGameObject.h:100

        if ( gCycleMovement::DoTurn( d ) )            // LINE 3734 — checks DoTurn result
        {
            sg_ArchiveCoord( pos, 1 );
            skewDot += 4*d;
            if (sn_GetNetState() == nCLIENT && Owner() == ::sn_myNetID)
                AddDestination();
            if (sn_GetNetState()!=nCLIENT)
                RequestSync();
            { ... DropWall() ... }                    // line 3750-3759
            return true;                              // LINE 3761 — turn succeeded
        }
    }
    return false;                                     // LINE 3765 — turn failed/not alive
}
```

`gCycle::DoTurn` correctly checks and propagates `gCycleMovement::DoTurn`'s return value.
Returns `true` iff `gCycleMovement::DoTurn` returned `true` AND the cycle is alive.

---

### Step 4: `gCycleMovement::DoTurn(int dir)` — `gCycleMovement.cpp:3362-3568`

```cpp
bool gCycleMovement::DoTurn( int dir )
{
    if ( turns == 0 )
        turns = 1;

    if (dir >  1) dir =  1;
    if (dir < -1) dir = -1;

    REAL nextTurnTime = GetNextTurn( dir );
    if ( nextTurnTime <= lastTime )                   // LINE 3371 — timing check
    {
        // ... uncanny timing checks, rubber checks ...
        // line 3424: refreshSpaceAhead_ = true;
        // line 3428: rubberSpeedFactor = 1;
        // line 3431: lastTurnPos_ = pos;
        // line 3433: turns++;
        // line 3442: AccelerationDiscontinuity();
        // line 3443: verletSpeed_ *= sg_cycleTurnSpeedFactor;
        // line 3444: rubberMalus += sg_rubberCycleMalusTurn;

        // turn winding numbers                          // LINE 3450-3453 — GRID UPDATED
        int wn = windingNumberWrapped_;
        Grid()->Turn(wn, dir);
        this->SetWindingNumberWrapped( wn );

        eCoord nextDirDrive = Grid()->GetDirection(windingNumberWrapped_);  // line 3455

        // ... sensor/drop-temp-wall logic (lines 3459-3531) ...

        // update driving directions                     // LINE 3533-3541 — DIRECTION UPDATED
        lastDirDrive = dirDrive;

        if(dir == 1)
            lastTurnTimeRight_ = lastTime;
        else
            lastTurnTimeLeft_ = lastTime;

        dirDrive = nextDirDrive;                        // LINE 3541 — DIRECTION COMMITTED

        return true;                                    // LINE 3548 — TURN APPLIED
    }
    else {
        int maxPendingTurns = sg_cycleTurnMemory;
        int size = pendingTurns.size();
        if (size <= maxPendingTurns)
            pendingTurns.push_back(dir);               // LINE 3555 — queued, not applied
        // ...
    }

    return false;                                       // LINE 3567 — TURN NOT APPLIED
}
```

**Definitive application point:** `gCycleMovement::DoTurn` line 3548 returns `true`
only after all state mutations are complete:
- Line 3452-3453: Grid winding number updated via `Grid()->Turn(wn, dir)`
- Line 3453: Wrapped winding number set via `SetWindingNumberWrapped(wn)`
- Line 3541: `dirDrive = nextDirDrive` — driving direction committed

If `nextTurnTime > lastTime` (timing check fails at line 3371), the turn is queued in
`pendingTurns` (line 3555) and `false` is returned (line 3567).

---

## 3. Success/Failure Return Propagation

| Function | File:Line | Returns `true` when | Returns `false` when | Propagates child result? |
|---|---|---|---|---|
| `gCycleMovement::DoTurn` | `gCycleMovement.cpp:3362` | Timing OK + all mutations done (line 3548) | Timing failed → queued (line 3567) | N/A (leaf) |
| `gCycle::DoTurn` | `gCycle.cpp:3707` | `DoTurn` succeeded + alive (line 3761) | Not alive or `DoTurn` failed (line 3765) | **Yes** — checks and returns `DoTurn` result |
| `gCycle::Turn` (inherited) | `gCycleMovement.cpp:1491` | `DoTurn` result (line 1493) | `DoTurn` result (line 1493) | **Yes** — direct pass-through |
| `gCycle::Act` | `gCycle.cpp:3644` | Always `true` for turn actions (lines 3655, 3660) | Premature input or unrecognized action | **No** — **discards `Turn()` result** |

**Key finding:** `gCycle::Act` is the entry point used by both human input (via
`su_HandleEvent` → `uBindPlayer::DoActivate` → `PlayerConfig::Act` → `gCycle::Act`)
and native bot AI (direct `owner_->Act(...)` calls at `gCycle.cpp:653-676`). However,
`Act` **always returns `true`** after calling `Turn()` for turn actions, even when
`Turn()`/`DoTurn()` fails due to timing. **The return value of `Act` cannot be used
to detect whether a turn was actually applied.**

---

## 4. Earliest Safe Observation Point

After `gCycleMovement::DoTurn` succeeds, the following mutations have completed:

| Mutation | File:Line | What changes |
|---|---|---|
| Grid winding number | `gCycleMovement.cpp:3452` | `Grid()->Turn(wn, dir)` — grid topology updated |
| Wrapped winding number | `gCycleMovement.cpp:3453` | `SetWindingNumberWrapped(wn)` — cycle's winding set |
| New direction computed | `gCycleMovement.cpp:3455` | `nextDirDrive = Grid()->GetDirection(windingNumberWrapped_)` |
| Old direction saved | `gCycleMovement.cpp:3534` | `lastDirDrive = dirDrive` |
| Last turn time updated | `gCycleMovement.cpp:3537-3539` | `lastTurnTimeRight_` or `lastTurnTimeLeft_` |
| **Direction committed** | **`gCycleMovement.cpp:3541`** | **`dirDrive = nextDirDrive` — driving direction changed** |

**Earliest safe observation point:** Immediately after line 3541
(`dirDrive = nextDirDrive`) in `gCycleMovement::DoTurn`. At this point:
- The cycle's winding number reflects the turn
- The cycle's driving direction (`dirDrive`) reflects the new heading
- The cycle's position is unchanged (turn is instantaneous in heading)
- `lastTurnPos_` was set to `pos` at line 3431 (before the turn)

Any hook placed **after line 3541** (but before `return true` at line 3548) observes
the fully-applied turn state.

---

## 5. Capturing Applied Turn Direction Without Confusing Rejected Requests

### The problem

`gCycle::Act` returns `true` unconditionally for turn actions, so a hook at `Act`
cannot distinguish applied turns from rejected ones. Multiple turn requests within
one tick may arrive, but only the first to pass `GetNextTurn(dir) <= lastTime` in
`gCycleMovement::DoTurn` is applied; the rest are queued in `pendingTurns`.

### Recommended capture point

**`gCycleMovement::DoTurn(int dir)` return points:**
- **Line 3548** (`return true`): Turn was applied. Capture `dir` as `executed_turn`.
- **Line 3567** (`return false`): Turn was NOT applied (timing check failed → queued). Do NOT record as executed turn.

At line 3548, `dir` contains the turn direction (-1 = left, 0 = straight, 1 = right)
that was actually applied to `dirDrive` at line 3541.

### Alternative: Hook at `gCycle::DoTurn`

**`gCycle.cpp:3761`** (`return true`) — turn applied; **line 3765** (`return false`) —
turn not applied. This is one level up from `gCycleMovement::DoTurn` and also
correctly reflects success/failure. However, `gCycle::DoTurn` also performs additional
work (archive coord, sync, wall drop) after the turn is applied, so hooking at
`gCycleMovement::DoTurn:3548` is more precise for capturing the exact moment of
application.

### Not recommended: Hook at `gCycle::Act`

`gCycle.cpp:3655` and `3660` return `true` unconditionally for turn actions. A hook
here would record turn *requests*, not executed turns, and would falsely record
turns that were suppressed by timing checks.

---

## 6. Action Source Attribution

### How actions reach `gCycle::Act`

| Source | Path | Distinguishing signal at `Act` |
|---|---|---|
| **Human** | SDL event → `su_HandleEvent` (`uInput.cpp:602`) → `keymap[sym]->Activate` → `uBindPlayer::DoActivate` (`uInput.cpp:770`) → `PlayerConfig(ePlayer-1)->Act(act, x)` → `gCycle::Act` | `su_delayed` flag indicates replay vs live; called from `uInput.cpp` call stack |
| **Native bot** | AI `Activate` → `owner_->Act(&gCycle::se_turnRight, 1)` directly (`gCycle.cpp:653-676`) | Called from `gCycle.cpp` chatbot code, no SDL event context |
| **Future policy** | Would call `gCycle::Act(&gCycle::se_turnLeft/Right, 1)` directly | No existing code path; new call site |
| **Unknown** | Network extrapolation / sync via `OnNotifyNewDestination` (`gCycle.cpp:1495`) | No direct `Act` call; direction set via sync message |

### The attribution problem

`gCycle::Act(uActionPlayer *Act, REAL x)` receives only:
- `Act`: identifies which action (`se_turnLeft`, `se_turnRight`, `s_brake`, etc.)
- `x`: strength value (`> 0.5` means pressed/applied for turns)

**There is no source parameter.** `gCycle::Act` cannot distinguish human from bot
from policy based on its arguments alone.

### Attribution options

| Option | Mechanism | Pros | Cons |
|---|---|---|---|
| Call-context tracking | Thread-local/global "current source" set at each entry point (`su_HandleEvent`, AI `Activate`, policy entry) | Reliable, explicit | Requires setting/clearing at each entry point |
| Call-stack inspection | Walk stack to detect `su_HandleEvent` vs AI `Activate` | No per-call state | Fragile, compiler-dependent, slow |
| Wrapper functions | Wrapper around `Act` that records source before calling | Explicit, type-safe | Requires modifying all call sites |
| Entry-point differentiation | Hook at `su_HandleEvent` (human) and AI `Activate` (bot) separately | Clean separation | Misses direct `Act` calls from other code |

**Recommended:** A call-context source variable (thread-local or engine-global) set
at each entry point before calling `gCycle::Act`, and cleared after. This gives
explicit source attribution with minimal per-call overhead.

### Multiple inputs within one tick

The game loop (`gGame.cpp:4252-4318`) processes all pending SDL events in a
`while(su_GetSDLInput(tEvent, time))` loop. Each key-down event calls
`su_HandleEvent` → `Activate` → `DoActivate` → `gCycle::Act` → `Turn` → `DoTurn`.
Multiple turn requests within one tick are possible.

`gCycleMovement::DoTurn` enforces timing via `GetNextTurn(dir) <= lastTime` (line
3371). Only the first turn request that passes this check is applied; subsequent
requests in the same tick are queued in `pendingTurns` (line 3555) and `DoTurn`
returns `false` for them.

**Representation:** Record only the **first successfully applied turn per tick per
player**. Additional requests within the same tick are either queued (pending) or
discarded if the queue is full. They are not separate executed actions.

---

## 7. Compatibility Constraints

| Constraint | Status | Notes |
|---|---|---|
| `ArenaRouteRecordStats` 96-byte ABI | Preserved | Offsets 8 (accepted) and 88 (copy_ns_max) asserted |
| Observation ABI v2 | Preserved | `ARENA_OBSERVATION_ABI_VERSION == 2` |
| `ArenaAiObservation` 344 bytes | Preserved | Layout-asserted in `ai.rs` |
| `ArenaAiAction` 16 bytes | Preserved | Layout-asserted in `ai.rs` |
| ARNROU01 format | Preserved | `b"ARNROU01"` magic unchanged |
| ARNREP02 format | Preserved | `b"ARNREP02"` magic unchanged |
| Existing C ABI entry points | Preserved | Signatures unchanged |
| No gameplay modification | Required | Turn application logic must not be altered |
| No rendering/controls change | Required | Input handling must remain unchanged |
| No live AI control | Required | Hook is read-only recording |

Any executed-action capture must use **additive, versioned sidecars** per Phase 6
patterns (`.partial` + rename, SHA-256 digests, bounded size).

---

## 8. Recommended Capture Interface

### Hook location

**`gCycleMovement::DoTurn(int dir)` at `gCycleMovement.cpp:3548`** (`return true` —
turn applied) and **line 3567** (`return false` — turn not applied).

This is the most precise point because:
1. It is the single point where all turn applications converge (human, bot, policy)
2. The return value reliably indicates success/failure
3. `dirDrive` has just been updated (line 3541), so the new heading is observable
4. The `dir` parameter contains the turn direction that was applied

### Capture interface signature (conceptual, not implemented)

```cpp
// Called immediately after dirDrive is updated (after gCycleMovement.cpp:3541)
// and before return true (line 3548).
void gCycleRecordExecutedTurn(int dir, ActionSource source);

// Called when DoTurn returns false (line 3567) — turn NOT applied.
void gCycleRecordTurnRejected(int dir, RejectionReason reason);
```

Where:
- `dir`: -1 (left), 0 (straight), 1 (right) — the direction that was applied
- `source`: human / native_bot / policy / unknown
- `reason`: timing_not_elapsed / queue_full / not_alive

### Source determination at hook time

Use a call-context source variable set at each entry point:
- `su_HandleEvent` → set source = `human` before calling `Activate`
- AI `Activate` → set source = `native_bot` before calling `owner_->Act`
- Future policy → set source = `policy` before calling `Act`
- Default / sync path → source = `unknown`

The hook reads this variable at `gCycleMovement::DoTurn:3548`.

---

## 9. Test Plan (for future implementation stage)

All tests must assert **actual behavior**, not merely no-panic:

| # | Test | Setup | Expected result |
|---|---|---|---|
| 1 | Human left turn applied | Key press left → `su_HandleEvent` → `Act(se_turnLeft, 1.0)` → timing OK | `executed_turn = -1`, `source = human`, `applied = true` |
| 2 | Human right turn applied | Key press right → `Act(se_turnRight, 1.0)` → timing OK | `executed_turn = 1`, `source = human`, `applied = true` |
| 3 | Bot turn applied | AI calls `owner_->Act(&gCycle::se_turnRight, 1)` → timing OK | `executed_turn = 1`, `source = native_bot`, `applied = true` |
| 4 | Key not pressed | `Act(se_turnLeft, 0.3)` → `x <= 0.5`, `Act` returns `false` | No turn event recorded |
| 5 | Turn timing not elapsed | Two rapid left turns; second fails `GetNextTurn` check | First: `applied = true`; second: `applied = false`, not recorded as executed |
| 6 | Multiple turns same tick | Two left turns, first passes timing, second queued | Only first turn recorded as executed |
| 7 | Not alive | Cycle dead, `Act` called on server | `Act` returns `false`, no turn event, `terminal = true` |
| 8 | Replay input (`su_delayed`) | `su_HandleEvent` with `delayed = true` | `source` marked as replay/unknown |
| 9 | Source attribution | Human vs bot call paths | Correct source in each case |
| 10 | Direction observable after hook | Hook at `DoTurn:3548`, read `dirDrive` | `dirDrive` reflects new heading |

Tests should use simulated/synthetic input at the C++ level, not live game capture.
No game launch required.

---

## 10. Verified Facts vs. Unresolved Assumptions

### Verified facts

1. `gCycleMovement::DoTurn(int dir)` at `gCycleMovement.cpp:3362` is the authoritative
   turn application point — it updates grid winding number (line 3452) and
   `dirDrive` direction (line 3541).

2. `gCycle::Act(uActionPlayer*, REAL)` at `gCycle.cpp:3644` returns `true`
   unconditionally for turn actions (lines 3655, 3660), **discarding** `Turn()`'s
   return value. It cannot be used to detect executed turns.

3. `gCycle::DoTurn(int)` at `gCycle.cpp:3707` correctly checks and propagates
   `gCycleMovement::DoTurn`'s return value (line 3734 → 3761/3765).

4. `gCycleMovement::Turn(int)` at `gCycleMovement.cpp:1491` is a direct pass-through
   to `DoTurn(dir)` (line 1493).

5. `gCycle` inherits from `gCycleMovement` (gCycle.h:158), so `gCycle::Turn` resolves
   to `gCycleMovement::Turn(int)`.

6. Turn timing is enforced by `GetNextTurn(dir) <= lastTime` at
   `gCycleMovement.cpp:3371`. Failed turns go to `pendingTurns` queue (line 3555).

7. `clientside_action()` at `gCycle.cpp:3732` is defined in `eNetGameObject.h:100`
   as `lastClientsideAction = lastTime` — a timestamp update only, not turn-related.

### Unresolved assumptions

1. **Source attribution mechanism** — No decision yet on how to track human/bot/policy
   source at `gCycleMovement::DoTurn`. A call-context variable is recommended but not
   implemented or tested.

2. **`GetNextTurn` timing formula** — The exact formula and its interaction with
   multiple rapid inputs was not fully traced. `GetNextTurn` is declared at
   `gCycleMovement.h:101` but its implementation was not read.

3. **Multi-player attribution** — `gCycle::Act` is called on a specific `gCycle`
   instance; `Owner()` provides the player/net ID, but how this maps to RL training
   players was not investigated.

4. **Network extrapolation interaction** — `gCycleExtrapolator::DoTurn` is commented
   out (gCycle.cpp:1981-1985). Remote player turns arrive via
   `OnNotifyNewDestination` (gCycle.cpp:1495) which calls
   `gCycleMovement::OnNotifyNewDestination`, not `DoTurn`. How extrapolated turns
   relate to executed-action capture was not investigated.

5. **Hook insertion mechanism** — Whether the hook can be inserted without modifying
   `.cpp` files (function interposition) or requires source modification was not
   determined.

---

## 11. Source Code Reference Summary

| File | Line(s) | Role |
|---|---|---|
| `upstream/armagetronad/src/ui/uInput.cpp` | 602 | `su_HandleEvent` — SDL event processing entry |
| `upstream/armagetronad/src/ui/uInput.cpp` | 770 | `uBindPlayer::DoActivate` — player bind dispatch → `Act` |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3644 | `gCycle::Act` — action dispatch (returns `true` unconditionally for turns) |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3652-3660 | Turn left/right handling in `Act` |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3707 | `gCycle::DoTurn` — turn wrapper, propagates `DoTurn` result |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3734 | `gCycleMovement::DoTurn(d)` call |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3761 | `return true` — turn applied |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 3765 | `return false` — turn not applied |
| `upstream/armagetronad/src/tron/gCycle.cpp` | 644-678 | Bot AI `Activate` calling `owner_->Act(...)` directly |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 1491 | `gCycleMovement::Turn(int)` — pass-through to `DoTurn` |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3362 | `gCycleMovement::DoTurn` — **authoritative turn application** |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3371 | `GetNextTurn(dir) <= lastTime` — timing check |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3452-3453 | Grid winding number updated |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3541 | `dirDrive = nextDirDrive` — **direction committed** |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3548 | `return true` — turn applied (hook point) |
| `upstream/armagetronad/src/tron/gCycleMovement.cpp` | 3567 | `return false` — turn not applied (hook point) |
| `upstream/armagetronad/src/tron/gCycleMovement.h` | 158 | `class gCycle: public gCycleMovement` — inheritance |
| `upstream/armagetronad/src/tron/gCycleMovement.h` | 121 | `bool Turn(int dir)` declaration |
| `upstream/armagetronad/src/tron/gGame.cpp` | 4252-4318 | Game loop with input processing |
| `integration/bridge/src/observation.cpp` | 319 | `arena_capture_step` — Rust observation capture (no action capture) |
| `integration/bridge/src/route_record.rs` | 893 | `Recorder::submit` — observation recording (no action) |

---

## 12. Conclusion

The **definitive turn application point** is `gCycleMovement::DoTurn(int dir)` at
`gCycleMovement.cpp:3362`, specifically the `return true` at line 3548, which occurs
after `dirDrive = nextDirDrive` at line 3541 commits the new heading.

The capture hook should be placed at `gCycleMovement::DoTurn:3548` (applied) and
`3567` (rejected), capturing the `dir` parameter as `executed_turn`. The return value
of `gCycle::Act` at `gCycle.cpp:3644` is **not reliable** for this purpose since it
returns `true` unconditionally for turn actions.

Action source attribution remains unresolved — `gCycle::Act` has no source parameter,
and a call-context tracking mechanism would need to be designed and implemented
separately.

**No implementation has been performed.** This investigation is read-only. Stage 3
Step 2 (implement the capture hook) is not authorized by this investigation.
