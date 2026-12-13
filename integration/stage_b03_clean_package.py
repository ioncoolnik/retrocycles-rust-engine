"""Create a fresh validation-only package from the B03 build and pinned runtime."""
import argparse
import hashlib
from pathlib import Path
import shutil

DLLS = ("SDL.dll", "SDL_image.dll", "SDL_mixer.dll", "iconv.dll", "jpeg.dll",
        "libpng13.dll", "libxml2.dll", "zlib1.dll")
DATA = ("config", "doc", "language", "models", "resource", "sound", "textures")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--mingw", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists():
        raise SystemExit(f"refusing to overwrite clean B03 package: {output}")
    output.mkdir(parents=True)
    shutil.copy2(args.exe.resolve(), output / "Retrocycles.exe")
    for name in DLLS:
        shutil.copy2(args.runtime.resolve() / name, output / name)
    shutil.copy2(args.mingw.resolve() / "libwinpthread-1.dll", output / "libwinpthread-1.dll")
    for name in DATA:
        shutil.copytree(args.runtime.resolve() / name, output / name)
    files = sorted((path for path in output.rglob("*") if path.is_file()),
                   key=lambda path: path.relative_to(output).as_posix().casefold())
    manifest = "".join(f"{sha(path)}  {path.relative_to(output).as_posix()}\n" for path in files)
    (output / "MANIFEST-SHA256.txt").write_text(manifest, encoding="ascii", newline="\n")
    print(f"created clean B03 package: {output}")
    print(f"executable sha256={sha(output / 'Retrocycles.exe')} files={len(files) + 1}")


if __name__ == "__main__":
    main()
