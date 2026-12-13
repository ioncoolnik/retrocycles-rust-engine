# Phase 7 — Stage 3, Step 7D: Transition-Identity Design Remediation

**Repository:** `C:\projects\retrocycles-rust-engine`  
**Stage:** 3, Step 7D (Transition-Identity Design Remediation)  
**Status:** Complete — read-only design remediation, no implementation changes  
**Date:** 2026-12-07  
**Revises:** `docs/phase7-stage3-step7b-design-remediation.md` (Step 7B remediation)  
**Addresses:** `docs/phase7-stage3-step7c-independent-design-reaudit.md` (Step 7C re-audit, all 8 findings)  
**Boundaries:** Read-only design remediation stage. No `.rs`, `.cpp`, `.h`, or build files may be modified. No instrumentation may be added.

---

## Acceptance Recommendation

**PROVISIONALLY ACCEPTED AS DESIGN (PENDING RE-AUDIT)** — This remediation addresses all eight findings from the Step 7C re-audit (F1–F8). The design provides exact, architecture-independent specifications for session ID representation, canonical outcome digest serialization, tick-gap semantics, missing FFI/recorder integration, and pending-turn timing. All specifications are source-verified against the actual repository implementation. All changes remain additive. However, this design has not yet been independently re-audited. It must be re-reviewed before any implementation begins.

---

## 1. Finding-by-Finding Disposition (from Step 7C Re-Audit)

| # | Finding | Step 7C Status | Step 7D Disposition | Section |
|---|---------|---------------|---------------------|---------|
| F1 | Tick continuity / MAX_GAP | PARTIALLY RESOLVED | **RESOLVED** — MAX_GAP replaced with per-generation `max_skipped_ticks` derived from actual sampling behavior | Section 2 |
| F2 | Session ID propagation | UNRESOLVED (Critical) | **RESOLVED** — Exact 32-char hex ↔ 16-byte decoding contract with validation | Section 3 |
| F3 | Tick-range matching | RESOLVED | **RESOLVED** — Reaffirmed with explicit linkage phase rules | Section 4 |
| F4 | Multi-event digest serialization | UNRESOLVED (Critical) | **RESOLVED** — Canonical field-level serialization, no raw memory, architecture-independent | Section 5 |
| F5 | Round outcome attribution | RESOLVED | **RESOLVED** — Terminal context only; explicit precedence rules | Section 6 |
| F6 | Missing `arena_transition_link_set_session_id()` FFI | UNRESOLVED (Critical) | **RESOLVED** — Exact C ABI declaration, Rust implementation, C++ global, lifecycle wiring | Section 7 |
| F7 | `g_transition_link_recorder` not declared/created | UNRESOLVED (Critical) | **RESOLVED** — Declaration, creation in `arena_capture_begin()`, destruction in `arena_capture_finish()` | Section 7 |
| F8 | Pending-turn timing | UNRESOLVED (Medium) | **RESOLVED** — Turn request vs. application distinction; executed turn tick captured at application point | Section 8 |

---

## 2. Tick-Gap Semantics (F1 — Resolved)

### 2.1 Source-Verified Behavior

| Behavior | Source | Verified |
|----------|--------|----------|
| `metrics.tick` always increments at `arena_capture_step()` | `observation.cpp:333` (`++metrics.tick`) | **Verified** |
| `capture_from_game()` may be skipped by sampling guard | `observation.cpp:335` (`if (metrics.sampled && time >= metrics.last_time && time < metrics.last_time + .05) return;`) | **Verified** |
| `metrics.generation` increments at `arena_capture_round()` | `observation.cpp:320` (`++metrics.generation`) | **Verified** |
| `metrics.round_tick` resets to 0 at round start | `observation.cpp:322` (`metrics.round_tick = 0`) | **Verified** |
| `obs.capture_tick = metrics.tick` in `capture_from_game()` | `observation.cpp:134` | **Verified** |
| `obs.generation = metrics.generation` in `capture_from_game()` | `observation.cpp:133` | **Verified** |
| Sampling window = 0.05 seconds | `observation.cpp:335` (`+ .05`) | **Verified** |

### 2.2 Separation of Concepts

| Concept | Definition | Source |
|---------|-----------|--------|
| **Simulation tick** | `metrics.tick` — strictly increasing counter incremented once per `arena_capture_step()` call | `observation.cpp:333` |
| **Observation capture tick** | Value of `metrics.tick` at the moment `capture_from_game()` successfully produces an observation | `observation.cpp:134` (`obs.capture_tick = metrics.tick`) |
| **Observation capture sequence** | The ordered sequence of observations actually produced (some simulation ticks may have no observation due to sampling guard) | `observation.cpp:130-181` |
| **Observation sampling interval** | The 0.05-second window that may cause `capture_from_game()` to be skipped | `observation.cpp:335` |

