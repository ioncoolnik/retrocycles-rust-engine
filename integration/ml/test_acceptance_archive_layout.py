"""Regression checks on the C01 acceptance archive layout.

The acceptance archive wraps the repository tree in a single top-level directory
named after the archive. `integration/c01-windows-validation.ps1` resolves that
directory after extraction, so these tests pin the layout it relies on:

  L1  the archive contains exactly one top-level entry, it is a directory, and
      its name is the archive's own filename stem
  L2  all eleven patch rows resolve (ten under `patches/`, the learned-seat
      seam patch under `integration/patches/`)
  L3  the twelve build-critical files exist with their pinned SHA-256 values
      (raw or CR-stripped, matching the script's CRLF tolerance)
  L4  the verified SDL 1.2.14 license ships inside the archive unmodified

Nothing here pins the archive's own SHA-256: a rebuilt package is expected to
have a different hash. The hash of each published archive is recorded in its
TRANSFER-NOTE file instead.

Locate the archive with `C01_ACCEPTANCE_ZIP`; when unset, the repository root is
searched for a single `retrocycles-c01-acceptance-*.zip`. Run from the repository
root:

    C01_ACCEPTANCE_ZIP=<path to zip> python -m pytest -q integration/ml/test_acceptance_archive_layout.py
"""

from __future__ import annotations

import glob
import hashlib
import os
import posixpath
import zipfile

import pytest

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ARCHIVE_GLOB = os.path.join(REPO_ROOT, "retrocycles-c01-acceptance-*.zip")
SCRIPT_PATH = os.path.join(REPO_ROOT, "integration/c01-windows-validation.ps1")

# Patch rows 1-8 live in the archive's top-level patches/ directory; row 10
# (the learned-seat seam patch) ships only under integration/patches/.
PATCHES = {
    "patches/c01-audit-corrections.patch",
    "patches/c01-docs.patch",
    "patches/c01-measurement-window.patch",
    "patches/c01-native-integration-reconstructed.patch",
    "patches/c01-steering-abi.patch",
    "patches/c01-steering-module.patch",
    "patches/c01-windows-validation-script.patch",
    "patches/phase7-headless-and-ml.patch",
    "patches/provenance-executable-machine.patch",
    "patches/provenance-header-tests.patch",
    "integration/patches/c01-learned-seat-seam.patch",
}

# The twelve build-critical files hashed by the validation script (section 1).
BUILD_CRITICAL = {
    "integration/bridge/src/observation.cpp": "e12ef0b7882d6160962896e4d284f2623777406dbb9a8595b52aeb3f9ba4ae09",
    "integration/include/arena_observation.h": "84b7a06ec42d199a857a1f8ff38caea5765536e53d7d471e3b561af7f3b72a45",
    "integration/include/c01_measurement_window.hpp": "bdcf061c672355cdff0c30723e5e3209829facb8b8fceb17a3fef707a2942ebc",
    "integration/include/arena_engine_bridge.h": "7c517fe929ba64d6a908cd841a739130f537083f50aed251c6cf562f0130fade",
    "integration/include/arena_abi_assertions.hpp": "3803c09c403729da8a53ee6cf6121c6732a8ebfd04e9f64ff1ddfae2529c822a",
    "integration/include/c01_learned_seat.h": "82318f44e89168766489c053147399acd04e3cec57c106c518e1543ce354252f",
    "integration/bridge/src/c01_steering.rs": "1dbe4a444c8a9b2a4ce5d328a92a809824ac3fffeaf0b3bf89660dd7c91e3809",
    "integration/bridge/src/lib.rs": "b0afed373b3a39d3026eca5ec82402995915e8c467b07d65cef81ba3781ff776",
    "integration/bridge/src/route_provenance.rs": "589cd29f1a913835a87d544e7bcbcd57d7359121e50d40a0cb13c15568bbcefb",
    "integration/bridge/cpp_tests/c01_measurement_window_test.cpp": "7d6f17b864435a2ed79f9aaab253300e6ac4105b5a8a05eca8b1c902d1b7d43e",
    "integration/bridge/cpp_tests/c01_learned_seat_test.cpp": "4d9924c7890dd466b160d03a65077f3941a18eb51bf399276305533a4d425b47",
    "integration/bridge/cpp_tests/c01_learned_seat_link_test.cpp": "27531ca94d7e19d555f5871b720abfe6d8d8734b387975114203248b5753ef89",
}

# Authentic SDL 1.2.14 COPYING; provenance in integration/licenses/SDL-1.2.14-PROVENANCE.txt.
SDL_COPYING_SHA256 = "bb117c0fbd7f57f64170b690285d7df07c2371b578e3b3cd3aa2e1155ef461a0"
BUNDLED_LICENSES = {
    "SDL-1.2.14-COPYING.txt": SDL_COPYING_SHA256,
    "SDL_image-1.2.4-LGPL-2.0.txt": "a3317e252193a3d65734dd1af68da9956e50e04cd4827824b90765893886d0c4",
    "SDL_mixer-1.2.6-LGPL-2.0.txt": "a3317e252193a3d65734dd1af68da9956e50e04cd4827824b90765893886d0c4",
    "libiconv-1.9.1-GNU-Library-GPL-v2.txt": "d7bf9d064ac3e5840f9dd02422b7eeec4f1fd03f37fadbd043602be5e882304f",
    "libxml2-2.6.20-MIT.txt": "013556ff1aa847ac0e365337321c200eee1c69051db8870db37002c852a4e98d",
    "zlib-1.2.3.txt": "365db9b693fda6c66ddd97d81ae3eb17be32c890909553973a77439d85900494",
    "IJG-JPEG-6b.txt": "4cf9c190f184019b61c36bcc49d4a24ffeb2a838c6f1690d6c4db14cfb2d0478",
}


