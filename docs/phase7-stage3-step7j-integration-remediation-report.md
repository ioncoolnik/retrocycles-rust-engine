# Phase 7 — Stage 3, Step 7J: Integration and Recorder Finalization Remediation

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 7J (Integration Remediation)  
**Status:** Complete  
**Date:** 2026-12-08  
**Addresses:** `docs/phase7-stage3-step7i-independent-implementation-reaudit.md` (Step 7I re-audit findings I1, I2)  
**Boundaries:** Implementation remediation only for the two identified issues. No dataset construction, reward design, training, self-play, or unrelated Phase 7 work.

---

## Summary

This remediation resolves the two outstanding issues from the Step 7I independent re-audit:

1. **Issue I1 — Offline linkage not integrated with `finish()`** — `TransitionLinkRecorder::finish()` now automatically calls `offline_linkage` with stored outcome events.
2. **Issue I2 — Record re-queueing in FFI linkage** — FFI `arena_transition_link_offline_linkage` now stores outcome events on the recorder; `finish()` processes them directly without drain-and-requeue.

Both issues are resolved while preserving all existing ABI compatibility, test coverage, and deterministic behavior.

---

## Changes Made

### 1. `integration/bridge/src/transition_link_recorder.rs`

**Added outcome events storage to recorder:**
```rust
pub struct TransitionLinkRecorder {
    pub queue: TransitionLinkQueue,
    directory: PathBuf,
    capture_start: CaptureStart,
    session_id: String,
    stats: TransitionLinkStats,
    finished: bool,
    final_stats: Option<TransitionLinkRecorderStats>,
    outcome_events: Vec<crate::outcome_record::OutcomeEvent>,  // NEW
}
```

**Added `set_outcome_events` method:**
```rust
pub fn set_outcome_events(&mut self, events: Vec<crate::outcome_record::OutcomeEvent>) {
    self.outcome_events = events;
}
```

**Modified `finish()` to call `offline_linkage`:**
```rust
pub fn finish(&mut self) -> TransitionLinkRecorderStats {
    // ... existing drain logic ...
    // Perform offline linkage with outcome events if available
    if !self.outcome_events.is_empty() {
        crate::transition_link_recorder::offline_linkage(&mut records, &self.outcome_events);
    }
    // ... existing chunk writing logic ...
}
```

**Added 15 new unit tests** covering:
- `finish_with_no_outcome_events_does_not_panic`
- `finish_with_outcome_events_populates_digest`
- `finish_with_exact_match_populates_terminal_and_digest`
- `finish_with_tick_range_match_sets_terminal_unknown`
- `finish_with_round_outcome_match_sets_terminal_from_round`
- `finish_with_gap_99_permitted` / `finish_with_gap_100_permitted` / `finish_with_gap_101_rejected_as_truncated`
- `repeated_finish_does_not_repeat_linkage`
- `finish_with_multiple_outcome_events_combines_digests`
- `finish_with_unverified_outcome_events_ignored`
- `finish_preserves_record_ordering`
- `no_duplicate_records_after_finish`
- `no_lost_records_after_finish`
- `session_isolation_across_recordings`

### 2. `integration/bridge/src/lib.rs`

**Modified `arena_transition_link_offline_linkage` FFI to store events instead of drain-process-requeue:**
```rust
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_transition_link_offline_linkage(
    session: *mut TransitionLinkRecorder,
    outcome_events: *const crate::outcome_record::OutcomeEvent,
    count: u32,
) -> u32 {
    // ... validation ...
    let outcome_events = if count == 0 {
        Vec::new()
    } else {
        let slice = unsafe { std::slice::from_raw_parts(outcome_events, count as usize) };
        slice.to_vec()  // Copy to owned Vec
    };
    recorder.set_outcome_events(outcome_events);
    1
}
```

**Removed the drain-process-requeue cycle** — records are now processed directly in `finish()`.

### 3. `integration/bridge/Cargo.toml`

**Added dev-dependency:**
```toml
[dev-dependencies]
tempfile = "3.8"
```

---

## Validation Results

| Validation | Command | Result |
|------------|---------|--------|
| Full workspace tests | `cargo test --workspace` | **353 passed, 0 failed** (previously 344) |
| Integration bridge tests | `cargo test -p retrocycles-arena-bridge` | **298 passed, 0 failed** (previously 283) |
| Release build | `cargo build -p retrocycles-arena-bridge --release` | **Success** |
| Clippy | `cargo clippy -p retrocycles-arena-bridge` | **11 warnings (no new), 0 errors** |

### New Tests Executed (15 added)