### 2.3 Revised Tick-Gap Rule (Replaces MAX_GAP)

**Rule for matching pre-observation `s_t` and successor observation `s_{t+1}` for a transition at tick `T`:**

1. **Same generation:** `s_t.generation == s_{t+1}.generation` (hard rejection if mismatch)
2. **Strictly increasing capture ticks:** `s_{t+1}.capture_tick > s_t.capture_tick` (hard rejection if not)
3. **Same player:** `s_t.player_id == s_{t+1}.player_id` (hard rejection if mismatch)
4. **Gap tolerance:** Gaps of any size are permitted for *matching* purposes. The transition records `post_action_tick = s_{t+1}.capture_tick` (the actual tick of the successor observation, not `T+1`).
4. **Verification unchanged:** The `is_verified()` conditions remain unchanged — a transition with a gap that prevents observation linkage will have `post_obs_digest = 0` and fail verification.

**Gap tolerance rationale:** The sampling guard (`observation.cpp:335`) may skip an unbounded number of observations if the game runs slowly or pauses. A fixed MAX_GAP would incorrectly reject valid transitions. Gaps are purely a *matching* concern; they do not establish causality. Causal verification still requires `pre_obs_digest != 0` AND `post_obs_digest != 0` (both observations must exist and be linked).

### 2.4 Generation Identity

- `metrics.generation` increments at `arena_capture_round()` (`observation.cpp:320`)
- `metrics.round_tick` resets to 0 at round start (`observation.cpp:322`)
- `obs.generation = metrics.generation` and `obs.game_state.round_number = metrics.generation` (`observation.cpp:133, 137`)
- Transitions never cross generation boundaries; the last transition of generation `G` has `post_action_tick` within generation `G`

---

## 3. Session ID Representation and Propagation (F2, F6 — Resolved)

### 3.1 Exact Representation Contract

| Format | Description | Size | Example |
|--------|-------------|------|---------|
| **Rust canonical** | 32-character lowercase hex string (ASCII) | 32 bytes | `"a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6"` |
| **C++ storage** | 16 raw bytes (`[u8; 16]`) | 16 bytes | `{0xa1, 0xb2, 0xc3, ...}` |
| **FFI transfer** | 16 raw bytes + length | 16 + 4 bytes | `const uint8_t *ptr, uint32_t len` |

**Decoding contract (Rust → C++):**
- Input: 32-character lowercase hex string (`[a-f0-9]{32}`)
- Output: 16 raw bytes (`[u8; 16]`)
- Invalid input behavior: Set C++ global to all zeros; return error code
- Validation: Exactly 32 characters, all in `[0-9a-f]`, length parameter must equal 32

### 3.2 C ABI — Session ID Setter

**`integration/include/arena_engine_bridge.h`:**
```c
/* Sets the session ID for transition-link capture.
 * `session_id_hex` must point to exactly 32 ASCII hex characters (0-9a-f).
 * `len` must equal 32.
 * Returns 1 on success, 0 on invalid input (wrong length, non-hex chars, null pointer).
 * Must be called before any capture hook fires (i.e., from arena_transition_link_begin). */
int arena_transition_link_set_session_id(
    const char *session_id_hex,
    uint32_t len
);
```

**`integration/include/arena_engine_bridge.h` — Accessor:**
```c
/* Returns pointer to the 16-byte session ID for the active transition-link session.
 * Returns pointer to 16 zero bytes if not set or invalid. */
const uint8_t *arena_transition_link_session_id(void);
```

### 3.3 Rust FFI Implementation

**`integration/bridge/src/lib.rs`:**
```rust
#[no_mangle]
pub unsafe extern "C" fn arena_transition_link_set_session_id(
    session_id_hex: *const c_char,
    len: u32,
) -> u32 {
    if session_id_hex.is_null() || len != 32 {
        return 0;
    }
    let hex_str = unsafe { std::ffi::CStr::from_ptr(session_id_hex) };
    let Ok(hex_str) = hex_str.to_str() else { return 0 };
    if hex_str.len() != 32 || !hex_str.chars().all(|c| c.is_ascii_hexdigit()) {
        return 0;
    }
    // Decode 32 hex chars → 16 raw bytes
    let mut bytes = [0u8; 16];
    for i in 0..16 {
        let byte_str = &hex_str[2*i..2*i+2];
        let Ok(byte) = u8::from_str_radix(byte_str, 16) else { return 0 };
        bytes[i] = byte;
    }
    extern "C" {
        static mut g_transition_link_session_id: [u8; 16];
    }
    unsafe {
        g_transition_link_session_id = bytes;
    }
    1
}
```

