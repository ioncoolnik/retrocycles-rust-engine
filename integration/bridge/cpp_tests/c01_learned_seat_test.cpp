// Native tests for the C01 learned steering seat seam: mode selection, the
// open/decide/close lifecycle, fallback accounting and the disabled policy.
// The seat's C ABI is faked here, so the test proves the client-side contract
// (what the client asks the bridge and what it does with the answer) without an
// engine, a model or the bridge library.
// Build: g++ -std=c++17 -I integration/include cpp_tests/c01_learned_seat_test.cpp
#include "c01_learned_seat.h"

#include <cassert>
#include <cstdio>

using namespace arena_c01;

// ---------------------------------------------------------------- fake seat
struct ArenaLearnedSeat {
    uint32_t mode;
    double last_time;
};

static uint32_t fake_open_status = kArenaLearnedOk;
static uint32_t fake_open_calls = 0;
static ArenaLearnedSeatConfig fake_open_config;
static size_t fake_open_len = 0;
static const uint8_t *fake_open_blob = 0;

static uint32_t fake_decide_status = kArenaLearnedOk;
static ArenaLearnedDecision fake_decision;
static uint32_t fake_decide_calls = 0;
static double fake_decide_time = 0;

static uint32_t fake_set_mode_status = kArenaLearnedOk;
static uint32_t fake_set_mode_calls = 0;
static uint32_t fake_set_mode_last = 0xffffffffu;

static uint32_t fake_stats_status = kArenaLearnedOk;
static ArenaLearnedSeatStats fake_stats;

static uint32_t fake_close_calls = 0;

static ArenaLearnedSeat *fake_seat()
{
    static ArenaLearnedSeat seat = {kArenaLearnedModeAuto, 0.0};
    return &seat;
}

static void reset_fakes()
{
    fake_open_status = kArenaLearnedOk;
    fake_open_calls = 0;
    fake_open_len = 0;
    fake_open_blob = 0;
    fake_decide_status = kArenaLearnedOk;
    fake_decision = ArenaLearnedDecision();
    fake_decide_calls = 0;
    fake_decide_time = 0;
    fake_set_mode_status = kArenaLearnedOk;
    fake_set_mode_calls = 0;
    fake_set_mode_last = 0xffffffffu;
    fake_stats_status = kArenaLearnedOk;
    fake_stats = ArenaLearnedSeatStats();
    fake_close_calls = 0;
}

extern "C" {

uint32_t arena_learned_seat_open(const uint8_t *blob, size_t len,
                                 const ArenaLearnedSeatConfig *config,
                                 ArenaLearnedSeat **out)
{
    ++fake_open_calls;
    fake_open_blob = blob;
    fake_open_len = len;
    if (config) fake_open_config = *config;
    if (fake_open_status != kArenaLearnedOk) {
        if (out) *out = 0;
        return fake_open_status;
    }
    ArenaLearnedSeat *seat = fake_seat();
    seat->mode = config ? config->mode : static_cast<uint32_t>(kArenaLearnedModeAuto);
    if (out) *out = seat;
    return kArenaLearnedOk;
}

uint32_t arena_learned_seat_decide(ArenaLearnedSeat *seat, const void *observation,
                                   double simulation_time, ArenaLearnedDecision *out)
{
    ++fake_decide_calls;
    fake_decide_time = simulation_time;
    assert(seat != 0);
    assert(observation != 0);
    if (fake_decide_status != kArenaLearnedOk) return fake_decide_status;
    if (out) *out = fake_decision;
    return kArenaLearnedOk;
}

uint32_t arena_learned_seat_stats(const ArenaLearnedSeat *seat, ArenaLearnedSeatStats *out)
{
    assert(seat != 0);
    if (fake_stats_status != kArenaLearnedOk) return fake_stats_status;
    if (out) *out = fake_stats;
    return kArenaLearnedOk;
}

uint32_t arena_learned_seat_set_mode(ArenaLearnedSeat *seat, uint32_t mode)
{
    ++fake_set_mode_calls;
    fake_set_mode_last = mode;
    assert(seat != 0);
    if (fake_set_mode_status != kArenaLearnedOk) return fake_set_mode_status;
    seat->mode = mode;
    return kArenaLearnedOk;
}

void arena_learned_seat_close(ArenaLearnedSeat *seat)
{
    ++fake_close_calls;
    assert(seat != 0);
}

}  // extern "C"

