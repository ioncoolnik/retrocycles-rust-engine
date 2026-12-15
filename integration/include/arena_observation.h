#ifndef RETROCYCLES_ARENA_OBSERVATION_H
#define RETROCYCLES_ARENA_OBSERVATION_H

#include "arena_engine_bridge.h"
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

enum { ARENA_OBSERVATION_ABI_VERSION = 2 };

typedef struct ArenaWallSegment {
    ArenaCoord start;
    ArenaCoord end;
    float height;
    uint32_t obstacle;
    uint32_t owner_id;
    uint32_t team_id;
    uint64_t creation_tick;
    uint64_t segment_id;
} ArenaWallSegment;

typedef struct ArenaPlayerState {
    uint32_t player_id;
    uint32_t team_id;
    ArenaCoord position;
    ArenaCoord direction;
    float speed;
    uint32_t face_index;
    uint32_t flags;
    uint32_t round_number;
    uint64_t last_turn_tick;
    uint64_t reserved[3];
} ArenaPlayerState;

typedef struct ArenaBounds {
    ArenaCoord min;
    ArenaCoord max;
} ArenaBounds;

typedef struct ArenaGameState {
    uint32_t round_number;
    uint64_t round_tick;
    uint32_t game_mode;
    uint32_t alive_players;
    uint32_t total_players;
    float arena_area;
    uint64_t reserved[4];
} ArenaGameState;

typedef struct ArenaObservation {
    uint32_t abi_version;
    uint64_t generation;
    uint64_t capture_tick;
    ArenaBounds bounds;
    ArenaGameState game_state;
    const ArenaWallSegment* walls;
    size_t wall_count;
    const ArenaPlayerState* players;
    size_t player_count;
    uint64_t reserved[4];
} ArenaObservation;

/* Returns the ABI version this library was compiled against. */
uint32_t arena_observation_version(void);

typedef struct ArenaCaptureSummary {
    uint32_t walls, trails, players, alive;
    double player_x_sum, player_y_sum;
} ArenaCaptureSummary;

typedef struct ArenaShadowSession ArenaShadowSession;
typedef struct ArenaShadowProbes {
    uint32_t version, size;
    float horizon;
    ArenaCoord headings[3];
    float exits[3][3];
    struct { float distance; uint32_t hit; } sensors[3];
    float next_turn[2];
} ArenaShadowProbes;
ArenaShadowSession *arena_shadow_begin(void);
ArenaShadowSession *arena_shadow_begin_replay(const char *path);
void arena_shadow_submit_replay(ArenaShadowSession *);
void arena_shadow_round(ArenaShadowSession *, uint64_t generation);
void arena_shadow_submit(ArenaShadowSession *, const ArenaObservation *, const ArenaShadowProbes *);
void arena_shadow_finish(ArenaShadowSession *, const char *path);

typedef struct ArenaRouteRecorder ArenaRouteRecorder;
typedef struct ArenaRouteRecordStats {
    uint32_t version, size;
    uint64_t accepted, rejected, queue_full, written, dropped, capacity_drops, chunks;
    uint64_t write_errors, worker_failed, copy_ns_total, copy_ns_max;
} ArenaRouteRecordStats;
/* Additive ARNEVT01 capture stream. These plain-value records do not alter
 * TRANSV01, OUTCOMV01, TRANSL01, or ArenaObservation layouts. */