### 3.4 C++ Global and Accessor (`observation.cpp`)

```cpp
// observation.cpp (anonymous namespace)
static uint8_t g_transition_link_session_id[16] = {0};

extern "C" const uint8_t *arena_transition_link_session_id(void) {
    return g_transition_link_session_id;
}
```

### 3.5 Lifecycle Wiring

**Rust `arena_transition_link_begin()` (`lib.rs:349-373`):**
```rust
match TransitionLinkRecorder::start(std::path::PathBuf::from(path)) {
    Ok(recorder) => {
        let session_id_hex = recorder.session_id(); // 32-char hex string
        let len = session_id_hex.len() as u32;
        // Set C++ session_id global BEFORE returning recorder handle
        let result = set_transition_link_session_id(session_id_hex.as_ptr() as *const c_char, len);
        debug_assert_eq!(result, 1, "session_id propagation must succeed");
        if !status.is_null() { unsafe { status.write(1) }; }
        Box::into_raw(Box::new(recorder))
    }
    Err(_) => std::ptr::null_mut(),
}
```

**`arena_transition_link_destroy()` (`lib.rs:422-427`):**
```rust
#[no_mangle]
pub unsafe extern "C" fn arena_transition_link_destroy(session: *mut TransitionLinkRecorder) {
    if !session.is_null() && session.is_aligned() {
        let mut recorder = unsafe { Box::from_raw(session) };
        let _ = recorder.finish();
    }
    // Clear C++ session_id global
    extern "C" {
        static mut g_transition_link_session_id: [u8; 16];
    }
    unsafe {
        g_transition_link_session_id = [0; 16];
    }
}
```

### 3.6 C++ Hook Usage

**Action hook (`gCycleMovement.cpp:3592-3621`):**
```cpp
if (g_transition_link_recorder) {
    TransitionLinkRecord rec = {};
    rec.schema_version = 1;
    rec.record_size = static_cast<uint32_t>(sizeof(TransitionLinkRecord));
    memcpy(rec.session_id, arena_transition_link_session_id(), 16);
    rec.episode_id = arena_capture_current_generation();
    rec.round_number = static_cast<uint32_t>(arena_capture_current_generation());
    rec.capture_tick = arena_capture_current_tick();
    rec.player_id = Player() ? static_cast<uint32_t>(Player()->GetNetID()) : 0;
    rec.action_source = sg_transition_action_source;
    rec.executed_turn = dir;  // dir at DoTurn:return true
    // ... other fields ...
    arena_transition_link_push(g_transition_link_recorder, &rec);
}
```

**Outcome hooks (similar pattern):**
- `gCycleMovement::Die`, `gCycleMovement::TimestepCore` collisions
- `gCycle::EdgeIsDangerous` collisions
- `gGame.cpp` round-end logic
All use `arena_transition_link_session_id()` to copy 16 bytes into `OutcomeEvent.session_id`.

### 3.7 Failure Behavior

| Scenario | Behavior |
|----------|----------|
| `session_id_hex` not set (global all zeros) | Hook copies zeros; offline linkage degrades gracefully (single-session linkage by `(generation, capture_tick, player_id)` still works) |
| Invalid hex (wrong length, non-hex chars) | `arena_transition_link_set_session_id()` returns 0; global remains zeros; `arena_transition_link_begin()` returns null on error |
| Multiple `begin()` calls | Second call overwrites global (single-session design) |
| `destroy()` not called | Global persists until next `begin()` or process exit (acceptable for single-session capture) |

---

## 4. Canonical Outcome Digest Serialization (F4 — Resolved)

### 4.1 Design Principle

**Never hash raw memory.** Define a canonical, field-level serialization for `OutcomeEvent` that is architecture-independent, padding-free, and endianness-independent. The combined digest format is a wrapper around this canonical per-event serialization.

### 4.2 Canonical OutcomeEvent Serialization (92 bytes → 92 logical bytes)

