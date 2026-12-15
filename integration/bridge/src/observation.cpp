// Sample native state after the simulation step. No C++ pointers escape the call.
#ifdef HAVE_ARENA_ENGINE_BRIDGE
#include "arena_abi_assertions.hpp"
#include "route_sampling.hpp"
#include "c01_measurement_window.hpp"
#include "c01_learned_seat.h"
#include "eAdvWall.h"
#include "eGrid.h"
#include "ePlayer.h"
#include "eTeam.h"
#include "tron/gCycle.h"
#include "tron/gWall.h"
#include "tron/gSensor.h"
#include "tDirectories.h"
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>
#ifdef _WIN32
#include <windows.h>
#endif

TransitionRecorder *g_transition_recorder = nullptr;
OutcomeRecorder *g_outcome_recorder = nullptr;
TransitionLinkRecorder *g_transition_link_recorder = nullptr;
NativeEventRecorder *g_native_event_recorder = nullptr;

namespace {
using Clock = std::chrono::steady_clock;
ArenaWallSegment walls[4096];
ArenaPlayerState players[64];
constexpr size_t sample_limit = 65536;
constexpr double route_record_sample_interval_us = 1e6 / 12.8;
double probe_samples_us[sample_limit], swap_intervals_us[sample_limit], swap_calls_us[sample_limit];
double loop_intervals_us[sample_limit];
size_t probe_saved = 0, interval_saved = 0, call_saved = 0, loop_saved = 0;
double percentile(double *samples, size_t count, double fraction)
{
    if (!count) return 0;
    std::sort(samples, samples + count);
    return samples[std::min(count - 1, static_cast<size_t>(fraction * (count - 1)))];
}
struct Metrics {
    uint64_t generation = 0, tick = 0, round_tick = 0, count = 0, rejected = 0;
    uint64_t last_observation_tick = 0;
    int last_error = 0;
    double capture_us = 0, rust_us = 0, max_age = 0;
    double last_sample_clock_us = 0;
    bool has_sampled = false;
    uint64_t last_sample_generation = 0;
    double last_sample_simulation_time = 0;
    uint64_t sampling_interval_skipped_steps = 0;
    uint64_t sampling_nonadvancing_time_skipped_steps = 0;
    bool preflight_enabled = false;
    uint64_t preflight_samples = 0, preflight_local_missing = 0;
    uint64_t preflight_rim_unverified = 0, preflight_invalid = 0;
    uint64_t preflight_local_reason[5] = {};
    uint64_t preflight_local_marker_zero = 0, preflight_local_marker_one = 0;
    uint64_t preflight_local_marker_multiple = 0;
    uint64_t preflight_rim_reason[9] = {};
    uint64_t preflight_rim_edges_min = 0, preflight_rim_edges_max = 0;
    uint64_t preflight_rim_vertices_min = 0, preflight_rim_vertices_max = 0;
    uint64_t preflight_geometry_changed_samples = 0;
    uint64_t preflight_rim_analysis_unverified = 0;
    uint64_t preflight_progress_rows = 0, preflight_progress_write_errors = 0;
    double preflight_last_progress_us = 0;
    std::vector<ArenaWallSegment> preflight_geometry;
    double first_us = 0, last_us = 0;
    uint32_t peak_trails = 0, peak_players = 0;
    uint64_t moving_samples = 0;
    ArenaCaptureSummary latest = {};
    ArenaBounds bounds = {};
    double frame_last = 0, frame_sum = 0, probe_us = 0;
    uint64_t frames = 0, probes = 0, stale = 0;
    double swap_start = 0, swap_last = 0, swap_block_sum = 0, swap_interval_sum = 0;
    uint64_t swaps = 0, swap_intervals = 0;
    double window_start_us = 0, window_end_us = 0, window_limit_us = 0;
    int64_t window_start_utc_us = 0, window_end_utc_us = 0;
    bool finished = false;
} metrics;
std::string preflight_requested_map_identity, preflight_effective_map_identity;
bool preflight_effective_map_fallback = false, preflight_map_identity_seen = false;
ArenaShadowSession *shadow = nullptr;
ArenaRouteRecorder *route_recorder = nullptr;
ArenaRouteRecordStats route_record_stats = {};
OutcomeRecorderStats outcome_stats = {};
int route_record_status = 0;
int transition_record_status = 0;
int outcome_record_status = 0;
int transition_link_record_status = 0;
int native_event_record_status = 0;
ArenaNativeEventStats native_event_stats = {};
int shadow_mode = 0;
int benchmark_error = 0;
int current_local_marker_reason = 0;

namespace {
// C01 preflight steering. The measurement window opens on the first valid
// observation whose preflight detail reports exactly one local marker
// (marker_one); steering acts only after that, through the native
// gCycle::Act path under the Policy action source (3), so the transition
// record carries the executed turn plus the observation it was based on.
arena_c01::SteeringMode c01_steering_mode = arena_c01::kSteeringDisabled;
bool c01_steering_mode_read = false;
arena_c01::MeasurementWindow c01_measurement_window;
int c01_last_decided_turn = 0;
double c01_last_decision_time = 0;
uint64_t c01_window_opened_tick = 0, c01_decisions = 0, c01_turns_issued = 0;

// Learned-seat wiring. The seat is opened when steering first acts after a
// session reset and closed on the next reset, so every capture window runs
// against exactly one seat. Policy blob: RETROCYCLES_ARENA_MODEL names the
// learned-weights file; when unset or unreadable the seat opens without weights
// and every decision falls back to the planner, so the capture still steers.
// RETROCYCLES_ARENA_SEAT_MODE picks planner/learned/auto and defaults to auto.
// The window keeps its own accounting so capture evidence shows which code
// steered and why the planner took over.
arena_c01::SeatWindow c01_seat;
uint64_t c01_learned_turns = 0, c01_planner_turns = 0;
ArenaLearnedSeatStats c01_seat_last_stats = {};

// Reads the model file into memory. Returns an empty vector exactly when no
// bytes were read (unset variable, unreadable file or empty file); in every
// case the seat still opens and the bridge decides which weights apply.
static std::vector<uint8_t> c01_read_model_file()
{
    std::vector<uint8_t> bytes;
    const char *path = std::getenv("RETROCYCLES_ARENA_MODEL");
    if (!path || !*path) return bytes;  // no override: seat uses its defaults
    std::FILE *file = std::fopen(path, "rb");
    if (!file) return bytes;  // unreadable: seat opens without weights
    if (std::fseek(file, 0, SEEK_END) != 0) { std::fclose(file); return bytes; }
    long size = std::ftell(file);
    if (size <= 0) { std::fclose(file); return bytes; }
    std::rewind(file);
    bytes.resize(static_cast<size_t>(size));
    size_t got = std::fread(bytes.data(), 1, bytes.size(), file);
    std::fclose(file);
    if (got == 0) bytes.clear();
    bytes.resize(got);
    return bytes;
}

// Opens the seat once per capture window in the mode the environment asks for.
// Learned mode without weights is refused by the bridge; a refusal leaves the
// window inactive and the deterministic planner in charge.
static void c01_seat_open()
{
    if (c01_seat.attempted) return;
    c01_seat.mode =
        arena_c01::seat_mode_from_env(std::getenv("RETROCYCLES_ARENA_SEAT_MODE"));
    std::vector<uint8_t> model = c01_read_model_file();
    c01_seat.open(model.empty() ? nullptr : model.data(), model.size());
}

}  // namespace
}  // namespace

