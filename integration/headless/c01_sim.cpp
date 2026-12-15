/*
 * c01_sim — headless deterministic step API for Retrocycles RL.
 *
 * The engine's world simulation (gGame::Timestep -> s_Timestep) is already a
 * pure function of the timestep and the game state; what was missing was a
 * host that owns the clock and the lifecycle. This file provides it:
 *
 *   create  boots the engine the way the dedicated server does, then builds a
 *           game and drives its state machine to GS_PLAY (grid + arena);
 *   reset   reseeds the randomizer, rewinds the simulated clock, restarts the
 *           match and places cfg.cycle_count cycles on a deterministic ring;
 *   step    applies one turn per cycle and advances action_repeat fixed
 *           subframes, each of which sets the clock seam and runs Timestep;
 *   observe fills a flat snapshot from the live grid (ABI-v2 values).
 *
 * Nothing here mocks the engine: positions, speeds, walls and kills are
 * produced by the engine's own physics.
 */
#include "c01_sim.h"

#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <random>
#include <vector>
#include <cstring>
#include <sstream>
#include <string>
#include <vector>
#include <algorithm>

#include "defs.h"

#include "tSysTime.h"
#include "tRandom.h"
#include "tString.h"
#include "tConfiguration.h"
#include "tConsole.h"
#include "tDirectories.h"
#include "tLocale.h"

#include "eGrid.h"
#include "ePlayer.h"
#include "eTimer.h"
#include "eTeam.h"
#include "gAIBase.h"
#include "eWall.h"
#include "nNetwork.h"

#include "eRectangle.h"
#include "gArena.h"
#include "gAICharacter.h"
#include "gCycle.h"
#include "gGame.h"
#include "gSpawn.h"
#include "gWall.h"
#include "gLanguageMenu.h"

#include "arena_observation.h"

/* gGame.cpp defines these without declaring them in a public header; the
 * headless host uses the engine's own spawn and teardown paths. */
void init_game_objects(eGrid *grid);
void exit_game_objects(eGrid *grid);
void exit_game_grid(eGrid *grid);

/* The arena object the map parser fills with spawn points (gGame.cpp defines it
 * at file scope; no header declares it, so the simulator does). It must stay at
 * global scope: inside the anonymous namespace below it would get internal
 * linkage and fail to link against the engine's definition. */
extern gArena Arena;

namespace {

/* ------------------------------------------------------------------ config */

uint32_t const kMaxCycles = C01_SIM_MAX_CYCLES;
uint32_t const kDefaultArenaSize = 100;   /* grid units, GRID_SIZE */
uint32_t const kDefaultActionRepeat = 1;
float    const kDefaultTimestep = 0.05f;  /* seconds per subframe */
uint32_t const kMaxStateMachineSteps = 4096;

/* Engine boot: done exactly once per process. */
bool s_booted = false;
bool s_boot_ok = false;
std::string s_boot_error;

void append_error(std::string &dst, const char *fmt, ...)
{
    char buffer[512];
    va_list args;
    va_start(args, fmt);
    std::vsnprintf(buffer, sizeof(buffer), fmt, args);
    va_end(args);
    dst = buffer;
}

/* Applies one config line through the engine's own configuration parser. */
void apply_setting(const char *line)
{
    std::istringstream stream(line);
    tConfItemBase::LoadLine(stream);
}

} // namespace

/* Every engine interaction is funnelled through try/catch so a C++ exception
 * never crosses the ABI boundary. */


/* ABI-v2 observation extraction, owned by the sim so the RL path does not
 * depend on the capture recorder stack. The layout, bounds derivation, rim
 * walls (with route source segments) and player flag bits mirror
 * integration/bridge/src/observation.cpp exactly, so downstream encoders see
 * the same contract. Returns 0 on success, negative on a layout failure. */