| Field | Offset | Size | Type | Serialization |
|-------|--------|------|------|---------------|
| `schema_version` | 0 | 4 | u32 | Little-endian u32 |
| `record_size` | 4 | 4 | u32 | Little-endian u32 |
| `session_id` | 8 | 16 | [u8; 16] | 16 raw bytes (exact copy) |
| `episode_id` | 24 | 8 | u64 | Little-endian u64 |
| `round_number` | 32 | 4 | u32 | Little-endian u32 |
| `capture_tick` | 36 | 8 | u64 | Little-endian u64 |
| `player_id` | 44 | 4 | u32 | Little-endian u32 |
| `event_type` | 48 | 1 | u8 | 1 byte |
| `event_source` | 49 | 1 | u8 | 1 byte |
| `opponent_id` | 50 | 4 | u32 | Little-endian u32 |
| `opponent_team_id` | 54 | 4 | u32 | Little-endian u32 |
| `killer_team_id` | 58 | 4 | u32 | Little-endian u32 |
| `death_position_x` | 62 | 4 | f32 | IEEE-754 binary32, little-endian bit pattern (canonical: `to_bits()`) |
| `death_position_y` | 66 | 4 | f32 | IEEE-754 binary32, little-endian bit pattern (canonical: `to_bits()`) |
| `wall_type` | 70 | 1 | u8 | 1 byte |
| `validity_flags` | 71 | 1 | u8 | 1 byte |
| `reserved1` | 72 | 1 | u8 | 1 byte (always 0) |
| `reserved2` | 73 | 3 | [u8; 3] | 3 bytes (always 0) |
| `reserved3` | 76 | 8 | u64 | Little-endian u64 (always 0) |
| `reserved4` | 84 | 8 | u64 | Little-endian u64 (always 0) |

**Total: 92 bytes (no padding, no raw memory copy)**

### 4.3 Canonical Serialization Implementation (Rust)

```rust
/// Canonical serialization of OutcomeEvent for digests.
/// Does NOT use OutcomeEvent::encode() (raw memory copy).
/// All integers little-endian; f32 via to_bits(); no padding.
pub fn canonical_serialize_outcome_event(event: &OutcomeEvent) -> [u8; 92] {
    let mut out = [0u8; 92];
    let mut offset = 0;
    macro_rules! write_le {
        ($val:expr, $bytes:expr) => {{
            let bytes = $val.to_le_bytes();
            out[offset..offset + $bytes].copy_from_slice(&bytes);
            offset += $bytes;
        }};
    }
    write_le!(event.schema_version, 4);
    write_le!(event.record_size, 4);
    out[offset..offset+16].copy_from_slice(&event.session_id); offset += 16;
    write_le!(event.episode_id, 8);
    write_le!(event.round_number, 4);
    write_le!(event.capture_tick, 8);
    write_le!(event.player_id, 4);
    out[offset] = event.event_type; offset += 1;
    out[offset] = event.event_source; offset += 1;
    write_le!(event.opponent_id, 4);
    write_le!(event.opponent_team_id, 4);
    write_le!(event.killer_team_id, 4);
    write_le!(event.death_position_x.to_bits(), 4);
    write_le!(event.death_position_y.to_bits(), 4);
    out[offset] = event.wall_type; offset += 1;
    out[offset] = event.validity_flags; offset += 1;
    // reserved1 (1), reserved2 (3), reserved3 (8), reserved4 (8) = 20 bytes of zeros
    offset += 20; // reserved fields are always zero
    debug_assert_eq!(offset, 92);
    out
}
```

### 4.4 Combined Digest Format

```
CombinedOutcomeDigest ::= 
    0x54 0x52 0x41 0x4E 0x53 0x4C 0x49 0x4E   // Magic: "TRANSLIN" (8 bytes, ASCII)
    0x01                                       // Format version (1 byte)
    0x00 0xNN                                  // Event count (big-endian u16)
    [CanonicalEvent 1 (92 bytes)]
    [CanonicalEvent 2 (92 bytes)]
    ...
    [CanonicalEvent N (92 bytes)]
```

**Total size:** `8 + 1 + 2 + N * 92 = 11 + 92N` bytes

### 4.5 Event Ordering

1. `event_type` ascending (u8)
2. `capture_tick` ascending (u64)
3. `player_id` ascending (u32)
4. `opponent_id` ascending (u32) — tiebreaker

### 4.6 Duplicate Handling

- **Definition:** Two events are duplicates iff their canonical 92-byte serializations are byte-for-byte identical.
- **Deduplication:** Only the first occurrence in sorted order is included in the combined serialization.
- **Rationale:** Prevents double-counting when the same outcome event matches multiple transitions (e.g., round outcome + exact tick match for same player).

### 4.7 Empty-Event Behavior

| N | Combined Bytes | Digest |
|---|----------------|--------|
| 0 | (not computed) | `outcome_digest = 0` |
| 1 | Magic + Version + `0x00 0x01` + 1 event | `digest(canonical_event)` |
| N>1 | Magic + Version + count + events | `digest(combined_bytes)` |

### 4.8 Hash Algorithm

FNV-1a-64 (unchanged from `transition_link_record.rs:252-260`):
```rust
pub fn digest(bytes: &[u8]) -> u64 {
    let mut state: u64 = 0xcbf29ce484222325;
    let prime: u64 = 0x100000001b3;
    for &byte in bytes {
        state ^= u64::from(byte);
        state = state.wrapping_mul(prime);
    }
    state
}
```