// Exposed for tests and the capture verifier: one accounting window per
// capture session. arena_capture_c01_learned_reset starts a new window on the
// same open seat, so a round boundary does not reload the policy.
void arena_capture_c01_learned_reset()
{
    c01_learned_turns = 0;
    c01_planner_turns = 0;
    c01_seat.reset_window();
}

uint32_t arena_capture_c01_learned_open_status() { return c01_seat.open_status; }

uint32_t arena_capture_c01_learned_mode() { return c01_seat.mode; }

uint64_t arena_capture_c01_learned_turns() { return c01_learned_turns; }

uint64_t arena_capture_c01_planner_turns() { return c01_planner_turns; }

int arena_capture_c01_learned_active() { return c01_seat.active() ? 1 : 0; }

uint64_t arena_capture_c01_learned_decisions() { return c01_seat.decisions; }

uint64_t arena_capture_c01_learned_failures() { return c01_seat.failures; }

uint32_t arena_capture_c01_learned_last_fallback() { return c01_seat.last_fallback; }

uint32_t arena_capture_c01_learned_last_status() { return c01_seat.last_status; }

int arena_capture_c01_learned_faulted() { return c01_seat.faulted ? 1 : 0; }

// Runtime switch for the seat's mode: lets an operator or a test disable the
// learned policy mid-capture (kArenaLearnedModePlanner) and restore it without
// tearing the session down. Returns 1 when the switch was accepted.
int arena_capture_c01_learned_set_mode(uint32_t mode)
{
    return c01_seat.set_mode(mode) == kArenaLearnedOk ? 1 : 0;
}

const char *arena_capture_c01_learned_mode_name() { return arena_c01::seat_mode_name(c01_seat.mode); }

const char *arena_capture_c01_learned_fallback_name()
{
    return arena_c01::fallback_name(c01_seat.last_fallback);
}

const ArenaLearnedSeatStats *arena_capture_c01_learned_stats()
{
    if (!c01_seat.stats(&c01_seat_last_stats)) return nullptr;
    return &c01_seat_last_stats;
}

