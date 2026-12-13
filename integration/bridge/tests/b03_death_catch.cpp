#include "eGameObject.h"

#include <cstddef>

static_assert(sizeof(eDeath) == 1, "death token size must match the pinned header");
extern "C" std::size_t b03_death_thrower_size();
extern "C" std::size_t b03_death_thrower_align();
extern "C" void b03_throw_death_token();

int main() {
    if (b03_death_thrower_size() != sizeof(eDeath) ||
        b03_death_thrower_align() != alignof(eDeath)) return 1;
    try {
        b03_throw_death_token();
    } catch (eDeath const &) {
        return 0;
    } catch (...) {
        return 2;
    }
    return 3;
}