enum ArenaNativeEventKind {
    ARENA_NATIVE_EVENT_ACTION = 1,
    ARENA_NATIVE_EVENT_COLLISION = 2,
    ARENA_NATIVE_EVENT_DEATH_CONFIRMED = 3,
    ARENA_NATIVE_EVENT_ROUND_AGGREGATE = 4,
    ARENA_NATIVE_EVENT_DEATH_FROM_COLLISION = 5,
    ARENA_NATIVE_EVENT_SESSION_INTERRUPTED = 6,
    ARENA_NATIVE_EVENT_UNCLASSIFIED_OUTCOME = 7
};
enum ArenaNativeEventRelation {
    ARENA_NATIVE_RELATION_NONE = 0,
    ARENA_NATIVE_RELATION_RESULT_OF_EVENT = 1,
    ARENA_NATIVE_RELATION_AGGREGATE = 2
};
enum ArenaNativeAttributionState {
    ARENA_NATIVE_ATTRIBUTION_UNAVAILABLE = 0,
    ARENA_NATIVE_ATTRIBUTION_DIRECT = 1,
    ARENA_NATIVE_ATTRIBUTION_MULTIPLE = 2,
    ARENA_NATIVE_ATTRIBUTION_AGGREGATE = 3,
    ARENA_NATIVE_ATTRIBUTION_AMBIGUOUS = 4
};
typedef struct ArenaNativeEventInput {
    uint32_t kind;
    uint32_t relation;
    uint64_t generation;
    uint32_t round;
    uint32_t player_id;
    uint32_t other_player_id;
    uint64_t callback_tick;
    /* Must be zero on input; Rust assigns action identity on successful emit. */
    uint64_t action_sequence;
    uint64_t related_event_sequence;
    uint64_t source_observation_tick;
    uint64_t source_observation_generation;
    int32_t value;
    uint32_t action_source;
    /* Values are ArenaNativeAttributionState; validation is repeated in Rust. */
    uint32_t attribution_state;
} ArenaNativeEventInput;
typedef struct ArenaNativeEventStats {
    uint32_t version, size;
    uint64_t accepted, persisted, dropped, write_errors;
} ArenaNativeEventStats;
typedef struct NativeEventRecorder NativeEventRecorder;
/* begin status: 0 disabled, 1 started, -2 invalid arguments/path, -3 filesystem startup failure. */
NativeEventRecorder *arena_native_event_begin(const char *directory, const uint8_t *session_id, int *status);
uint64_t arena_native_event_emit(NativeEventRecorder *, const ArenaNativeEventInput *);
void arena_native_event_finish(NativeEventRecorder *, ArenaNativeEventStats *);
/* Default-off, read-only recording side channel. A null session is safe at finish.
 * The caller keeps observation arrays alive until submit returns. */
ArenaRouteRecorder *arena_route_record_begin(const char *directory, int *status);
/* Additive ABI: bind the four freshly started recorders to one measured
 * capture identity before any record is submitted. Zero means capture must
 * be abandoned; no handle is consumed. */
uint32_t arena_capture_bind_recorders(ArenaRouteRecorder *, TransitionRecorder *,
                                      OutcomeRecorder *, TransitionLinkRecorder *);
int arena_route_record_submit(ArenaRouteRecorder *, const ArenaObservation *);
void arena_route_record_reject(ArenaRouteRecorder *);
/* Idempotent shutdown while the opaque handle remains allocated. */
void arena_route_record_shutdown(ArenaRouteRecorder *, ArenaRouteRecordStats *);
/* Releases the opaque handle; performs shutdown first if necessary. */
void arena_route_record_destroy(ArenaRouteRecorder *);
/* Legacy one-shot shutdown-and-destroy entry point. */
void arena_route_record_finish(ArenaRouteRecorder *, ArenaRouteRecordStats *);

/* Arrays are borrowed for this synchronous call only. In ABI v2, reserved[0]
 * carries the binary64 simulation time in seconds for the observation/player.
 * Player reserved[1] is the native last-turn time. Flags 16/32 mean left/right
 * currently legal. A raw trail span is not marked solid because it may have holes.
 * Status: 0 success, -1 invalid pointers, -2 ABI, -3 stale, -4 capacity, -5 data.
 * Output is modified only on success. */
int arena_validate_and_construct(
    const ArenaObservation* observation,
    uint64_t expected_generation,
    uint64_t expected_tick,
    ArenaCaptureSummary* output
);

/* Diagnostic-only C01 preflight. Bit 0: exactly one local marker. Bit 1:
 * strict convex rim certified. Returns zero for an invalid observation.
 * Does not submit or alter capture data. */
uint32_t arena_route_preflight_check(
    const ArenaObservation* observation,
    uint64_t generation,
    uint64_t tick
);

