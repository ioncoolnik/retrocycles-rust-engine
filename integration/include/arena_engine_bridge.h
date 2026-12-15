#ifndef ARMAGETRON_ARENA_ENGINE_BRIDGE_H
#define ARMAGETRON_ARENA_ENGINE_BRIDGE_H

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ArenaCoord {
    float x;
    float y;
} ArenaCoord;

/* Original engine bridge ABI, retained alongside the additive recorders. */
uint32_t arena_checked_half_edge_intersection(
    ArenaCoord start,
    ArenaCoord end,
    ArenaCoord other_start,
    ArenaCoord other_end,
    ArenaCoord *output);

void arena_unchecked_half_edge_intersection(
    ArenaCoord start,
    ArenaCoord end,
    ArenaCoord other_start,
    ArenaCoord other_end,
    ArenaCoord *output);

#pragma pack(push, 1)

/* Transition record (transition-v1): exactly 112 bytes, packed.
 * Field offsets match the Rust `TransitionRecord` in transition_record.rs. */
typedef struct TransitionRecord {
    uint32_t schema_version;      /* offset 0,   constant 1 */
    uint32_t record_size;         /* offset 4,   sizeof(TransitionRecord) */
    uint8_t  session_id[16];      /* offset 8,   session identity (SHA-256 prefix) */
    uint64_t episode_id;          /* offset 24,  round/generation identifier */
    uint32_t round_number;        /* offset 32,  round within session */
    uint64_t capture_tick;        /* offset 36,  tick of pre-action observation */
    uint32_t player_id;           /* offset 44,  tracked player identity */
    uint8_t  action_source;       /* offset 48,  0=unavail,1=human,2=bot,3=policy,255=unknown */
    uint8_t  _pad_49_51[3];       /* offset 49, explicit reserved bytes */
    int32_t  executed_turn;       /* offset 52,  -1/0/+1 applied, or INT32_MIN=unknown */
    int32_t  proposed_turn;       /* offset 56,  planner's shadow decision (separate field) */
    uint32_t legal_turns;         /* offset 60,  bitmask of permitted turns */
    uint64_t pre_action_tick;     /* offset 64,  tick of s_t observation */
    uint64_t post_action_tick;    /* offset 72,  tick of s_{t+1} observation, or 0 */
    uint64_t pre_obs_digest;      /* offset 80,  FNV-1a digest of serialized s_t */
    uint64_t post_obs_digest;     /* offset 88,  FNV-1a digest of serialized s_{t+1}, or 0 */
    uint8_t  collision;           /* offset 96,  0=no,1=yes,2=unknown */
    uint8_t  elimination;         /* offset 97,  0=no,1=yes,2=unknown */
    uint8_t  round_complete;      /* offset 98,  0=no,1=yes,2=unknown */
    uint8_t  round_outcome;       /* offset 99,  0=none,1=win,2=loss,3=draw,255=unknown */
    uint8_t  terminal;            /* offset 100, 0=not terminal,1=terminal,2=unknown */
    uint8_t  truncated;           /* offset 101, 0=not truncated,1=truncated */
    uint8_t  padding[2];          /* offset 102, zero-padded for alignment */
    uint64_t reserved;            /* offset 104, reserved for future expansion */
} TransitionRecord;

#pragma pack(pop)

#ifdef __cplusplus
#define ARENA_RECORD_OFFSET(type, field, offset) static_assert(offsetof(type, field) == offset, #type " " #field " ABI offset")
static_assert(sizeof(TransitionRecord) == 112, "TransitionRecord ABI size");
static_assert(alignof(TransitionRecord) == 1, "TransitionRecord ABI alignment");
ARENA_RECORD_OFFSET(TransitionRecord, schema_version, 0);
ARENA_RECORD_OFFSET(TransitionRecord, record_size, 4);
ARENA_RECORD_OFFSET(TransitionRecord, session_id, 8);
ARENA_RECORD_OFFSET(TransitionRecord, episode_id, 24);
ARENA_RECORD_OFFSET(TransitionRecord, round_number, 32);
ARENA_RECORD_OFFSET(TransitionRecord, capture_tick, 36);
ARENA_RECORD_OFFSET(TransitionRecord, player_id, 44);
ARENA_RECORD_OFFSET(TransitionRecord, action_source, 48);
ARENA_RECORD_OFFSET(TransitionRecord, _pad_49_51, 49);
ARENA_RECORD_OFFSET(TransitionRecord, executed_turn, 52);
ARENA_RECORD_OFFSET(TransitionRecord, proposed_turn, 56);
ARENA_RECORD_OFFSET(TransitionRecord, legal_turns, 60);
ARENA_RECORD_OFFSET(TransitionRecord, pre_action_tick, 64);
ARENA_RECORD_OFFSET(TransitionRecord, post_action_tick, 72);
ARENA_RECORD_OFFSET(TransitionRecord, pre_obs_digest, 80);
ARENA_RECORD_OFFSET(TransitionRecord, post_obs_digest, 88);
ARENA_RECORD_OFFSET(TransitionRecord, collision, 96);
ARENA_RECORD_OFFSET(TransitionRecord, elimination, 97);
ARENA_RECORD_OFFSET(TransitionRecord, round_complete, 98);
ARENA_RECORD_OFFSET(TransitionRecord, round_outcome, 99);
ARENA_RECORD_OFFSET(TransitionRecord, terminal, 100);
ARENA_RECORD_OFFSET(TransitionRecord, truncated, 101);
ARENA_RECORD_OFFSET(TransitionRecord, padding, 102);
ARENA_RECORD_OFFSET(TransitionRecord, reserved, 104);
#endif

