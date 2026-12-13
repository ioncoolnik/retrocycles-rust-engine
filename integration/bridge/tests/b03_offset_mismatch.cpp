#include "arena_abi_assertions.hpp"
// This deliberately incorrect expectation is compiled only by the negative
// test runner. A functioning ABI assertion gate must reject this translation unit.
static_assert(offsetof(TransitionLinkRecord, outcome_digest) == 85,
              "B03 negative fixture must expose an offset mismatch");