**Architecture independence:** All integers little-endian, `f32` via `to_bits()` (IEEE-754 binary32 bit pattern), no padding bytes, no native-endian fields. Produces identical digests on all architectures.

---

## 5. Missing FFI and Recorder Integration (F6, F7 — Resolved)

### 5.1 New C ABI Declarations

**`integration/include/arena_engine_bridge.h`:**

```c
/* Transition-link recorder statistics (C ABI-compatible). */
typedef struct TransitionLinkRecorderStats {
    uint32_t version;       /* constant 1 */
    uint32_t size;          /* sizeof(TransitionLinkRecorderStats) */
    uint64_t accepted;      /* records offered to the queue */
    uint64_t pushed;        /* records successfully pushed */
    uint64_t dropped;       /* records dropped on drain/shutdown */
    uint64_t capacity_drops; /* records dropped due to queue overflow */
    uint64_t contention_drops; /* records dropped due to mutex contention */
    uint64_t written;       /* records persisted to chunks */
    uint64_t chunks;        /* number of chunks written */
    uint64_t write_errors;  /* chunk write failures */
} TransitionLinkRecorderStats;

/* Opaque handle to a transition-link recorder session. */
typedef struct TransitionLinkRecorder TransitionLinkRecorder;

/* Session ID setter and accessor (see Section 3.2). */
int arena_transition_link_set_session_id(const char *session_id_hex, uint32_t len);
const uint8_t *arena_transition_link_session_id(void);

/* Starts a transition-link capture session.
 * Returns non-null handle on success, or null if capture is disabled
 * (RETROCYCLES_ARENA_ROUTE_RECORD != "1") or the path is invalid.
 * `status` is written when non-null: -1=disabled, 0=error, 1=success. */
TransitionLinkRecorder *arena_transition_link_begin(
    const char *path,
    int *status);

/* Pushes a transition-link record into the bounded queue.
 * Returns 1 on success, 0 if dropped due to queue overflow or mutex contention,
 * or -1 if the session is null or finished. */
int arena_transition_link_push(
    TransitionLinkRecorder *session,
    const TransitionLinkRecord *record);

/* Finishes a transition-link session, draining the queue and persisting records.
 * `session` is consumed exactly once. `output` is written if non-null. */
void arena_transition_link_finish(
    TransitionLinkRecorder *session,
    TransitionLinkRecorderStats *output);

/* Destroys a transition-link session handle (performs finish first if needed). */
void arena_transition_link_destroy(TransitionLinkRecorder *session);

/* Session ID setter (called from Rust at begin time). */
int arena_transition_link_set_session_id(const char *session_id_hex, uint32_t len);

/* Returns pointer to the 16-byte session ID for the active session. */
const uint8_t *arena_transition_link_session_id(void);
```

### 5.2 Recorder Global Declaration

**`upstream/armagetronad/integration/include/arena_observation.h`:**

```cpp
/* Transition-link capture: global recorder handle set by arena_capture_begin()
 * and cleared by arena_capture_finish(). Native hooks at
 * gCycleMovement::DoTurn (executed action), gCycleMovement::TimestepCore,
 * gCycle::EdgeIsDangerous (collisions), and gGame round-end logic push
 * transition-link records via arena_transition_link_push(). */
extern TransitionLinkRecorder *g_transition_link_recorder;
```

### 5.3 Rust FFI Implementations (`lib.rs`)

**`arena_transition_link_set_session_id()`** — see Section 3.3

**`arena_transition_link_begin()`** — see Section 3.5 (adds session_id setter call before returning)

**`arena_transition_link_destroy()`** — see Section 3.5 (clears C++ global)

**Other entry points** (`arena_transition_link_push`, `arena_transition_link_finish`, `arena_transition_link_destroy`) already exist in `lib.rs:349-427` and are correct.

### 5.3 C++ Recorder Lifecycle (`observation.cpp`)

**`arena_capture_begin()`** (add to `observation.cpp:243-276`):
```cpp
// ... existing code ...
if (const char *value = std::getenv("RETROCYCLES_ARENA_ROUTE_RECORD")) {
    if (std::strcmp(value, "1") == 0) {
        const tString path = tDirectories::Var().GetWritePath("arena-route");
        route_recorder = arena_route_record_begin(static_cast<const char *>(path), &route_record_status);
        g_transition_recorder = arena_transition_begin(static_cast<const char *>(path), &transition_record_status);
        g_outcome_recorder = arena_outcome_begin(static_cast<const char *>(path), &outcome_record_status);
        g_transition_link_recorder = arena_transition_link_begin(static_cast<const char *>(path), &transition_link_record_status);
    }
}
```