/* Transition recorder statistics (C ABI-compatible). */
typedef struct TransitionRecorderStats {
    uint32_t version;       /* constant 1 */
    uint32_t size;          /* sizeof(TransitionRecorderStats) */
    uint64_t accepted;      /* records offered to the queue */
    uint64_t pushed;        /* records successfully pushed */
    uint64_t dropped;       /* records dropped on drain/shutdown */
    uint64_t capacity_drops; /* records dropped due to queue overflow */
    uint64_t written;       /* records persisted to chunks */
    uint64_t chunks;        /* number of chunks written */
    uint64_t write_errors;  /* chunk write failures */
} TransitionRecorderStats;

/* Opaque handle to a transition recorder session. */
typedef struct TransitionRecorder TransitionRecorder;

/* Starts a transition capture session for the given output directory.
 * Returns a non-null handle on success, or null if capture is disabled
 * (RETROCYCLES_ARENA_ROUTE_RECORD != "1") or the path is invalid.
 * `status` is written when non-null: -1=disabled, 0=error, 1=success. */
TransitionRecorder *arena_transition_begin(
    const char *path,
    int *status);

/* Pushes a transition record into the bounded queue.
 * Returns 1 on success, 0 if dropped due to queue overflow,
 * or -1 if the session is null or finished. */
int arena_transition_push(
    TransitionRecorder *session,
    const TransitionRecord *record);

/* Finishes a transition session, draining the queue and persisting records.
 * `session` is consumed exactly once. `output` is written if non-null. */
void arena_transition_finish(
    TransitionRecorder *session,
    TransitionRecorderStats *output);

/* Destroys a transition session handle (performs finish first if needed). */
void arena_transition_destroy(TransitionRecorder *session);

/* Outcome event record (outcome-v1): exactly 92 bytes, packed.
 * Field offsets match the Rust `OutcomeEvent` in outcome_record.rs. */
#pragma pack(push, 1)
typedef struct OutcomeEvent {
    uint32_t schema_version;      /* offset 0,   constant 1 */
    uint32_t record_size;         /* offset 4,   sizeof(OutcomeEvent) */
    uint8_t  session_id[16];      /* offset 8,   session identity (SHA-256 prefix) */
    uint64_t episode_id;          /* offset 24,  round/generation identifier */
    uint32_t round_number;        /* offset 32,  round within session */
    uint64_t capture_tick;        /* offset 36,  tick when event was observed */
    uint32_t player_id;           /* offset 44,  subject player identity */
    uint8_t  event_type;          /* offset 48,  0=collision,1=elimination,2=round_won,3=round_lost,4=round_draw,5=round_ended_unknown,6=session_interrupted,255=unknown */
    uint8_t  event_source;        /* offset 49,  0=observed_alive_delta,1=observed_death_call,2=derived_round_end,3=unknown */
    uint32_t opponent_id;         /* offset 50,  killer/opponent player identity, or 0 if none/unknown */
    uint32_t opponent_team_id;    /* offset 54,  opponent team identity, or 0 if none/unknown */
    uint32_t killer_team_id;      /* offset 58,  team of the killer, or 0 if none/unknown */
    float    death_position_x;    /* offset 62,  X coordinate of death/collision point, or 0 if unknown */
    float    death_position_y;    /* offset 66,  Y coordinate of death/collision point, or 0 if unknown */
    uint8_t  wall_type;           /* offset 70,  0=none,1=self,2=teammate,3=enemy,4=rim,5=unknown */
    uint8_t  validity_flags;      /* offset 71,  bitmask: bit0=position_valid, bit1=opponent_valid, bit2=team_valid */
    uint8_t  reserved1;           /* offset 72,  padding */
    uint8_t  reserved2[3];        /* offset 73,  padding */
    uint64_t reserved3;           /* offset 76,  reserved for future expansion */
    uint64_t reserved4;           /* offset 84,  reserved for future expansion */
} OutcomeEvent;

