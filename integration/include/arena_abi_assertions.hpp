#ifndef RETROCYCLES_ARENA_ABI_ASSERTIONS_HPP
#define RETROCYCLES_ARENA_ABI_ASSERTIONS_HPP

#include "arena_observation.h"
#include <type_traits>

#define ARENA_ABI_FIELD(type, field, offset) \
    static_assert(offsetof(type, field) == (offset), #type "::" #field " offset")
#define ARENA_ABI_WIDTH(type, field, width) \
    static_assert(sizeof(((type *)0)->field) == (width), #type "::" #field " width")
#define ARENA_ABI_SIZE(type, size) static_assert(sizeof(type) == (size), #type " ABI size")

static_assert(sizeof(uint8_t) == 1 && sizeof(uint32_t) == 4 && sizeof(uint64_t) == 8,
              "fixed width integer ABI");
ARENA_ABI_SIZE(ArenaCoord, 8);
ARENA_ABI_FIELD(ArenaCoord, x, 0); ARENA_ABI_FIELD(ArenaCoord, y, 4);
ARENA_ABI_WIDTH(ArenaCoord, x, 4); ARENA_ABI_WIDTH(ArenaCoord, y, 4);
ARENA_ABI_SIZE(ArenaWallSegment, 48);
ARENA_ABI_FIELD(ArenaWallSegment, start, 0); ARENA_ABI_FIELD(ArenaWallSegment, end, 8);
ARENA_ABI_FIELD(ArenaWallSegment, height, 16); ARENA_ABI_FIELD(ArenaWallSegment, obstacle, 20);
ARENA_ABI_FIELD(ArenaWallSegment, owner_id, 24); ARENA_ABI_FIELD(ArenaWallSegment, team_id, 28);
ARENA_ABI_FIELD(ArenaWallSegment, creation_tick, 32); ARENA_ABI_FIELD(ArenaWallSegment, segment_id, 40);
ARENA_ABI_WIDTH(ArenaWallSegment, start, 8); ARENA_ABI_WIDTH(ArenaWallSegment, end, 8);
ARENA_ABI_WIDTH(ArenaWallSegment, height, 4); ARENA_ABI_WIDTH(ArenaWallSegment, obstacle, 4);
ARENA_ABI_WIDTH(ArenaWallSegment, owner_id, 4); ARENA_ABI_WIDTH(ArenaWallSegment, team_id, 4);
ARENA_ABI_WIDTH(ArenaWallSegment, creation_tick, 8); ARENA_ABI_WIDTH(ArenaWallSegment, segment_id, 8);
ARENA_ABI_SIZE(ArenaPlayerState, 72);
ARENA_ABI_FIELD(ArenaPlayerState, player_id, 0); ARENA_ABI_FIELD(ArenaPlayerState, team_id, 4);
ARENA_ABI_FIELD(ArenaPlayerState, position, 8); ARENA_ABI_FIELD(ArenaPlayerState, direction, 16);
ARENA_ABI_FIELD(ArenaPlayerState, speed, 24); ARENA_ABI_FIELD(ArenaPlayerState, face_index, 28);
ARENA_ABI_FIELD(ArenaPlayerState, flags, 32); ARENA_ABI_FIELD(ArenaPlayerState, round_number, 36);
ARENA_ABI_FIELD(ArenaPlayerState, last_turn_tick, 40); ARENA_ABI_FIELD(ArenaPlayerState, reserved, 48);
ARENA_ABI_WIDTH(ArenaPlayerState, player_id, 4); ARENA_ABI_WIDTH(ArenaPlayerState, team_id, 4);
ARENA_ABI_WIDTH(ArenaPlayerState, position, 8); ARENA_ABI_WIDTH(ArenaPlayerState, direction, 8);
ARENA_ABI_WIDTH(ArenaPlayerState, speed, 4); ARENA_ABI_WIDTH(ArenaPlayerState, face_index, 4);
ARENA_ABI_WIDTH(ArenaPlayerState, flags, 4); ARENA_ABI_WIDTH(ArenaPlayerState, round_number, 4);
ARENA_ABI_WIDTH(ArenaPlayerState, last_turn_tick, 8); ARENA_ABI_WIDTH(ArenaPlayerState, reserved, 24);
ARENA_ABI_SIZE(ArenaBounds, 16);
ARENA_ABI_FIELD(ArenaBounds, min, 0); ARENA_ABI_FIELD(ArenaBounds, max, 8);
ARENA_ABI_WIDTH(ArenaBounds, min, 8); ARENA_ABI_WIDTH(ArenaBounds, max, 8);
ARENA_ABI_SIZE(ArenaGameState, 64);
ARENA_ABI_FIELD(ArenaGameState, round_number, 0); ARENA_ABI_FIELD(ArenaGameState, round_tick, 8);
ARENA_ABI_FIELD(ArenaGameState, game_mode, 16); ARENA_ABI_FIELD(ArenaGameState, alive_players, 20);
ARENA_ABI_FIELD(ArenaGameState, total_players, 24); ARENA_ABI_FIELD(ArenaGameState, arena_area, 28);
ARENA_ABI_FIELD(ArenaGameState, reserved, 32);
ARENA_ABI_WIDTH(ArenaGameState, round_number, 4); ARENA_ABI_WIDTH(ArenaGameState, round_tick, 8);
ARENA_ABI_WIDTH(ArenaGameState, game_mode, 4); ARENA_ABI_WIDTH(ArenaGameState, alive_players, 4);
ARENA_ABI_WIDTH(ArenaGameState, total_players, 4); ARENA_ABI_WIDTH(ArenaGameState, arena_area, 4);
ARENA_ABI_WIDTH(ArenaGameState, reserved, 32);
ARENA_ABI_FIELD(ArenaObservation, abi_version, 0); ARENA_ABI_FIELD(ArenaObservation, generation, 8);
ARENA_ABI_FIELD(ArenaObservation, capture_tick, 16); ARENA_ABI_FIELD(ArenaObservation, bounds, 24);
ARENA_ABI_FIELD(ArenaObservation, game_state, 40); ARENA_ABI_FIELD(ArenaObservation, walls, 104);
ARENA_ABI_FIELD(ArenaObservation, wall_count, 104 + sizeof(const ArenaWallSegment *));
ARENA_ABI_FIELD(ArenaObservation, players, 104 + 2 * sizeof(size_t));
ARENA_ABI_FIELD(ArenaObservation, player_count, 104 + 3 * sizeof(size_t));
ARENA_ABI_FIELD(ArenaObservation, reserved, 104 + 4 * sizeof(size_t));
static_assert(sizeof(ArenaObservation) == 136 + 4 * sizeof(size_t), "ArenaObservation ABI size");
ARENA_ABI_WIDTH(ArenaObservation, abi_version, 4); ARENA_ABI_WIDTH(ArenaObservation, generation, 8);
ARENA_ABI_WIDTH(ArenaObservation, capture_tick, 8); ARENA_ABI_WIDTH(ArenaObservation, bounds, 16);
ARENA_ABI_WIDTH(ArenaObservation, game_state, 64); ARENA_ABI_WIDTH(ArenaObservation, walls, sizeof(const ArenaWallSegment *));
ARENA_ABI_WIDTH(ArenaObservation, wall_count, sizeof(size_t)); ARENA_ABI_WIDTH(ArenaObservation, players, sizeof(const ArenaPlayerState *));
ARENA_ABI_WIDTH(ArenaObservation, player_count, sizeof(size_t)); ARENA_ABI_WIDTH(ArenaObservation, reserved, 32);
ARENA_ABI_SIZE(ArenaCaptureSummary, 32);
ARENA_ABI_FIELD(ArenaCaptureSummary, walls, 0); ARENA_ABI_FIELD(ArenaCaptureSummary, trails, 4);
ARENA_ABI_FIELD(ArenaCaptureSummary, players, 8); ARENA_ABI_FIELD(ArenaCaptureSummary, alive, 12);
ARENA_ABI_FIELD(ArenaCaptureSummary, player_x_sum, 16); ARENA_ABI_FIELD(ArenaCaptureSummary, player_y_sum, 24);
ARENA_ABI_WIDTH(ArenaCaptureSummary, walls, 4); ARENA_ABI_WIDTH(ArenaCaptureSummary, trails, 4);
ARENA_ABI_WIDTH(ArenaCaptureSummary, players, 4); ARENA_ABI_WIDTH(ArenaCaptureSummary, alive, 4);
ARENA_ABI_WIDTH(ArenaCaptureSummary, player_x_sum, 8); ARENA_ABI_WIDTH(ArenaCaptureSummary, player_y_sum, 8);
ARENA_ABI_SIZE(ArenaShadowProbes, 104);
ARENA_ABI_FIELD(ArenaShadowProbes, version, 0); ARENA_ABI_FIELD(ArenaShadowProbes, size, 4);
ARENA_ABI_FIELD(ArenaShadowProbes, horizon, 8); ARENA_ABI_FIELD(ArenaShadowProbes, headings, 12);
ARENA_ABI_FIELD(ArenaShadowProbes, exits, 36); ARENA_ABI_FIELD(ArenaShadowProbes, sensors, 72);
ARENA_ABI_FIELD(ArenaShadowProbes, next_turn, 96);
ARENA_ABI_WIDTH(ArenaShadowProbes, version, 4); ARENA_ABI_WIDTH(ArenaShadowProbes, size, 4);
ARENA_ABI_WIDTH(ArenaShadowProbes, horizon, 4); ARENA_ABI_WIDTH(ArenaShadowProbes, headings, 24);
ARENA_ABI_WIDTH(ArenaShadowProbes, exits, 36); ARENA_ABI_WIDTH(ArenaShadowProbes, sensors, 24);
ARENA_ABI_WIDTH(ArenaShadowProbes, next_turn, 8);
ARENA_ABI_SIZE(ArenaRouteRecordStats, 96);
ARENA_ABI_FIELD(ArenaRouteRecordStats, version, 0); ARENA_ABI_FIELD(ArenaRouteRecordStats, size, 4);
ARENA_ABI_FIELD(ArenaRouteRecordStats, accepted, 8); ARENA_ABI_FIELD(ArenaRouteRecordStats, rejected, 16);
ARENA_ABI_FIELD(ArenaRouteRecordStats, queue_full, 24); ARENA_ABI_FIELD(ArenaRouteRecordStats, written, 32);
ARENA_ABI_FIELD(ArenaRouteRecordStats, dropped, 40); ARENA_ABI_FIELD(ArenaRouteRecordStats, capacity_drops, 48);
ARENA_ABI_FIELD(ArenaRouteRecordStats, chunks, 56); ARENA_ABI_FIELD(ArenaRouteRecordStats, write_errors, 64);
ARENA_ABI_FIELD(ArenaRouteRecordStats, worker_failed, 72); ARENA_ABI_FIELD(ArenaRouteRecordStats, copy_ns_total, 80);
ARENA_ABI_FIELD(ArenaRouteRecordStats, copy_ns_max, 88);
ARENA_ABI_WIDTH(ArenaRouteRecordStats, version, 4); ARENA_ABI_WIDTH(ArenaRouteRecordStats, size, 4);
#define ARENA_U64_WIDTH(type, field) ARENA_ABI_WIDTH(type, field, 8)
ARENA_U64_WIDTH(ArenaRouteRecordStats, accepted); ARENA_U64_WIDTH(ArenaRouteRecordStats, rejected);
ARENA_U64_WIDTH(ArenaRouteRecordStats, queue_full); ARENA_U64_WIDTH(ArenaRouteRecordStats, written);
ARENA_U64_WIDTH(ArenaRouteRecordStats, dropped); ARENA_U64_WIDTH(ArenaRouteRecordStats, capacity_drops);
ARENA_U64_WIDTH(ArenaRouteRecordStats, chunks); ARENA_U64_WIDTH(ArenaRouteRecordStats, write_errors);
ARENA_U64_WIDTH(ArenaRouteRecordStats, worker_failed); ARENA_U64_WIDTH(ArenaRouteRecordStats, copy_ns_total);
ARENA_U64_WIDTH(ArenaRouteRecordStats, copy_ns_max);
ARENA_ABI_SIZE(ArenaNativeEventInput, 88);
ARENA_ABI_FIELD(ArenaNativeEventInput, kind, 0); ARENA_ABI_FIELD(ArenaNativeEventInput, relation, 4);
ARENA_ABI_FIELD(ArenaNativeEventInput, generation, 8); ARENA_ABI_FIELD(ArenaNativeEventInput, round, 16);
ARENA_ABI_FIELD(ArenaNativeEventInput, player_id, 20); ARENA_ABI_FIELD(ArenaNativeEventInput, other_player_id, 24);
ARENA_ABI_FIELD(ArenaNativeEventInput, callback_tick, 32); ARENA_ABI_FIELD(ArenaNativeEventInput, action_sequence, 40);
ARENA_ABI_FIELD(ArenaNativeEventInput, related_event_sequence, 48);
ARENA_ABI_FIELD(ArenaNativeEventInput, source_observation_tick, 56);
ARENA_ABI_FIELD(ArenaNativeEventInput, source_observation_generation, 64);
ARENA_ABI_FIELD(ArenaNativeEventInput, value, 72); ARENA_ABI_FIELD(ArenaNativeEventInput, action_source, 76);
ARENA_ABI_FIELD(ArenaNativeEventInput, attribution_state, 80);
ARENA_ABI_WIDTH(ArenaNativeEventInput, kind, 4); ARENA_ABI_WIDTH(ArenaNativeEventInput, relation, 4);
ARENA_U64_WIDTH(ArenaNativeEventInput, generation); ARENA_ABI_WIDTH(ArenaNativeEventInput, round, 4);
ARENA_ABI_WIDTH(ArenaNativeEventInput, player_id, 4); ARENA_ABI_WIDTH(ArenaNativeEventInput, other_player_id, 4);
ARENA_U64_WIDTH(ArenaNativeEventInput, callback_tick); ARENA_U64_WIDTH(ArenaNativeEventInput, action_sequence);
ARENA_U64_WIDTH(ArenaNativeEventInput, related_event_sequence); ARENA_U64_WIDTH(ArenaNativeEventInput, source_observation_tick);
ARENA_U64_WIDTH(ArenaNativeEventInput, source_observation_generation); ARENA_ABI_WIDTH(ArenaNativeEventInput, value, 4);
ARENA_ABI_WIDTH(ArenaNativeEventInput, action_source, 4); ARENA_ABI_WIDTH(ArenaNativeEventInput, attribution_state, 4);
ARENA_ABI_SIZE(ArenaNativeEventStats, 40);
ARENA_ABI_FIELD(ArenaNativeEventStats, version, 0); ARENA_ABI_FIELD(ArenaNativeEventStats, size, 4);
ARENA_ABI_FIELD(ArenaNativeEventStats, accepted, 8); ARENA_ABI_FIELD(ArenaNativeEventStats, persisted, 16);
ARENA_ABI_FIELD(ArenaNativeEventStats, dropped, 24); ARENA_ABI_FIELD(ArenaNativeEventStats, write_errors, 32);
ARENA_ABI_WIDTH(ArenaNativeEventStats, version, 4); ARENA_ABI_WIDTH(ArenaNativeEventStats, size, 4);
ARENA_U64_WIDTH(ArenaNativeEventStats, accepted); ARENA_U64_WIDTH(ArenaNativeEventStats, persisted);
ARENA_U64_WIDTH(ArenaNativeEventStats, dropped); ARENA_U64_WIDTH(ArenaNativeEventStats, write_errors);

ARENA_ABI_SIZE(TransitionRecord, 112); ARENA_ABI_SIZE(OutcomeEvent, 92);
ARENA_ABI_SIZE(TransitionLinkRecord, 96);
static_assert(alignof(TransitionRecord) == 1 && alignof(OutcomeEvent) == 1 &&
              alignof(TransitionLinkRecord) == 1, "packed wire record alignment");
ARENA_ABI_FIELD(TransitionLinkRecord, schema_version, 0); ARENA_ABI_FIELD(TransitionLinkRecord, record_size, 4);
ARENA_ABI_FIELD(TransitionLinkRecord, session_id, 8); ARENA_ABI_FIELD(TransitionLinkRecord, episode_id, 24);
ARENA_ABI_FIELD(TransitionLinkRecord, round_number, 32); ARENA_ABI_FIELD(TransitionLinkRecord, capture_tick, 36);
ARENA_ABI_FIELD(TransitionLinkRecord, player_id, 44); ARENA_ABI_FIELD(TransitionLinkRecord, executed_turn, 48);
ARENA_ABI_FIELD(TransitionLinkRecord, pre_action_tick, 52); ARENA_ABI_FIELD(TransitionLinkRecord, post_action_tick, 60);
ARENA_ABI_FIELD(TransitionLinkRecord, pre_obs_digest, 68); ARENA_ABI_FIELD(TransitionLinkRecord, post_obs_digest, 76);
ARENA_ABI_FIELD(TransitionLinkRecord, outcome_digest, 84); ARENA_ABI_FIELD(TransitionLinkRecord, terminal, 92);
ARENA_ABI_FIELD(TransitionLinkRecord, truncated, 93); ARENA_ABI_FIELD(TransitionLinkRecord, verified, 94);
ARENA_ABI_FIELD(TransitionLinkRecord, has_outcome, 95);
ARENA_ABI_WIDTH(TransitionRecord, schema_version, 4); ARENA_ABI_WIDTH(TransitionRecord, record_size, 4);
ARENA_ABI_WIDTH(TransitionRecord, session_id, 16); ARENA_ABI_WIDTH(TransitionRecord, episode_id, 8);
ARENA_ABI_WIDTH(TransitionRecord, round_number, 4); ARENA_ABI_WIDTH(TransitionRecord, capture_tick, 8);
ARENA_ABI_WIDTH(TransitionRecord, player_id, 4); ARENA_ABI_WIDTH(TransitionRecord, action_source, 1);
ARENA_ABI_WIDTH(TransitionRecord, _pad_49_51, 3); ARENA_ABI_WIDTH(TransitionRecord, executed_turn, 4);
ARENA_ABI_WIDTH(TransitionRecord, proposed_turn, 4); ARENA_ABI_WIDTH(TransitionRecord, legal_turns, 4);
ARENA_ABI_WIDTH(TransitionRecord, pre_action_tick, 8); ARENA_ABI_WIDTH(TransitionRecord, post_action_tick, 8);
ARENA_ABI_WIDTH(TransitionRecord, pre_obs_digest, 8); ARENA_ABI_WIDTH(TransitionRecord, post_obs_digest, 8);
ARENA_ABI_WIDTH(TransitionRecord, collision, 1); ARENA_ABI_WIDTH(TransitionRecord, elimination, 1);
ARENA_ABI_WIDTH(TransitionRecord, round_complete, 1); ARENA_ABI_WIDTH(TransitionRecord, round_outcome, 1);
ARENA_ABI_WIDTH(TransitionRecord, terminal, 1); ARENA_ABI_WIDTH(TransitionRecord, truncated, 1);
ARENA_ABI_WIDTH(TransitionRecord, padding, 2); ARENA_ABI_WIDTH(TransitionRecord, reserved, 8);
ARENA_ABI_WIDTH(TransitionLinkRecord, schema_version, 4); ARENA_ABI_WIDTH(TransitionLinkRecord, record_size, 4);
ARENA_ABI_WIDTH(TransitionLinkRecord, session_id, 16); ARENA_ABI_WIDTH(TransitionLinkRecord, episode_id, 8);
ARENA_ABI_WIDTH(TransitionLinkRecord, round_number, 4); ARENA_ABI_WIDTH(TransitionLinkRecord, capture_tick, 8);
ARENA_ABI_WIDTH(TransitionLinkRecord, player_id, 4); ARENA_ABI_WIDTH(TransitionLinkRecord, executed_turn, 4);
ARENA_ABI_WIDTH(TransitionLinkRecord, pre_action_tick, 8); ARENA_ABI_WIDTH(TransitionLinkRecord, post_action_tick, 8);
ARENA_ABI_WIDTH(TransitionLinkRecord, pre_obs_digest, 8); ARENA_ABI_WIDTH(TransitionLinkRecord, post_obs_digest, 8);
ARENA_ABI_WIDTH(TransitionLinkRecord, outcome_digest, 8); ARENA_ABI_WIDTH(TransitionLinkRecord, terminal, 1);
ARENA_ABI_WIDTH(TransitionLinkRecord, truncated, 1); ARENA_ABI_WIDTH(TransitionLinkRecord, verified, 1);
ARENA_ABI_WIDTH(TransitionLinkRecord, has_outcome, 1);
ARENA_ABI_WIDTH(OutcomeEvent, schema_version, 4); ARENA_ABI_WIDTH(OutcomeEvent, record_size, 4);
ARENA_ABI_WIDTH(OutcomeEvent, session_id, 16); ARENA_ABI_WIDTH(OutcomeEvent, episode_id, 8);
ARENA_ABI_WIDTH(OutcomeEvent, round_number, 4); ARENA_ABI_WIDTH(OutcomeEvent, capture_tick, 8);
ARENA_ABI_WIDTH(OutcomeEvent, player_id, 4); ARENA_ABI_WIDTH(OutcomeEvent, event_type, 1);
ARENA_ABI_WIDTH(OutcomeEvent, event_source, 1); ARENA_ABI_WIDTH(OutcomeEvent, opponent_id, 4);
ARENA_ABI_WIDTH(OutcomeEvent, opponent_team_id, 4); ARENA_ABI_WIDTH(OutcomeEvent, killer_team_id, 4);
ARENA_ABI_WIDTH(OutcomeEvent, death_position_x, 4); ARENA_ABI_WIDTH(OutcomeEvent, death_position_y, 4);
ARENA_ABI_WIDTH(OutcomeEvent, wall_type, 1); ARENA_ABI_WIDTH(OutcomeEvent, validity_flags, 1);
ARENA_ABI_WIDTH(OutcomeEvent, reserved1, 1); ARENA_ABI_WIDTH(OutcomeEvent, reserved2, 3);
ARENA_ABI_WIDTH(OutcomeEvent, reserved3, 8); ARENA_ABI_WIDTH(OutcomeEvent, reserved4, 8);
ARENA_ABI_SIZE(TransitionRecorderStats, 64); ARENA_ABI_SIZE(OutcomeRecorderStats, 64);
ARENA_ABI_SIZE(TransitionLinkRecorderStats, 64);
ARENA_ABI_FIELD(TransitionRecorderStats, version, 0); ARENA_ABI_FIELD(TransitionRecorderStats, size, 4);
ARENA_ABI_FIELD(TransitionRecorderStats, accepted, 8); ARENA_ABI_FIELD(TransitionRecorderStats, pushed, 16);
ARENA_ABI_FIELD(TransitionRecorderStats, dropped, 24); ARENA_ABI_FIELD(TransitionRecorderStats, capacity_drops, 32);
ARENA_ABI_FIELD(TransitionRecorderStats, written, 40); ARENA_ABI_FIELD(TransitionRecorderStats, chunks, 48);
ARENA_ABI_FIELD(TransitionRecorderStats, write_errors, 56);
ARENA_ABI_FIELD(OutcomeRecorderStats, version, 0); ARENA_ABI_FIELD(OutcomeRecorderStats, size, 4);
ARENA_ABI_FIELD(OutcomeRecorderStats, accepted, 8); ARENA_ABI_FIELD(OutcomeRecorderStats, pushed, 16);
ARENA_ABI_FIELD(OutcomeRecorderStats, dropped, 24); ARENA_ABI_FIELD(OutcomeRecorderStats, capacity_drops, 32);
ARENA_ABI_FIELD(OutcomeRecorderStats, written, 40); ARENA_ABI_FIELD(OutcomeRecorderStats, chunks, 48);
ARENA_ABI_FIELD(OutcomeRecorderStats, write_errors, 56);
ARENA_ABI_WIDTH(TransitionRecorderStats, version, 4); ARENA_ABI_WIDTH(TransitionRecorderStats, size, 4);
ARENA_U64_WIDTH(TransitionRecorderStats, accepted); ARENA_U64_WIDTH(TransitionRecorderStats, pushed);
ARENA_U64_WIDTH(TransitionRecorderStats, dropped); ARENA_U64_WIDTH(TransitionRecorderStats, capacity_drops);
ARENA_U64_WIDTH(TransitionRecorderStats, written); ARENA_U64_WIDTH(TransitionRecorderStats, chunks);
ARENA_U64_WIDTH(TransitionRecorderStats, write_errors);
ARENA_ABI_WIDTH(OutcomeRecorderStats, version, 4); ARENA_ABI_WIDTH(OutcomeRecorderStats, size, 4);
ARENA_U64_WIDTH(OutcomeRecorderStats, accepted); ARENA_U64_WIDTH(OutcomeRecorderStats, pushed);
ARENA_U64_WIDTH(OutcomeRecorderStats, dropped); ARENA_U64_WIDTH(OutcomeRecorderStats, capacity_drops);
ARENA_U64_WIDTH(OutcomeRecorderStats, written); ARENA_U64_WIDTH(OutcomeRecorderStats, chunks);
ARENA_U64_WIDTH(OutcomeRecorderStats, write_errors);
ARENA_ABI_FIELD(TransitionLinkRecorderStats, version, 0); ARENA_ABI_FIELD(TransitionLinkRecorderStats, size, 4);
ARENA_ABI_FIELD(TransitionLinkRecorderStats, accepted, 8); ARENA_ABI_FIELD(TransitionLinkRecorderStats, pushed, 16);
ARENA_ABI_FIELD(TransitionLinkRecorderStats, dropped, 24); ARENA_ABI_FIELD(TransitionLinkRecorderStats, capacity_drops, 32);
ARENA_ABI_FIELD(TransitionLinkRecorderStats, written, 40); ARENA_ABI_FIELD(TransitionLinkRecorderStats, chunks, 48);
ARENA_ABI_FIELD(TransitionLinkRecorderStats, write_errors, 56);
ARENA_ABI_WIDTH(TransitionLinkRecorderStats, version, 4); ARENA_ABI_WIDTH(TransitionLinkRecorderStats, size, 4);
ARENA_U64_WIDTH(TransitionLinkRecorderStats, accepted); ARENA_U64_WIDTH(TransitionLinkRecorderStats, pushed);
ARENA_U64_WIDTH(TransitionLinkRecorderStats, dropped); ARENA_U64_WIDTH(TransitionLinkRecorderStats, capacity_drops);
ARENA_U64_WIDTH(TransitionLinkRecorderStats, written); ARENA_U64_WIDTH(TransitionLinkRecorderStats, chunks);
ARENA_U64_WIDTH(TransitionLinkRecorderStats, write_errors);
static_assert(ARENA_NATIVE_EVENT_ACTION == 1 && ARENA_NATIVE_EVENT_COLLISION == 2 &&
              ARENA_NATIVE_EVENT_DEATH_CONFIRMED == 3 && ARENA_NATIVE_EVENT_ROUND_AGGREGATE == 4 &&
              ARENA_NATIVE_EVENT_DEATH_FROM_COLLISION == 5 && ARENA_NATIVE_EVENT_SESSION_INTERRUPTED == 6 &&
              ARENA_NATIVE_EVENT_UNCLASSIFIED_OUTCOME == 7, "native event kind constants");
static_assert(ARENA_NATIVE_RELATION_NONE == 0 && ARENA_NATIVE_RELATION_RESULT_OF_EVENT == 1 &&
              ARENA_NATIVE_RELATION_AGGREGATE == 2, "native relation constants");
static_assert(ARENA_NATIVE_ATTRIBUTION_UNAVAILABLE == 0 && ARENA_NATIVE_ATTRIBUTION_DIRECT == 1 &&
              ARENA_NATIVE_ATTRIBUTION_MULTIPLE == 2 && ARENA_NATIVE_ATTRIBUTION_AGGREGATE == 3 &&
              ARENA_NATIVE_ATTRIBUTION_AMBIGUOUS == 4, "native attribution constants");
static_assert(ARENA_OBSERVATION_ABI_VERSION == 2, "observation ABI version");

#define ARENA_ABI_FN(function, signature) \
    static_assert(std::is_same<decltype(&function), signature>::value, #function " C ABI signature")
ARENA_ABI_FN(arena_transition_begin, TransitionRecorder *(*)(const char *, int *));
ARENA_ABI_FN(arena_transition_push, int (*)(TransitionRecorder *, const TransitionRecord *));
ARENA_ABI_FN(arena_transition_finish, void (*)(TransitionRecorder *, TransitionRecorderStats *));
ARENA_ABI_FN(arena_transition_destroy, void (*)(TransitionRecorder *));
ARENA_ABI_FN(arena_outcome_begin, OutcomeRecorder *(*)(const char *, int *));
ARENA_ABI_FN(arena_outcome_push, int (*)(OutcomeRecorder *, const OutcomeEvent *));
ARENA_ABI_FN(arena_outcome_finish, void (*)(OutcomeRecorder *, OutcomeRecorderStats *));
ARENA_ABI_FN(arena_outcome_destroy, void (*)(OutcomeRecorder *));
ARENA_ABI_FN(arena_transition_link_begin, TransitionLinkRecorder *(*)(const char *, int *));
ARENA_ABI_FN(arena_transition_link_push, int (*)(TransitionLinkRecorder *, const TransitionLinkRecord *));
ARENA_ABI_FN(arena_transition_link_finish, void (*)(TransitionLinkRecorder *, TransitionLinkRecorderStats *));
ARENA_ABI_FN(arena_transition_link_destroy, void (*)(TransitionLinkRecorder *));
ARENA_ABI_FN(arena_transition_link_set_session_id, int (*)(const char *, uint32_t));
ARENA_ABI_FN(arena_transition_link_offline_linkage, int (*)(TransitionLinkRecorder *, const OutcomeEvent *, uint32_t));
ARENA_ABI_FN(arena_native_event_begin, NativeEventRecorder *(*)(const char *, const uint8_t *, int *));
ARENA_ABI_FN(arena_native_event_emit, uint64_t (*)(NativeEventRecorder *, const ArenaNativeEventInput *));
ARENA_ABI_FN(arena_native_event_finish, void (*)(NativeEventRecorder *, ArenaNativeEventStats *));
ARENA_ABI_FN(arena_route_record_begin, ArenaRouteRecorder *(*)(const char *, int *));
ARENA_ABI_FN(arena_route_record_submit, int (*)(ArenaRouteRecorder *, const ArenaObservation *));
ARENA_ABI_FN(arena_route_record_reject, void (*)(ArenaRouteRecorder *));
ARENA_ABI_FN(arena_route_record_shutdown, void (*)(ArenaRouteRecorder *, ArenaRouteRecordStats *));
ARENA_ABI_FN(arena_route_record_destroy, void (*)(ArenaRouteRecorder *));
ARENA_ABI_FN(arena_route_record_finish, void (*)(ArenaRouteRecorder *, ArenaRouteRecordStats *));
ARENA_ABI_FN(arena_capture_bind_recorders, uint32_t (*)(ArenaRouteRecorder *, TransitionRecorder *, OutcomeRecorder *, TransitionLinkRecorder *));
ARENA_ABI_FN(arena_capture_outcome_push, int (*)(OutcomeRecorder *, TransitionLinkRecorder *, const OutcomeEvent *));
ARENA_ABI_FN(arena_c01_steering_decide, uint32_t (*)(const ArenaSteeringInput *, ArenaSteeringDecision *));
#undef ARENA_ABI_FN

#undef ARENA_ABI_FIELD
#undef ARENA_ABI_WIDTH
#undef ARENA_U64_WIDTH
ARENA_ABI_SIZE(ArenaSteeringInput, 80);
ARENA_ABI_SIZE(ArenaSteeringDecision, 16);
#undef ARENA_ABI_SIZE
#endif
