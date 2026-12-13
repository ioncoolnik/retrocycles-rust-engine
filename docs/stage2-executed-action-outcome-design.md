# Phase 7 Stage 2 — Executed-Action and Outcome Capture Design

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 2 (Executed-Action and Outcome Capture Design)  
**Status:** Complete — design and audit only, no implementation changes  
**Date:** 2026-12-06  

---

## 1. Purpose

Stage 2 designs a reliable, bounded, versioned data interface for capturing **actual executed player actions**, **subsequent observations**, and **verified outcomes**. This is a design and audit stage only: **no implementation code changes are made**, and Stage 3 is not started.

The design extends the Phase 6 recorder/provenance infrastructure (bounded sidecars, deterministic SHA-256 digests, atomic `.partial` + rename writes) to record the transition tuple `(s_t, a_t, s_{t+1}, r_t, terminal_t)` required for offline reinforcement learning.

All design artifacts are read-only with respect to the live game. No gameplay, physics, rendering, or controls are modified.

---

## 2. Actual action-application and outcome-detection paths found

The following source locations were inspected to trace where actual actions are applied and where authoritative outcomes become known. All are **verified existing behaviour** (read-only).

### 2.1 Observation capture — `integration/bridge/src/observation.cpp`

| Function | Line | Role |
|---|---|---|
| `arena_capture_step` | 319 | Per-tick capture hook. Increments `metrics.tick` and `metrics.round_tick`, builds `ArenaObservation` via `capture_from_game`, validates with `arena_validate_and_construct`, then submits valid observations to the route recorder (`arena_route_record_submit`) and shadow worker (`arena_shadow_submit`). |
| `capture_from_game` | 125 | Builds the observation from native game state: walls from `se_rimWalls`/`sg_netPlayerWalls`, players from `grid.GameObjects()`. Player flags encode `alive` (0x1), `active` (0x2), `human` (0x4), `local` (0x8), and legal-turn bits (0x10/0x20 from `cycle->CanMakeTurn`). |
| `arena_capture_round` | 311 | Increments `metrics.generation` and resets `round_tick`. Called at round boundaries. |
| `arena_capture_finish` | 370 | Shutdown: shuts down the recorder and shadow worker, writes `arena-capture.txt` diagnostics. |

**Key finding:** The observation capture path records **state** (positions, directions, speeds, alive flags, legal-turn bits) but does **not** record the action actually applied to move a cycle between ticks. The legal-turn bits (0x10/0x20) are derived from `CanMakeTurn(-1)` / `CanMakeTurn(1)` on the native cycle — they describe what moves are *permitted*, not what move was *taken*.

### 2.2 Shadow worker — `integration/bridge/src/ai/shadow.rs`

| Function | Line | Role |
|---|---|---|
| `arena_shadow_submit` | 425 | Receives a validated `ArenaObservation` + `ShadowProbes`, adapts to `ArenaAiObservation`, and enqueues a `Job` for the worker thread. |
| `run` | 185 | Runs `planner::plan_scored` on the job and records a `Row` containing `{job, tick, generation, status, turn, margin, duration, ...}`. The `turn` field is the **planner's proposed decision**, not an executed action. |
| `adapt` | 127 | Converts `ArenaObservation` → `ArenaAiObservation`. `legal_turns` comes from `(local.flags >> 4) & 3`. |

**Key finding:** `shadow.rs` records **planner decisions** (`ArenaAiAction.turn`), which are proposed actions. These must never be labelled as executed actions (Stage 1 critical rule).

### 2.3 Route recorder — `integration/bridge/src/route_record.rs`