namespace {

arena_c01::SteeringMode c01_mode()
{
    if (!c01_steering_mode_read) {
        c01_steering_mode = arena_c01::steering_mode_from_env(
            std::getenv("RETROCYCLES_ARENA_STEERING"));
        c01_steering_mode_read = true;
    }
    return c01_steering_mode;
}

void reset_c01_session()
{
    c01_seat.close();
    c01_learned_turns = 0;
    c01_planner_turns = 0;
    c01_seat_last_stats = ArenaLearnedSeatStats();
    c01_measurement_window = arena_c01::MeasurementWindow();
    c01_last_decided_turn = 0;
    c01_last_decision_time = 0;
    c01_window_opened_tick = 0;
}

void c01_steering_apply(const ArenaObservation &obs, float time);

std::ofstream preflight_progress_stream;


double clock_us()
{
#ifdef _WIN32
    static const double scale = [] {
        LARGE_INTEGER frequency;
        return QueryPerformanceFrequency(&frequency) ? 1e6 / frequency.QuadPart : 0.;
    }();
    LARGE_INTEGER counter;
    if (scale && QueryPerformanceCounter(&counter))
        return counter.QuadPart * scale;
#endif
    return std::chrono::duration<double, std::micro>(Clock::now().time_since_epoch()).count();
}

int64_t utc_epoch_us()
{
    return std::chrono::duration_cast<std::chrono::microseconds>(
        std::chrono::system_clock::now().time_since_epoch()).count();
}

void write_preflight_progress(double now_us, bool force = false)
{
    if (!metrics.preflight_enabled || !preflight_progress_stream.is_open() ||
        !metrics.window_start_us) return;
    const double elapsed = now_us - metrics.window_start_us;
    if (!force && elapsed - metrics.preflight_last_progress_us < 1e6 &&
        elapsed < metrics.window_limit_us) return;
    preflight_progress_stream << elapsed / 1e6 << ',' << metrics.preflight_samples << ','
        << metrics.preflight_local_missing << ',' << metrics.preflight_local_marker_zero << ','
        << metrics.preflight_local_marker_one << ',' << metrics.preflight_local_marker_multiple << ','
        << metrics.preflight_rim_unverified << ',' << metrics.preflight_invalid << ','
        << metrics.preflight_rim_edges_min << ',' << metrics.preflight_rim_edges_max << ','
        << metrics.preflight_rim_vertices_min << ',' << metrics.preflight_rim_vertices_max << ','
        << metrics.preflight_geometry_changed_samples << ','
        << (preflight_map_identity_seen ? 1 : 0) << ','
        << (preflight_effective_map_fallback ? 1 : 0) << ','
        << metrics.preflight_rim_reason[0] << ',' << metrics.preflight_rim_reason[1] << ','
        << metrics.preflight_rim_reason[2] << ',' << metrics.preflight_rim_reason[3] << ','
        << metrics.preflight_rim_reason[4] << ',' << metrics.preflight_rim_reason[5] << ','
        << metrics.preflight_rim_reason[6] << ',' << metrics.preflight_rim_reason[7] << ','
        << metrics.preflight_rim_reason[8] << ','
        << metrics.preflight_local_reason[0] << ',' << metrics.preflight_local_reason[1] << ','
        << metrics.preflight_local_reason[2] << ',' << metrics.preflight_local_reason[3] << ','
        << metrics.preflight_local_reason[4] << ',' << metrics.preflight_rim_analysis_unverified << ','
        << (preflight_map_identity_seen ? preflight_requested_map_identity : "unknown") << ','
        << (preflight_map_identity_seen ? preflight_effective_map_identity : "unknown") << '\n';
    preflight_progress_stream.flush();
    if (preflight_progress_stream) ++metrics.preflight_progress_rows;
    else ++metrics.preflight_progress_write_errors;
    metrics.preflight_last_progress_us = elapsed;
}

uint64_t time_bits(double time)
{
    uint64_t bits;
    std::memcpy(&bits, &time, sizeof(bits));
    return bits;
}

ArenaCoord coord(const eCoord &point) { return {point.x, point.y}; }

bool append(ArenaObservation &obs, const eCoord &a, const eCoord &b, float height,
            uint32_t solid, uint32_t owner, uint32_t team)
{
    if (a.x == b.x && a.y == b.y)
        return true; // a newly created trail may not have grown yet
    if (obs.wall_count == sizeof(walls) / sizeof(*walls))
        return false;
    const size_t index = obs.wall_count++;
    walls[index] = {coord(a), coord(b), height, solid, owner, team, 0, index + 1};
    return true;
}

bool trails(ArenaObservation &obs, const tList<gNetPlayerWall> &list)
{
    for (int i = 0; i < list.Len(); ++i)
    {
        const auto *wall = list(i);
        const auto *cycle = wall ? wall->Cycle() : nullptr;
        if (cycle && !append(obs, wall->EndPoint(0), wall->EndPoint(1), 0.f, 0,
                             nNetObject::ID(cycle->Player()), nNetObject::ID(cycle->Team())))
            return false;
    }
    return true;
}

int capture_from_game(eGrid &grid, float time, uint32_t mode, ArenaObservation &obs)
{
    obs.abi_version = ARENA_OBSERVATION_ABI_VERSION;
    obs.generation = metrics.generation;
    obs.capture_tick = metrics.tick;
    obs.reserved[0] = time_bits(time);
    obs.game_state.round_tick = metrics.round_tick;
    obs.game_state.round_number = static_cast<uint32_t>(metrics.generation);
    obs.game_state.game_mode = mode;
    obs.walls = walls;
    obs.players = players;

    if (!se_rimWalls.Len()) return -5;
    obs.bounds.min = obs.bounds.max = coord(se_rimWalls(0)->EndPoint(0));
    std::vector<uint64_t> emitted_route_source_segments;
    emitted_route_source_segments.reserve(static_cast<size_t>(se_rimWalls.Len()));
    for (int i = 0; i < se_rimWalls.Len(); ++i) {
        const auto *rim = se_rimWalls(i);
        eCoord route_start = rim->EndPoint(0);
        eCoord route_end = rim->EndPoint(1);
        const auto *game_rim = dynamic_cast<const gWallRim *>(rim);
        if (game_rim && game_rim->HasRouteSourceSegment()) {
            const uint64_t source_id = game_rim->RouteSourceSegmentId();
            if (std::find(emitted_route_source_segments.begin(),
                          emitted_route_source_segments.end(), source_id) !=
                emitted_route_source_segments.end())
                continue;
            emitted_route_source_segments.push_back(source_id);
            route_start = game_rim->RouteSourceStart();
            route_end = game_rim->RouteSourceEnd();
        }
        for (const auto *p : {&route_start, &route_end}) {
            obs.bounds.min.x = std::min(obs.bounds.min.x, p->x);
            obs.bounds.min.y = std::min(obs.bounds.min.y, p->y);
            obs.bounds.max.x = std::max(obs.bounds.max.x, p->x);
            obs.bounds.max.y = std::max(obs.bounds.max.y, p->y);
        }
        if (!append(obs, route_start, route_end, rim->Height(), 1, 0, 0))
            return -4;
    }
    obs.game_state.arena_area = (obs.bounds.max.x - obs.bounds.min.x) *
                                (obs.bounds.max.y - obs.bounds.min.y);
    if (!trails(obs, sg_netPlayerWalls) || !trails(obs, sg_netPlayerWallsGridded))
        return -4;

    auto *local = ePlayer::PlayerConfig(0);
    if (metrics.preflight_enabled)
        current_local_marker_reason = local ? (local->netPlayer ? 3 : 2) : 1;
    bool local_cycle_found = false;
    for (int i = 0; i < grid.GameObjects().Len(); ++i) {
        const auto *cycle = dynamic_cast<const gCycle *>(grid.GameObjects()(i));
        const auto *player = cycle ? cycle->Player() : nullptr;
        if (!player || !player->ID()) continue;
        if (metrics.preflight_enabled && local && local->netPlayer &&
            static_cast<const ePlayerNetID *>(local->netPlayer) == player)
            local_cycle_found = true;
        if (obs.player_count == sizeof(players) / sizeof(*players)) return -4;
        const bool alive = cycle->Alive();
        const uint32_t flags = (alive ? 3u : 0u) | (player->IsHuman() ? 4u : 0u) |
            (local && static_cast<const ePlayerNetID *>(local->netPlayer) == player ? 8u : 0u) |
            (alive && cycle->CanMakeTurn(-1) ? 16u : 0u) |
            (alive && cycle->CanMakeTurn(1) ? 32u : 0u);
        players[obs.player_count++] = {
            player->ID(), nNetObject::ID(cycle->Team()), coord(cycle->Position()), coord(cycle->Direction()),
            cycle->Speed(), 0, flags, obs.game_state.round_number, 0,
            {time_bits(cycle->LastTime()), time_bits(cycle->GetLastTurnTime()), 0}
        };
        if (alive) ++obs.game_state.alive_players;
    }
    if (metrics.preflight_enabled) {
        if (local && local->netPlayer && local_cycle_found)
            current_local_marker_reason = 0;
        else if (local && local->netPlayer)
            current_local_marker_reason = 3;
    }
    obs.game_state.total_players = static_cast<uint32_t>(obs.player_count);
    return 0;
}

void submit_shadow(eGrid &grid, const ArenaObservation &obs)
{
    const auto *local = ePlayer::PlayerConfig(0);
    ePlayerNetID *player = local ? static_cast<ePlayerNetID *>(local->netPlayer) : nullptr;
    auto *cycle = player ? dynamic_cast<gCycle *>(player->Object()) : nullptr;
    if (!cycle || !cycle->Alive() || cycle->Grid() != &grid || cycle->Speed() <= 0) return;
    ArenaShadowProbes probes = {};
    probes.version = 1;
    probes.size = 72; // size of the existing planner's lookahead ABI
    probes.horizon = .35f;
    const double start = clock_us();
    const float speed = cycle->Speed(), range = std::min(speed * 1.1f, 100.f);
    const auto position = cycle->Position();
    const int winding = grid.DirectionWinding(cycle->Direction());
    const int turns[] = {0, -1, 1};
    auto cast = [&](eCoord p, eCoord d, uint32_t &hit) {
        gSensor sensor(cycle, p, d);
        sensor.SetInverseSpeed(1.f / speed);
        sensor.detect(range);
        hit = sensor.ehit ? 1u : 0u;
        return hit ? sensor.hit : range;
    };
    for (int i = 0; i < 3; ++i) {
        int heading = winding;
        grid.Turn(heading, turns[i]);
        auto direction = grid.GetDirection(heading);
        if (!(direction.NormSquared() > 0) || !std::isfinite(direction.NormSquared())) return;
        direction.Normalize();
        probes.headings[i] = coord(direction);
        probes.sensors[i].distance = cast(position, direction, probes.sensors[i].hit);
        const float delay = turns[i] ? cycle->GetTurnDelayDb() : 0.f;
        const float leg = speed * std::max(probes.horizon, delay);
        if (!std::isfinite(leg) || leg >= probes.sensors[i].distance * .85f ||
            (turns[i] && !cycle->CanMakeTurn(turns[i]))) continue;
        const auto endpoint = position + direction * leg;
        for (int j = 0; j < 3; ++j) {
            int exit = heading;
            grid.Turn(exit, turns[j]);
            auto d = grid.GetDirection(exit);
            if (!(d.NormSquared() > 0) || !std::isfinite(d.NormSquared())) return;
            d.Normalize();
            uint32_t hit;
            probes.exits[i][j] = cast(endpoint, d, hit);
        }
    }
    probes.next_turn[0] = cycle->GetNextTurn(-1);
    probes.next_turn[1] = cycle->GetNextTurn(1);
    metrics.probe_us += clock_us() - start;
    if (probe_saved < sample_limit) probe_samples_us[probe_saved++] = clock_us() - start;
    ++metrics.probes;
    arena_shadow_submit(shadow, &obs, &probes);
}
}

bool arena_capture_enabled()
{
    const char *value = std::getenv("RETROCYCLES_ARENA_DIAGNOSTICS");
    return value && std::strcmp(value, "1") == 0;
}

extern "C" void arena_preflight_set_map_identity(
    const char *requested_map, const char *effective_map, uint32_t used_fallback)
{
    const char *preflight = std::getenv("RETROCYCLES_ARENA_PREFLIGHT");
    if (!preflight || std::strcmp(preflight, "1") != 0) return;
    preflight_requested_map_identity = requested_map ? requested_map : "";
    preflight_effective_map_identity = effective_map ? effective_map : "";
    preflight_effective_map_fallback = used_fallback != 0;
    preflight_map_identity_seen = true;
}

// Startup-only fault localization. Disabled unless explicitly requested and
// never called from the observation or planner hot path.
static void arena_capture_startup_trace(const char *stage)
{
    const char *enabled = std::getenv("RETROCYCLES_ARENA_STARTUP_TRACE");
    if (!enabled || std::strcmp(enabled, "1") != 0) return;
    const tString path = tDirectories::Var().GetWritePath("arena-startup-trace.txt");
    std::ofstream out(static_cast<const char *>(path), std::ios::app);
    if (out) out << stage << '\n';
}

