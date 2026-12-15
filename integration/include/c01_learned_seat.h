#ifndef RETROCYCLES_C01_LEARNED_SEAT_H
#define RETROCYCLES_C01_LEARNED_SEAT_H

// C++ side of the learned steering seat. The seat lives in the bridge library
// (learned_seat.rs): its `arena_learned_seat_*` C ABI is declared here verbatim
// so the native build links against the same contract the Python host tests.
//
// Wiring: when the steering mode asks for the policy (learned or auto), the
// client opens the seat at session start, asks it for every steering decision,
// and closes it when the session ends. Only a decision the seat reports as
// learned steers the cycle; any fallback hands the frame back to the
// deterministic planner ABI so guest behaviour never changes underneath a
// failed or absent policy. Policy blob: RETROCYCLES_ARENA_MODEL names the
// learned-weights file; when unset or unreadable the seat opens without weights
// and every decision falls back to the planner, so the capture still steers.
// RETROCYCLES_ARENA_SEAT_MODE selects planner/learned/auto. Every check is
// recorded so capture evidence shows exactly which code steered.

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Status codes, mirror of learned_seat.rs ARENA_LEARNED_*.
enum {
    kArenaLearnedOk = 0,
    kArenaLearnedBadArgument = 1,
    kArenaLearnedBadConfig = 2,
    kArenaLearnedNoModel = 3,
};

// Seat modes, mirror of learned_seat.rs Mode.
enum {
    kArenaLearnedModePlanner = 0,
    kArenaLearnedModeLearned = 1,
    kArenaLearnedModeAuto = 2,
};

// Fallback reasons, mirror of learned_seat.rs Fallback::code().
enum {
    kArenaLearnedFallbackNone = 0,
    kArenaLearnedFallbackLoadFailed = 1,
    kArenaLearnedFallbackAbiVersion = 2,
    kArenaLearnedFallbackNoLocalPlayer = 3,
    kArenaLearnedFallbackDegenerateHeading = 4,
    kArenaLearnedFallbackNonFiniteObservation = 5,
    kArenaLearnedFallbackWrongObservationDim = 6,
    kArenaLearnedFallbackNonFiniteOutput = 7,
    kArenaLearnedFallbackPlannerUnavailable = 8,
};

// Decision sources, mirror of learned_seat.rs Source::code().
enum {
    kArenaLearnedSourcePlanner = 1,
    kArenaLearnedSourceLearned = 2,
};

typedef struct ArenaLearnedSeatConfig {
    uint32_t version;  // must be 1
    uint32_t size;     // sizeof(ArenaLearnedSeatConfig)
    uint32_t mode;     // kArenaLearnedMode*
    uint32_t reserved;
} ArenaLearnedSeatConfig;

typedef struct ArenaLearnedDecision {
    int8_t turn;      // -1 left, 0 straight, +1 right
    uint8_t source;   // kArenaLearnedSource*
    uint8_t action;   // argmax action index when has_action
    uint8_t has_action;
    uint32_t reason;  // kArenaLearnedFallback*, 0 when none
    double next_decision_time;
} ArenaLearnedDecision;

typedef struct ArenaLearnedSeatStats {
    uint64_t decisions;
    uint64_t learned;
    uint64_t planner;
    uint64_t encode_failures;
    uint64_t inference_failures;
    uint64_t load_failures;
    uint32_t last_fallback;
    uint32_t mode;
} ArenaLearnedSeatStats;

typedef struct ArenaLearnedSeat ArenaLearnedSeat;  // opaque bridge-side seat

uint32_t arena_learned_seat_open(const uint8_t *blob, size_t len,
                                 const ArenaLearnedSeatConfig *config,
                                 ArenaLearnedSeat **out);
uint32_t arena_learned_seat_decide(ArenaLearnedSeat *seat,
                                   const void *observation,
                                   double simulation_time,
                                   ArenaLearnedDecision *out);
uint32_t arena_learned_seat_stats(const ArenaLearnedSeat *seat,
                                  ArenaLearnedSeatStats *out);
uint32_t arena_learned_seat_set_mode(ArenaLearnedSeat *seat, uint32_t mode);
void arena_learned_seat_close(ArenaLearnedSeat *seat);

// Capture-seam telemetry, defined by the client's capture translation unit
// (integration/bridge/src/observation.cpp) on top of the seat above. Turn
// counters restart at every capture round; the seat survives the round.
void arena_capture_c01_learned_reset(void);
uint32_t arena_capture_c01_learned_open_status(void);
uint32_t arena_capture_c01_learned_mode(void);
uint64_t arena_capture_c01_learned_turns(void);
uint64_t arena_capture_c01_planner_turns(void);
int arena_capture_c01_learned_active(void);
uint64_t arena_capture_c01_learned_decisions(void);
uint64_t arena_capture_c01_learned_failures(void);
uint32_t arena_capture_c01_learned_last_fallback(void);
uint32_t arena_capture_c01_learned_last_status(void);
int arena_capture_c01_learned_faulted(void);
int arena_capture_c01_learned_set_mode(uint32_t mode);