// ------------------------------------------------------------------ helpers
static const uint8_t kWeights[4] = {'R', 'C', 'W', '1'};

static ArenaLearnedDecision learned_decision(int8_t turn, uint8_t action)
{
    ArenaLearnedDecision decision = ArenaLearnedDecision();
    decision.turn = turn;
    decision.source = kArenaLearnedSourceLearned;
    decision.action = action;
    decision.has_action = 1;
    return decision;
}

// -------------------------------------------------------------------- tests
static void the_closed_seam_keeps_the_planner_in_charge()
{
    reset_fakes();
    SeatWindow window;
    assert(!window.active());
    assert(!window.wants_learned());  // nothing can steer before a seat opens
    ArenaLearnedDecision out;
    out.turn = 1;  // must be cleared by a failed decide
    assert(!window.decide(&window, 1.0, &out));
    assert(out.turn == 0 && out.source == 0);
    assert(window.failures == 1);
    assert(window.decisions == 0);
    assert(fake_decide_calls == 0);
}

static void modes_parse_from_the_environment()
{
    assert(seat_mode_from_env(0) == kArenaLearnedModeAuto);
    assert(seat_mode_from_env("") == kArenaLearnedModeAuto);
    assert(seat_mode_from_env("auto") == kArenaLearnedModeAuto);
    assert(seat_mode_from_env("learned") == kArenaLearnedModeLearned);
    assert(seat_mode_from_env("on") == kArenaLearnedModeLearned);
    assert(seat_mode_from_env("1") == kArenaLearnedModeLearned);
    assert(seat_mode_from_env("planner") == kArenaLearnedModePlanner);
    assert(seat_mode_from_env("off") == kArenaLearnedModePlanner);
    assert(seat_mode_from_env("0") == kArenaLearnedModePlanner);
    // Unknown values never disable the policy silently; auto stays in force.
    assert(seat_mode_from_env("Learned") == kArenaLearnedModeAuto);
    assert(seat_mode_from_env("banana") == kArenaLearnedModeAuto);
    assert(seat_mode_valid(kArenaLearnedModePlanner));
    assert(seat_mode_valid(kArenaLearnedModeLearned));
    assert(seat_mode_valid(kArenaLearnedModeAuto));
    assert(!seat_mode_valid(3));
}

static void the_action_index_maps_onto_the_training_turns()
{
    assert(learned_action_to_turn(0) == 0);   // straight
    assert(learned_action_to_turn(1) == -1);  // left, TURN_LEFT
    assert(learned_action_to_turn(2) == 1);   // right, TURN_RIGHT
    assert(learned_action_to_turn(3) == 0);   // unknown index never turns
    assert(!seat_turn_acts(0));
    assert(seat_turn_acts(-1));
    assert(seat_turn_acts(1));
}

static void opening_hands_the_bridge_a_well_formed_config_once()
{
    reset_fakes();
    SeatWindow window;
    window.mode = seat_mode_from_env("learned");
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    assert(window.active() && window.open_status == kArenaLearnedOk);
    assert(fake_open_calls == 1);
    assert(fake_open_blob == kWeights && fake_open_len == sizeof kWeights);
    assert(fake_open_config.version == kLearnedSeatConfigVersion);
    assert(fake_open_config.size == sizeof(ArenaLearnedSeatConfig));
    assert(fake_open_config.mode == kArenaLearnedModeLearned);
    assert(fake_open_config.reserved == 0);
    // Round boundaries and repeated opens never reload the policy.
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    window.reset_window();
    assert(window.open(0, 0) == kArenaLearnedOk);
    assert(fake_open_calls == 1);
}