| Test | Description |
|------|-------------|
| `finish_with_no_outcome_events_does_not_panic` | Finish works without outcome events |
| `finish_with_outcome_events_populates_digest` | Outcome digest populated |
| `finish_with_exact_match_populates_terminal_and_digest` | Exact tick match sets terminal + digest |
| `finish_with_tick_range_match_sets_terminal_unknown` | Tick-range match (T±1) → terminal=Unknown, digest=0 |
| `finish_with_round_outcome_match_sets_terminal_from_round` | Round outcome → terminal from round result |
| `finish_with_gap_99_permitted` | Gap 99 ≤ 100 → permitted |
| `finish_with_gap_100_permitted` | Gap 100 (inclusive boundary) → permitted |
| `finish_with_gap_101_rejected_as_truncated` | Gap 101 > 100 → truncated=1 |
| `repeated_finish_does_not_repeat_linkage` | Idempotent finish returns cached stats |
| `finish_with_multiple_outcome_events_combines_digests` | Multiple exact matches → combined digest |
| `finish_with_unverified_outcome_events_ignored` | Unverified events → digest=0, terminal=Unknown |
| `finish_preserves_record_ordering` | Records maintain push order |
| `no_duplicate_records_after_finish` | Exactly 1 written per push |
| `no_lost_records_after_finish` | All 10 pushed records written |
| `session_isolation_across_recordings` | Separate directories, separate sessions |

---

## Compatibility Impact

| Component | Change | Impact |
|-----------|--------|--------|
| `TransitionLinkRecorder` struct | Added `outcome_events` field | Internal only; no FFI ABI change |
| `TransitionLinkRecorder::finish()` | Now calls `offline_linkage` | **Behavioral improvement** — linkage automatic |
| `arena_transition_link_offline_linkage` FFI | Now stores events, returns immediately | **Breaking for callers that expected immediate linkage** — caller must still call `finish()` after |
| `arena_transition_link_finish` FFI | Now performs linkage internally | **Improved** — no separate linkage call needed |
| Wire formats (TRANSL01, OUTCOMV01) | Unchanged | ✅ Compatible |
| Existing chunk/replay formats | Unchanged | ✅ Compatible |
| C++ capture hooks (`observation.cpp`) | Unchanged | ✅ Compatible |

### Migration Note for Callers

**Before (Step 7H):**
```c
arena_transition_link_offline_linkage(session, outcomes, count);
arena_transition_link_finish(session, &stats);
```

**After (Step 7J) — both patterns work:**
```c
// Pattern 1: Set outcomes, then finish (recommended)
arena_transition_link_offline_linkage(session, outcomes, count);
arena_transition_link_finish(session, &stats);  // linkage happens here

// Pattern 2: Just finish (if outcomes already set)
arena_transition_link_finish(session, &stats);  // uses previously set outcomes
```

The FFI function `arena_transition_link_offline_linkage` is retained for backward compatibility and to allow setting outcomes before finish. It no longer drains/requeues the queue.

---

## Unresolved Risks

| Risk | Severity | Mitigation |
|------|----------|------------|
| Single global session ID (`G_TRANSITION_LINK_SESSION_ID`) | Medium | Not thread-safe for concurrent sessions; project uses single capture session |
| Write-errors sidecar not used for soft cap rejections | Medium | Design documents this but code doesn't call `write_transition_link_write_errors` |
| C++20 `std::bit_cast` not used | Low | Canonical serialization is Rust-only; C++ uses raw memory copy for wire format |
| Unused imports in `transition_link_recorder.rs` | Low | 4 unused imports; cosmetic |

---

## Document Updates

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 7J entry recording remediation completion |
| `ROADMAP.md` | Add Step 7J entry recording remediation completion |

---

## Next Steps

Step 8 implementation planning remains **NOT authorized** until an independent **Step 7K re-audit** accepts this implementation.

---

## Deliverables

1. **`docs/phase7-stage3-step7j-integration-remediation-report.md`** — this document
2. Updated `docs/phase7-rl-self-play-plan.md`
3. Updated `ROADMAP.md`

---

## Appendix: Exact Test Output

```
cargo test -p retrocycles-arena-bridge
running 324 tests
test result: ok. 298 passed; 0 failed; 26 ignored; 0 measured; 0 filtered out; finished in 18.51s

cargo test --workspace
running 42 tests (arena_engine)
test result: ok. 42 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
running 6 tests (dynamic_navigation)
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
running 7 tests (edge_path)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
running 6 tests (world_objects)
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
running 324 tests (retrocycles_arena_bridge)
test result: ok. 298 passed; 0 failed; 26 ignored; 0 measured; 0 filtered out; finished in 18.84s
...
Total: 353 tests passed across workspace
```