| Function | Line | Role |
|---|---|---|
| `Recorder::submit` | 893 | Copies a validated `ArenaObservation` into an `OwnedRecord` (via `OwnedRecord::from_observation`), enqueues it to the worker. Returns 1 on success, 0 on queue-full, -2 on disconnected, -1 on invalid record. |
| `worker_loop` | 654 | Drains the channel, flushes chunks of `CHUNK_RECORDS` (16) records via `write_chunk`, which calls `write_sequence` (ARNROU01) and readback-verifies each chunk. |
| `Recorder::finish` | 944 | Drains the queue, joins the worker, writes the provenance sidecar, manifest, and shutdown receipt. |

**Key finding:** The recorder stores `OwnedRecord` chunks (observation snapshots only). It does **not** record actions, outcomes, or successor-observation linkages.

### 2.4 Reconciliation — `integration/bridge/src/route_reconcile.rs`

| Function | Line | Role |
|---|---|---|
| `reconcile_capture_dir` | 804 | Read-only directory validation. Checks manifest vs. chunks vs. shutdown report vs. provenance sidecar. Produces `ReconciliationReport { complete, fully_verified, issues }`. |
| `shutdown_evidence_for` | 895 | Validates `recorder-shutdown-v1.csv` including provenance binding agreement with the manifest. |

**Key finding:** Reconciliation can detect missing/mismatched shutdown reports and provenance bindings, but has **no concept of action-outcome transitions**.

### 2.5 Recovery — `integration/bridge/src/route_recovery.rs`

| Function | Line | Role |
|---|---|---|
| `recover_verified_chunks` | 289 | Non-destructive offline recovery: copies only readback-verified chunks into a new directory, always marks output incomplete, never modifies source evidence. |

### 2.6 C ABI — `integration/include/arena_observation.h`

| Symbol | Line | Role |
|---|---|---|
| `arena_route_record_begin/submit/shutdown/destroy` | 97-105 | Recorder lifecycle. `submit` takes only an `ArenaObservation *` — no action parameter. |
| `arena_validate_and_construct` | 113-118 | Validates an observation snapshot; returns `ArenaCaptureSummary` (counts, sums). No outcome recording. |

### 2.7 Engine replay — `src/replay.rs`

| Symbol | Line | Role |
|---|---|---|
| `ReplayWriter` / `ReplayReader` | 50/69 | RUSTTICK format: one byte per tick encoding left/right/brake/restart input bits. Playback requires the same starting world and settings; the format stores inputs alone, not state. |

**Key finding:** The engine replay format stores **raw input frames** per tick, but it is not currently connected to the Rust recorder path. It represents a potential source of executed actions if integrated, but requires the same starting world (state is not preserved in the format).

### 2.8 Opponent tracking — `integration/bridge/src/opponent_input.rs`, `opponent_tracker.rs`

| Component | Role |
|---|---|
| `OpponentInput` | Per-snapshot sample of local/opponent player states with sequence state (First/Consecutive/Gap/NewRound). |
| `OpponentTracker` | Bounded history (4 samples per track) with lifecycle events (New/Continued/Missing/Removed/etc.). No motion estimates, no collision outcomes. |
| `opponent_motion.rs` | Read-only motion estimates (velocity/heading) from a single track — observations, not predictions. |

**Key finding:** Opponent tracking provides identity continuity across ticks but **no collision/elimination outcome attribution**.

---

## 3. Proposed transition schema

### 3.1 Design principles

- **Versioned:** Every record carries `schema_version`; the format is additive and bounded.
- **Deterministic:** Serialization is pure — identical inputs produce identical bytes.
- **Bounded:** Fixed-size fields, bounded counts, bounded sidecars (Phase 6 pattern).
- **No planner-as-action:** A `proposed_turn` (planner decision) is a separate field from `executed_turn`; they may differ and must never be conflated.
- **Explicit unknown states:** `unavailable`, `unknown`, `incomplete`, `verified` are distinct states, never silently coalesced.
- **Backward compatible:** Existing ARNROU01 chunks, ARNREP02 replays, 96-byte stats ABI, and observation ABI v2 are unchanged.

### 3.2 Transition record (`transition-v1`)

A transition captures one tick-step for one player:

| Field | Type | Size | Description |
|---|---|---|---|
| `schema_version` | u32 | 4 | Constant 1 |
| `record_size` | u32 | 4 | `size_of::<TransitionRecord>()` |
| `session_id` | [u8; 16] | 16 | Session identity (SHA-256 prefix, Phase 6 pattern) |
| `episode_id` | u64 | 8 | Round/generation identifier |
| `round_number` | u32 | 4 | Round within session |
| `capture_tick` | u64 | 8 | Tick of the pre-action observation |
| `player_id` | u32 | 4 | Tracked player identity |
| `action_source` | u8 | 1 | 0=unavailable, 1=human, 2=native_bot, 3=policy, 255=unknown |
| `executed_turn` | i32 | 4 | Action actually applied: -1/0/1, or `i32::MIN` = unknown |
| `proposed_turn` | i32 | 4 | Planner's proposed decision (shadow), separate from executed |
| `legal_turns` | u32 | 4 | Bitmask of permitted turns at `s_t` |
| `pre_action_tick` | u64 | 8 | Tick of `s_t` observation |
| `post_action_tick` | u64 | 8 | Tick of `s_{t+1}` observation, or 0 if missing |
| `pre_obs_digest` | u64 | 8 | FNV-1a digest of serialized `s_t` |
| `post_obs_digest` | u64 | 8 | FNV-1a digest of serialized `s_{t+1}`, or 0 if missing |
| `collision` | u8 | 1 | 0=no, 1=yes, 2=unknown |
| `elimination` | u8 | 1 | 0=no, 1=yes, 2=unknown |
| `round_complete` | u8 | 1 | 0=no, 1=yes, 2=unknown |
| `round_outcome` | u8 | 1 | 0=none, 1=win, 2=loss, 3=draw, 255=unknown |
| `terminal` | u8 | 1 | 0=not terminal, 1=terminal, 2=unknown |
| `truncated` | u8 | 1 | 0=not truncated, 1=truncated |
| `reserved` | [u8; 8] | 8 | Zero-padded for alignment |

**Estimated size:** ~100 bytes (fixed, layout-asserted). The `pre_action_observation` and `post_action_observation` are **not** embedded inline in the transition; they are referenced by digest and stored in the associated ARNROU01 chunks. This keeps transitions bounded and avoids duplicating large observation payloads.

### 3.3 Transition chunk (`transition-chunk-v1`)

Transitions are written in bounded chunks mirroring ARNROU01:

| Field | Type | Size |
|---|---|---|
| Magic | [u8; 8] | `b"TRANSV01"` |
| Record count | u32 | LE |
| Per record: length u32, bytes, FNV-1a digest u64 | variable | bounded by `MAX_TRANSITION_RECORD_BYTES` |
| Sequence digest | u64 | LE |

Limits:
- `MAX_TRANSITION_RECORDS = 256` (matches ARNROU01)
- `MAX_TRANSITION_RECORD_BYTES = 1024` (bounded, well above the ~100-byte record)

### 3.4 Validity states

Each evidence field carries one of four explicit states:

| State | Meaning | Encoding |
|---|---|---|
| `unavailable` | Interface does not exist in this build | Explicit sentinel (e.g. `action_source=0`) |
| `unknown` | Interface exists but value not captured | Sentinel (e.g. `executed_turn=i32::MIN`) |
| `incomplete` | Value captured but evidence chain broken | Normal value + `terminal=2` or `truncated=1` |
| `verified` | Value captured and chain complete | Normal value + `terminal`/`round_outcome` known |

A transition is **verified** only when all of: `action_source != unknown`, `executed_turn != unknown`, both observation digests present and chronology-valid, and `terminal` known.

---

## 4. Capture lifecycle and temporal ordering

### 4.1 Exact capture ordering (per tick)