#ifdef __cplusplus
}  // extern "C"
#endif

#ifdef __cplusplus
#include <cstring>

namespace arena_c01 {

// The config version the bridge accepts; learned_seat.rs rejects anything else.
static const uint32_t kLearnedSeatConfigVersion = 1;

// Turns a learned action index into the same -1/0/+1 turn the planner ABI
// emits. The policy's action indices map onto turns through the training
// layout ACTION_TO_TURN = (straight, left, right) with TURN_LEFT = -1 and
// TURN_RIGHT = +1, so index 1 is a left turn and index 2 a right turn.
inline int8_t learned_action_to_turn(uint8_t action) {
    switch (action) {
    case 1: return -1;  // left
    case 2: return 1;   // right
    default: return 0;  // straight, including any unknown index
    }
}

// A seat decision steers the cycle only when it asks for a turn. Turning left
// and right are the only actions that move the cycle; straight keeps the
// current heading and is not re-issued.
inline bool seat_turn_acts(int turn) { return turn != 0; }

// RETROCYCLES_ARENA_SEAT_MODE. Unset, empty or unknown keeps auto, the mode the
// capture pipeline ships with: the policy steers when its weights load and the
// planner steers otherwise. "planner"/"off"/"0" disables the policy; a capture
// that must not be steered by the learned code sets it.
inline uint32_t seat_mode_from_env(const char *value) {
    if (value == 0 || *value == '\0') return kArenaLearnedModeAuto;
    if (std::strcmp(value, "planner") == 0 || std::strcmp(value, "off") == 0 ||
        std::strcmp(value, "0") == 0) {
        return kArenaLearnedModePlanner;
    }
    if (std::strcmp(value, "learned") == 0 || std::strcmp(value, "on") == 0 ||
        std::strcmp(value, "1") == 0) {
        return kArenaLearnedModeLearned;
    }
    return kArenaLearnedModeAuto;
}

inline const char *seat_mode_name(uint32_t mode) {
    switch (mode) {
    case kArenaLearnedModePlanner: return "planner";
    case kArenaLearnedModeLearned: return "learned";
    case kArenaLearnedModeAuto: return "auto";
    default: return "unknown";
    }
}

inline const char *fallback_name(uint32_t reason) {
    switch (reason) {
    case kArenaLearnedFallbackNone: return "none";
    case kArenaLearnedFallbackLoadFailed: return "load-failed";
    case kArenaLearnedFallbackAbiVersion: return "abi-version";
    case kArenaLearnedFallbackNoLocalPlayer: return "no-local-player";
    case kArenaLearnedFallbackDegenerateHeading: return "degenerate-heading";
    case kArenaLearnedFallbackNonFiniteObservation: return "non-finite-observation";
    case kArenaLearnedFallbackWrongObservationDim: return "wrong-observation-dim";
    case kArenaLearnedFallbackNonFiniteOutput: return "non-finite-output";
    case kArenaLearnedFallbackPlannerUnavailable: return "planner-unavailable";
    default: return "unknown";
    }
}

inline bool seat_mode_valid(uint32_t mode) {
    return mode == kArenaLearnedModePlanner || mode == kArenaLearnedModeLearned ||
           mode == kArenaLearnedModeAuto;
}

// One seat per capture window. The window owns exactly one open seat: opening
// twice keeps the first seat, closing twice closes once, and resetting the
// counters between rounds keeps the seat warm so a round boundary does not
// reload the policy. Every call is counted so capture evidence can show which
// code steered, and a fault anywhere leaves `active()` false or
// `wants_learned()` false, which puts the deterministic planner back in charge.
struct SeatWindow {
    ArenaLearnedSeat *seat;
    uint32_t mode;           // requested kArenaLearnedMode*
    uint32_t open_status;    // kArenaLearnedOk when the seat is active
    bool attempted;          // an open has been attempted for this window
    uint64_t decisions;      // seat decisions answered
    uint64_t learned_decisions;  // decisions the policy produced
    uint64_t planner_decisions;  // decisions the seat handed to its planner
    uint64_t failures;       // decide() calls that could not answer
    uint32_t last_fallback;  // last kArenaLearnedFallback* the seat reported
    uint32_t last_status;    // last kArenaLearned* status decide() returned
    uint32_t consecutive_failures;
    bool faulted;            // the seat reported a caller/ABI fault; stop asking

