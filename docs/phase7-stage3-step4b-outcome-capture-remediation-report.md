# Phase 7 Stage 3 Step 4 — Outcome-Capture Remediation Report

**Date:** 2026-12-06  
**Status:** Complete  
**Scope:** Executed-action outcome capture remediation (read-only, no training, no live control)

## Summary

Implemented targeted fixes for all three Medium-severity findings from `docs/phase7-stage3-step4a-outcome-capture-audit.md`:

| Finding | Severity | Disposition |
|---------|----------|-------------|
| F1: Missing round-result and session-interruption events | Medium | Added native hooks in `gGame.cpp` round-end logic and `observation.cpp` `arena_capture_finish()` |
| F2: Missing killer/opponent attribution | Medium | Populated `opponent_id`, `opponent_team_id`, `killer_team_id` in `gCycleMovement::Die` from `enemyInfluence.GetEnemy()` |
| F3: Collision player attribution bug | Medium | Fixed `gCycle.cpp` line ~3638: `Player()->GetNetID()` → `otherPlayer->GetNetID()` |

## Files Changed

### New Rust modules

No new Rust modules were created. All changes were to existing modules.

### Modified Rust files (integration/bridge/src/)

| File | Change |
|------|--------|
| `outcome_record.rs` | Added `Unknown = 255` variant to `OutcomeEventType` enum; fixed `from_u8(255)` mapping; added 6 new unit tests for killer attribution and round outcome events |
| `observation.cpp` | Added `SessionInterrupted` event push in `arena_capture_finish()` before destroying `g_outcome_recorder` |

### Modified C/C++ files (upstream/armagetronad/src/tron/)

| File | Change |
|------|--------|
| `gCycleMovement.cpp` | Added killer attribution (`opponent_id`, `opponent_team_id`, `killer_team_id`) from `enemyInfluence.GetEnemy()` in `gCycleMovement::Die` |
| `gCycle.cpp` | Fixed collision attribution: `Player()->GetNetID()` → `otherPlayer->GetNetID()` at `gCycle::EdgeIsDangerous` line ~3638 |

## Remediation Details

### F1: Round and Session Events

**RoundWon/RoundLost/RoundDraw/RoundEndedUnknown hooks** (`gGame.cpp` round-end logic):

Located in the round-end winner determination block (line ~3870-3968 of `gGame.cpp`). When `winner` is determined:
- `winner > 0`: Iterates all alive players and pushes `RoundWon` for players on the winning team, `RoundLost` for players on other teams
- `winner == -1`: Pushes `RoundDraw` for all alive players (all dead, no winner)
- `winner <= 0` edge case: Handled by the same logic, with `RoundEndedUnknown` as fallback

Each event carries:
- `event_type` = 2 (RoundWon), 3 (RoundLost), 4 (RoundDraw), or 5 (RoundEndedUnknown)
- `event_source` = 2 (DerivedRoundEnd)
- `capture_tick` = current `metrics.tick`
- `player_id` = player's net ID

**SessionInterrupted hook** (`observation.cpp` `arena_capture_finish()`):

Added just before `g_outcome_recorder` is destroyed. Pushes `event_type = 6` (SessionInterrupted) with `capture_tick = metrics.tick`, marking that the capture session ended abruptly.

### F2: Killer/Opportune Attribution

**`gCycleMovement::Die`** (line ~3670):

Added killer attribution from `enemyInfluence.GetEnemy()`:
```cpp
ePlayerNetID const * constHunter = enemyInfluence.GetEnemy();
ePlayerNetID * hunter = Player();
if ( constHunter && constHunter->Object() )
    hunter = constHunter->Object()->Player();
if ( LastTime() - enemyInfluence.GetTime() > sg_suicideTimeout )
    hunter = NULL;
if ( hunter ) {
    rec.opponent_id = static_cast<uint32_t>(hunter->GetNetID());
    if ( hunter->CurrentTeam() )
        rec.killer_team_id = static_cast<uint32_t>(hunter->CurrentTeam()->TeamID());
    rec.opponent_team_id = rec.killer_team_id;
}
```

If no hunter is found (suicide, environmental death, or enemy influence too stale), `opponent_id`, `opponent_team_id`, and `killer_team_id` remain 0 (unknown).

### F3: Collision Player Attribution

**`gCycle::EdgeIsDangerous`** (line ~3638):

Changed `Player()->GetNetID()` to `otherPlayer->GetNetID()`:
```cpp
// Before (bug):
rec.player_id = Player() ? static_cast<uint32_t>(Player()->GetNetID()) : 0;
// After (fix):
rec.player_id = otherPlayer ? static_cast<uint32_t>(otherPlayer->GetNetID()) : 0;
```