static void a_policy_that_cannot_load_returns_the_planner()
{
    reset_fakes();
    fake_open_status = kArenaLearnedNoModel;
    SeatWindow window;
    window.mode = kArenaLearnedModeLearned;
    assert(window.open(0, 0) == kArenaLearnedNoModel);
    assert(!window.active());
    assert(window.open_status == kArenaLearnedNoModel);
    ArenaLearnedDecision out;
    assert(!window.decide(&window, 1.0, &out));
    assert(window.failures == 1 && window.learned_decisions == 0);
    // Close on a window that never opened must not reach the bridge.
    window.close();
    assert(fake_close_calls == 0);
    assert(!window.active() && !window.attempted);
}

static void a_learned_decision_reaches_the_caller_unchanged()
{
    reset_fakes();
    SeatWindow window;
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    fake_decision = learned_decision(-1, 1);
    ArenaLearnedDecision out;
    assert(window.decide(&window, 12.5, &out));
    assert(out.turn == -1 && out.source == kArenaLearnedSourceLearned);
    assert(out.action == 1 && out.has_action == 1);
    assert(fake_decide_time == 12.5);
    assert(window.decisions == 1 && window.learned_decisions == 1);
    assert(window.planner_decisions == 0);
    assert(window.last_fallback == kArenaLearnedFallbackNone);
}

static void a_seat_fallback_is_recorded_and_not_steered_as_learned()
{
    reset_fakes();
    SeatWindow window;
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    ArenaLearnedDecision decision = ArenaLearnedDecision();
    decision.turn = 1;
    decision.source = kArenaLearnedSourcePlanner;
    decision.reason = kArenaLearnedFallbackNonFiniteOutput;
    fake_decision = decision;
    ArenaLearnedDecision out;
    assert(window.decide(&window, 2.0, &out));
    // The decision exists, but it is the seat's planner, not the policy: the
    // client must steer this frame with the planner ABI instead.
    assert(out.source == kArenaLearnedSourcePlanner);
    assert(window.planner_decisions == 1 && window.learned_decisions == 0);
    assert(window.last_fallback == kArenaLearnedFallbackNonFiniteOutput);
    assert(window.decisions == 1);
}

static void a_status_fault_clears_the_decision_and_counts_once()
{
    reset_fakes();
    SeatWindow window;
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    fake_decide_status = kArenaLearnedBadArgument;  // ABI mismatch
    ArenaLearnedDecision out = learned_decision(1, 2);
    assert(!window.decide(&window, 3.0, &out));
    assert(out.turn == 0 && out.source == 0);
    assert(window.failures == 1);
    assert(window.decisions == 0 && window.learned_decisions == 0);
    assert(window.last_status == kArenaLearnedBadArgument);
    assert(window.consecutive_failures == 1);
    // A caller-side fault latches: the bridge is not asked again this session
    // and the policy is no longer wanted, so the planner steers every frame.
    assert(window.faulted);
    assert(!window.wants_learned());
    assert(!window.decide(&window, 3.5, &out));
    assert(fake_decide_calls == 1);
    assert(window.failures == 2);
    // Round boundaries keep the latch; a new session clears it.
    window.reset_window();
    assert(window.faulted && !window.wants_learned());
    window.close();
    assert(!window.faulted);
}

static void the_policy_is_disabled_and_restored_at_runtime()
{
    reset_fakes();
    SeatWindow window;
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    assert(window.set_mode(kArenaLearnedModePlanner) == kArenaLearnedOk);
    assert(fake_set_mode_calls == 1 && fake_set_mode_last == kArenaLearnedModePlanner);
    assert(window.mode == kArenaLearnedModePlanner);
    assert(!window.wants_learned());  // ordinary gameplay: planner only
    ArenaLearnedDecision out;
    assert(window.decide(&window, 4.0, &out));
    assert(!window.wants_learned());

    assert(window.set_mode(kArenaLearnedModeAuto) == kArenaLearnedOk);
    assert(window.mode == kArenaLearnedModeAuto && window.wants_learned());
    assert(fake_set_mode_last == kArenaLearnedModeAuto);

    // An invalid mode is refused and leaves the current mode in force.
    assert(window.set_mode(7) == kArenaLearnedBadConfig);
    assert(window.mode == kArenaLearnedModeAuto);
    assert(fake_set_mode_calls == 2);

    // A refused bridge-side switch keeps the previous mode and stays usable.
    fake_set_mode_status = kArenaLearnedNoModel;
    assert(window.set_mode(kArenaLearnedModeLearned) == kArenaLearnedNoModel);
    assert(window.mode == kArenaLearnedModeAuto);
    assert(window.active());
}

