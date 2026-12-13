#include "eGameObject.h"

static_assert(sizeof(eDeath) == 1, "death token size must match the pinned header");
extern "C" std::size_t b03_death_thrower_size() { return sizeof(eDeath); }
extern "C" std::size_t b03_death_thrower_align() { return alignof(eDeath); }
extern "C" void b03_throw_death_token() { throw eDeath(); }
