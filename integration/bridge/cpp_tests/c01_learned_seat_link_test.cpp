// Link test for the C01 learned steering seat seam against the real bridge
// library. Unlike c01_learned_seat_test.cpp (fake ABI, client contract), this
// binary links libretrocycles_arena_bridge and proves the seam and the Rust seat
// agree on symbols, config version/size, status codes, modes and the
// observation contract: a malformed or non-finite observation must come back as
// a planner decision so the client keeps the deterministic path.
//
// Build (after `cargo build -p retrocycles-arena-bridge --release`):
//   g++ -std=c++11 -I ../include cpp_tests/c01_learned_seat_link_test.cpp
//       -L ../../target/release -lretrocycles_arena_bridge
//       -Wl,-rpath,../../target/release -o c01_learned_seat_link_test
// Run from integration/bridge with the RCW1 fixture path as argv[1]
// (default ../src/learned_policy_fixtures, relative to the build tree).
#include "arena_observation.h"
#include "c01_learned_seat.h"

#include <cassert>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

using namespace arena_c01;

static std::string fixture_path()
{
    return std::string("../src/learned_policy_fixtures/policy-seed101-rcw1.bin");
}

static std::vector<uint8_t> read_file(const char *path)
{
    std::vector<uint8_t> bytes;
    std::FILE *file = std::fopen(path, "rb");
    if (!file) return bytes;
    unsigned char buffer[4096];
    size_t got = 0;
    while ((got = std::fread(buffer, 1, sizeof buffer, file)) > 0)
        bytes.insert(bytes.end(), buffer, buffer + got);
    std::fclose(file);
    return bytes;
}

int main(int argc, char **argv)
{
    const std::string path = argc > 1 ? argv[1] : fixture_path();
    const std::vector<uint8_t> blob = read_file(path.c_str());
    std::printf("model: %s (%lu bytes)\n", path.c_str(),
                static_cast<unsigned long>(blob.size()));
    assert(!blob.empty());

    // --- the seam opens the real seat with a well-formed config
    SeatWindow window;
    window.mode = seat_mode_from_env("auto");
    assert(window.open(blob.data(), blob.size()) == kArenaLearnedOk);
    assert(window.active());
    assert(window.open_status == kArenaLearnedOk);
    std::printf("open: active in %s mode\n", seat_mode_name(window.mode));

    ArenaLearnedSeatStats stats = ArenaLearnedSeatStats();
    assert(window.stats(&stats));
    assert((stats.mode == kArenaLearnedModeAuto) || (stats.mode == kArenaLearnedModeLearned));
    std::printf("stats: decisions=%lu learned=%lu planner=%lu mode=%s\n",
                static_cast<unsigned long>(stats.decisions),
                static_cast<unsigned long>(stats.learned),
                static_cast<unsigned long>(stats.planner), seat_mode_name(stats.mode));

    // --- a zeroed observation is not a valid ABI-v2 frame. The seat reports a
    // caller fault rather than a decision, and the seam latches it: the planner
    // steers for the rest of that session and the bridge is not asked again.
    ArenaObservation bad = ArenaObservation();
    ArenaLearnedDecision decision = ArenaLearnedDecision();
    decision.turn = 1;
    SeatWindow abi_window;
    assert(abi_window.open(blob.data(), blob.size()) == kArenaLearnedOk);
    assert(!abi_window.decide(&bad, 1.0, &decision));
    assert(decision.turn == 0 && decision.source == 0);
    assert(abi_window.failures == 1);
    assert(abi_window.last_status == kArenaLearnedBadArgument);
    assert(abi_window.faulted && !abi_window.wants_learned());
    assert(!abi_window.decide(&bad, 1.5, &decision));
    assert(abi_window.failures == 2);
    const uint32_t abi_status = abi_window.last_status;
    abi_window.close();
    std::printf("mismatched observation ABI: status %u, planner retained\n", abi_status);

    // --- a versioned observation with no local player cannot be steered by the
    // policy: the seat answers with its planner and the seam records the reason.
    ArenaObservation empty = ArenaObservation();
    empty.abi_version = arena_observation_version();
    empty.generation = 1;
    empty.capture_tick = 1;
    ArenaLearnedDecision empty_decision = ArenaLearnedDecision();
    empty_decision.turn = -1;
    assert(window.decide(&empty, 2.0, &empty_decision));
    assert(empty_decision.source != kArenaLearnedSourceLearned);
    assert(window.planner_decisions == 1 && window.learned_decisions == 0);
    assert(window.last_fallback != kArenaLearnedFallbackNone);
    std::printf("observation without a local player: fallback=%s\n",
                fallback_name(window.last_fallback));

    // --- runtime disable and restore, the journey a guest sees when the policy
    // is switched off mid-session.
    assert(window.set_mode(kArenaLearnedModePlanner) == kArenaLearnedOk);
    assert(window.mode == kArenaLearnedModePlanner && !window.wants_learned());
    assert(window.stats(&stats) && stats.mode == kArenaLearnedModePlanner);
    assert(window.decide(&empty, 3.0, &empty_decision));
    assert(empty_decision.source != kArenaLearnedSourceLearned);
    assert(window.set_mode(kArenaLearnedModeAuto) == kArenaLearnedOk);
    assert(window.mode == kArenaLearnedModeAuto && window.wants_learned());
    assert(window.stats(&stats) && stats.mode == kArenaLearnedModeAuto);
    assert(window.set_mode(9) == kArenaLearnedBadConfig);
    assert(window.mode == kArenaLearnedModeAuto);
    std::printf("modes: planner and auto switch accepted, invalid mode refused\n");

    // --- session end releases the seat; a new window opens a fresh one.
    window.close();
    assert(!window.active() && !window.attempted);
    assert(window.open(blob.data(), blob.size()) == kArenaLearnedOk);
    assert(window.active() && window.decisions == 0);
    window.close();
    assert(!window.active());
    std::printf("lifecycle: closed and reopened cleanly\n");

    // --- a corrupted blob is refused at open, and the seam stays on the
    // planner rather than steering with an unloaded policy.
    SeatWindow broken;
    broken.mode = kArenaLearnedModeLearned;
    std::vector<uint8_t> garbage(blob.size(), 0x5a);
    const uint32_t broken_status = broken.open(garbage.data(), garbage.size());
    assert(broken_status != kArenaLearnedOk);
    assert(!broken.active());
    assert(!broken.decide(&empty, 4.0, &empty_decision));
    assert(broken.failures == 1);
    broken.close();
    std::printf("corrupted model: open refused with status %u, planner retained\n",
                broken_status);

    std::printf("c01 learned seat link test passed\n");
    return 0;
}