def archive_path() -> str:
    env = os.environ.get("C01_ACCEPTANCE_ZIP")
    if env:
        return env
    matches = sorted(glob.glob(ARCHIVE_GLOB))
    if len(matches) == 1:
        return matches[0]
    if not matches:
        pytest.skip(f"acceptance archive not found; set C01_ACCEPTANCE_ZIP (no match for {ARCHIVE_GLOB})")
    pytest.skip(f"several acceptance archives present; set C01_ACCEPTANCE_ZIP to one of {matches}")


def top_level_entry(zf: zipfile.ZipFile) -> str:
    tops = {name.split("/")[0] for name in zf.namelist()}
    assert len(tops) == 1, f"expected exactly one top-level entry, found {sorted(tops)}"
    top = tops.pop()
    assert all(name == top or name.startswith(top + "/") for name in zf.namelist()), (
        f"entries escape the top-level directory {top!r}"
    )
    return top


def test_archive_has_single_top_level_directory():
    path = archive_path()
    stem = os.path.basename(path)[: -len(".zip")]
    with zipfile.ZipFile(path) as zf:
        top = top_level_entry(zf)
        assert top == stem, f"top-level directory {top!r} does not match archive stem {stem!r}"
        assert any(name.startswith(top + "/") for name in zf.namelist()), "archive has no files"


def test_all_patch_rows_resolve_in_archive():
    path = archive_path()
    with zipfile.ZipFile(path) as zf:
        top = top_level_entry(zf)
        entries = set(zf.namelist())
        for rel in PATCHES:
            assert posixpath.join(top, rel) in entries, f"missing patch row in archive: {rel}"


def test_packaged_exe_path_matches_packager_default():
    """The validation script checks dist/<PackageName>/Retrocycles.exe; pin the
    name against the archived packager's default -PackageName."""
    path = archive_path()
    script = open(SCRIPT_PATH, encoding="utf-8").read()
    with zipfile.ZipFile(path) as zf:
        top = top_level_entry(zf)
        packager = zf.read(posixpath.join(top, "integration/package_windows_preview.ps1")).decode("utf-8")
    default = None
    for line in packager.splitlines():
        if "PackageName" in line and "=" in line:
            default = line.split("=", 1)[1].strip().strip("'")
            break
    assert default, "could not read default PackageName from archived package_windows_preview.ps1"
    # The script joins the path in two pieces: dist/<PackageName>, then Retrocycles.exe.
    assert f"dist/{default}" in script and "Retrocycles.exe" in script, (
        f"validation script does not reference dist/{default}/Retrocycles.exe"
    )


def test_build_critical_files_match_pinned_hashes():
    path = archive_path()
    with zipfile.ZipFile(path) as zf:
        top = top_level_entry(zf)
        for rel, expected in BUILD_CRITICAL.items():
            data = zf.read(posixpath.join(top, rel))
            raw = hashlib.sha256(data).hexdigest()
            stripped = hashlib.sha256(data.replace(b"\r\n", b"\n")).hexdigest()
            assert expected in (raw, stripped), (
                f"{rel}: sha256 raw={raw} cr-stripped={stripped}, expected {expected}"
            )


def test_archive_ships_verified_sdl_license():
    path = archive_path()
    rel = "integration/licenses/SDL-1.2.14-COPYING.txt"
    with zipfile.ZipFile(path) as zf:
        top = top_level_entry(zf)
        data = zf.read(posixpath.join(top, rel))
    digest = hashlib.sha256(data).hexdigest()
    assert digest == SDL_COPYING_SHA256, f"{rel} in archive has sha256 {digest}"
    assert b"GNU LESSER GENERAL PUBLIC LICENSE" in data


def test_archive_ships_bundled_licenses_and_provenance():
    path = archive_path()
    with zipfile.ZipFile(path) as zf:
        top = top_level_entry(zf)
        provenance = zf.read(posixpath.join(top, "integration/licenses/SOURCE-PROVENANCE.md"))
        sdl_provenance = zf.read(posixpath.join(top, "integration/licenses/SDL-1.2.14-PROVENANCE.txt"))
        for name, expected in BUNDLED_LICENSES.items():
            rel = posixpath.join(top, "integration/licenses", name)
            actual = hashlib.sha256(zf.read(rel)).hexdigest()
            assert actual == expected, f"{rel}: sha256={actual}, expected {expected}"
            assert name.encode() in provenance + sdl_provenance
            assert expected.encode() in provenance + sdl_provenance
        assert posixpath.join(top, "integration/licenses/libiconv-1.9.1-LGPL-2.1.txt") not in zf.namelist()
