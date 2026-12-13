"""Stage the canonical bridge headers into the pinned native source tree."""
import argparse
import hashlib
from pathlib import Path

HEADERS = ("arena_engine_bridge.h", "arena_observation.h")


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--source", type=Path, required=True,
                        help="pinned armagetronad source checkout")
    args = parser.parse_args()
    repo, source = args.repo.resolve(), args.source.resolve()
    target = source / "integration" / "include"
    target.mkdir(parents=True, exist_ok=True)
    inventory = []
    for name in HEADERS:
        original = repo / "integration" / "include" / name
        staged = target / name
        data = original.read_bytes()
        if not staged.exists() or staged.read_bytes() != data:
            staged.write_bytes(data)
        inventory.append({
            "name": name,
            "canonical": str(original),
            "staged": str(staged),
            "sha256": sha256(original),
            "staged_sha256": sha256(staged),
        })
        if inventory[-1]["sha256"] != inventory[-1]["staged_sha256"]:
            raise SystemExit(f"staged header hash mismatch: {name}")
    wrapper = source / "src" / "engine" / "arena_engine_bridge.h"
    expected_wrapper = '#include "../../integration/include/arena_engine_bridge.h"'
    if not wrapper.is_file() or expected_wrapper not in wrapper.read_text(encoding="utf-8"):
        raise SystemExit(f"unexpected or missing bridge wrapper: {wrapper}")
    for item in inventory:
        print(f"{item['name']} sha256={item['sha256']} staged={item['staged']}")


if __name__ == "__main__":
    main()