    SeatWindow()
        : seat(0),
          mode(kArenaLearnedModeAuto),
          open_status(kArenaLearnedOk),
          attempted(false),
          decisions(0),
          learned_decisions(0),
          planner_decisions(0),
          failures(0),
          last_fallback(kArenaLearnedFallbackNone),
          last_status(kArenaLearnedOk),
          consecutive_failures(0),
          faulted(false) {}

    bool active() const { return seat != 0; }

    // True when the policy may steer right now: a seat is open, the mode allows
    // it, and the seat has not reported a caller-side fault.
    bool wants_learned() const { return seat != 0 && !faulted && mode != kArenaLearnedModePlanner; }

    // Opens the seat once per window. `blob`/`len` may be empty: the bridge then
    // falls back to its embedded fixture weights, and a policy that still
    // refuses to load leaves the window inactive with `open_status` explaining
    // why. Returns the status of the first attempt; later calls are no-ops.
    uint32_t open(const uint8_t *blob, size_t len) {
        if (attempted) return open_status;
        attempted = true;
        ArenaLearnedSeatConfig config;
        config.version = kLearnedSeatConfigVersion;
        config.size = static_cast<uint32_t>(sizeof(ArenaLearnedSeatConfig));
        config.mode = seat_mode_valid(mode) ? mode
                                            : static_cast<uint32_t>(kArenaLearnedModeAuto);
        config.reserved = 0;
        ArenaLearnedSeat *opened = 0;
        open_status = arena_learned_seat_open(blob, len, &config, &opened);
        seat = (open_status == kArenaLearnedOk) ? opened : 0;
        if (seat == 0 && open_status == kArenaLearnedOk) {
            // A status of OK without a seat is a contract violation, not a
            // usable seat: treat it as a fault so nothing dereferences it.
            open_status = kArenaLearnedBadArgument;
            faulted = true;
        } else {
            faulted = false;
            last_status = kArenaLearnedOk;
            consecutive_failures = 0;
        }
        return open_status;
    }

    // Asks the seat for this frame. False means the caller must use the planner
    // path: no seat, a status-level fault, or a decision that is not the
    // policy's. `out` is cleared first so a failed call cannot leak an earlier
    // frame's turn into the game.
    bool decide(const void *observation, double simulation_time,
                ArenaLearnedDecision *out) {
        if (out) *out = ArenaLearnedDecision();
        if (seat == 0 || faulted) {
            ++failures;
            return false;
        }
        ArenaLearnedDecision decision = ArenaLearnedDecision();
        const uint32_t status =
            arena_learned_seat_decide(seat, observation, simulation_time, &decision);
        last_status = status;
        if (status != kArenaLearnedOk) {
            ++failures;
            ++consecutive_failures;
            // A bad argument or config means the client and the bridge disagree
            // about the ABI. Asking again every frame cannot fix that: latch the
            // fault so the planner steers for the rest of the session and the
            // capture evidence shows why, instead of retrying silently.
            if (status == kArenaLearnedBadArgument || status == kArenaLearnedBadConfig)
                faulted = true;
            return false;
        }
        ++decisions;
        consecutive_failures = 0;
        if (decision.source == kArenaLearnedSourceLearned) {
            ++learned_decisions;
        } else {
            ++planner_decisions;
            if (decision.reason != kArenaLearnedFallbackNone) last_fallback = decision.reason;
        }
        if (out) *out = decision;
        return true;
    }

    // Runtime enable/disable. The mode only changes when the bridge accepts it,
    // so a policy that cannot load in learned mode leaves the previous mode in
    // force instead of half-switching the seam.
    uint32_t set_mode(uint32_t requested) {
        if (!seat_mode_valid(requested)) return kArenaLearnedBadConfig;
        if (seat != 0) {
            const uint32_t status = arena_learned_seat_set_mode(seat, requested);
            if (status != kArenaLearnedOk) return status;
        } else if (attempted && requested == kArenaLearnedModeLearned) {
            return kArenaLearnedNoModel;
        }
        mode = requested;
        return kArenaLearnedOk;
    }

    bool stats(ArenaLearnedSeatStats *out) const {
        if (seat == 0 || out == 0) return false;
        return arena_learned_seat_stats(seat, out) == kArenaLearnedOk;
    }

    // Round boundary: counters restart, the seat stays open. A latched ABI fault
    // is not cleared here: a new round cannot repair a mismatched bridge.
    void reset_window() {
        decisions = learned_decisions = planner_decisions = failures = 0;
        last_fallback = kArenaLearnedFallbackNone;
        consecutive_failures = 0;
    }

    // Session end. The window can be opened again afterwards.
    void close() {
        if (seat != 0) arena_learned_seat_close(seat);
        seat = 0;
        attempted = false;
        open_status = kArenaLearnedOk;
        faulted = false;
        last_status = kArenaLearnedOk;
        reset_window();
    }
};

}  // namespace arena_c01
#endif

#endif  // RETROCYCLES_C01_LEARNED_SEAT_H