#pragma pack(pop)

#ifdef __cplusplus
static_assert(sizeof(OutcomeEvent) == 92, "OutcomeEvent ABI size");
static_assert(alignof(OutcomeEvent) == 1, "OutcomeEvent ABI alignment");
ARENA_RECORD_OFFSET(OutcomeEvent, schema_version, 0);
ARENA_RECORD_OFFSET(OutcomeEvent, record_size, 4);
ARENA_RECORD_OFFSET(OutcomeEvent, session_id, 8);
ARENA_RECORD_OFFSET(OutcomeEvent, episode_id, 24);
ARENA_RECORD_OFFSET(OutcomeEvent, round_number, 32);
ARENA_RECORD_OFFSET(OutcomeEvent, capture_tick, 36);
ARENA_RECORD_OFFSET(OutcomeEvent, player_id, 44);
ARENA_RECORD_OFFSET(OutcomeEvent, event_type, 48);
ARENA_RECORD_OFFSET(OutcomeEvent, event_source, 49);
ARENA_RECORD_OFFSET(OutcomeEvent, opponent_id, 50);
ARENA_RECORD_OFFSET(OutcomeEvent, opponent_team_id, 54);
ARENA_RECORD_OFFSET(OutcomeEvent, killer_team_id, 58);
ARENA_RECORD_OFFSET(OutcomeEvent, death_position_x, 62);
ARENA_RECORD_OFFSET(OutcomeEvent, death_position_y, 66);
ARENA_RECORD_OFFSET(OutcomeEvent, wall_type, 70);
ARENA_RECORD_OFFSET(OutcomeEvent, validity_flags, 71);
ARENA_RECORD_OFFSET(OutcomeEvent, reserved1, 72);
ARENA_RECORD_OFFSET(OutcomeEvent, reserved2, 73);
ARENA_RECORD_OFFSET(OutcomeEvent, reserved3, 76);
ARENA_RECORD_OFFSET(OutcomeEvent, reserved4, 84);
#undef ARENA_RECORD_OFFSET
#endif

/* Outcome recorder statistics (C ABI-compatible). */
typedef struct OutcomeRecorderStats {
    uint32_t version;       /* constant 1 */
    uint32_t size;          /* sizeof(OutcomeRecorderStats) */
    uint64_t accepted;      /* records offered to the queue */
    uint64_t pushed;        /* records successfully pushed */
    uint64_t dropped;       /* records dropped on drain/shutdown */
    uint64_t capacity_drops; /* records dropped due to queue overflow */
    uint64_t written;       /* records persisted to chunks */
    uint64_t chunks;        /* number of chunks written */
    uint64_t write_errors;  /* chunk write failures */
} OutcomeRecorderStats;

/* Opaque handle to an outcome recorder session. */
typedef struct OutcomeRecorder OutcomeRecorder;

/* Starts an outcome capture session for the given output directory.
 * Returns a non-null handle on success, or null if capture is disabled
 * (RETROCYCLES_ARENA_ROUTE_RECORD != "1") or the path is invalid.
 * `status` is written when non-null: -1=disabled, 0=error, 1=success. */
OutcomeRecorder *arena_outcome_begin(
    const char *path,
    int *status);

/* Pushes an outcome event into the bounded queue.
 * Returns 1 on success, 0 if dropped due to queue overflow or mutex contention,
 * or -1 if the session is null or finished. */
int arena_outcome_push(
    OutcomeRecorder *session,
    const OutcomeEvent *record);

/* Finishes an outcome session, draining the queue and persisting records.
 * `session` is consumed exactly once. `output` is written if non-null. */
void arena_outcome_finish(
    OutcomeRecorder *session,
    OutcomeRecorderStats *output);

/* Destroys an outcome session handle (performs finish first if needed). */
void arena_outcome_destroy(OutcomeRecorder *session);

/* TRANSL01 v1/v2 record layout: 96 bytes, matching Rust's packed
 * TransitionLinkRecord. Source action metadata is not part of this ABI. */
#pragma pack(push, 1)
typedef struct TransitionLinkRecord {
    uint32_t schema_version;
    uint32_t record_size;
    uint8_t session_id[16];
    uint64_t episode_id;
    uint32_t round_number;
    uint64_t capture_tick;
    uint32_t player_id;
    int32_t executed_turn;
    uint64_t pre_action_tick;
    uint64_t post_action_tick;
    uint64_t pre_obs_digest;
    uint64_t post_obs_digest;
    uint64_t outcome_digest;
    uint8_t terminal;
    uint8_t truncated;
    uint8_t verified;
    uint8_t has_outcome;
} TransitionLinkRecord;
#pragma pack(pop)