static unsigned arena_capture_traced_steps = 0;

void arena_capture_begin()
{
    arena_capture_startup_trace("begin");
    arena_capture_traced_steps = 0;
    metrics = Metrics{};
    reset_c01_session();
    route_recorder = nullptr;
    g_native_event_recorder = nullptr;
    route_record_stats = {};
    native_event_stats = {};
    outcome_stats = {};
    route_record_status = 0;
    transition_record_status = 0;
    outcome_record_status = 0;
    transition_link_record_status = 0;
    native_event_record_status = 0;
    probe_saved = interval_saved = call_saved = loop_saved = 0;
    shadow_mode = benchmark_error = 0;
    if (const char *preflight = std::getenv("RETROCYCLES_ARENA_PREFLIGHT"))
        metrics.preflight_enabled = std::strcmp(preflight, "1") == 0;
    if (metrics.preflight_enabled) {
        const tString path = tDirectories::Var().GetWritePath("arena-preflight-progress.csv");
        preflight_progress_stream.open(static_cast<const char *>(path), std::ios::out | std::ios::trunc);
        if (preflight_progress_stream)
            preflight_progress_stream << "elapsed_s,samples,local_missing,marker_zero,marker_one,marker_multiple,rim_unverified,invalid,edge_min,edge_max,vertex_min,vertex_max,geometry_changed,map_seen,map_fallback,rim_ok,rim_edge_count,rim_invalid_edge,rim_vertex_edge_count,rim_vertex_degree,rim_open_disconnected,rim_self_intersection,rim_mixed_turn,rim_degenerate,local_reason_present,local_reason_no_config,local_reason_no_net_player,local_reason_cycle_absent,local_reason_unclassified,rim_analysis_unverified,map_requested,map_effective\n";
        else
            ++metrics.preflight_progress_write_errors;
    }
    if (const char *seconds = std::getenv("RETROCYCLES_ARENA_BENCH_SECONDS")) {
        const double value = std::atof(seconds);
        if (std::isfinite(value) && value >= 5. && value <= 3600.)
            metrics.window_limit_us = value * 1e6;
        else benchmark_error = 1;
    }
    const char *mode = std::getenv("RETROCYCLES_ARENA_BENCH_MODE");
    const char *value = std::getenv("RETROCYCLES_ARENA_SHADOW");
    if (mode && std::strcmp(mode, "replay-shadow") == 0) {
        const char *path = std::getenv("RETROCYCLES_ARENA_REPLAY_FILE");
        shadow = path ? arena_shadow_begin_replay(path) : nullptr;
        if (shadow) shadow_mode = 1; else benchmark_error = 1;
    } else if ((mode && std::strcmp(mode, "probe-shadow") == 0) ||
               (!mode && value && std::strcmp(value, "1") == 0)) {
        shadow = arena_shadow_begin();
        if (shadow) shadow_mode = 2; else benchmark_error = 1;
    } else if (mode && std::strcmp(mode, "capture-only") != 0) benchmark_error = 1;
    if (const char *value = std::getenv("RETROCYCLES_ARENA_ROUTE_RECORD")) {
        if (std::strcmp(value, "1") == 0) {
            const tString path = tDirectories::Var().GetWritePath("arena-route");
            arena_capture_startup_trace("route_begin_before");
            route_recorder = arena_route_record_begin(static_cast<const char *>(path), &route_record_status);
            arena_capture_startup_trace("route_begin_after");
            g_transition_recorder = arena_transition_begin(static_cast<const char *>(path), &transition_record_status);
            arena_capture_startup_trace("transition_begin_after");
            g_outcome_recorder = arena_outcome_begin(static_cast<const char *>(path), &outcome_record_status);
            arena_capture_startup_trace("outcome_begin_after");
            g_transition_link_recorder = arena_transition_link_begin(static_cast<const char *>(path), &transition_link_record_status);
            arena_capture_startup_trace("link_begin_after");
            if (!arena_capture_bind_recorders(route_recorder, g_transition_recorder,
                                              g_outcome_recorder, g_transition_link_recorder)) {
                arena_capture_startup_trace("bind_failed");
                benchmark_error = 1;
                if (route_recorder) { arena_route_record_destroy(route_recorder); route_recorder = nullptr; }
                if (g_transition_recorder) { arena_transition_destroy(g_transition_recorder); g_transition_recorder = nullptr; }
                if (g_outcome_recorder) { arena_outcome_destroy(g_outcome_recorder); g_outcome_recorder = nullptr; }
                if (g_transition_link_recorder) { arena_transition_link_destroy(g_transition_link_recorder); g_transition_link_recorder = nullptr; }
            }
            else {
                arena_capture_startup_trace("bind_succeeded");
                g_native_event_recorder = arena_native_event_begin(
                    static_cast<const char *>(path), arena_transition_link_session_id(),
                    &native_event_record_status);
                if (!g_native_event_recorder) benchmark_error = 1;
            }
        }
    }
    arena_capture_startup_trace("begin_complete");
}

void arena_capture_frame(float gameTime)
{
    if (metrics.finished) return;
    if (gameTime < 0) { metrics.frame_last = 0; return; }
    const double now = clock_us();
    if (metrics.frame_last) {
        ++metrics.frames;
        metrics.frame_sum += now - metrics.frame_last;
        if (loop_saved < sample_limit) loop_intervals_us[loop_saved++] = now - metrics.frame_last;
    }
    metrics.frame_last = now;
    write_preflight_progress(now);
    if (metrics.window_limit_us && metrics.window_start_us &&
        now - metrics.window_start_us >= metrics.window_limit_us)
        arena_capture_finish();
}

void arena_capture_swap_begin()
{
    if (!metrics.generation) return;
    const double now = clock_us();
    if (metrics.swap_last) {
        ++metrics.swap_intervals;
        const double interval = now - metrics.swap_last;
        metrics.swap_interval_sum += interval;
        if (interval_saved < sample_limit) swap_intervals_us[interval_saved++] = interval;
    }
    metrics.swap_last = now;
    metrics.swap_start = now;
}

void arena_capture_swap_end()
{
    if (!metrics.swap_start) return;
    ++metrics.swaps;
    const double elapsed = clock_us() - metrics.swap_start;
    metrics.swap_block_sum += elapsed;
    if (call_saved < sample_limit) swap_calls_us[call_saved++] = elapsed;
    metrics.swap_start = 0;
}

void arena_capture_round()
{
    arena_capture_startup_trace("round_enter");
    ++metrics.generation;
    metrics.last_observation_tick = 0;
    reset_c01_session();
    if (shadow_mode == 2) arena_shadow_round(shadow, metrics.generation);
    metrics.round_tick = 0;
    arena_capture_startup_trace("round_exit");
}