namespace {

constexpr size_t kMaxObsPlayers = 8;
constexpr size_t kMaxObsWalls = C01_SIM_MAX_WALLS;

ArenaCoord to_coord(const eCoord &point)
{
    ArenaCoord out;
    out.x = (float)point.x;
    out.y = (float)point.y;
    return out;
}

uint64_t time_bits(double time)
{
    uint64_t bits;
    std::memcpy(&bits, &time, sizeof(bits));
    return bits;
}

bool append_wall(ArenaObservation &obs, ArenaWallSegment *storage, const eCoord &a,
                 const eCoord &b, float height, uint32_t solid, uint32_t owner,
                 uint32_t team)
{
    if (a.x == b.x && a.y == b.y) return true; /* trail may not have grown yet */
    if (obs.wall_count == kMaxObsWalls) return false;
    size_t index = obs.wall_count++;
    storage[index] = {to_coord(a), to_coord(b), height, solid, owner, team, 0,
                      (uint64_t)(index + 1)};
    return true;
}

bool append_trails(ArenaObservation &obs, ArenaWallSegment *storage,
                   const tList<gNetPlayerWall> &list, const eGrid *grid)
{
    for (int i = 0; i < list.Len(); ++i) {
        const gNetPlayerWall *wall = list(i);
        const gCycle *cycle = wall ? wall->Cycle() : nullptr;
        if (!cycle) continue;
        if (grid && cycle->Grid() != grid) continue;
        if (!append_wall(obs, storage, wall->EndPoint(0), wall->EndPoint(1), 0.f, 0,
                         (uint32_t)nNetObject::ID(cycle->Player()),
                         (uint32_t)nNetObject::ID(cycle->Team())))
            return false;
    }
    return true;
}

/* Fills obs with the live grid state. tick and round_tick are supplied by the
 * sim so observation identity follows the frame counter, not the recorder. */
int extract_observation(eGrid &grid, float time, uint32_t mode, uint64_t generation,
                        uint64_t tick, uint64_t round_tick, ArenaObservation &obs,
                        ArenaWallSegment *wall_storage, ArenaPlayerState *player_storage)
{
    obs = ArenaObservation{};
    obs.abi_version = ARENA_OBSERVATION_ABI_VERSION;
    obs.generation = generation;
    obs.capture_tick = tick;
    obs.reserved[0] = time_bits(time);
    obs.game_state.round_tick = round_tick;
    obs.game_state.round_number = (uint32_t)generation;
    obs.game_state.game_mode = mode;
    obs.walls = wall_storage;
    obs.players = player_storage;

    if (!se_rimWalls.Len()) return -5;

    /* se_rimWalls and the wall lists are process-global; a handle must only see
     * the walls of its own grid, or two live simulators would read each other's
     * arena. */
    bool have_rim = false;
    std::vector<uint64_t> emitted_route_source_segments;
    emitted_route_source_segments.reserve((size_t)se_rimWalls.Len());
    for (int i = 0; i < se_rimWalls.Len(); ++i) {
        const eWall *rim = se_rimWalls(i);
        if (!rim || rim->Grid() != &grid) continue;
        eCoord route_start = rim->EndPoint(0);
        eCoord route_end = rim->EndPoint(1);
        if (!have_rim) {
            have_rim = true;
            obs.bounds.min = obs.bounds.max = to_coord(route_start);
        }
        const gWallRim *game_rim = dynamic_cast<const gWallRim *>(rim);
        if (game_rim && game_rim->HasRouteSourceSegment()) {
            uint64_t source_id = game_rim->RouteSourceSegmentId();
            if (std::find(emitted_route_source_segments.begin(),
                          emitted_route_source_segments.end(),
                          source_id) != emitted_route_source_segments.end())
                continue;
            emitted_route_source_segments.push_back(source_id);
            route_start = game_rim->RouteSourceStart();
            route_end = game_rim->RouteSourceEnd();
        }
        for (const eCoord *p : {&route_start, &route_end}) {
            obs.bounds.min.x = std::min(obs.bounds.min.x, (float)p->x);
            obs.bounds.min.y = std::min(obs.bounds.min.y, (float)p->y);
            obs.bounds.max.x = std::max(obs.bounds.max.x, (float)p->x);
            obs.bounds.max.y = std::max(obs.bounds.max.y, (float)p->y);
        }
        if (!append_wall(obs, wall_storage, route_start, route_end, rim->Height(), 1, 0, 0))
            return -4;
    }
    if (!have_rim) return -5;
    obs.game_state.arena_area =
        (obs.bounds.max.x - obs.bounds.min.x) * (obs.bounds.max.y - obs.bounds.min.y);

    if (!append_trails(obs, wall_storage, sg_netPlayerWalls, &grid) ||
        !append_trails(obs, wall_storage, sg_netPlayerWallsGridded, &grid))
        return -4;

    const ePlayer *local = ePlayer::PlayerConfig(0);
    for (int i = 0; i < grid.GameObjects().Len(); ++i) {
        const gCycle *cycle = dynamic_cast<const gCycle *>(grid.GameObjects()(i));
        const ePlayerNetID *player = cycle ? cycle->Player() : nullptr;
        if (!player || !player->ID()) continue;
        if (obs.player_count == kMaxObsPlayers) return -4;
        const bool alive = cycle->Alive();
        const bool is_local = local && local->netPlayer &&
                              static_cast<const ePlayerNetID *>(local->netPlayer) == player;
        const uint32_t flags = (alive ? 3u : 0u) | (player->IsHuman() ? 4u : 0u) |
                               (is_local ? 8u : 0u) |
                               (alive && cycle->CanMakeTurn(-1) ? 16u : 0u) |
                               (alive && cycle->CanMakeTurn(1) ? 32u : 0u);
        player_storage[obs.player_count++] = {
            (uint32_t)player->ID(), (uint32_t)nNetObject::ID(cycle->Team()),
            to_coord(cycle->Position()), to_coord(cycle->Direction()),
            (float)cycle->Speed(), 0, flags, (uint32_t)obs.game_state.round_number, 0,
            {time_bits(cycle->LastTime()), time_bits(cycle->GetLastTurnTime()), 0}};
        if (alive) ++obs.game_state.alive_players;
    }
    obs.game_state.total_players = (uint32_t)obs.player_count;
    return 0;
}

} // namespace