typedef struct TransitionLinkRecorder TransitionLinkRecorder;
/* Submit one measured native event to both bounded recording streams. */
int arena_capture_outcome_push(OutcomeRecorder *outcome,
                               TransitionLinkRecorder *link,
                               const OutcomeEvent *event);
typedef struct TransitionLinkRecorderStats {
    uint32_t version;
    uint32_t size;
    uint64_t accepted;
    uint64_t pushed;
    uint64_t dropped;
    uint64_t capacity_drops;
    uint64_t written;
    uint64_t chunks;
    uint64_t write_errors;
} TransitionLinkRecorderStats;

TransitionLinkRecorder *arena_transition_link_begin(const char *path, int *status);
int arena_transition_link_push(TransitionLinkRecorder *session, const TransitionLinkRecord *record);
/* finish consumes the handle; do not call destroy afterward. */
void arena_transition_link_finish(TransitionLinkRecorder *session, TransitionLinkRecorderStats *output);
void arena_transition_link_destroy(TransitionLinkRecorder *session);
uint64_t arena_capture_current_tick(void);
uint64_t arena_capture_current_generation(void);
/* Last ABI v2 observation successfully admitted to the bounded route queue.
 * Zero means no persisted source can be identified in this round. */
uint64_t arena_capture_last_observation_tick(void);

/* Transition-link capture: global recorder handle set by arena_capture_begin()
 * and cleared by arena_capture_finish(). Native hooks at
 * gCycleMovement::DoTurn (executed action) push transition-link records
 * via arena_transition_link_push(). */
extern TransitionLinkRecorder *g_transition_link_recorder;

/* Sets the session ID for transition-link capture.
 * `session_id_hex` points to 32 readable ASCII hex bytes (0-9, a-f, A-F).
 * The input is length-delimited; a NUL terminator is not required.
 * `len` must equal 32.
 * Returns 1 on success, 0 on invalid input (wrong length, non-hex chars, null pointer). */
int arena_transition_link_set_session_id(
    const char *session_id_hex,
    uint32_t len);

/* Returns pointer to the 16-byte session ID for the active transition-link session.
 * Returns pointer to 16 zero bytes if not set or invalid. */
const uint8_t *arena_transition_link_session_id(void);

/* Stores outcome events for independent offline inspection. The current
 * transition-link schema cannot match them to actions or establish causality.
 * Returns 1 on success, 0 on failure. */
int arena_transition_link_offline_linkage(
    TransitionLinkRecorder *session,
    const OutcomeEvent *outcome_events,
    uint32_t count);

/* C01 preflight steering: pure decision toward the arena centre at the 10 Hz
 * cadence. The native call site applies the returned turn through
 * gCycleMovement::Turn; this call keeps no state and never blocks gameplay.
 * Layout: 80 bytes, natural alignment 8, matching Rust's repr(C)
 * ArenaSteeringInput. */
typedef struct ArenaSteeringInput {
    double position[2];
    double direction[2];
    double centre[2];
    double speed;
    int8_t previous_turn;
    double simulation_time;
    double last_decision_time;
} ArenaSteeringInput;

/* Steering decision reason codes (Rust `Reason::code`):
 * 1 unavailable, 2 cadence, 3 centred, 4 deadband, 5 hysteresis hold,
 * 6 turn left, 7 turn right, 8 reverse left, 9 reverse right. */
#define ARENA_STEERING_REASON_UNAVAILABLE 1
#define ARENA_STEERING_REASON_CADENCE 2
#define ARENA_STEERING_REASON_CENTRED 3
#define ARENA_STEERING_REASON_DEADBAND 4
#define ARENA_STEERING_REASON_HYSTERESIS_HOLD 5
#define ARENA_STEERING_REASON_TURN_LEFT 6
#define ARENA_STEERING_REASON_TURN_RIGHT 7
#define ARENA_STEERING_REASON_REVERSE_LEFT 8
#define ARENA_STEERING_REASON_REVERSE_RIGHT 9

/* Layout: 16 bytes, natural alignment 8, matching Rust's repr(C)
 * ArenaSteeringDecision. */
typedef struct ArenaSteeringDecision {
    int8_t turn;
    uint32_t reason;
    double next_decision_time;
} ArenaSteeringDecision;

/* Decides the next turn toward input->centre. Returns 0 and writes *decision
 * on success; returns nonzero and writes nothing when either pointer is null
 * or misaligned. */
uint32_t arena_c01_steering_decide(
    const ArenaSteeringInput *input,
    ArenaSteeringDecision *decision);

#ifdef __cplusplus
}
#endif

#endif
