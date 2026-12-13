"""Compile and run the native C-to-Rust recorder round trip with either bridge flag."""
import argparse
from pathlib import Path
import subprocess


LIBS = ["-lgdiplus", "-lopengl32", "-lwinmm", "-lgdi32", "-luser32", "-lkernel32",
        "-lshell32", "-lole32", "-lws2_32", "-luserenv", "-lbcrypt", "-ladvapi32",
        "-lntdll", "-lwinpthread", "-lwsock32", "-lmswsock"]


def run(args, cwd):
    print("RUN:", " ".join(str(arg) for arg in args), flush=True)
    subprocess.run([str(arg) for arg in args], cwd=cwd, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gcc", type=Path, required=True)
    parser.add_argument("--gxx", type=Path, required=True)
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--include", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    repo = Path(__file__).resolve().parents[1]
    fixture = repo / "integration/bridge/tests/b03_native_abi.c"
    for label, defines in (("without-bridge-flag", []),
                           ("with-bridge-flag", ["-DHAVE_ARENA_ENGINE_BRIDGE=1"])):
        obj = output / f"b03_native_abi-{label}.o"
        run([args.gcc.resolve(), "-std=c11", "-Wall", "-Wextra", "-Werror", *defines,
             "-I", args.include.resolve(), "-c", fixture, "-o", obj], repo)
        exe = output / f"b03-native-{label}.exe"
        run([args.gxx.resolve(), *defines, obj, args.archive.resolve(), "-o", exe, *LIBS], repo)
        destination = output / f"b03-native-{label}-records"
        destination.mkdir()
        run([exe, destination], repo)
    print("both C ABI flag configurations passed", flush=True)


if __name__ == "__main__":
    main()