typedef struct ArenaRoutePreflightDetail {
    uint32_t status, local_marker_count, rim_edge_count, rim_vertex_count;
    uint32_t rim_rejection;
} ArenaRoutePreflightDetail;
/* Detailed diagnostic companion to the quality-bit API. Does not mutate or
 * submit the observation. rim_rejection values are documented in route_input.rs. */
int arena_route_preflight_detail(
    const ArenaObservation* observation,
    uint64_t generation,
    uint64_t tick,
    ArenaRoutePreflightDetail* output
);
/* Called only when the opt-in recording-disabled preflight is enabled. */
void arena_preflight_set_map_identity(
    const char* requested_map, const char* effective_map, uint32_t used_fallback
);

/* C01 steering status for diagnostics and evidence. The measurement window
 * opens on the first valid observation with exactly one local marker
 * (marker_one) of the current round; arena_c01_measurement_window_tick is that
 * observation's tick. Steering issues native turns only while the window is
 * open and RETROCYCLES_ARENA_STEERING enables it. arena_c01_steering_mode_value
 * returns 0 disabled, 1 enabled, 2 negative-control. */
uint32_t arena_c01_steering_mode_value(void);
uint32_t arena_c01_measurement_window_open(void);
uint64_t arena_c01_measurement_window_tick(void);
uint64_t arena_c01_decisions_taken(void);
uint64_t arena_c01_turns_issued(void);

#ifdef __cplusplus
}
extern TransitionRecorder *g_transition_recorder;
extern OutcomeRecorder *g_outcome_recorder;
extern TransitionLinkRecorder *g_transition_link_recorder;
extern NativeEventRecorder *g_native_event_recorder;
int arena_capture_record_outcome(OutcomeEvent *event);
uint64_t arena_capture_record_outcome_identity(OutcomeEvent *event);
int arena_capture_record_transition(TransitionRecord *record);
uint64_t arena_capture_record_native_action(uint32_t player_id, int32_t turn,
                                           uint64_t source_observation_generation,
                                           uint64_t source_observation_tick);
uint64_t arena_capture_record_native_collision(uint32_t player_id);
void arena_capture_record_native_death(uint32_t player_id, uint64_t collision_event_id);
void sg_SetTransitionActionSource(uint8_t source);
uint8_t sg_GetTransitionActionSource();
void sg_ClearTransitionActionSource();
void sg_SetTransitionObservationIdentity(uint64_t generation, uint64_t tick);
uint64_t sg_GetTransitionObservationGeneration();
uint64_t sg_GetTransitionObservationTick();
class TransitionActionSourceGuard {
    uint8_t previous_;
    uint64_t previous_generation_, previous_tick_;
public:
    explicit TransitionActionSourceGuard(uint8_t source)
        : previous_(sg_GetTransitionActionSource()),
          previous_generation_(sg_GetTransitionObservationGeneration()),
          previous_tick_(sg_GetTransitionObservationTick()) {
        sg_SetTransitionActionSource(source);
        sg_SetTransitionObservationIdentity(arena_capture_current_generation(),
                                            arena_capture_last_observation_tick());
    }
    TransitionActionSourceGuard(uint8_t source, uint64_t generation, uint64_t tick)
        : previous_(sg_GetTransitionActionSource()),
          previous_generation_(sg_GetTransitionObservationGeneration()),
          previous_tick_(sg_GetTransitionObservationTick()) {
        sg_SetTransitionActionSource(source);
        sg_SetTransitionObservationIdentity(generation, tick);
    }
    ~TransitionActionSourceGuard() {
        sg_SetTransitionActionSource(previous_);
        sg_SetTransitionObservationIdentity(previous_generation_, previous_tick_);
    }
    TransitionActionSourceGuard(const TransitionActionSourceGuard&) = delete;
    TransitionActionSourceGuard& operator=(const TransitionActionSourceGuard&) = delete;
};
class eGrid;
bool arena_capture_enabled();
void arena_capture_begin();
void arena_capture_round();
void arena_capture_step(eGrid &grid, float time, uint32_t mode);
void arena_capture_finish();
void arena_capture_frame(float gameTime);
void arena_capture_swap_begin(void);
void arena_capture_swap_end(void);
#endif

#endif
