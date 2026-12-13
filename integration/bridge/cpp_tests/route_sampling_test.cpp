#include "route_sampling.hpp"

#include <cassert>

int main()
{
    assert(arena::route_sample_source_time_advances(false, 0, 0.0, 1, 0.0));
    assert(arena::route_sample_source_time_advances(true, 4, 10.0, 4, 10.1));
    assert(!arena::route_sample_source_time_advances(true, 4, 10.0, 4, 10.0));
    assert(!arena::route_sample_source_time_advances(true, 4, 10.0, 4, 9.9));
    assert(arena::route_sample_source_time_advances(true, 4, 10.0, 5, 0.0));
    assert(!arena::route_sample_source_time_advances(true, 5, 10.0, 4, 10.1));
    return 0;
}