void arena_capture_step(eGrid &grid, float time, uint32_t mode)
{
    const bool trace_step = arena_capture_traced_steps < 3;
    if (trace_step) arena_capture_startup_trace("step_enter");
    if (metrics.finished || !metrics.generation || !std::isfinite(time) || time < 0) return;
    if (!metrics.window_start_us) {
        metrics.window_start_us = clock_us();
        metrics.window_start_utc_us = utc_epoch_us();
    }
    ++metrics.tick;
    ++metrics.round_tick;
    const double sample_clock_us = clock_us();
    const bool source_time_advances = arena::route_sample_source_time_advances(
        metrics.has_sampled, metrics.last_sample_generation,
        metrics.last_sample_simulation_time, metrics.generation, time);
    if (metrics.has_sampled && !source_time_advances) {
        ++metrics.sampling_nonadvancing_time_skipped_steps;
        return;
    }
    if (metrics.has_sampled &&
        sample_clock_us - metrics.last_sample_clock_us < route_record_sample_interval_us) {
        ++metrics.sampling_interval_skipped_steps;
        return;
    }
    if (trace_step) ++arena_capture_traced_steps;
    metrics.has_sampled = true;
    metrics.last_sample_clock_us = sample_clock_us;
    metrics.last_sample_generation = metrics.generation;
    metrics.last_sample_simulation_time = time;
    const double start = clock_us();
    ArenaObservation obs = {};
    if (trace_step) arena_capture_startup_trace("capture_before");
    const int captured = capture_from_game(grid, time, mode, obs);
    if (trace_step) arena_capture_startup_trace("capture_after");
    const double bridged = clock_us();
    ArenaCaptureSummary summary = {};
    const int status = captured ? captured :
        arena_validate_and_construct(&obs, metrics.generation, metrics.tick, &summary);
    if (trace_step) arena_capture_startup_trace("validate_after");
    const double end = clock_us();
    if (!metrics.count && !metrics.rejected) metrics.first_us = start;
    metrics.last_us = end;
    metrics.capture_us += bridged - start;
    metrics.rust_us += end - bridged;
    if (status) {
        if (metrics.preflight_enabled) ++metrics.preflight_invalid;
        if (route_recorder) arena_route_record_reject(route_recorder);
        ++metrics.rejected;
        metrics.last_error = status;
        if (status == -3) ++metrics.stale;
    } else {
        if (metrics.preflight_enabled) {
            ++metrics.preflight_samples;
            const uint32_t quality = arena_route_preflight_check(
                &obs, metrics.generation, metrics.tick);
            ArenaRoutePreflightDetail detail = {};
            const int detail_status = arena_route_preflight_detail(
                &obs, metrics.generation, metrics.tick, &detail);
            if (!(quality & 1u)) ++metrics.preflight_local_missing;
            if (!(quality & 2u)) ++metrics.preflight_rim_unverified;
            if (quality & ~3u) ++metrics.preflight_invalid;
            if (detail_status != 0) ++metrics.preflight_invalid;
            else {
                if (detail.local_marker_count == 0) ++metrics.preflight_local_marker_zero;
                else if (detail.local_marker_count == 1) ++metrics.preflight_local_marker_one;
                else ++metrics.preflight_local_marker_multiple;
                const uint32_t local_reason = detail.local_marker_count == 1 ? 0u :
                    (detail.local_marker_count == 0 ?
                        static_cast<uint32_t>(current_local_marker_reason) : 4u);
                if (local_reason < 5) ++metrics.preflight_local_reason[local_reason];
                if (detail.rim_rejection < 9) ++metrics.preflight_rim_reason[detail.rim_rejection];
                if (!(quality & 2u) && detail.rim_rejection == 0)
                    ++metrics.preflight_rim_analysis_unverified;
                if (!metrics.preflight_rim_edges_min) {
                    metrics.preflight_rim_edges_min = metrics.preflight_rim_edges_max = detail.rim_edge_count;
                    metrics.preflight_rim_vertices_min = metrics.preflight_rim_vertices_max = detail.rim_vertex_count;
                } else {
                    metrics.preflight_rim_edges_min = std::min<uint64_t>(metrics.preflight_rim_edges_min, detail.rim_edge_count);
                    metrics.preflight_rim_edges_max = std::max<uint64_t>(metrics.preflight_rim_edges_max, detail.rim_edge_count);
                    metrics.preflight_rim_vertices_min = std::min<uint64_t>(metrics.preflight_rim_vertices_min, detail.rim_vertex_count);
                    metrics.preflight_rim_vertices_max = std::max<uint64_t>(metrics.preflight_rim_vertices_max, detail.rim_vertex_count);
                }
                if (metrics.preflight_geometry.empty()) {
                    for (size_t i = 0; i < obs.wall_count; ++i)
                        if (obs.walls[i].obstacle == 1)
                            metrics.preflight_geometry.push_back(obs.walls[i]);
                } else {
                    size_t rim_index = 0;
                    bool same = true;
                    for (size_t i = 0; i < obs.wall_count; ++i) {
                        if (obs.walls[i].obstacle != 1) continue;
                        if (rim_index >= metrics.preflight_geometry.size()) { same = false; break; }
                        const auto &saved = metrics.preflight_geometry[rim_index++];
                        const auto &current = obs.walls[i];
                        if (saved.start.x != current.start.x || saved.start.y != current.start.y ||
                            saved.end.x != current.end.x || saved.end.y != current.end.y ||
                            saved.height != current.height) same = false;
                    }
                    if (rim_index != metrics.preflight_geometry.size()) same = false;
                    if (!same) ++metrics.preflight_geometry_changed_samples;
                }
            }
        }
        if (trace_step) arena_capture_startup_trace("submit_before");
        if (route_recorder && arena_route_record_submit(route_recorder, &obs) == 1)
            metrics.last_observation_tick = metrics.tick;
        if (trace_step) arena_capture_startup_trace("submit_after");
        ++metrics.count;
        metrics.peak_trails = std::max(metrics.peak_trails, summary.trails);
        metrics.peak_players = std::max(metrics.peak_players, summary.players);
        if (metrics.latest.players == summary.players &&
            (metrics.latest.player_x_sum != summary.player_x_sum ||
             metrics.latest.player_y_sum != summary.player_y_sum))
            ++metrics.moving_samples;
        metrics.latest = summary;
        metrics.bounds = obs.bounds;
        if (shadow_mode == 2) submit_shadow(grid, obs);
        else if (shadow_mode == 1) arena_shadow_submit_replay(shadow);
        if (trace_step) arena_capture_startup_trace("shadow_after");
        for (size_t i = 0; i < obs.player_count; ++i) {
            double sampled;
            std::memcpy(&sampled, &players[i].reserved[0], sizeof(sampled));
            if (players[i].flags & 1u)
                metrics.max_age = std::max(metrics.max_age, std::abs(time - sampled));
        }
        if (c01_mode() != arena_c01::kSteeringDisabled) {
            ArenaRoutePreflightDetail c01_detail = {};
            if (arena_route_preflight_detail(&obs, metrics.generation, metrics.tick, &c01_detail) == 0) {
                if (c01_measurement_window.observe(
                        c01_detail.local_marker_count, metrics.generation, metrics.tick))
                    c01_window_opened_tick = metrics.tick;
                if (arena_c01::steering_act_allowed(c01_mode(), c01_measurement_window))
                    c01_steering_apply(obs, time);
            }
        }
    }
    if (trace_step) arena_capture_startup_trace("step_exit");
}