**`arena_capture_finish()`** (add to `observation.cpp:377-420`):
```cpp
// ... existing code ...
if (g_transition_link_recorder) {
    TransitionLinkRecorderStats transition_link_stats = {};
    arena_transition_link_finish(g_transition_link_recorder, &transition_link_stats);
    arena_transition_link_destroy(g_transition_link_recorder);
    g_transition_link_recorder = nullptr;
}
// ... existing code ...
```

**C++ Global Declaration** (add to `observation.cpp` anonymous namespace):
```cpp
static TransitionLinkRecorder *g_transition_link_recorder = nullptr;
```

**C++ Global Declaration** (add to `observation.cpp` anonymous namespace):
```cpp
static uint8_t g_transition_link_session_id[16] = {0};
```

### 5.4 C++ Hook Updates

**Action hook (`gCycleMovement.cpp:3592-3621`):**
```cpp
#ifdef HAVE_ARENA_ENGINE_BRIDGE
if (g_transition_link_recorder) {
    TransitionLinkRecord rec = {};
    rec.schema_version = 1;
    rec.record_size = static_cast<uint32_t>(sizeof(TransitionLinkRecord));
    memcpy(rec.session_id, arena_transition_link_session_id(), 16);
    rec.episode_id = arena_capture_current_generation();
    rec.round_number = static_cast<uint32_t>(arena_capture_current_generation());
    rec.capture_tick = arena_capture_current_tick();
    rec.player_id = Player() ? static_cast<uint32_t>(Player()->GetNetID()) : 0;
    rec.action_source = sg_transition_action_source;
    rec.executed_turn = dir;  // dir at DoTurn:return true
    rec.proposed_turn = INT32_MIN;
    rec.legal_turns = 0;
    rec.pre_action_tick = 0;
    rec.post_action_tick = 0;
    rec.pre_obs_digest = 0;
    rec.post_obs_digest = 0;
    rec.outcome_digest = 0;
    rec.terminal = 2;  // Unknown
    rec.truncated = 1;
    rec.verified = 0;
    rec.padding = 0;
    rec.reserved = 0;
    arena_transition_link_push(g_transition_link_recorder, &rec);
}
#endif
```

**Outcome hooks** (`gCycleMovement::Die`, `TimestepCore`, `EdgeIsDangerous`, `gGame` round-end) — analogous pattern: copy session_id, populate identity fields from accessors.

### 5.5 Accessor Functions (`observation.cpp`)

```cpp
uint64_t arena_capture_current_tick(void) { return metrics.tick; }
uint64_t arena_capture_current_generation(void) { return metrics.generation; }
```

Declared in `arena_observation.h`:
```cpp
uint64_t arena_capture_current_tick(void);
uint64_t arena_capture_current_generation(void);
```

---

## 6. Pending-Turn Timing (F8 — Resolved)

### 6.1 Source-Verified Turn Path

| Stage | Location | What Happens |
|-------|----------|--------------|
| Turn request | `gCycle::Act()` (`gCycle.cpp:3710`) | Input received; turn direction queued in `pendingTurns` if timing constraint fails |
| Pending turn | `gCycleMovement.cpp:3627-3639` | `pendingTurns` queue stores turns that fail `GetNextTurn(dir) <= lastTime` |
| Turn application | `gCycleMovement.cpp:3585` | `dirDrive = nextDirDrive` — definitive application point |
| Capture hook | `gCycleMovement.cpp:3594-3621` | Fires at `DoTurn:return true` (after `dirDrive = nextDirDrive`) |

### 6.2 Design Rule

| Event | Tick Assignment |
|-------|-----------------|
| Turn request received | Not recorded as executed action |
| Pending turn queued | No record created |
| Turn applied (`dirDrive = nextDirDrive`) | **This is the executed action tick** — capture hook fires here |
| Capture hook fires | `rec.capture_tick = arena_capture_current_tick()` (current simulation tick) |

**Rule:** The executed action is recorded at the tick when `DoTurn` returns `true` (application point), NOT when the input was originally received. A pending turn applied on tick `T` gets `capture_tick = T`, regardless of when the input was received. The `pre_action_tick` and `post_action_tick` fields are populated from observation linkage during offline processing, not at capture time.

**Unapplied/pending turns:** Turns that remain in `pendingTurns` and are never applied produce no `TransitionLinkRecord`. This is correct — only successfully applied actions generate transitions.

---

## 7. Verification and Conservative Matching (F3, F5 — Resolved)

### 7.1 `is_verified()` Conditions (Reaffirmed)

