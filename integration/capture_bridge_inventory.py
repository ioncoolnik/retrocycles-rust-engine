"""Capture compiler dependency, source-byte and linked-symbol inventory for a build."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build", type=Path, required=True)
    parser.add_argument("--ninja", type=Path, required=True)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--objdump", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--mingw", type=Path, help="MinGW bin directory; defaults beside ninja")
    args = parser.parse_args()
    build, repo = args.build.resolve(), args.repo.resolve()
    output = args.output.resolve()
    if output.exists():
        raise SystemExit(f"refusing to overwrite build inventory: {output}")
    targets = subprocess.run([args.ninja, "-C", build, "-t", "targets", "all"],
                             check=True, capture_output=True, text=True).stdout
    objects = sorted(set(re.findall(r"^(obj/[^:\r\n]+\.o):", targets, re.M)))
    if not objects:
        raise SystemExit("Ninja exposes no object targets")
    dep_by_object, files = {}, set()
    expected_root = {
        "arena_engine_bridge.h": (repo / "integration/include/arena_engine_bridge.h").resolve(),
        "arena_observation.h": (repo / "integration/include/arena_observation.h").resolve(),
        "arena_abi_assertions.hpp": (repo / "integration/include/arena_abi_assertions.hpp").resolve(),
    }
    staged_bridge = (repo / "upstream/armagetronad/integration/include/arena_engine_bridge.h").resolve()
    for obj in objects:
        result = subprocess.run([args.ninja, "-C", build, "-t", "deps", obj],
                                check=True, capture_output=True, text=True)
        paths = [Path(line.strip()).resolve() for line in result.stdout.splitlines()[1:]
                 if line.startswith("    ")]
        for path in paths:
            expected = expected_root.get(path.name)
            if expected:
                allowed = {expected}
                if path.name == "arena_engine_bridge.h":
                    allowed.add(staged_bridge)
                    allowed.add((repo / "upstream/armagetronad/src/engine/arena_engine_bridge.h").resolve())
                if path not in allowed:
                    raise SystemExit(f"{obj} resolved {path.name} from unexpected path: {path}")
        dep_by_object[obj] = [str(path) for path in paths]
        files.update(path for path in paths if path.is_file())
    staged_observation = (repo / "upstream/armagetronad/integration/include/arena_observation.h").resolve()
    for src_name, staged in (("arena_engine_bridge.h", staged_bridge),
                             ("arena_observation.h", staged_observation)):
        canonical = expected_root[src_name]
        if not staged.is_file() or sha(staged) != sha(canonical):
            raise SystemExit(f"staged and canonical header differ: {src_name}")
    symbols = subprocess.run([args.objdump, "-C", "-t", args.exe.resolve()], check=True,
                             capture_output=True, text=True, errors="replace").stdout
    symbol_names = sorted(set(re.findall(r"\b_?(arena_[A-Za-z0-9_]+)\b", symbols)))
    key_inputs = [repo / "integration/original-source.patch",
                  repo / "integration/build_windows.py",
                  repo / "integration/include/arena_engine_bridge.h",
                  repo / "integration/include/arena_observation.h",
                  repo / "integration/include/arena_abi_assertions.hpp",
                  repo / "upstream/build-codeblocks/Armagetron.cbp",
                  repo / "target/i686-pc-windows-gnu/release/libretrocycles_arena_bridge.a",
                  args.exe.resolve()]
    files.update(path.resolve() for path in key_inputs if path.is_file())
    mingw = args.mingw.resolve() if args.mingw else args.ninja.resolve().parent
    revisions = {}
    for name, checkout in (("armagetronad", repo / "upstream/armagetronad"),
                           ("build-codeblocks", repo / "upstream/build-codeblocks"),
                           ("winlibs", repo / "upstream/winlibs")):
        revisions[name] = subprocess.run(["git", "-C", checkout, "rev-parse", "HEAD"],
                                         check=True, capture_output=True, text=True).stdout.strip()
    tool_versions = {}
    for name, command in (("g++", [mingw / "g++.exe", "--version"]),
                          ("gcc-target", [mingw / "gcc.exe", "-dumpmachine"])):
        result = subprocess.run(command, check=True, capture_output=True, text=True)
        tool_versions[name] = result.stdout.splitlines()[0].strip()
    verification_inputs = [
        "integration/stage_bridge_headers.py", "integration/capture_bridge_inventory.py",
        "integration/stage_b03_clean_package.py", "integration/validate_integrated_build.py",
        "integration/test_b03_abi.py", "integration/run_b03_native_abi.py",
        "integration/bridge/tests/b03_native_abi.c",
        "integration/bridge/tests/b03_offset_mismatch.cpp",
        "integration/bridge/tests/b03_death_throw.cpp",
        "integration/bridge/tests/b03_death_catch.cpp",
        "integration/bridge/Cargo.toml", "Cargo.lock", ".github/workflows/integration-preview.yml",
        "integration/BUILD-WINDOWS.md",
    ]
    key_inputs.extend(repo / name for name in verification_inputs)
    inventory = {
        "executable": str(args.exe.resolve()),
        "pinned_source_revisions": revisions,
        "native_tool_versions": tool_versions,
        "translation_unit_dependencies": dep_by_object,
        "byte_inventory": [{"path": str(path), "size": path.stat().st_size, "sha256": sha(path)}
                           for path in sorted(files, key=lambda value: str(value).casefold())],
        "linked_arena_symbols": symbol_names,
    }
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(inventory, indent=2) + "\n", encoding="utf-8")
    print(f"captured {len(objects)} translation-unit dependency lists and {len(files)} file hashes: {output}")


if __name__ == "__main__":
    main()