namespace {
void c01_steering_apply(const ArenaObservation &obs, float time)
{
    const ArenaBounds &bounds = obs.bounds;
    auto *local = ePlayer::PlayerConfig(0);
    ePlayerNetID *player = local ? static_cast<ePlayerNetID *>(local->netPlayer) : nullptr;
    gCycle *cycle = player ? dynamic_cast<gCycle *>(player->Object()) : nullptr;
    if (!cycle || !cycle->Alive()) return;
    const auto position = cycle->Position(), direction = cycle->Direction();
    ArenaSteeringInput input = {};
    input.position[0] = position.x;
    input.position[1] = position.y;
    input.direction[0] = direction.x;
    input.direction[1] = direction.y;
    input.centre[0] = (bounds.min.x + bounds.max.x) * 0.5;
    input.centre[1] = (bounds.min.y + bounds.max.y) * 0.5;
    input.speed = cycle->Speed();
    input.previous_turn = static_cast<int8_t>(c01_last_decided_turn);
    input.simulation_time = time;
    input.last_decision_time = c01_last_decision_time;
    ArenaSteeringDecision decision = {};
    // Seat decide: the seat is opened lazily on the first acting frame in the
    // mode RETROCYCLES_ARENA_SEAT_MODE selects (auto when unset). Only a
    // decision the seat reports as the policy's steers the cycle, and only a
    // turn reaches gCycle::Act. An absent seat, an open refusal, a decide fault
    // or a seat-internal fallback all hand the frame to the deterministic
    // planner below, so a missing or broken policy changes nothing a guest sees.
    c01_seat_open();
    ArenaLearnedDecision learned = {};
    if (c01_seat.wants_learned() && c01_seat.decide(&obs, time, &learned) &&
        learned.source == kArenaLearnedSourceLearned) {
        ++c01_decisions;
        if (!arena_c01::seat_turn_acts(learned.turn)) return;  // straight: hold heading
        c01_last_decision_time = time;
        c01_last_decided_turn = learned.turn;
        TransitionActionSourceGuard guard(3);  // Policy: learned seat decision
        cycle->Act(learned.turn < 0 ? &eGameObject::se_turnLeft : &eGameObject::se_turnRight,
                   1);
        ++c01_learned_turns;
        ++c01_turns_issued;
        return;
    }
    // Deterministic planner: the same cadence, hysteresis and reason handling a
    // capture without a policy uses.
    if (arena_c01_steering_decide(&input, &decision) != 0) {
        return;
    }
    ++c01_decisions;
    if (decision.reason == ARENA_STEERING_REASON_CADENCE) return;
    c01_last_decision_time = time;
    c01_last_decided_turn = decision.turn;
    // Fresh turns act; hysteresis holds (5) keep the turn already executed, so
    // only a new decision ever reaches gCycle::Act.
    if (decision.reason < ARENA_STEERING_REASON_TURN_LEFT ||
        decision.reason > ARENA_STEERING_REASON_REVERSE_RIGHT || decision.turn == 0)
        return;
    TransitionActionSourceGuard guard(3);  // Policy: C01 steering decision
    cycle->Act(decision.turn < 0 ? &eGameObject::se_turnLeft : &eGameObject::se_turnRight, 1);
    ++c01_planner_turns;
    ++c01_turns_issued;
}
}  // namespace

extern "C" uint32_t arena_c01_steering_mode_value(void)
{
    return static_cast<uint32_t>(c01_mode());
}

extern "C" uint32_t arena_c01_measurement_window_open(void)
{
    return c01_measurement_window.open ? 1u : 0u;
}

extern "C" uint64_t arena_c01_measurement_window_tick(void)
{
    return c01_window_opened_tick;
}

extern "C" uint64_t arena_c01_decisions_taken(void)
{
    return c01_decisions;
}

extern "C" uint64_t arena_c01_turns_issued(void)
{
    return c01_turns_issued;
}

static int arena_capture_record_outcome_impl(OutcomeEvent *event, uint64_t *native_event_id)
{
    if (native_event_id) *native_event_id = 0;
    if (!event || !metrics.generation || !metrics.tick) return 0;
    uint64_t nativeEventId = 0;
    if (g_native_event_recorder) {
        ArenaNativeEventInput input = {};
        switch (event->event_type) {
        case 0: input.kind = ARENA_NATIVE_EVENT_COLLISION; break;
        case 1: input.kind = ARENA_NATIVE_EVENT_DEATH_CONFIRMED; break;
        case 2: case 3: case 4: case 5:
            input.kind = ARENA_NATIVE_EVENT_ROUND_AGGREGATE;
            break;
        case 6: input.kind = ARENA_NATIVE_EVENT_SESSION_INTERRUPTED; break;
        default: input.kind = ARENA_NATIVE_EVENT_UNCLASSIFIED_OUTCOME; break;
        }
        input.relation = input.kind == ARENA_NATIVE_EVENT_ROUND_AGGREGATE ?
            ARENA_NATIVE_RELATION_AGGREGATE : ARENA_NATIVE_RELATION_NONE;
        input.attribution_state = input.kind == ARENA_NATIVE_EVENT_ROUND_AGGREGATE ?
            ARENA_NATIVE_ATTRIBUTION_AGGREGATE : ARENA_NATIVE_ATTRIBUTION_UNAVAILABLE;
        input.generation = metrics.generation;
        input.round = static_cast<uint32_t>(metrics.generation);
        input.player_id = event->player_id;
        input.other_player_id = event->opponent_id;
        input.callback_tick = metrics.tick;
        input.value = event->event_type;
        nativeEventId = arena_native_event_emit(g_native_event_recorder, &input);
        if (!nativeEventId) benchmark_error = 1;
    }
    if (!g_outcome_recorder || !g_transition_link_recorder) {
        if (native_event_id) *native_event_id = nativeEventId;
        return 0;
    }
    std::memcpy(event->session_id, arena_transition_link_session_id(), 16);
    event->episode_id = metrics.generation;
    event->round_number = static_cast<uint32_t>(metrics.generation);
    event->capture_tick = metrics.tick;
    const int result = arena_capture_outcome_push(g_outcome_recorder,
                                                   g_transition_link_recorder, event);
    if (result != 1) benchmark_error = 1;
    if (native_event_id) *native_event_id = nativeEventId;
    return result;
}

int arena_capture_record_outcome(OutcomeEvent *event)
{
    return arena_capture_record_outcome_impl(event, nullptr);
}

uint64_t arena_capture_record_outcome_identity(OutcomeEvent *event)
{
    uint64_t nativeEventId = 0;
    (void)arena_capture_record_outcome_impl(event, &nativeEventId);
    return nativeEventId;
}

int arena_capture_record_transition(TransitionRecord *record)
{
    if (!record || !g_transition_recorder || !metrics.generation || !metrics.tick) return 0;
    std::memcpy(record->session_id, arena_transition_link_session_id(), 16);
    record->episode_id = metrics.generation;
    record->round_number = static_cast<uint32_t>(metrics.generation);
    record->capture_tick = metrics.tick;
    if (record->pre_action_tick > metrics.tick)
        record->pre_action_tick = 0;
    const int result = arena_transition_push(g_transition_recorder, record);
    if (result != 1) benchmark_error = 1;
    return result;
}

uint64_t arena_capture_record_native_action(uint32_t player_id, int32_t turn,
                                           uint64_t source_observation_generation,
                                           uint64_t source_observation_tick)
{
    if (!g_native_event_recorder || !metrics.generation || !metrics.tick) return 0;
    ArenaNativeEventInput input = {};
    input.kind = ARENA_NATIVE_EVENT_ACTION;
    input.generation = metrics.generation;
    input.round = static_cast<uint32_t>(metrics.generation);
    input.player_id = player_id;
    input.callback_tick = metrics.tick;
    input.source_observation_tick = source_observation_tick;
    input.source_observation_generation = source_observation_generation;
    input.value = turn;
    input.action_source = sg_GetTransitionActionSource();
    input.attribution_state = ARENA_NATIVE_ATTRIBUTION_DIRECT;
    const uint64_t id = arena_native_event_emit(g_native_event_recorder, &input);
    if (!id) benchmark_error = 1;
    return id;
}

