#include "arena_observation.h"
#include "eAdvWall.h"
#include "eGrid.h"
#include "gArena.h"
#include "gParser.h"
#include "gWall.h"
#include "nNetwork.h"
#include "tDirectories.h"
#include "tSafePTR.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <limits>
#include <string>
#include <unordered_set>
#include <utility>
#include <vector>

namespace {
struct Edge {
    ArenaCoord start;
    ArenaCoord end;
    size_t start_vertex;
    size_t end_vertex;
};

bool same(ArenaCoord a, ArenaCoord b) {
    return a.x == b.x && a.y == b.y;
}

size_t vertex_index(std::vector<ArenaCoord> &vertices, ArenaCoord point) {
    for (size_t i = 0; i < vertices.size(); ++i) {
        if (same(vertices[i], point)) return i;
    }
    vertices.push_back(point);
    return vertices.size() - 1;
}

double turn(ArenaCoord a, ArenaCoord b, ArenaCoord c) {
    return (static_cast<double>(b.x) - a.x) *
               (static_cast<double>(c.y) - b.y) -
           (static_cast<double>(b.y) - a.y) *
               (static_cast<double>(c.x) - b.x);
}

int fail(const char *message) {
    std::cerr << "NATIVE_MAP_TEST=FAIL reason=" << message << "\n";
    return 1;
}
} // namespace

