"""Validate an isolated Win32 integrated client without launching it."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import struct
import subprocess

RUNTIME_DLLS = (
    "SDL.dll", "SDL_image.dll", "SDL_mixer.dll", "iconv.dll", "jpeg.dll",
    "libpng13.dll", "libxml2.dll", "zlib1.dll", "libwinpthread-1.dll",
)
SYSTEM_DLLS = {
    "advapi32.dll", "bcryptprimitives.dll", "comctl32.dll", "comdlg32.dll", "gdi32.dll",
    "gdiplus.dll", "glu32.dll", "imm32.dll", "kernel32.dll", "msvcrt.dll",
    "ntdll.dll", "ole32.dll", "oleaut32.dll", "opengl32.dll", "rpcrt4.dll",
    "secur32.dll", "setupapi.dll", "shell32.dll", "shlwapi.dll", "user32.dll",
    "userenv.dll", "version.dll", "winmm.dll", "ws2_32.dll", "wsock32.dll",
}
SYMBOLS = (
    "arena_checked_half_edge_intersection",
    "arena_unchecked_half_edge_intersection",
    "arena_validate_and_construct",
    "arena_route_preflight_check",
    "arena_route_preflight_detail",
    "arena_shadow_begin",
    "arena_route_record_begin",
    "arena_route_record_submit",
    "arena_route_record_reject",
    "arena_route_record_finish",
    "arena_route_record_shutdown",
    "arena_route_record_destroy",
    "arena_transition_begin",
    "arena_transition_push",
    "arena_transition_finish",
    "arena_transition_destroy",
    "arena_outcome_begin",
    "arena_outcome_push",
    "arena_outcome_finish",
    "arena_outcome_destroy",
    "arena_transition_link_begin",
    "arena_transition_link_push",
    "arena_transition_link_finish",
    "arena_transition_link_destroy",
    "arena_transition_link_offline_linkage",
    "arena_transition_link_set_session_id",
    "arena_transition_link_session_id",
    "arena_native_event_begin",
    "arena_native_event_emit",
    "arena_native_event_finish",
    "arena_capture_bind_recorders",
    "arena_capture_outcome_push",
    "arena_observation_version",
    "arena_capture_record_outcome",
    "arena_capture_record_outcome_identity",
    "arena_capture_record_transition",
    "arena_capture_record_native_action",
    "arena_capture_record_native_collision",
    "arena_capture_record_native_death",
)
RESOURCES = (
    "language/languages.txt", "language/british.txt",
    "language/american.txt", "language/english_base.txt", "config/settings.cfg",
)


def machine(path):
    data = path.read_bytes()
    if data[:2] != b"MZ" or len(data) < 0x40:
        raise ValueError(f"invalid DOS header: {path}")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise ValueError(f"invalid PE header: {path}")
    return struct.unpack_from("<H", data, pe + 4)[0], struct.unpack_from("<H", data, pe + 24)[0]


def missing_symbols(symbol_text, required=SYMBOLS):
    return tuple(symbol for symbol in required
                 if not re.search(rf"\b_?{re.escape(symbol)}\b", symbol_text))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", type=Path, help="isolated directory with executable, DLLs and game data")
    parser.add_argument("--objdump", type=Path, required=True)
    args = parser.parse_args()
    stage = args.stage.resolve()
    exe = stage / "Retrocycles.exe"
    files = [exe, *(stage / name for name in RUNTIME_DLLS)]
    for file in files:
        if not file.is_file():
            raise ValueError(f"missing packaged binary: {file}")
        if machine(file) != (0x14C, 0x10B):
            raise ValueError(f"not a PE32 i386 image: {file}: {machine(file)}")
    for name in RESOURCES:
        if not (stage / name).is_file():
            raise ValueError(f"missing runtime resource: {name}")
    for name in ("config", "language", "models", "resource", "sound", "textures"):
        if not (stage / name).is_dir():
            raise ValueError(f"missing runtime directory: {name}")
    languages = (stage / "language/languages.txt").read_text(errors="replace")
    for name in ("british.txt", "american.txt"):
        if f"include {name}" not in languages:
            raise ValueError(f"languages.txt does not include {name}")
    symbols = subprocess.run(
        [args.objdump, "-C", "-t", exe], check=True, capture_output=True, text=True,
        errors="replace",
    ).stdout
    missing = missing_symbols(symbols)
    if missing:
        raise ValueError(f"missing linked Rust recording/bridge symbols: {', '.join(missing)}")
    packaged = {file.name.lower() for file in files}
    imports = {}
    for file in files:
        listing = subprocess.run(
            [args.objdump, "-p", file], check=True, capture_output=True,
            text=True, errors="replace",
        ).stdout
        names = sorted(set(re.findall(r"^\s*DLL Name:\s*(\S+)", listing, re.M)), key=str.lower)
        for name in names:
            if name.lower() not in SYSTEM_DLLS | packaged and not name.lower().startswith("api-ms-win-"):
                raise ValueError(f"unpackaged dependency: {file.name} -> {name}")
        imports[file.name] = names
    print(json.dumps({
        "executable": str(exe), "sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
        "machine": "i386 PE32", "verified_symbols": SYMBOLS,
        "imports": imports, "runtime_files": RESOURCES,
    }, indent=2))


if __name__ == "__main__":
    main()