uint64_t arena_capture_record_native_collision(uint32_t player_id)
{
    if (!g_native_event_recorder || !metrics.generation || !metrics.tick) return 0;
    ArenaNativeEventInput input = {};
    input.kind = ARENA_NATIVE_EVENT_COLLISION;
    input.generation = metrics.generation;
    input.round = static_cast<uint32_t>(metrics.generation);
    input.player_id = player_id;
    input.callback_tick = metrics.tick;
    input.attribution_state = ARENA_NATIVE_ATTRIBUTION_UNAVAILABLE;
    const uint64_t id = arena_native_event_emit(g_native_event_recorder, &input);
    if (!id) benchmark_error = 1;
    return id;
}

void arena_capture_record_native_death(uint32_t player_id, uint64_t collision_event_id)
{
    if (!g_native_event_recorder || !metrics.generation || !metrics.tick || !collision_event_id) return;
    ArenaNativeEventInput input = {};
    input.kind = ARENA_NATIVE_EVENT_DEATH_FROM_COLLISION;
    input.relation = ARENA_NATIVE_RELATION_RESULT_OF_EVENT;
    input.related_event_sequence = collision_event_id;
    input.generation = metrics.generation;
    input.round = static_cast<uint32_t>(metrics.generation);
    input.player_id = player_id;
    input.callback_tick = metrics.tick;
    input.attribution_state = ARENA_NATIVE_ATTRIBUTION_DIRECT;
    if (!arena_native_event_emit(g_native_event_recorder, &input)) benchmark_error = 1;
}