int main(int argc, char **argv) {
    if (argc != 6) {
        std::cerr << "usage: c01_native_map_geometry_test <map-file> <data-root> "
                     "<included-resource-root> <raw-geometry-csv> "
                     "<certified-geometry-csv>\n";
        return 2;
    }

    const std::string logical_path =
        "C01/polygon/regular/40-gon-closed-1.0.aamap.xml";
    tDirectories::SetData(tString(argv[2]));
    tDirectories::SetIncludedResource(tString(argv[3]));
    sn_SetNetState(nSTANDALONE);

    tStackObject<eGrid> grid;
    gArena arena;
    gParser parser(&arena, &grid);
    FILE *map = std::fopen(argv[1], "rb");
    if (!map) return fail("map_open_failed");
    const bool loaded = parser.LoadAndValidateMapXML("", map, logical_path.c_str());
    std::fclose(map);
    if (!loaded) return fail("native_map_validation_failed");

    // This is the same native arena setup path used by Local Game. It invokes
    // gParser::InstantiateMap -> parseWall -> DrawRim -> eGrid::DrawLine, so
    // eGrid performs its real gWallRim subdivisions before inspection.
    arena.PrepareGrid(&grid, &parser);
    if (se_rimWalls.Len() <= 0) return fail("native_parser_created_no_rim_walls");

    std::vector<ArenaWallSegment> walls;
    std::vector<ArenaWallSegment> certified_walls;
    std::unordered_set<uint64_t> emitted_source_ids;
    walls.reserve(static_cast<size_t>(se_rimWalls.Len()));
    certified_walls.reserve(64);
    std::vector<ArenaCoord> vertices;
    std::vector<Edge> edges;
    ArenaBounds bounds{};
    bool have_bounds = false;
    for (int i = 0; i < se_rimWalls.Len(); ++i) {
        const eWallRim *rim = se_rimWalls(i);
        const eCoord &native_start = rim->EndPoint(0);
        const eCoord &native_end = rim->EndPoint(1);
        ArenaWallSegment wall{};
        wall.start = {native_start.x, native_start.y};
        wall.end = {native_end.x, native_end.y};
        wall.height = rim->Height();
        wall.obstacle = 1;
        wall.segment_id = walls.size() + 1;
        const size_t a = vertex_index(vertices, wall.start);
        const size_t b = vertex_index(vertices, wall.end);
        edges.push_back({wall.start, wall.end, a, b});
        walls.push_back(wall);
        const auto *game_rim = dynamic_cast<const gWallRim *>(rim);
        if (game_rim && game_rim->HasRouteSourceSegment()) {
            const uint64_t source_id = game_rim->RouteSourceSegmentId();
            if (emitted_source_ids.insert(source_id).second) {
                ArenaWallSegment source_wall = wall;
                const eCoord &source_start = game_rim->RouteSourceStart();
                const eCoord &source_end = game_rim->RouteSourceEnd();
                source_wall.start = {source_start.x, source_start.y};
                source_wall.end = {source_end.x, source_end.y};
                source_wall.segment_id = certified_walls.size() + 1;
                certified_walls.push_back(source_wall);
            }
        } else {
            certified_walls.push_back(wall);
        }
        for (ArenaCoord point : {wall.start, wall.end}) {
            if (!have_bounds) {
                bounds.min = bounds.max = point;
                have_bounds = true;
            } else {
                bounds.min.x = std::min(bounds.min.x, point.x);
                bounds.min.y = std::min(bounds.min.y, point.y);
                bounds.max.x = std::max(bounds.max.x, point.x);
                bounds.max.y = std::max(bounds.max.y, point.y);
            }
        }
    }

    std::vector<std::vector<std::pair<size_t, size_t>>> adjacency(vertices.size());
    for (size_t i = 0; i < edges.size(); ++i) {
        adjacency[edges[i].start_vertex].push_back({edges[i].end_vertex, i});
        adjacency[edges[i].end_vertex].push_back({edges[i].start_vertex, i});
    }
    bool degree_two = true;
    for (const auto &neighbors : adjacency) degree_two &= neighbors.size() == 2;
    std::vector<size_t> order;
    std::vector<size_t> ordered_edges;
    if (!adjacency.empty() && degree_two) {
        size_t previous = std::numeric_limits<size_t>::max();
        size_t current = 0;
        for (size_t i = 0; i < vertices.size(); ++i) {
            order.push_back(current);
            const auto &neighbors = adjacency[current];
            const auto next = neighbors[neighbors[0].first == previous ? 1 : 0];
            ordered_edges.push_back(next.second);
            previous = current;
            current = next.first;
        }
        if (current != 0) degree_two = false;
    }
    const bool closed = degree_two && order.size() == vertices.size() &&
                        edges.size() == vertices.size();

    size_t positive_turns = 0, negative_turns = 0, zero_turns = 0;
    std::vector<double> turns;
    if (closed) {
        turns.reserve(order.size());
        for (size_t i = 0; i < order.size(); ++i) {
            const double value = turn(vertices[order[i]],
                                      vertices[order[(i + 1) % order.size()]],
                                      vertices[order[(i + 2) % order.size()]]);
            turns.push_back(value);
            if (value > 0) ++positive_turns;
            else if (value < 0) ++negative_turns;
            else ++zero_turns;
        }
    }

    auto certify = [&](std::vector<ArenaWallSegment> &candidate,
                       ArenaRoutePreflightDetail &detail) {
        ArenaObservation observation{};
        observation.abi_version = ARENA_OBSERVATION_ABI_VERSION;
        observation.generation = 1;
        observation.capture_tick = 1;
        observation.bounds = bounds;
        observation.game_state.round_number = 1;
        observation.game_state.round_tick = 1;
        observation.game_state.arena_area =
            (bounds.max.x - bounds.min.x) * (bounds.max.y - bounds.min.y);
        observation.walls = candidate.data();
        observation.wall_count = candidate.size();
        observation.reserved[0] = 0; // finite simulation time, geometry only
        return arena_route_preflight_detail(
            &observation, observation.generation, observation.capture_tick, &detail);
    };

    ArenaRoutePreflightDetail raw_detail{};
    ArenaRoutePreflightDetail certified_detail{};
    if (certify(walls, raw_detail) != 0 || certify(certified_walls, certified_detail) != 0)
        return fail("Rust_observation_validation_failed");

    auto write_csv = [&](const char *path, const std::vector<ArenaWallSegment> &records) {
        std::ofstream csv(path, std::ios::out | std::ios::trunc);
        if (!csv) return false;
        csv << std::setprecision(std::numeric_limits<float>::max_digits10)
            << "edge,start_x,start_y,end_x,end_y,height\n";
        for (size_t i = 0; i < records.size(); ++i) {
            const ArenaWallSegment &wall = records[i];
            csv << i << ',' << wall.start.x << ',' << wall.start.y << ','
                << wall.end.x << ',' << wall.end.y << ',' << wall.height << '\n';
        }
        return true;
    };
    if (!write_csv(argv[4], walls) || !write_csv(argv[5], certified_walls))
        return fail("geometry_output_open_failed");

    std::cout << std::setprecision(17)
              << "NATIVE_MAP_LOAD=PASS\n"
              << "native_edges=" << edges.size() << '\n'
              << "native_unique_vertices=" << vertices.size() << '\n'
              << "native_closed=" << (closed ? "true" : "false") << '\n'
              << "native_zero_length_edges=";
    size_t zero_edges = 0;
    for (const auto &edge : edges) zero_edges += same(edge.start, edge.end);
    std::cout << zero_edges << '\n'
              << "raw_strict_rust_rejection=" << raw_detail.rim_rejection << '\n'
              << "certified_edges=" << certified_walls.size() << '\n'
              << "certified_vertices=" << certified_walls.size() << '\n'
              << "certified_strict_rust_rejection=" << certified_detail.rim_rejection << '\n'
              << "positive_turns=" << positive_turns << '\n'
              << "negative_turns=" << negative_turns << '\n'
              << "zero_turns=" << zero_turns << '\n'
              << "raw_geometry_csv=" << argv[4] << '\n'
              << "certified_geometry_csv=" << argv[5] << '\n';
    if (closed) {
        for (size_t i = 0; i < turns.size(); ++i) {
            if (turns[i] <= 0.001) {
                const ArenaCoord before = vertices[order[i]];
                const ArenaCoord at = vertices[order[(i + 1) % order.size()]];
                const ArenaCoord after = vertices[order[(i + 2) % order.size()]];
                std::cout << "mixed_turn_at=" << i
                          << " turn=" << turns[i]
                          << " vertex_before=(" << before.x << ',' << before.y << ')'
                          << " vertex_at=(" << at.x << ',' << at.y << ')'
                          << " vertex_after=(" << after.x << ',' << after.y << ')'
                          << " edge_before=" << ordered_edges[i]
                          << " edge_at=" << ordered_edges[(i + 1) % ordered_edges.size()]
                          << " edge_after=" << ordered_edges[(i + 2) % ordered_edges.size()]
                          << '\n';
            }
        }
    }
    return raw_detail.rim_rejection == 7 && certified_detail.rim_rejection == 0
               ? 0
               : 3;
}