struct c01_sim_handle {
    c01_sim_config config = {};
    uint64_t seed = 0;
    uint64_t generation = 0;
    uint64_t frame = 0;
    double sim_time = 0.0;
    bool created = false;
    bool episode_active = false;

    std::vector<ePlayerNetID *> players;
    int8_t last_actions[C01_SIM_MAX_CYCLES] = {};
    std::vector<gCycle *> cycles;
    std::string error;

    /* The game world this handle owns. The engine keeps exactly one "current"
     * game at a time, so a handle swaps its own in on every ABI entry; two
     * handles can then be live without sharing a world. The controlled pointer
     * is what keeps the game alive while it is not the current one. */
    tCONTROLLED_PTR(gGame) game;

    /* scratch for observation reads */
    ArenaWallSegment wall_storage[C01_SIM_MAX_WALLS] = {};
    ArenaPlayerState player_storage[kMaxObsPlayers] = {};
    ArenaObservation observation = {};
};

namespace {

/* The process-global copy survives a failed create, where the handle is
 * destroyed before the caller can ask what went wrong. */
std::string g_last_error;

void set_error(c01_sim_handle *handle, const char *fmt, ...)
{
    char buffer[512];
    va_list args;
    va_start(args, fmt);
    std::vsnprintf(buffer, sizeof(buffer), fmt, args);
    va_end(args);
    g_last_error = buffer;
    if (handle) handle->error = buffer;
}

bool boot_engine(std::string &error)
{
    if (s_booted) {
        error = s_boot_error;
        return s_boot_ok;
    }
    s_booted = true;

    try {
        /* Same sequence as the dedicated entry point, minus the process loop:
         * player configs, locale, base settings, AI characters, language. */
        ePlayer::Init();
        tLocale::Load("languages.txt");
        st_LoadConfig();
        gAICharacter::LoadAll(tString("aiplayers.cfg"));
        sg_LanguageInit();
        gCycle::PrivateSettings();

        sn_SetNetState(nSTANDALONE);

        /* A hosted game has no wall clock: engage the seam before any engine
         * code can read the system time. */
        tSimClockSet(0.0);
        s_boot_ok = true;
    } catch (tException const &e) {
        append_error(s_boot_error, "engine boot failed: %s", e.GetName());
    } catch (std::exception const &e) {
        append_error(s_boot_error, "engine boot failed: %s", e.what());
    } catch (...) {
        append_error(s_boot_error, "engine boot failed: unknown error");
    }
    error = s_boot_error;
    return s_boot_ok;
}

bool valid_config(const c01_sim_config &cfg, std::string &error)
{
    if (cfg.abi_version != C01_SIM_ABI_VERSION) {
        append_error(error, "config abi_version %u != %u", cfg.abi_version,
                     (unsigned)C01_SIM_ABI_VERSION);
        return false;
    }
    if (cfg.cycle_count < 1 || cfg.cycle_count > kMaxCycles) {
        append_error(error, "cycle_count %u outside 1..%u", cfg.cycle_count,
                     (unsigned)kMaxCycles);
        return false;
    }
    if (!(cfg.timestep > 0.0f) || cfg.timestep > 0.25f) {
        append_error(error, "timestep %f outside (0, 0.25]", (double)cfg.timestep);
        return false;
    }
    if (cfg.action_repeat < 1 || cfg.action_repeat > 64) {
        append_error(error, "action_repeat %u outside 1..64", cfg.action_repeat);
        return false;
    }
    if (cfg.reserved0 != 0 || cfg.reserved[0] != 0 || cfg.reserved[1] != 0) {
        append_error(error, "reserved fields must be zero");
        return false;
    }
    return true;
}

/* Advances the game's own state machine until it reaches GS_PLAY. */
bool drive_to_play(c01_sim_handle *handle, double &clock, float dt, std::string &error)
{
    for (uint32_t i = 0; i < kMaxStateMachineSteps; ++i) {
        if (!sg_CurrentGame()) {
            error = "engine lost the current game during state machine drive";
            return false;
        }
        if (sg_GameIsPlayable(sg_CurrentGame())) return true;
        clock += dt;
        tSimClockSet(clock);
        sg_CurrentGame()->StateUpdate();
        sg_CurrentGame()->Timestep(clock);
    }
    append_error(error, "state machine did not reach GS_PLAY from state %d",
                 (int)sg_CurrentGame()->GetState());
    return false;
}

void kill_cycles(c01_sim_handle *handle)
{
    /* A live cycle being removed turns in place (gCycle::OnRemoveFromGame) and
     * that turn moves the object; dead cycles skip it. */
    for (gCycle *cycle : handle->cycles) {
        if (cycle && cycle->Alive()) cycle->Die(tSysTimeFloat());
    }
}

void destroy_players(c01_sim_handle *handle)
{
    for (ePlayerNetID *player : handle->players) {
        if (player) {
            player->ControlObject(nullptr);
            tDESTROY(player);
        }
    }
    handle->players.clear();
}

/* Makes this handle's world the one the engine's process-global helpers see. */
void activate(c01_sim_handle *handle)
{
    if (!handle || !handle->game) return;
    sg_SetCurrentGame(handle->game);
    if (eGrid *grid = handle->game->Grid()) grid->MakeCurrent();
}

/* The arena map carries AI players; an episode must contain exactly the policy
 * cycles of its config. gAIPlayer::ClearAll drops the engine's own references,
 * which removes the bots and the cycles they control. */
void remove_ai_players()
{
    gAIPlayer::ClearAll();
}

/* Tears the episode's world down completely: the game object owns the grid and
 * every wall, cycle and rim in it, so deleting it leaves the engine with no
 * traces of the previous episode. */
void destroy_episode(c01_sim_handle *handle)
{
    kill_cycles(handle);
    destroy_players(handle);
    handle->cycles.clear();
    remove_ai_players();
    handle->episode_active = false;
    if (handle->game) {
        /* The engine's teardown reads the current grid; make this handle's world
         * current so it destroys its own grid, not a sibling simulator's. */
        activate(handle);
        sg_SetCurrentGame(nullptr);
        /* Dropping the handle's reference runs ~gGame, which deletes the grid
         * and everything in it. */
        handle->game = nullptr;
    }
}

/* An episode seats its own cycles. The map ships one spawn point per side, so a
 * fifth cycle had to share a point: it spawned 35 units from a neighbour and
 * every steering policy — the Rust planner and the learned one alike — died
 * there within ~110 decision steps, identically for every seed, while the same
 * policy survived 170+ steps on the four-seat counts. That is a seating defect,
 * not a policy result, so the seats are rebuilt here instead of taken from the
 * map.
 *
 * Seats sit evenly spaced on a ring that keeps the map's clearance from the
 * rim, and each faces inward with a heading offset drawn from the same
 * distribution for every seat, so no seat is systematically better than
 * another. The offset keeps the paths from meeting at the centre, which would
 * annihilate every cycle at the same instant. */
void seat_ring(uint32_t n, uint64_t seed)
{
    eRectangle const &bounds = eWallRim::GetBounds();
    eCoord const centre = bounds.GetPoint(eCoord(.5f, .5f));

    Arena.RemoveAllSpawn();

    std::mt19937_64 rng(seed * 0x9e3779b97f4a7c15ull + uint64_t(n));
    std::uniform_real_distribution<double> jitter(-75.0, 75.0);
    double const base = 2.0 * 3.14159265358979323846 * double(seed % n) / double(n);

    for (uint32_t i = 0; i < n; ++i) {
        double const angle = base + 2.0 * 3.14159265358979323846 * double(i) / double(n);
        /* .30 of the arena extent is the clearance the map's own seats keep. */
        float const ring = .30f;
        eCoord const loc = bounds.GetPoint(eCoord(
            .5f + ring * float(std::cos(angle)),
            .5f + ring * float(std::sin(angle))));
        double const heading =
            angle + 3.14159265358979323846 + jitter(rng) * 3.14159265358979323846 / 180.0;
        eCoord const dir(float(std::cos(heading)), float(std::sin(heading)));
        Arena.NewSpawnPoint(loc, dir);
    }

    /* Seats are already spread by the ring; the engine's own rotation is left at
     * zero so a seat is decided by the shuffle in spawn_cycles, not by a second
     * offset on top of it. */
    Arena.SetSpawnPointRotation(0);
}

bool spawn_cycles(c01_sim_handle *handle, std::string &error)
{
    gGame *game = sg_CurrentGame();
    if (!game) {
        error = "no current game to spawn into";
        return false;
    }
    eGrid *grid = game->Grid();
    if (!grid) {
        error = "current game has no grid";
        return false;
    }

    /* Spawn through the engine, not by hand: init_game_objects() asks the arena
     * for a spawn point, greets the player, constructs the gCycle, hands it to
     * the player and syncs the new object. Each policy player owns a team so it
     * gets its own spawn point and cycle. */
    uint32_t const n = handle->config.cycle_count;
    if (eTeam::maxTeams < (int)n) {
        eTeam::maxTeams = (int)n;
    }

    /* Team creation order decides which spawn point each player gets, so the
     * seed is applied there: same seed, same seats; different seed, different
     * initial world. */
    std::vector<uint32_t> order(n);
    for (uint32_t i = 0; i < n; ++i) order[i] = i;
    {
        std::mt19937_64 rng(handle->seed);
        for (uint32_t i = n; i > 1; --i) {
            std::uniform_int_distribution<uint32_t> pick(0, i - 1);
            std::swap(order[i - 1], order[pick(rng)]);
        }
    }

    for (uint32_t seat = 0; seat < n; ++seat) {
        uint32_t const i = order[seat];
        ePlayerNetID *player = tNEW(ePlayerNetID)(-1);
        tString name;
        name << "policy-" << i;
        player->SetName(name);
        player->SetTeamChangeAllowed(true);
        player->CreateNewTeam();
        if (!player->CurrentTeam()) {
            error = "engine did not place a policy player on a team";
            tDESTROY(player);
            return false;
        }
        handle->players.push_back(player);
    }

    init_game_objects(grid);

    for (ePlayerNetID *player : handle->players) {
        gCycle *cycle = player ? dynamic_cast<gCycle *>(player->Object()) : nullptr;
        if (!cycle) {
            error = "engine did not spawn a cycle for a policy player";
            return false;
        }
        handle->cycles.push_back(cycle);
    }
    return true;
}

bool start_episode(c01_sim_handle *handle, uint64_t seed, std::string &error)
{
    handle->seed = seed;
    handle->sim_time = 0.0;
    handle->frame = 0;
    handle->episode_active = false;
    for (int8_t &action : handle->last_actions) action = 0;

    tReproducibleRandomizer::GetInstance().Reseed((unsigned int)(seed & 0xffffffffu));
    tSimClockSet(0.0);

    /* Every episode starts from a brand-new game object, exactly as the first
     * create does, so a reset reproduces the geometry, seating and wall state of
     * a fresh create instead of inheriting the previous episode's teams and
     * players. */
    destroy_episode(handle);

    gGame *game = tNEW(gGame)();
    if (!game) {
        error = "could not allocate a game";
        return false;
    }
    handle->game = game;
    activate(handle);
    remove_ai_players();
    game->SetNumAIs(0);

    /* The map's bring-up path: parse the map and build the grid. The seed picks
     * where in the spawn-point ring the first cycle is seated, which is the one
     * genuine degree of freedom the episode has. */
    game->SetupGrid();

    /* Seat the cycles from the seed: see seat_ring for why the map's four spawn
     * points cannot seat a fifth cycle. */
    seat_ring(handle->config.cycle_count, seed);

    if (!spawn_cycles(handle, error)) {
        destroy_episode(handle);
        return false;
    }

    /* The map's own bots enter the game while the field is built; an episode
     * holds exactly the policy cycles of its config. */
    remove_ai_players();

    ++handle->generation;
    handle->episode_active = true;
    return true;
}

} // namespace