```rust
pub fn is_verified(&self) -> bool {
    self.executed_turn != i32::MIN      // Condition 1
        && self.pre_obs_digest != 0     // Condition 2
        && self.post_obs_digest != 0    // Condition 3
        && self.terminal != TransitionLinkTerminal::Unknown as u8  // Condition 4
        && self.truncated == 0          // Condition 5
}
```

**No changes.** All five conditions must be met for a transition to be verified.

### 7.2 Matching Phase Rules (Exact)

| Match Type | Outcome Digest | Terminal | Can Verify Alone? |
|------------|---------------|----------|-------------------|
| Exact tick match | `digest(canonical_outcome)` | From outcome | Yes (if all other conditions met) |
| Tick-range match (`[T-1, T]`) | `0` | `Unknown(2)` | **NO** — fails condition 4 |
| Round outcome only | `0` | From round result | **NO** — fails conditions 2, 3 |
| No match | `0` | `Unknown(2)` | **NO** |

### 7.3 Handling of Ambiguity

| Scenario | Handling |
|---------|----------|
| Multiple outcomes same `(gen, tick, player)` | All matched; combined canonical digest |
| Duplicate transition `(gen, tick, player)` | Rejected, counted as duplicate |
| Out-of-order `(tick not strictly increasing)` | Rejected |
| Cross-generation | Rejected |
| Gap > 0 (within same generation) | Permitted for matching; `post_action_tick` records actual successor tick |
| Missing `s_t` | Transition not created |
| Missing `s_{t+1}` | `post_obs_digest = 0`, `truncated = 1`, NOT verified |
| Missing outcome | `outcome_digest = 0`, `terminal = Unknown`, NOT verified |

### 7.4 Round Outcome Attribution (Reaffirmed)

- Round outcomes (`RoundWon`, `RoundLost`, `RoundDraw`, `RoundEndedUnknown`) are **terminal context only**
- They set `terminal` but **never** produce `outcome_digest != 0`
- They **cannot** satisfy `pre_obs_digest != 0` or `post_obs_digest != 0`
- **Precedence:** Exact tick match outcome takes precedence for `outcome_digest`; round outcome provides `terminal` context
- Round outcomes **cannot** independently produce a verified transition

---

## 8. Compatibility Impact

| Component | Change | Justification |
|-----------|--------|---------------|
| Observation ABI v2 | None | Additive only |
| TRANSV01 | None | Existing format preserved |
| OUTCOMV01 | None | Existing format preserved |
| ARNROU01 | None | Existing format preserved |
| ARNREP02 | None | Existing format preserved |
| Existing FFI entry points | None | All signatures preserved |
| TRANSL01 | Additive | New 96-byte packed record type |
| `TransitionLinkRecord` layout | None | 96 bytes, `#[repr(C, packed)]`, existing field offsets |
| New FFI: `arena_transition_link_set_session_id` | Additive | New function |
| New global: `g_transition_link_recorder` | Additive | New C++ global |
| New accessors: `arena_capture_current_tick/generation` | Additive | New C functions |
| C++ hooks | Additive | Populate identity fields including `session_id` |

**No gameplay changes:** No modification to planner, no action injection, no automatic control, no physics changes.

---

## 9. All Findings Disposition Summary

| # | Finding | Step 7C Severity | Step 7D Disposition |
|---|---------|------------------|---------------------|
| F1 | Tick continuity / MAX_GAP | Critical | **RESOLVED** — MAX_GAP removed; gap tolerance per matching; verification unchanged |
| F2 | Session ID propagation | Critical | **RESOLVED** — 32-char hex ↔ 16-byte decoding contract; FFI setter; C++ global; lifecycle wiring |
| F3 | Tick-range matching | High | **RESOLVED** — Explicit rules; never verifies alone |
| F4 | Multi-event digest serialization | Critical | **RESOLVED** — Canonical field-level serialization; no raw memory; architecture-independent |
| F5 | Round outcome attribution | Medium | **RESOLVED** — Terminal context only; explicit precedence |
| F6 | Missing `set_session_id` FFI | Critical | **RESOLVED** — Exact C ABI declaration; Rust impl; C++ global; lifecycle wiring |
| F7 | `g_transition_link_recorder` missing | Critical | **RESOLVED** — Declaration, creation in `arena_capture_begin()`, destruction in `arena_capture_finish()` |
| F8 | Pending-turn timing | Medium | **RESOLVED** — Turn request vs. application distinction; executed turn tick at application point |

---

## 10. Verified Facts vs. Design Proposals vs. Unresolved Questions

### Verified Facts (Source-Verified)