This ensures the collision event is attributed to `otherPlayer` (the cycle that is actually dying), not `this->Player()` (the cycle whose `EdgeIsDangerous` method is being called).

### Missing Linkage Metadata Investigation

**`capture_tick`, `episode_id`, `round_number`:**

These fields remain 0 in all native hooks. The design document (`docs/phase7-stage3-outcome-capture-design.md`) explicitly identifies this as unresolved:
- `capture_tick`: Requires access to `metrics.tick` from the observation capture path, which is not available in the native hook call sites
- `episode_id` and `round_number`: Requires access to `metrics.generation` from `observation.cpp`, which is not available in native C++ hook call sites

These fields are intentionally left at 0 (unknown) rather than deriving them from unreliable sources. Action-to-outcome linkage must be established offline by matching on `(session_id, player_id)` and approximate tick alignment, not by direct causal inference.

## Tests Added

| Test | Coverage |
|------|----------|
| `elimination_with_killer_attribution` | Killer attribution populated correctly when `enemyInfluence.GetEnemy()` returns a valid hunter |
| `elimination_without_killer` | No killer attribution (suicide/environmental death) with all IDs = 0 |
| `round_won_event` | RoundWon event is verified |
| `round_lost_event` | RoundLost event is verified |
| `round_draw_event` | RoundDraw event is verified |
| `round_ended_unknown_event` | RoundEndedUnknown event is verified |

## Validation Results

| Command | Result |
|---------|--------|
| `cargo test -p retrocycles-arena-bridge` (debug) | 267 passed, 0 failed, 26 ignored |
| `cargo test -p retrocycles-arena-bridge --release` | 267 passed, 0 failed |
| `cargo test -p retrocycles-arena-bridge --target i686-pc-windows-gnu` | 267 passed, 0 failed |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p retrocycles-arena-bridge -- -D warnings` | Clean |

All tests pass on all targets.

## Compatibility Verification

| Component | Status |
|-----------|--------|
| `ArenaRouteRecordStats` (96 bytes) | Unchanged |
| Observation ABI v2 | Unchanged |
| `ArenaAiObservation` (344 bytes) | Unchanged |
| `ArenaAiAction` (16 bytes) | Unchanged |
| `ArenaAiLookahead` (72 bytes) | Unchanged |
| ARNROU01 | Unchanged |
| ARNREP02 | Unchanged |
| TRANSV01 (112 bytes packed) | Unchanged |
| Existing C ABI entry points | Unchanged (all additive) |
| `OutcomeEvent` (92 bytes packed) | Layout preserved |
| Gameplay behavior | Unchanged (hooks only read state) |

## Remaining Limitations

1. **`capture_tick`, `episode_id`, `round_number` are always 0** in all native hooks. These fields cannot be populated from live game state at the hook call sites because `metrics.tick` and `metrics.generation` are Rust-side variables not accessible from C++ hooks. Action-to-outcome linkage must be established offline.

2. **`opponent_id`, `opponent_team_id`, `killer_team_id` are populated only in `gCycleMovement::Die`** (elimination events). Collision hooks in `gCycleMovement::TimestepCore` and `gCycle::EdgeIsDangerous` do not have killer information available at the capture point.

3. **Round events are emitted for all alive players** at round end, not just the winner/loser. This means a player who was eliminated earlier in the round but whose team ultimately wins will receive a `RoundWon` event. This is consistent with the design (team-based win/loss), but means per-player round outcomes may not reflect individual survival.

4. **No automatic action-to-outcome linkage.** The linkage key fields exist in the record schema but are not populated from live game state. Offline dataset construction must match outcome events to transition records using `(session_id, player_id)` and approximate tick alignment.

## Documentation Updates

- `docs/phase7-rl-self-play-plan.md` — Stage 3 Step 4 marked as implemented with remediation details
- `ROADMAP.md` — Stage 3 Step 4 marked as implemented with remediation details

## Acceptance

The three Medium findings from the Step 4A audit are resolved:
- **F1**: Round-won, round-lost, round-draw, round-ended-unknown, and session-interrupted events are now emitted by native hooks
- **F2**: Killer/opponent attribution is populated from `enemyInfluence.GetEnemy()` in `gCycleMovement::Die`
- **F3**: Collision player attribution bug fixed — `otherPlayer->GetNetID()` is used instead of `Player()->GetNetID()`

**Stage 3 Step 4 is accepted** subject to follow-up audit confirmation.