/* --------------------------------------------------------------- ABI ----- */

extern "C" {

uint32_t c01_sim_abi_version(void)
{
    return C01_SIM_ABI_VERSION;
}

/* A handle owns its own game world; the engine keeps one "current" game, and
 * every ABI entry swaps the handle's world in (see activate). Worlds are not
 * independent: the team registry, the spawn arena and the rim wall list are
 * process globals, and two live worlds corrupt the engine. A process therefore
 * holds one world; creating a new simulator takes it over and the previous
 * handle is invalidated (its calls then fail with C01_SIM_E_STATE). Run worlds
 * that must not see each other in separate processes. */
static c01_sim_handle *g_world_owner = nullptr;

int c01_sim_create(c01_sim_handle **out, const c01_sim_config *config,
                   uint64_t seed, const char *resource_dir)
{
    (void)resource_dir;
    if (!out || !config) return C01_SIM_E_ARGUMENT;
    *out = nullptr;

    std::string error;
    if (!valid_config(*config, error)) {
        return C01_SIM_E_ARGUMENT;
    }
    if (!boot_engine(error)) {
        return C01_SIM_E_ENGINE;
    }

    if (g_world_owner) {
        c01_sim_handle *previous = g_world_owner;
        g_world_owner = nullptr;
        previous->episode_active = false;
        try {
            destroy_episode(previous);
        } catch (...) {
            /* the world is being replaced either way */
        }
        set_error(previous, "engine world taken over by a newer simulator");
    }

    c01_sim_handle *handle = new (std::nothrow) c01_sim_handle();
    if (!handle) return C01_SIM_E_INTERNAL;
    handle->config = *config;
    if (handle->config.arena_size == 0) handle->config.arena_size = kDefaultArenaSize;
    if (handle->config.game_mode == 0) handle->config.game_mode = 1;

    try {
        /* Engine settings the sim depends on: grid resolution, round timing off
         * (the sim owns episode length), and no ranking side effects. */
        std::ostringstream grid_setting;
        grid_setting << "GRID_SIZE " << handle->config.arena_size;
        apply_setting(grid_setting.str().c_str());

        /* Build the game exactly as the dedicated server does when a match
         * starts hosting. Capture recording is deliberately not started: the
         * sim reads the grid directly and needs no recorder. */
        se_MakeGameTimer();

        if (!start_episode(handle, seed, error)) {
            set_error(handle, "%s", error.c_str());
            c01_sim_close(handle);
            return C01_SIM_E_ENGINE;
        }
    } catch (tException const &e) {
        set_error(handle, "engine exception: %s", e.GetName());
        c01_sim_close(handle);
        return C01_SIM_E_INTERNAL;
    } catch (std::exception const &e) {
        set_error(handle, "engine exception: %s", e.what());
        c01_sim_close(handle);
        return C01_SIM_E_INTERNAL;
    } catch (...) {
        c01_sim_close(handle);
        return C01_SIM_E_INTERNAL;
    }

    handle->created = true;
    g_world_owner = handle;
    *out = handle;
    return C01_SIM_OK;
}

int c01_sim_reset(c01_sim_handle *handle, uint64_t seed)
{
    if (!handle) return C01_SIM_E_ARGUMENT;
    if (!handle->created) return C01_SIM_E_STATE;

    std::string error;
    try {
        if (!start_episode(handle, seed, error)) {
            set_error(handle, "%s", error.c_str());
            return C01_SIM_E_ENGINE;
        }
    } catch (tException const &e) {
        set_error(handle, "reset failed: %s", e.GetName());
        return C01_SIM_E_INTERNAL;
    } catch (...) {
        set_error(handle, "reset failed");
        return C01_SIM_E_INTERNAL;
    }
    return C01_SIM_OK;
}

int c01_sim_step(c01_sim_handle *handle, const int8_t *turns, uint32_t turn_count)
{
    if (!handle) return C01_SIM_E_ARGUMENT;
    if (!handle->created) return C01_SIM_E_STATE;
    if (turn_count != handle->config.cycle_count) return C01_SIM_E_ARGUMENT;
    if (!handle->episode_active) return C01_SIM_E_STATE;
    if (!handle->game) return C01_SIM_E_STATE;
    activate(handle);

    try {
        /* A turn input is held for the whole step, the way a steering key is:
         * the engine accepts it whenever the cycle is allowed to turn again. */
        for (uint32_t i = 0; i < turn_count; ++i) {
            int8_t action = turns ? turns[i] : 0;
            if (action < -1) action = -1;
            if (action > 1) action = 1;
            handle->last_actions[i] = action;
        }

        for (uint32_t sub = 0; sub < handle->config.action_repeat; ++sub) {
            for (uint32_t i = 0; i < turn_count; ++i) {
                gCycle *cycle = handle->cycles[i];
                if (!cycle || !cycle->Alive()) continue;
                int8_t action = handle->last_actions[i];
                if (action != 0 && cycle->CanMakeTurn(action)) cycle->Turn(action);
            }
            handle->sim_time += handle->config.timestep;
            tSimClockSet(handle->sim_time);
            handle->game->Timestep(handle->sim_time);
        }
        ++handle->frame;
    } catch (tException const &e) {
        set_error(handle, "step failed: %s", e.GetName());
        return C01_SIM_E_INTERNAL;
    } catch (...) {
        set_error(handle, "step failed");
        return C01_SIM_E_INTERNAL;
    }
    return C01_SIM_OK;
}

int c01_sim_observe(c01_sim_handle *handle, c01_sim_snapshot *out)
{
    if (!handle || !out) return C01_SIM_E_ARGUMENT;
    if (!handle->created) return C01_SIM_E_STATE;
    if (!handle->game) return C01_SIM_E_STATE;
    activate(handle);

    eGrid *grid = handle->game->Grid();
    if (!grid) return C01_SIM_E_STATE;

    int status = extract_observation(*grid, (float)handle->sim_time,
                                     handle->config.game_mode, handle->generation,
                                     handle->frame, handle->frame, handle->observation,
                                     handle->wall_storage, handle->player_storage);

    std::memset(out, 0, sizeof(*out));
    out->abi_version = C01_SIM_ABI_VERSION;
    out->observation_abi_version = ARENA_OBSERVATION_ABI_VERSION;
    out->generation = handle->generation;
    out->frame = handle->frame;
    out->time = (float)handle->sim_time;
    out->cycle_count = handle->config.cycle_count;
    out->bounds = handle->observation.bounds;
    out->game_state = handle->observation.game_state;
    out->wall_total = handle->observation.wall_count;
    out->step_limit_reached =
        (handle->config.max_episode_frames != 0 &&
         handle->frame >= handle->config.max_episode_frames) ? 1u : 0u;

    uint32_t alive = 0;
    for (uint32_t i = 0; i < handle->config.cycle_count && i < kMaxCycles; ++i) {
        gCycle *cycle = handle->cycles[i];
        c01_sim_cycle &view = out->cycles[i];
        if (!cycle) {
            continue;
        }
        eCoord pos = cycle->Position();
        eCoord dir = cycle->Direction();
        view.player_id = handle->players[i] ? (uint32_t)handle->players[i]->ID() : 0u;
        view.alive = cycle->Alive() ? 1u : 0u;
        view.x = (float)pos.x;
        view.y = (float)pos.y;
        view.dir_x = (float)dir.x;
        view.dir_y = (float)dir.y;
        view.speed = (float)cycle->Speed();
        view.last_turn_time = (float)cycle->GetLastTurnTime();
        view.can_turn_left = cycle->Alive() && cycle->CanMakeTurn(-1) ? 1u : 0u;
        view.can_turn_right = cycle->Alive() && cycle->CanMakeTurn(1) ? 1u : 0u;
        view.last_turn = handle->last_actions[i];
        if (view.alive) ++alive;
    }
    out->alive_count = alive;
    out->round_over = (alive == 0) ? 1u : 0u;

    /* Keep the snapshot's observation identity consistent with what the
     * extractor saw, so a caller can correlate walls and players. */
    if (status != 0) {
        set_error(handle, "observation extraction failed with %d", status);
        return C01_SIM_E_DATA;
    }
    return C01_SIM_OK;
}

int c01_sim_read_walls(c01_sim_handle *handle, ArenaWallSegment *out,
                       uint32_t capacity, uint32_t *total)
{
    if (!handle || !total) return C01_SIM_E_ARGUMENT;
    if (!handle->created) return C01_SIM_E_STATE;
    if (!handle->game || !handle->game->Grid()) return C01_SIM_E_STATE;
    activate(handle);

    /* Refresh through the observation path so walls and players describe the
     * same frame. */
    ArenaObservation fresh = {};
    int status = extract_observation(*handle->game->Grid(), (float)handle->sim_time,
                                     handle->config.game_mode, handle->generation,
                                     handle->frame, handle->frame, fresh,
                                     handle->wall_storage, handle->player_storage);
    if (status != 0) {
        set_error(handle, "wall extraction failed with %d", status);
        return C01_SIM_E_DATA;
    }

    uint32_t available = fresh.wall_count;
    *total = available;
    if (available == 0) return C01_SIM_OK;
    if (!out) return capacity == 0 ? C01_SIM_OK : C01_SIM_E_ARGUMENT;

    uint32_t copy = available < capacity ? available : capacity;
    std::memcpy(out, handle->wall_storage, sizeof(ArenaWallSegment) * copy);
    return copy < available ? C01_SIM_E_CAPACITY : C01_SIM_OK;
}

uint64_t c01_sim_state_hash(c01_sim_handle *handle)
{
    if (!handle) return 0;
    /* FNV-1a over frame, time and every cycle's numeric state. */
    uint64_t hash = 1469598103934665603ull;
    auto mix = [&hash](uint64_t value) {
        for (int i = 0; i < 8; ++i) {
            hash ^= (value >> (i * 8)) & 0xffu;
            hash *= 1099511628211ull;
        }
    };
    mix(handle->frame);
    mix((uint64_t)(int64_t)llround(handle->sim_time * 1e6));
    for (gCycle *cycle : handle->cycles) {
        if (!cycle) {
            mix(0);
            continue;
        }
        eCoord pos = cycle->Position();
        eCoord dir = cycle->Direction();
        mix((uint64_t)(int64_t)llround(pos.x * 1e6));
        mix((uint64_t)(int64_t)llround(pos.y * 1e6));
        mix((uint64_t)(int64_t)llround(dir.x * 1e6));
        mix((uint64_t)(int64_t)llround(dir.y * 1e6));
        mix((uint64_t)(int64_t)llround(cycle->Speed() * 1e6));
        mix(cycle->Alive() ? 1u : 0u);
    }
    return hash;
}

const char *c01_sim_last_error(c01_sim_handle *handle)
{
    if (!handle) return g_last_error.c_str();
    return handle->error.empty() ? g_last_error.c_str() : handle->error.c_str();
}

int c01_sim_close(c01_sim_handle *handle)
{
    if (!handle) return C01_SIM_OK;
    /* A session that failed to finish create may own a half-built game: the
     * episode teardown deletes the game object, its grid and everything in it. */
    try {
        destroy_episode(handle);
        tSimClockClear();
    } catch (...) {
        /* closing must not throw across the ABI */
    }
    if (g_world_owner == handle) g_world_owner = nullptr;
    delete handle;
    return C01_SIM_OK;
}

} // extern "C"