static void learned_mode_without_a_seat_is_refused()
{
    reset_fakes();
    fake_open_status = kArenaLearnedNoModel;
    SeatWindow window;
    assert(window.open(0, 0) == kArenaLearnedNoModel);
    assert(window.set_mode(kArenaLearnedModeLearned) == kArenaLearnedNoModel);
    assert(window.mode == kArenaLearnedModeAuto);
    assert(window.set_mode(kArenaLearnedModePlanner) == kArenaLearnedOk);
    assert(window.mode == kArenaLearnedModePlanner);
}

static void closing_releases_the_seat_once_and_reopens_cleanly()
{
    reset_fakes();
    SeatWindow window;
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    fake_decision = learned_decision(1, 2);
    ArenaLearnedDecision out;
    assert(window.decide(&window, 5.0, &out));
    assert(window.decisions == 1);

    window.close();
    assert(fake_close_calls == 1);
    assert(!window.active() && !window.attempted);
    assert(window.decisions == 0 && window.learned_decisions == 0);
    window.close();
    assert(fake_close_calls == 1);  // never a double close

    // A new capture window opens a fresh seat.
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    assert(fake_open_calls == 2);
    assert(window.active());
    window.close();
    assert(fake_close_calls == 2);
}

static void stats_pass_through_and_fail_without_a_seat()
{
    reset_fakes();
    SeatWindow window;
    ArenaLearnedSeatStats stats;
    assert(!window.stats(&stats));
    assert(window.open(kWeights, sizeof kWeights) == kArenaLearnedOk);
    fake_stats.decisions = 9;
    fake_stats.learned = 6;
    fake_stats.mode = kArenaLearnedModeAuto;
    assert(window.stats(&stats));
    assert(stats.decisions == 9 && stats.learned == 6);
    assert(!window.stats(0));
    fake_stats_status = kArenaLearnedBadArgument;
    assert(!window.stats(&stats));
}

static void names_cover_every_reason_the_bridge_can_report()
{
    assert(std::strcmp(fallback_name(kArenaLearnedFallbackNone), "none") == 0);
    assert(std::strcmp(fallback_name(kArenaLearnedFallbackLoadFailed), "load-failed") == 0);
    assert(std::strcmp(fallback_name(kArenaLearnedFallbackNonFiniteOutput),
                       "non-finite-output") == 0);
    assert(std::strcmp(fallback_name(kArenaLearnedFallbackPlannerUnavailable),
                       "planner-unavailable") == 0);
    assert(std::strcmp(fallback_name(99), "unknown") == 0);
    assert(std::strcmp(seat_mode_name(kArenaLearnedModePlanner), "planner") == 0);
    assert(std::strcmp(seat_mode_name(kArenaLearnedModeLearned), "learned") == 0);
    assert(std::strcmp(seat_mode_name(kArenaLearnedModeAuto), "auto") == 0);
    assert(std::strcmp(seat_mode_name(9), "unknown") == 0);
}

int main()
{
    the_closed_seam_keeps_the_planner_in_charge();
    modes_parse_from_the_environment();
    the_action_index_maps_onto_the_training_turns();
    opening_hands_the_bridge_a_well_formed_config_once();
    a_policy_that_cannot_load_returns_the_planner();
    a_learned_decision_reaches_the_caller_unchanged();
    a_seat_fallback_is_recorded_and_not_steered_as_learned();
    a_status_fault_clears_the_decision_and_counts_once();
    the_policy_is_disabled_and_restored_at_runtime();
    learned_mode_without_a_seat_is_refused();
    closing_releases_the_seat_once_and_reopens_cleanly();
    stats_pass_through_and_fail_without_a_seat();
    names_cover_every_reason_the_bridge_can_report();
    std::printf("c01 learned seat tests passed\n");
    return 0;
}
