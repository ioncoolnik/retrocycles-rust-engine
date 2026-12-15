"""Regression checks for the source-controlled Windows license bundle."""

import hashlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
LICENSES = ROOT / "integration" / "licenses"
EXPECTED = {
    "SDL_image-1.2.4-LGPL-2.0.txt": "a3317e252193a3d65734dd1af68da9956e50e04cd4827824b90765893886d0c4",
    "SDL_mixer-1.2.6-LGPL-2.0.txt": "a3317e252193a3d65734dd1af68da9956e50e04cd4827824b90765893886d0c4",
    "libiconv-1.9.1-GNU-Library-GPL-v2.txt": "d7bf9d064ac3e5840f9dd02422b7eeec4f1fd03f37fadbd043602be5e882304f",
    "libxml2-2.6.20-MIT.txt": "013556ff1aa847ac0e365337321c200eee1c69051db8870db37002c852a4e98d",
    "zlib-1.2.3.txt": "365db9b693fda6c66ddd97d81ae3eb17be32c890909553973a77439d85900494",
    "IJG-JPEG-6b.txt": "4cf9c190f184019b61c36bcc49d4a24ffeb2a838c6f1690d6c4db14cfb2d0478",
    "SDL-1.2.14-LGPL-2.1.txt": "bb117c0fbd7f57f64170b690285d7df07c2371b578e3b3cd3aa2e1155ef461a0",
}
RUNTIME_FILES = (
    "SDL.dll", "SDL_image.dll", "SDL_mixer.dll", "iconv.dll", "jpeg.dll",
    "libpng13.dll", "libxml2.dll", "zlib1.dll",
)
DATA_DIRS = ("config", "language", "models", "resource", "sound", "textures")


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class AcceptanceArchiveLicenseTests(unittest.TestCase):
    def test_source_files_and_provenance(self):
        provenance = (LICENSES / "SOURCE-PROVENANCE.md").read_text(encoding="utf-8")
        provenance += (LICENSES / "SDL-1.2.14-PROVENANCE.txt").read_text(encoding="utf-8")
        self.assertNotIn("libiconv-1.9.1-LGPL-2.1.txt", provenance)
        notices = (ROOT / "integration" / "package" / "THIRD_PARTY_NOTICES.txt").read_text(encoding="utf-8")
        self.assertIn("GNU libiconv 1.9.1 - GNU Library GPL 2-or-later", notices)
        for name, expected in EXPECTED.items():
            with self.subTest(name=name):
                bundled_name = "SDL-1.2.14-COPYING.txt" if name == "SDL-1.2.14-LGPL-2.1.txt" else name
                self.assertEqual(digest(LICENSES / bundled_name), expected)
                self.assertIn(name, provenance)
                self.assertIn(expected, provenance)
        for archive in (
            "SDL_image-1.2.4.tar.gz", "SDL_mixer-1.2.6.tar.gz",
            "libiconv-1.9.1.tar.gz", "libxml2-2.6.20.tar.gz",
            "zlib-1.2.3.tar.gz", "jpegsrc.v6b.tar.gz",
        ):
            self.assertIn(archive, provenance)
        self.assertIn("https://", provenance)

    def _fixture(self, base: Path, omitted: str | None = None):
        integration = base / "integration"
        shutil.copytree(ROOT / "integration" / "package", integration / "package")
        (integration / "licenses").mkdir()
        shutil.copy2(ROOT / "integration" / "package_windows_preview.ps1", integration)
        for name in EXPECTED:
            if name != omitted:
                bundled_name = "SDL-1.2.14-COPYING.txt" if name == "SDL-1.2.14-LGPL-2.1.txt" else name
                shutil.copy2(LICENSES / bundled_name, integration / "licenses" / bundled_name)
        (base / "runtime").mkdir()
        for name in RUNTIME_FILES:
            (base / "runtime" / name).write_bytes(b"test DLL")
        for name in DATA_DIRS:
            (base / "runtime" / name).mkdir()
        (base / "source" / "textures").mkdir(parents=True)
        for name in ("COPYING.txt", "AUTHORS"):
            (base / "source" / name).write_text(name, encoding="ascii")
        (base / "source" / "textures" / "title.jpg").write_bytes(b"test title")
        header = base / "winlibs" / "SDL_image" / "VisualC" / "graphics" / "include"
        header.mkdir(parents=True)
        (header / "png.h").write_text("test notice\n" * 220, encoding="ascii")
        return integration / "package_windows_preview.ps1"

    def _package(self, base: Path, script: Path, fallback: Path | None = None):
        executable = shutil.which("pwsh.exe") or shutil.which("powershell.exe")
        if not executable:
            self.skipTest("PowerShell unavailable")
        args = [executable, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script),
                "-ClientExe", str(base / "client.exe"),
                "-RuntimeRoot", str(base / "runtime"),
                "-OriginalSourceRoot", str(base / "source"),
                "-WinlibsRoot", str(base / "winlibs"),
                "-OutputDirectory", str(base / "out"),
                "-PackageName", "license-test"]
        (base / "client.exe").write_bytes(b"test client")
        if fallback is not None:
            args += ["-ThirdPartySourceRoot", str(fallback)]
        return subprocess.run(args, text=True, capture_output=True, check=False)

    def test_package_without_extracted_sources_and_prefer_bundle(self):
        with tempfile.TemporaryDirectory(prefix="retrocycles license test ") as directory:
            base = Path(directory)
            script = self._fixture(base)
            self.assertFalse((base / "upstream" / "third-party" / "extracted").exists())
            result = self._package(base, script)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            for name, expected in EXPECTED.items():
                self.assertEqual(digest(base / "out" / "license-test" / "licenses" / name), expected)
            self.assertFalse((base / "out" / "license-test" / "licenses" / "libiconv-1.9.1-LGPL-2.1.txt").exists())
            self.assertEqual(len(list((base / "out" / "license-test" / "licenses").glob("SDL-1.2.14*"))), 1)
            fallback = base / "fallback"
            (fallback / "SDL_image-1.2.4").mkdir(parents=True)
            (fallback / "SDL_image-1.2.4" / "COPYING").write_bytes(b"wrong source")
            result = self._package(base, script, fallback)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            for name, expected in EXPECTED.items():
                self.assertEqual(digest(base / "out" / "license-test" / "licenses" / name), expected)
            self.assertTrue((base / "out" / "license-test.zip").is_file())

    def test_missing_license_uses_extracted_fallback(self):
        with tempfile.TemporaryDirectory(prefix="retrocycles license fallback ") as directory:
            base = Path(directory)
            missing = "zlib-1.2.3.txt"
            script = self._fixture(base, missing)
            fallback = base / "fallback" / "zlib-1.2.3"
            fallback.mkdir(parents=True)
            shutil.copy2(LICENSES / missing, fallback / "README")
            result = self._package(base, script, fallback.parent)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(digest(base / "out" / "license-test" / "licenses" / missing), EXPECTED[missing])

    def test_missing_license_is_clear_error(self):
        with tempfile.TemporaryDirectory(prefix="retrocycles license missing ") as directory:
            base = Path(directory)
            script = self._fixture(base, "IJG-JPEG-6b.txt")
            result = self._package(base, script)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("Missing license IJG-JPEG-6b.txt", result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