1. **Capture pre-action observation (`s_t`):** The native `arena_capture_step` builds `ArenaObservation` and validates it via `arena_validate_and_construct`. The recorder copies it into an `OwnedRecord` (ARNROU01 chunk). At this point the action for tick `t` has **not yet been applied** by the game simulation — `s_t` is the state *before* the action.

2. **Observe the authoritative action actually applied:** The game applies the player's input (human or native bot) and advances the simulation one tick. The executed action is derived from the **delta between `s_t` and `s_{t+1}`** (change in heading/direction consistent with a turn), **not** from the planner's proposed decision. Where the native input stream is available (engine replay `InputFrame`), those bits are the authoritative source. Where unavailable, `action_source=unavailable` and `executed_turn=unknown`.

3. **Capture subsequent observation (`s_{t+1}`):** The next `arena_capture_step` invocation produces the post-action observation. This is copied into a subsequent ARNROU01 record with `capture_tick = t+1`.

4. **Associate verified events and outcomes:** Collision/elimination is detected when a player's `alive` flag clears between `s_t` and `s_{t+1}`. Round completion is detected when `round_number` increments or `alive_players` reaches 1. Win/loss/draw is derived from the surviving player(s) at round end.

5. **Finalise the transition only when all required evidence is available:** A transition record is emitted only when `s_t`, `s_{t+1}`, and the executed action are all present. If any piece is missing, the transition is recorded with the appropriate `unknown`/`incomplete` state and **not** promoted to verified.

### 4.2 Fixed-tick boundaries

- The recorder operates on the fixed 120 Hz tick clock (`TickClock`).
- Each transition is keyed by `(generation, round_number, capture_tick)` — the same `RouteEvidenceKey` used by ARNROU01.
- `validate_next` (route_sequence.rs) enforces chronology: ticks must be strictly increasing within a generation; generation increments imply round transitions.
- A round boundary (`arena_capture_round`, generation increment) starts a new episode. Transitions never cross episode boundaries: the last transition of round N has `post_action_tick` within round N; the first transition of round N+1 has no pre-action link to round N.

### 4.3 Multiple inputs in one tick

- If multiple input frames arrive for one tick (native input queue), the **last applied input** before the simulation step is authoritative. Earlier inputs in the same tick are not separate transitions.
- If no input is applied (player idle), `executed_turn=0` (straight) with `action_source` reflecting the source.

### 4.4 Missing observations and player elimination

- If `s_{t+1}` is missing (recorder gap, rejected observation), the transition for tick `t` records `post_action_tick=0`, `post_obs_digest=0`, `terminal=unknown`, `truncated=1`. It is **not** verified.
- If a player is eliminated between `s_t` and `s_{t+1}`, `elimination=1`, `terminal=1`. The transition is verified if the elimination is detectable from the alive-flag delta.
- No false transitions are created across episode boundaries.

### 4.5 Interrupted recording

- Recorder shutdown, manifest incomplete, missing sidecar → all in-flight transitions are `truncated=1`, never verified.
- Partial `.transition-v1` files are preserved (Phase 6 pattern) and never promoted automatically.

---

## 5. Outcome and reward evidence

### 5.1 Authoritative outcome sources (verified existing behaviour)

| Outcome | Source | Location | Confidence |
|---|---|---|---|
| Survival duration | `capture_tick` delta within a generation | `ArenaObservation.capture_tick` | High (per-tick) |
| Collision | Wall intersection at player position | Native `eGrid`/collision queries in `capture_from_game` | Medium (not currently emitted to Rust) |
| Elimination | `alive` flag (0x1) clears between snapshots | `ArenaPlayerState.flags` | High (per-snapshot) |
| Round completion | `round_number` increments / `arena_capture_round` | `ArenaGameState.round_number`, `metrics.generation` | High |
| Win/loss/draw | `alive_players` == 1 at round end, or all dead | `ArenaGameState.alive_players` / `total_players` | High (at round end) |
| Opponent attribution | `player_id` continuity via `OpponentTracker` | `opponent_tracker.rs` | High (within captured samples) |