void arena_capture_finish()
{
    if (metrics.finished) return;
    write_preflight_progress(clock_us(), true);
    metrics.finished = true;
    metrics.window_end_us = clock_us();
    metrics.window_end_utc_us = utc_epoch_us();
    const double finish_start = clock_us();
    if (g_native_event_recorder) {
        arena_native_event_finish(g_native_event_recorder, &native_event_stats);
        g_native_event_recorder = nullptr;
        if (native_event_stats.dropped || native_event_stats.write_errors) benchmark_error = 1;
    }
    if (route_recorder) {
        arena_route_record_shutdown(route_recorder, &route_record_stats);
        arena_route_record_destroy(route_recorder);
        route_recorder = nullptr;
    }
    TransitionRecorderStats transition_stats = {};
    TransitionLinkRecorderStats transition_link_stats = {};
    if (g_transition_recorder) {
        arena_transition_finish(g_transition_recorder, &transition_stats);
        // finish consumes this handle under the existing C ABI contract.
        g_transition_recorder = nullptr;
    }
    if (g_outcome_recorder) {
        arena_outcome_finish(g_outcome_recorder, &outcome_stats);
        // finish consumes this handle under the existing C ABI contract.
        g_outcome_recorder = nullptr;
    }
    if (g_transition_link_recorder) {
        arena_transition_link_finish(g_transition_link_recorder, &transition_link_stats);
        // finish consumes this handle under the existing C ABI contract.
        g_transition_link_recorder = nullptr;
    }
    if (shadow) {
        const tString path = tDirectories::Var().GetWritePath("arena-shadow.csv");
        arena_shadow_finish(shadow, static_cast<const char *>(path));
        shadow = nullptr;
    }
    const double shadow_finish_us = clock_us() - finish_start;
    const double samples = double(metrics.count + metrics.rejected);
    std::ofstream out;
    if (!tDirectories::Var().Open(out, "arena-capture.txt")) return;
    const double duration = (metrics.last_us - metrics.first_us) / 1e6;
    const double sample_denominator = samples > 0 ? samples : 1;
    out << "accepted=" << metrics.count << " rejected=" << metrics.rejected
        << " route_record_status=" << route_record_status
        << " route_record_accepted=" << route_record_stats.accepted
        << " route_record_rejected=" << route_record_stats.rejected
        << " route_record_queue_full=" << route_record_stats.queue_full
        << " route_record_written=" << route_record_stats.written
        << " route_record_dropped=" << route_record_stats.dropped
        << " route_record_capacity_drops=" << route_record_stats.capacity_drops
        << " route_record_chunks=" << route_record_stats.chunks
        << " route_record_write_errors=" << route_record_stats.write_errors
        << " route_record_worker_failed=" << route_record_stats.worker_failed
        << " route_record_capacity_records=4096"
        << " route_record_remaining_capacity_records="
        << (route_record_stats.accepted < 4096 ? 4096 - route_record_stats.accepted : 0)
        << " route_record_supported_duration_s=300"
        << " route_record_supported_rate_hz=12.8"
        << " route_record_sampling_policy=steady_monotonic_interval"
        << " route_record_sampling_interval_us=" << route_record_sample_interval_us
        << " route_record_sampling_skipped_steps="
        << (metrics.tick >= metrics.count + metrics.rejected ?
            metrics.tick - metrics.count - metrics.rejected : 0)
        << " route_record_sampling_interval_skipped_steps="
        << metrics.sampling_interval_skipped_steps
        << " route_record_sampling_nonadvancing_time_skipped_steps="
        << metrics.sampling_nonadvancing_time_skipped_steps
        << " route_record_capacity_scope=recorder_start_to_finish_observation_submissions"
        << " route_record_copy_total_us=" << route_record_stats.copy_ns_total / 1000.
        << " route_record_copy_max_us=" << route_record_stats.copy_ns_max / 1000.
        << " route_preflight_enabled=" << (metrics.preflight_enabled ? 1 : 0)
        << " route_preflight_samples=" << metrics.preflight_samples
        << " route_preflight_local_missing=" << metrics.preflight_local_missing
        << " route_preflight_rim_unverified=" << metrics.preflight_rim_unverified
        << " route_preflight_invalid=" << metrics.preflight_invalid
        << " route_preflight_progress_rows=" << metrics.preflight_progress_rows
        << " route_preflight_progress_write_errors=" << metrics.preflight_progress_write_errors
        << " route_preflight_map_requested="
        << (!preflight_map_identity_seen ? "unknown" : preflight_requested_map_identity)
        << " route_preflight_map_effective="
        << (!preflight_map_identity_seen ? "unknown" : preflight_effective_map_identity)
        << " route_preflight_map_identity_seen=" << (preflight_map_identity_seen ? 1 : 0)
        << " route_preflight_map_fallback=" << (preflight_effective_map_fallback ? 1 : 0)
        << " route_preflight_rim_edges_min=" << metrics.preflight_rim_edges_min
        << " route_preflight_rim_edges_max=" << metrics.preflight_rim_edges_max
        << " route_preflight_rim_vertices_min=" << metrics.preflight_rim_vertices_min
        << " route_preflight_rim_vertices_max=" << metrics.preflight_rim_vertices_max
        << " route_preflight_geometry_snapshot_edges=" << metrics.preflight_geometry.size()
        << " route_preflight_geometry_changed_samples=" << metrics.preflight_geometry_changed_samples
        << " route_preflight_rim_analysis_unverified=" << metrics.preflight_rim_analysis_unverified
        << " route_preflight_local_reason_present=" << metrics.preflight_local_reason[0]
        << " route_preflight_local_reason_no_config=" << metrics.preflight_local_reason[1]
        << " route_preflight_local_reason_no_net_player=" << metrics.preflight_local_reason[2]
        << " route_preflight_local_reason_cycle_absent=" << metrics.preflight_local_reason[3]
        << " route_preflight_local_reason_unclassified=" << metrics.preflight_local_reason[4]
        << " route_preflight_local_marker_zero=" << metrics.preflight_local_marker_zero
        << " route_preflight_local_marker_one=" << metrics.preflight_local_marker_one
        << " route_preflight_local_marker_multiple=" << metrics.preflight_local_marker_multiple
        << " route_preflight_rim_reason_none=" << metrics.preflight_rim_reason[0]
        << " route_preflight_rim_reason_edge_count=" << metrics.preflight_rim_reason[1]
        << " route_preflight_rim_reason_invalid_edge=" << metrics.preflight_rim_reason[2]
        << " route_preflight_rim_reason_vertex_edge_count=" << metrics.preflight_rim_reason[3]
        << " route_preflight_rim_reason_vertex_degree=" << metrics.preflight_rim_reason[4]
        << " route_preflight_rim_reason_open_disconnected=" << metrics.preflight_rim_reason[5]
        << " route_preflight_rim_reason_self_intersection=" << metrics.preflight_rim_reason[6]
        << " route_preflight_rim_reason_mixed_turn=" << metrics.preflight_rim_reason[7]
        << " route_preflight_rim_reason_degenerate=" << metrics.preflight_rim_reason[8]
        << " route_preflight_status=" << (!metrics.preflight_enabled ? "not_run" :
            (metrics.preflight_samples && !metrics.preflight_local_missing &&
             !metrics.preflight_rim_unverified && !metrics.preflight_invalid ? "pass" : "fail"))
        << " outcome_record_status=" << outcome_record_status
        << " outcome_record_accepted=" << outcome_stats.accepted
        << " outcome_record_pushed=" << outcome_stats.pushed
        << " outcome_record_dropped=" << outcome_stats.dropped
        << " outcome_record_capacity_drops=" << outcome_stats.capacity_drops
        << " outcome_record_written=" << outcome_stats.written
        << " outcome_record_chunks=" << outcome_stats.chunks
        << " outcome_record_write_errors=" << outcome_stats.write_errors
        << " transition_record_status=" << transition_record_status
        << " transition_record_accepted=" << transition_stats.accepted
        << " transition_record_pushed=" << transition_stats.pushed
        << " transition_record_written=" << transition_stats.written
        << " transition_record_dropped=" << transition_stats.dropped
        << " transition_record_capacity_drops=" << transition_stats.capacity_drops
        << " transition_record_write_errors=" << transition_stats.write_errors
        << " transition_record_chunks=" << transition_stats.chunks
        << " transition_link_record_status=" << transition_link_record_status
        << " transition_link_record_accepted=" << transition_link_stats.accepted
        << " transition_link_record_pushed=" << transition_link_stats.pushed
        << " transition_link_record_written=" << transition_link_stats.written
        << " transition_link_record_dropped=" << transition_link_stats.dropped
        << " transition_link_record_capacity_drops=" << transition_link_stats.capacity_drops
        << " transition_link_record_write_errors=" << transition_link_stats.write_errors
        << " transition_link_record_chunks=" << transition_link_stats.chunks
        << " native_event_record_status=" << native_event_record_status
        << " native_event_accepted=" << native_event_stats.accepted
        << " native_event_persisted=" << native_event_stats.persisted
        << " native_event_dropped=" << native_event_stats.dropped
        << " native_event_write_errors=" << native_event_stats.write_errors
        << " last_error=" << metrics.last_error << " generations=" << metrics.generation
        << " steps=" << metrics.tick << " duration_s=" << duration
        << " capture_hz=" << (duration > 0 && samples > 0 ? (samples - 1) / duration : 0)
        << " capture_mean_us=" << metrics.capture_us / sample_denominator
        << " validation_mean_us=" << metrics.rust_us / sample_denominator
        << " max_live_age_ms=" << metrics.max_age * 1000
        << " peak_trails=" << metrics.peak_trails << " peak_players=" << metrics.peak_players
        << " position_sum_changes=" << metrics.moving_samples
        << " stale=" << metrics.stale << " probe_samples=" << metrics.probes
        << " probe_mean_us=" << (metrics.probes ? metrics.probe_us / metrics.probes : 0)
        << " game_loop_mean_us=" << (metrics.frames ? metrics.frame_sum / metrics.frames : 0)
        << " game_loop_intervals=" << metrics.frames << "\n"
        << "game_loop_median_us=" << percentile(loop_intervals_us, loop_saved, .5)
        << " game_loop_p95_us=" << percentile(loop_intervals_us, loop_saved, .95)
        << " game_loop_p99_us=" << percentile(loop_intervals_us, loop_saved, .99)
        << " game_loop_max_us=" << percentile(loop_intervals_us, loop_saved, 1.)
        << " benchmark_window_s=" << (metrics.window_start_us ?
            (metrics.window_end_us - metrics.window_start_us) / 1e6 : 0)
        << " benchmark_start_utc_us=" << metrics.window_start_utc_us
        << " benchmark_end_utc_us=" << metrics.window_end_utc_us << "\n"
        << "swap_calls=" << metrics.swaps << " swap_interval_mean_us="
        << (metrics.swap_intervals ? metrics.swap_interval_sum / metrics.swap_intervals : 0)
        << " swap_call_mean_us=" << (metrics.swaps ? metrics.swap_block_sum / metrics.swaps : 0)
        << " swap_intervals=" << metrics.swap_intervals << "\n"
        << "benchmark_mode=" << shadow_mode << " benchmark_error=" << benchmark_error << "\n"
        << "probe_median_us=" << percentile(probe_samples_us, probe_saved, .5)
        << " probe_p95_us=" << percentile(probe_samples_us, probe_saved, .95)
        << " probe_p99_us=" << percentile(probe_samples_us, probe_saved, .99)
        << " probe_max_us=" << percentile(probe_samples_us, probe_saved, 1.)
        << " swap_interval_median_us=" << percentile(swap_intervals_us, interval_saved, .5)
        << " swap_interval_p95_us=" << percentile(swap_intervals_us, interval_saved, .95)
        << " swap_interval_p99_us=" << percentile(swap_intervals_us, interval_saved, .99)
        << " swap_interval_max_us=" << percentile(swap_intervals_us, interval_saved, 1.)
        << " swap_call_median_us=" << percentile(swap_calls_us, call_saved, .5)
        << " swap_call_p95_us=" << percentile(swap_calls_us, call_saved, .95)
        << " swap_call_p99_us=" << percentile(swap_calls_us, call_saved, .99)
        << " swap_call_max_us=" << percentile(swap_calls_us, call_saved, 1.)
        << " shadow_finish_us=" << shadow_finish_us << "\n"
        << "rust_walls=" << metrics.latest.walls << " rust_trails=" << metrics.latest.trails
        << " rust_players=" << metrics.latest.players << " rust_alive=" << metrics.latest.alive
        << " rust_x_sum=" << metrics.latest.player_x_sum << " rust_y_sum=" << metrics.latest.player_y_sum
        << " bounds=" << metrics.bounds.min.x << "," << metrics.bounds.min.y << ":"
        << metrics.bounds.max.x << "," << metrics.bounds.max.y << "\n";
    if (metrics.preflight_enabled && !metrics.preflight_geometry.empty()) {
        std::ofstream geometry;
        if (tDirectories::Var().Open(geometry, "arena-preflight-geometry.csv")) {
            geometry << "edge,start_x,start_y,end_x,end_y,height\n";
            for (size_t i = 0; i < metrics.preflight_geometry.size(); ++i) {
                const auto &wall = metrics.preflight_geometry[i];
                geometry << i << ',' << wall.start.x << ',' << wall.start.y << ','
                         << wall.end.x << ',' << wall.end.y << ',' << wall.height << '\n';
            }
        }
    }
    if (preflight_progress_stream.is_open()) preflight_progress_stream.close();
}
#endif

uint64_t arena_capture_current_tick(void) { return metrics.tick; }
uint64_t arena_capture_current_generation(void) { return metrics.generation; }
uint64_t arena_capture_last_observation_tick(void) { return metrics.last_observation_tick; }
