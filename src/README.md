# Rust source layout

This directory contains the reusable Rust engine library. The crate root is
`lib.rs`, which exposes the modules listed below. Platform-specific modules
are enabled only on Windows where indicated.

| Module | Responsibility |
| --- | --- |
| `arena_intelligence` | Arena observation and intelligence data structures. |
| `audio` | Windows audio support. |
| `clock` | Timekeeping and simulation clock utilities. |
| `collision` | Collision queries and geometric intersection support. |
| `config` | Engine configuration types. |
| `coord` | Coordinate and vector primitives. |
| `dynamic_grid` | Dynamic spatial-grid structures. |
| `edge_path` | Edge-path representation and related operations. |
| `geometry` | Shared geometric primitives and calculations. |
| `graphics` | Windows graphics support. |
| `input` | Input abstractions. |
| `legacy_edges` | Compatibility support for legacy edge representations. |
| `mesh` | Mesh data and geometry construction. |
| `navigation` | Navigation and route-planning support. |
| `net` | Networking primitives. |
| `replay` | Replay data and playback support. |
| `resource` | Resource loading and management. |
| `settings` | Runtime settings. |
| `topology` | Spatial topology structures. |
| `waypoints` | Waypoint data and navigation helpers. |
| `window` | Windows window integration. |
| `world` | World and simulation state. |

The module list is taken from the crate root. This guide describes code
organization; it does not imply that every subsystem is a complete replacement
for the original game's implementation. See the repository documentation index
for architecture, compatibility status, native integration scope, and the
current roadmap.