### 5.2 Raw outcome evidence vs. reward calculation

**Raw outcome evidence** (captured in the transition record):
- `collision`, `elimination`, `round_complete`, `round_outcome`, `terminal`

**Reward calculation** (offline, future stage):
- Survival reward: `post_action_tick - pre_action_tick` while alive
- Completion reward: `round_outcome == win`
- Collision penalty: `collision == 1`
- Distance travelled: position delta between `s_t` and `s_{t+1}`

**Constraint:** Reward values are **not invented** and **not inferred** from incomplete observations. If `round_outcome == unknown`, no outcome-based reward is computed for that transition. Reward computation is deferred to a future offline stage that consumes verified transitions.

---

## 6. Bounded persistence design

### 6.1 Record and chunk limits

| Limit | Value | Rationale |
|---|---|---|
| `MAX_TRANSITION_RECORDS` | 256 | Matches ARNROU01 `MAX_RECORDS` |
| `MAX_TRANSITION_RECORD_BYTES` | 1024 | Bounded; ~100 bytes per record leaves headroom |
| `MAX_TRANSITION_CHUNKS` | 64 | Matches Phase 6 `MAX_CHUNKS` |
| Sidecar bound | 16 KiB | Matches Phase 6 `MAX_BYTES` |

### 6.2 Queue capacity and overflow

- The recorder's internal channel (`mpsc::sync_channel`) has bounded capacity (1..=64, Phase 6 `Recorder::start_with_capacity`).
- Queue-full → `action_source` unaffected; the transition is dropped and counted in `queue_dropped` (Phase 6 ledger).
- Disconnected → `enqueue_failed`; transition is `incomplete`.
- Both equations from Phase 6 Stage 1 are preserved: `accepted = enqueued + queue_dropped + enqueue_failed` and `enqueued = persisted + worker_dropped + persistence_failed + outstanding`.

### 6.3 Sequence and integrity checks

- Each transition chunk: FNV-1a digest per record + sequence digest (mirrors `route_sequence.rs` `write_sequence`/`read_sequence`).
- Chronology: `validate_next` on `(generation, round_number, capture_tick)` — no duplicate, reordered, or stale transitions.
- Readback verification: each chunk is read back and verified before promotion (Phase 6 `write_chunk` pattern).
- Manifest: `manifest-v1.csv` extended additively OR a new `transition-manifest-v1.csv` referencing transition chunk digests (decided at implementation; must not alter existing manifest schema semantics).

### 6.4 SHA-256 manifests and provenance

- Transition dataset manifest references each chunk's SHA-256 (following Phase 6 `rows_digest_for_chunks` pattern).
- Provenance sidecar (`capture-provenance-v1.txt`) is extended additively OR a new sidecar binds the transition manifest SHA-256 and session ID.
- Shutdown receipt (`recorder-shutdown-v1.csv`) repeats the transition manifest binding (Phase 6 pattern).
- Validation rejects any dataset where manifest, sidecar, and shutdown receipt disagree.

### 6.5 Partial-write and recovery handling

- `.partial` staging + `sync_all` + readback + atomic `rename` (Phase 6 pattern).
- Existing `.partial` files are preserved, never overwritten, never promoted automatically.
- Recovery (`recover_verified_chunks`) copies only verified transition chunks into a new incomplete output, never modifies source evidence.

### 6.6 Backward compatibility

| Format | Status |
|---|---|
| ARNROU01 chunks | Unchanged |
| ARNREP02 replays | Unchanged |
| 96-byte `ArenaRouteRecordStats` ABI | Unchanged (offsets 8 and 88 asserted) |
| Observation ABI v2 | Unchanged (`ARENA_OBSERVATION_ABI_VERSION == 2`) |
| Existing manifest-v1.csv schema | Unchanged (additive columns only, if extended at all) |
| Existing shutdown-receipt schema | Unchanged (additive fields only) |

### 6.7 Dataset rejection rules

