#ifndef RETROCYCLES_C01_MEASUREMENT_WINDOW_HPP
#define RETROCYCLES_C01_MEASUREMENT_WINDOW_HPP

#include <cstdint>
#include <cstring>

namespace arena_c01 {

// Measurement window for C01 steering. It opens exactly once, on the first
// valid observation whose preflight detail reports a single local marker
// (marker_one). Invalid, marker_zero and marker_multiple samples never open it,
// so no steering action can be attributed to a window that was never verified.
struct MeasurementWindow {
    bool open;
    uint64_t generation;
    uint64_t tick;

    MeasurementWindow() : open(false), generation(0), tick(0) {}

    bool observe(uint32_t local_marker_count, uint64_t sample_generation,
                 uint64_t sample_tick) {
        if (open || local_marker_count != 1) return false;
        open = true;
        generation = sample_generation;
        tick = sample_tick;
        return true;
    }
};

// RETROCYCLES_ARENA_STEERING=1|on|enabled|positive enables C01 steering;
// "negative-control" keeps the measurement-window requirement but never issues
// a turn (it reproduces the original no-steering failure while still proving
// the window opens); any other value leaves steering off.
enum SteeringMode {
    kSteeringDisabled = 0,
    kSteeringEnabled = 1,
    kSteeringNegativeControl = 2,
};

inline SteeringMode steering_mode_from_env(const char* value) {
    if (!value) return kSteeringDisabled;
    if (!std::strcmp(value, "1") || !std::strcmp(value, "on") ||
        !std::strcmp(value, "enabled") || !std::strcmp(value, "positive"))
        return kSteeringEnabled;
    if (!std::strcmp(value, "negative-control")) return kSteeringNegativeControl;
    return kSteeringDisabled;
}

// A turn is issued only when steering is enabled and the window is open. The
// negative control still requires the open window but never acts.
inline bool steering_act_allowed(SteeringMode mode, const MeasurementWindow& window) {
    return mode == kSteeringEnabled && window.open;
}

}  // namespace arena_c01

#endif