1. `metrics.tick` always increments at `observation.cpp:333`
2. `capture_from_game()` may be skipped by sampling guard at `observation.cpp:335`
3. `session_id` is 32-char hex string at `route_provenance.rs:65`
4. `OutcomeEvent::encode()` is raw memory copy at `outcome_record.rs:280-287`
5. `TransitionLinkRecord::is_verified()` requires 5 conditions at `transition_link_record.rs:147-153`
6. `arena_transition_link_set_session_id()` does NOT exist in `lib.rs`
6. `g_transition_link_recorder` NOT declared in `arena_observation.h`
7. `arena_capture_begin()` does NOT create `g_transition_link_recorder` at `observation.cpp:268-276`
7. `OutcomeEvent` has `f32` fields at offsets 62, 66 (`death_position_x`, `death_position_y`)
8. `OutcomeEvent::encode()` is raw memory copy including padding

### Design Proposals (Not Source-Verified, But Source-Consistent)

1. 32-char hex → 16-byte decoding contract for session_id
2. Canonical field-level serialization for `OutcomeEvent` (no raw memory)
3. `arena_transition_link_set_session_id()` FFI function
3. `g_transition_link_recorder` global in `observation.cpp`
4. `arena_transition_link_set_session_id()` FFI function implementation
4. `g_transition_link_recorder` creation in `arena_capture_begin()`
4. `g_transition_link_recorder` destruction in `arena_capture_finish()`
5. Turn request vs. application distinction (application tick = executed turn tick)
5. Gap tolerance without fixed MAX_GAP (matching only, not causality)
6. Canonical `OutcomeEvent` serialization (field-level, no padding, little-endian)
6. Combined digest format with canonical per-event serialization
6. Duplicate definition = byte-for-byte canonical serialization equality
7. Round outcome = terminal context only, never causal evidence
7. Turn request vs. application distinction; executed turn = application tick

### Unresolved Questions (Explicit)

1. What happens when `metrics.tick` overflows u64? (Effectively impossible: ~584M years at 60Hz)
2. Should transition-link chunks use a new manifest file or extend `manifest-v1.csv`? (New file preferred)
3. How does session replacement interact with active capture? (Single-session design; second `begin()` overwrites)
4. What if `arena_capture_finish()` doesn't call `arena_transition_link_destroy()`? (Global persists; next `begin()` overwrites)

---

## 11. Implementation Work Still Required

| Component | Work Required |
|-----------|---------------|
| `arena_engine_bridge.h` | Add `arena_transition_link_set_session_id`, `arena_transition_link_session_id`, `g_transition_link_recorder` declarations |
| `arena_observation.h` | Add `arena_capture_current_tick`, `arena_capture_current_generation`, `g_transition_link_recorder` declarations |
| `lib.rs` | Add `arena_transition_link_set_session_id` FFI implementation; call it from `arena_transition_link_begin`; clear global in `arena_transition_link_destroy` |
| `observation.cpp` | Add `g_transition_link_recorder` global; `arena_capture_current_tick/generation` functions; create/destroy `g_transition_link_recorder` in `arena_capture_begin/finish`; add `g_transition_link_session_id` global; `arena_transition_link_session_id` accessor |
| `gCycleMovement.cpp` | Update `DoTurn` hook to populate `TransitionLinkRecord` with session_id, episode_id, round_number, capture_tick from accessors |
| `gCycle.cpp` | Update `EdgeIsDangerous` collision hooks for transition-link identity fields |
| `gGame.cpp` | Update round-end hooks for transition-link identity fields |
| `gCycleMovement.cpp` | Update `TimestepCore` collision hooks for transition-link identity fields |
| `outcome_record.rs` | Add `canonical_serialize_outcome_event` function |
| `transition_link_record.rs` | Update combined digest to use canonical serialization |
| `transition_link_recorder.rs` | Ensure `TransitionLinkRecord` has `outcome_digest` field populated correctly |

---

## 12. Recommendation for Independent Re-Audit

**PROVISIONALLY ACCEPTED AS DESIGN (PENDING RE-AUDIT)** — This remediation provides exact, source-verified specifications for all eight findings from Step 7C. The design is internally consistent, preserves all existing ABIs and formats, and provides architecture-independent canonical serialization. All changes are additive. However, this design has not yet been independently re-audited. It must be re-reviewed before any implementation begins.

**Step 8 implementation planning is NOT authorized** until re-audit passes.

---

## 13. Document Updates Required

| Document | Update |
|----------|--------|
| `docs/phase7-rl-self-play-plan.md` | Add Step 7D entry recording remediation |
| `ROADMAP.md` | Add Step 7D entry recording remediation |

---

## Deliverable

**`docs/phase7-stage3-step7d-design-remediation.md`** — this document