A dataset is rejected (not verified) when any of:
- Manifest missing, partial, malformed, or exceeding 64 KiB
- Sidecar missing, truncated, oversized, or SHA-256 mismatch
- Shutdown receipt missing, partial, malformed, or binding mismatch with manifest
- Any transition chunk fails readback verification or chronology check
- Any verified transition has `executed_turn == unknown` or `terminal == unknown` when completeness is claimed
- Duplicate observation keys across transitions
- Any transition crosses an episode boundary

---

## 7. Compatibility analysis

### 7.1 Preserved (verified existing behaviour)

- 96-byte `ArenaRouteRecordStats` ABI — `size_of == 96`, `accepted` offset 8, `copy_ns_max` offset 88 (asserted in `opt_in_is_exact_and_default_off`).
- Observation ABI v2 — `ARENA_OBSERVATION_ABI_VERSION == 2`, `ArenaObservation` layout 136 + 4×usize.
- `ArenaAiObservation` 344 bytes, `ArenaAiAction` 16 bytes — layout-asserted in `ai.rs`.
- `ArenaAiLookahead` 72 bytes — layout-asserted.
- ARNROU01 magic `b"ARNROU01"` — unchanged.
- ARNREP02 magic `b"ARNREP02"` — unchanged.
- Existing C ABI entry points — unchanged signatures.
- All Phase 6 tests — must continue to pass (validated below).

### 7.2 Extended (additive only)

- New transition chunk format (`TRANSV01`) — new file type, does not alter ARNROU01.
- New transition manifest — new file name OR additive columns in existing manifest (decided at implementation; additive only).
- New provenance/shutdown binding for transition manifest — additive fields, existing fields unchanged.

### 7.3 Not modified

- `planner::plan_scored`, `arena_ai_decide`, `arena_ai_plan` — untouched.
- `arena_capture_step`, `capture_from_game` — untouched.
- Game physics, rendering, controls — untouched.
- Existing capture files under `artifacts/` — untouched.
- Previously verified executable — untouched.

---

## 8. Failure and recovery scenarios

| Scenario | Detection | Handling |
|---|---|---|
| Queue full | `try_send` returns `TrySendError::Full` | `queue_dropped++`, transition dropped, `truncated=1` for any partial batch |
| Chunk write failure | `write_chunk` returns `Err` at any of 8 stages | `persistence_failed++`, chunk not promoted, `.partial` preserved |
| Manifest finalization failure | `write_manifest` returns `Err` | `.partial` preserved, no final manifest, `incomplete` |
| Shutdown receipt failure | `write_shutdown_report` returns `Err` | `.partial` preserved, `incomplete` |
| Worker panic | `catch_unwind` in `worker` | Unresolved records → `worker_dropped`, `outstanding=0`, `incomplete` |
| Chronology violation | `validate_next` returns `Err` | Transition rejected, `duplicate`/`out_of_order` issue |
| Missing `s_{t+1}` | Gap in capture_tick sequence | `post_action_tick=0`, `truncated=1`, not verified |
| Player elimination | `alive` flag clears between snapshots | `elimination=1`, `terminal=1`, verified if chain complete |
| Round boundary | `generation` increments | New episode, no cross-boundary transition |
| Executable hash change | Sidecar `hash_status != measured_unchanged` | `Unverified`, not `Valid` |
| Architecture mismatch | `pe_machine` vs `rust_target_arch` | `Invalid("executable architecture mismatch")` |

Recovery never modifies source evidence; output is always marked incomplete.

---

## 9. Test plan for a future implementation stage

All tests assert **actual rejection behaviour**, not merely no-panic:

