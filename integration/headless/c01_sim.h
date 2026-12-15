/*
 * c01_sim — stable C ABI for the headless deterministic Armagetron step API.
 *
 * This is the seam between the authoritative engine and a learning host. A
 * caller creates a session, resets it with a seed, then drives the simulation
 * in fixed timesteps and reads ABI-v2 observations (arena_observation.h).
 *
 * Contract:
 *   - time only advances inside c01_sim_step/reset; the engine's clock seam is
 *     engaged for the whole session, so no host or OS clock leaks in;
 *   - every step advances exactly cfg.timestep seconds of simulation per
 *     subframe, cfg.action_repeat subframes per step, in that order, so the
 *     same seed + action sequence reproduces the same observations bit for bit;
 *   - observations are caller-allocated flat structs; nothing in the snapshot
 *     points into engine memory, and the wall array is read separately;
 *   - all functions return C01_SIM_OK (0) or a negative C01_SIM_E_* value.
 *
 * Versioning: bump C01_SIM_ABI_VERSION for any layout or semantic change to
 * these structs. c01_sim_config.abi_version must equal the caller's expected
 * value and is checked on create.
 */
#ifndef RETROCYCLES_C01_SIM_H
#define RETROCYCLES_C01_SIM_H

#include <stdint.h>
#include "arena_observation.h"

#ifdef __cplusplus
extern "C" {
#endif

#define C01_SIM_ABI_VERSION 1
#define C01_SIM_MAX_CYCLES 8
#define C01_SIM_MAX_WALLS 2048

/* status codes */
#define C01_SIM_OK 0
#define C01_SIM_E_ARGUMENT (-1)   /* null pointer, wrong abi, bad config      */
#define C01_SIM_E_STATE (-2)      /* call not valid in the current lifecycle  */
#define C01_SIM_E_ENGINE (-3)     /* engine rejected the request              */
#define C01_SIM_E_CAPACITY (-4)   /* caller buffer too small                  */
#define C01_SIM_E_DATA (-5)       /* observation could not be extracted       */
#define C01_SIM_E_INTERNAL (-6)   /* unexpected engine failure                */

typedef struct c01_sim_config {
    uint32_t abi_version;       /* must be C01_SIM_ABI_VERSION              */
    uint32_t cycle_count;       /* number of policy-controlled cycles, 1..8 */
    uint32_t arena_size;        /* arena half size in grid units, 0 = map   */
    uint32_t action_repeat;     /* subframes per step, >= 1                 */
    float    timestep;          /* fixed subframe length in seconds, > 0    */
    uint32_t max_episode_frames;/* episode budget, 0 = unlimited            */
    uint32_t game_mode;         /* ABI-v2 game_mode tag for observations    */
    uint32_t reserved0;         /* must be 0                                */
    uint64_t reserved[2];       /* must be 0                                */
} c01_sim_config;

/* One policy-controlled cycle. Positions are ABI-v2 grid coordinates. */
typedef struct c01_sim_cycle {
    uint32_t player_id;         /* engine network id of the owning player   */
    uint32_t alive;             /* 1 while the cycle is alive               */
    float    x, y;              /* position                                 */
    float    dir_x, dir_y;      /* unit direction                           */
    float    speed;             /* current speed                            */
    float    last_turn_time;    /* simulation time of the last turn         */
    uint32_t can_turn_left;     /* 1 if a left turn is legal right now      */
    uint32_t can_turn_right;    /* 1 if a right turn is legal right now     */
    int32_t  last_turn;         /* last action applied: -1, 0, +1           */
    uint32_t reserved0;
} c01_sim_cycle;

/* Flat snapshot of one simulation frame. Caller-allocated. */
typedef struct c01_sim_snapshot {
    uint32_t abi_version;              /* C01_SIM_ABI_VERSION                */
    uint32_t observation_abi_version;  /* ARENA_OBSERVATION_ABI_VERSION      */
    uint64_t generation;               /* episode generation, 1-based        */
    uint64_t frame;                    /* completed steps since reset        */
    float    time;                     /* simulated seconds since reset      */
    uint32_t cycle_count;
    uint32_t alive_count;
    uint32_t round_over;               /* 1 once no cycle is alive           */
    uint32_t step_limit_reached;       /* 1 once the frame budget is used    */
    ArenaBounds bounds;                /* arena rim bounds                   */
    ArenaGameState game_state;         /* ABI-v2 game state                  */
    c01_sim_cycle cycles[C01_SIM_MAX_CYCLES];
    uint32_t wall_total;               /* walls on the grid, may exceed the
                                          capacity used by read_walls        */
    uint32_t reserved0;
    uint64_t reserved[3];
} c01_sim_snapshot;

typedef struct c01_sim_handle c01_sim_handle;

/* ABI introspection. */
uint32_t c01_sim_abi_version(void);

/* Creates a session and boots the engine once per process. resource_dir is
 * reserved and may be NULL (the build's compiled-in data paths are used). */
int c01_sim_create(c01_sim_handle **out, const c01_sim_config *config,
                   uint64_t seed, const char *resource_dir);

/* Starts a new episode: destroys cycles, reseeds the engine RNG, resets the
 * simulated clock to zero and spawns cycle_count fresh cycles. */
int c01_sim_reset(c01_sim_handle *handle, uint64_t seed);

/* Applies one turn per cycle and advances action_repeat fixed subframes.
 * actions[i] is the action for cycle i: -1 left, 0 straight, +1 right.
 * actions may be NULL (all straight); count must equal cfg.cycle_count. */
int c01_sim_step(c01_sim_handle *handle, const int8_t *actions, uint32_t count);

/* Writes the current frame's snapshot. */
int c01_sim_observe(c01_sim_handle *handle, c01_sim_snapshot *out);

/* Copies up to capacity ABI-v2 wall segments to out and reports the total in
 * *total. Returns C01_SIM_E_CAPACITY when the buffer is too small (the partial
 * copy is valid and *total says how many were available). */
int c01_sim_read_walls(c01_sim_handle *handle, ArenaWallSegment *out,
                       uint32_t capacity, uint32_t *total);

/* FNV-1a hash over the numeric state of every live cycle and the frame
 * counter. Equal hashes across runs are the determinism contract. */
uint64_t c01_sim_state_hash(c01_sim_handle *handle);

/* Last error text, never NULL. Valid until the next call on this handle. */
const char *c01_sim_last_error(c01_sim_handle *handle);

/* Releases the session. Passing NULL is a no-op. */
int c01_sim_close(c01_sim_handle *handle);

#ifdef __cplusplus
}
#endif

#endif /* RETROCYCLES_C01_SIM_H */
