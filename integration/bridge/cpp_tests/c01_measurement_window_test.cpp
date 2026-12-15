// Focused tests for the C01 measurement window and steering gate.
// Build: g++ -std=c++17 -I integration/include cpp_tests/c01_measurement_window_test.cpp
#include "c01_measurement_window.hpp"

#include <cassert>
#include <cstdio>
#include <initializer_list>

using namespace arena_c01;

static void the_window_opens_on_the_first_valid_marker_one()
{
    MeasurementWindow window;
    assert(!window.open);
    assert(window.observe(1, 7, 1000));
    assert(window.open && window.generation == 7 && window.tick == 1000);
    // Later valid samples never move the window.
    assert(!window.observe(1, 7, 1012));
    assert(!window.observe(1, 8, 2012));
    assert(window.generation == 7 && window.tick == 1000);
}

static void invalid_marker_counts_never_open_the_window()
{
    for (uint32_t count : {0u, 2u, 3u, 0xffffffffu}) {
        MeasurementWindow window;
        assert(!window.observe(count, 1, 1));
        assert(!window.open && window.generation == 0 && window.tick == 0);
    }
}

static void the_window_survives_invalid_samples_until_a_valid_marker_one()
{
    MeasurementWindow window;
    assert(!window.observe(0, 3, 10));
    assert(!window.observe(2, 3, 11));
    assert(!window.observe(3, 3, 12));
    assert(!window.open);
    assert(window.observe(1, 3, 13));
    assert(window.open && window.tick == 13);
}

static void steering_modes_parse()
{
    assert(steering_mode_from_env(nullptr) == kSteeringDisabled);
    assert(steering_mode_from_env("") == kSteeringDisabled);
    assert(steering_mode_from_env("0") == kSteeringDisabled);
    assert(steering_mode_from_env("1") == kSteeringEnabled);
    assert(steering_mode_from_env("on") == kSteeringEnabled);
    assert(steering_mode_from_env("enabled") == kSteeringEnabled);
    assert(steering_mode_from_env("positive") == kSteeringEnabled);
    assert(steering_mode_from_env("negative-control") == kSteeringNegativeControl);
    assert(steering_mode_from_env("bogus") == kSteeringDisabled);
}

static void steering_acts_only_with_an_open_window_and_enabled_mode()
{
    MeasurementWindow open, closed;
    assert(open.observe(1, 1, 1));
    assert(!steering_act_allowed(kSteeringEnabled, closed));
    assert(steering_act_allowed(kSteeringEnabled, open));
    // Negative control still requires (and opens) the window but never acts.
    assert(!steering_act_allowed(kSteeringNegativeControl, open));
    assert(!steering_act_allowed(kSteeringDisabled, open));
    MeasurementWindow control;
    assert(control.observe(1, 1, 1));
    assert(control.open && !steering_act_allowed(kSteeringNegativeControl, control));
}

int main()
{
    the_window_opens_on_the_first_valid_marker_one();
    invalid_marker_counts_never_open_the_window();
    the_window_survives_invalid_samples_until_a_valid_marker_one();
    steering_modes_parse();
    steering_acts_only_with_an_open_window_and_enabled_mode();
    std::printf("c01 measurement window tests passed\n");
    return 0;
}