| # | Test | Expected result |
|---|---|---|
| 1 | Valid transition: `s_t`, executed action, `s_{t+1}`, elimination outcome all present | Verified, `complete && fully_verified` |
| 2 | Missing subsequent observation (`s_{t+1}` absent) | `truncated=1`, not verified |
| 3 | Corrupted transition chunk (digest mismatch) | Chunk rejected, dataset incomplete |
| 4 | Wrong executed action source (`action_source=unknown`) | Not verified |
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
| 18 | Each of the 8 persistence-failure stages | Error recorded, incomplete, no overwrite |

All tests use temporary directories (system temp), clean up after themselves, and never write to `artifacts/`.

---

## 10. Unresolved questions

| Question | Status | Notes |
|---|---|---|
| How is the executed action authoritatively obtained from native C++? | Open | Options: engine replay `InputFrame`, native input-queue inspection, or delta inference from `s_t`→`s_{t+1}` heading change. Delta inference is unreliable for simultaneous inputs; replay integration requires state preservation (RUSTTICK stores inputs only). |
| How are collision events exposed to Rust? | Open | `capture_from_game` builds observations but does not report collision/contact events. A new native signal or derived-from-position approach is needed. |
| Should transitions extend `manifest-v1.csv` or use a new `transition-manifest-v1.csv`? | Open | Additive columns in the existing manifest risk changing its semantics; a new file is safer but requires a new provenance binding. |
| How is `round_outcome` (win/loss/draw) determined at round end? | Open | Derived from `alive_players` at `arena_capture_round`; needs a round-end hook that is not currently recorded. |
| What is the exact memory budget for transition sidecars on the game thread? | Open | Bounded at 16 KiB per sidecar, but per-transition allocation rate needs measurement. |

---

## 11. Acceptance criteria for Stage 2

- [x] `docs/stage2-executed-action-outcome-design.md` exists (this document)
- [x] `docs/phase7-rl-self-play-plan.md` updated to reference Stage 2 design
- [x] `ROADMAP.md` updated to show Phase 7 Stage 2 status
- [x] No implementation code changed (design only)
- [x] All existing tests continue to pass (validation run completed)
- [x] Safety boundaries explicitly documented (no planner modification, no action injection, no live control)
- [x] Backward compatibility analyzed (ARNROU01, ARNREP02, 96-byte ABI, observation ABI v2 all unchanged)
- [x] `unavailable`/`unknown`/`incomplete`/`verified` states explicitly defined
- [x] Planner-proposal-never-executed-action rule documented

---

## 12. Stage progression

- **Stage 1 (complete):** Architecture audit and training design.
- **Stage 2 (complete):** Executed-action and outcome capture design (this document).
- **Stage 3 (not started):** Implement the capture interface per this design; prototype offline transition construction from synthetic data. No implementation beyond Stage 2 is authorized by this plan.

## C01 recording-capacity and reconciliation update (2026-12-12)

Stage-2 readers must retain the existing bounded 64 KiB manifest and 1,024-file scan limits while accepting at most 256 route chunks. Each route chunk remains independently sequence-decoded, checksum-checked, ordered and readback-verified; the existing manifest/provenance row digest and shutdown conservation receipt cover the whole capture. The supported capture budget is five minutes at up to 12.8 submitted observations/second (3,840 expected, 4,096 hard capacity). A capacity drop, queue loss, write failure, interruption, or nonzero outstanding count makes whole-session reconciliation fail closed. The capture interval is recorder begin to finish; the observation-count budget only accrues on submitted samples. Two later real full-length captures are still needed to establish the no-loss workload gate.
C01 refinement: route chunks are grouped into four hard-bounded segments of 64 chunks (1,024 observations) each. `segments-v1.csv` uses atomic partial/final writing and readback, explicit chunk and record boundaries, first/last route keys, per-segment manifest-row SHA-256, previous-receipt SHA-256 and a receipt hash. Flat ARNROU01 chunks and manifest rows remain in place. New manifests require segment receipts; legacy manifests without the marker remain readable. Reconciliation rejects missing, partial, or altered receipts. At 1,025 observations, chunk 64 begins segment 1; over 4,096 observations produces capacity drops and an incomplete manifest.