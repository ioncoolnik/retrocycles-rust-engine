#pragma once

#include <cstdint>

namespace arena {

inline bool route_sample_source_time_advances(bool has_sampled,
                                               uint64_t previous_generation,
                                               double previous_simulation_time,
                                               uint64_t generation,
                                               double simulation_time) noexcept
{
    if (!has_sampled)
        return true;
    if (generation > previous_generation)
        return true;
    return generation == previous_generation &&
           simulation_time > previous_simulation_time;
}

} // namespace arena
