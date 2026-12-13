"""Negative and cross-object regressions for B03 native ABI verification."""
import argparse
import subprocess
import sys
from pathlib import Path

from validate_integrated_build import SYMBOLS, missing_symbols


def run(*args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--cxx", type=Path, required=True)
    parser.add_argument("--include", type=Path, required=True)
    parser.add_argument("--build-include", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    repo, output = args.repo.resolve(), args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)

    full_symbols = "\n".join(SYMBOLS)
    assert not missing_symbols(full_symbols)
    without_native_event = full_symbols.replace("arena_native_event_emit", "")
    missing = missing_symbols(without_native_event)
    assert "arena_native_event_emit" in missing, "event-export negative fixture was accepted"
    print("missing native-event export negative check passed")

    compiler = args.cxx.resolve()
    mismatch = repo / "integration/bridge/tests/b03_offset_mismatch.cpp"
    result = subprocess.run([str(compiler), "-std=c++11", "-I", str(args.include.resolve()),
                             "-c", str(mismatch), "-o", str(output / "must-not-exist.o")],
                            capture_output=True, text=True)
    if result.returncode == 0 or "B03 negative fixture must expose an offset mismatch" not in result.stderr:
        raise SystemExit("offset-mismatch negative fixture was not rejected as expected")
    print("offset mismatch negative check passed")

    source = repo / "upstream/armagetronad/src"
    includes = ["-I", str(source), "-I", str(source / "tools"), "-I", str(source / "engine"),
                "-I", str(args.build_include.resolve())]
    throw_object, catch_object, executable = (output / "b03_death_throw.o",
                                               output / "b03_death_catch.o",
                                               output / "b03_death_token.exe")
    run(compiler, "-std=gnu++0x", *includes, "-c",
        repo / "integration/bridge/tests/b03_death_throw.cpp", "-o", throw_object)
    run(compiler, "-std=gnu++0x", *includes, "-c",
        repo / "integration/bridge/tests/b03_death_catch.cpp", "-o", catch_object)
    run(compiler, throw_object, catch_object, "-o", executable)
    run(executable)
    print("eDeath layout comparison and cross-object throw/catch passed")


if __name__ == "__main__":
    main()
