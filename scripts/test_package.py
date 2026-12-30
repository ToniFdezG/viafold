"""Verify the bundled command independently of the packaging host."""

import io
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

from check_wheel import check_bindings

from package import ROOT, binding_entries, check_cli
from package_cli import notice_paths


class PackageInputs(unittest.TestCase):
    @staticmethod
    def git(*args: str) -> bytes:
        return subprocess.check_output(["git", *args], cwd=ROOT)

    def test_checkout_preserves_bytes_on_all_packaging_hosts(self) -> None:
        tracked = self.git("ls-files", "-z", "--", "python/viafold")
        paths = tracked.decode().removesuffix("\0").split("\0")
        self.assertIn("python/viafold/py.typed", paths)
        paths.extend(notice_paths())
        paths += [
            "examples/transfer.ndjson",
            "tests/fixtures/fixture.zip",
            "tests/fixtures/grid.osm.pbf",
        ]
        with tempfile.TemporaryDirectory() as tmp:
            lf, crlf = Path(tmp, "lf"), Path(tmp, "crlf")
            for folder, mode in [(lf, "false"), (crlf, "true")]:
                self.git(
                    "-c",
                    f"core.autocrlf={mode}",
                    "-c",
                    "core.eol=lf",
                    "checkout-index",
                    f"--prefix={folder.as_posix()}/",
                    "--",
                    *paths,
                )
            for name in paths:
                with self.subTest(path=name):
                    self.assertEqual(
                        (lf / name).read_bytes(), (crlf / name).read_bytes()
                    )


class NativeCommand(unittest.TestCase):
    def check(
        self, names: list[str], *, windows: bool, mode: int = 0o644, data: bytes = b"MZ"
    ) -> None:
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, "w") as archive:
            for name in names:
                info = zipfile.ZipInfo(f"viafold-0.1.0.data/scripts/{name}")
                info.external_attr = mode << 16
                archive.writestr(info, data)
        with zipfile.ZipFile(buffer) as archive:
            check_cli(archive, windows=windows)

    def test_require_the_platform_command_exactly_once(self) -> None:
        self.check(["viafold"], windows=False, mode=0o755)
        self.check(["viafold.exe"], windows=True)
        for windows, wrong in [(False, "viafold.exe"), (True, "viafold")]:
            for names in [[], [wrong], ["viafold", "viafold.exe"]]:
                with self.subTest(windows=windows, names=names):
                    with self.assertRaisesRegex(ValueError, "one native"):
                        self.check(names, windows=windows, mode=0o755)

    def test_check_execute_bits_or_windows_header(self) -> None:
        with self.assertRaisesRegex(ValueError, "permission"):
            self.check(["viafold"], windows=False)
        with self.assertRaisesRegex(ValueError, "header"):
            self.check(["viafold.exe"], windows=True, data=b"")


class InstalledBindings(unittest.TestCase):
    def test_require_the_reviewed_bindings_before_packaging(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch("package.ROOT", Path(tmp)):
            folder = Path(tmp) / "python/viafold"
            folder.mkdir(parents=True)
            (folder / "__init__.py").write_bytes(b"version = 1")
            (folder / "py.typed").touch()
            wheel = Path(tmp) / "local.whl"
            with zipfile.ZipFile(wheel, "w") as archive:
                archive.write(folder / "__init__.py", "viafold/__init__.py")
                archive.write(folder / "py.typed", "viafold/py.typed")
            with zipfile.ZipFile(wheel) as source:
                self.assertEqual(
                    binding_entries(source), {"viafold/__init__.py", "viafold/py.typed"}
                )
                (folder / "__init__.py").write_bytes(b"version = 2")
                with self.assertRaisesRegex(ValueError, "Python"):
                    binding_entries(source)
                (folder / "__init__.py").write_bytes(b"version = 1")
                (folder / "py.typed").write_bytes(b"partial")
                with self.assertRaisesRegex(ValueError, "Python"):
                    binding_entries(source)

    def test_check_changed_or_orphaned_modules_after_a_switch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp) / "viafold"
            package.mkdir()
            init = package / "__init__.py"
            init.write_bytes(b"version = 1")
            marker = package / "py.typed"
            marker.touch()
            wheel = Path(tmp) / "local.whl"
            with zipfile.ZipFile(wheel, "w") as archive:
                archive.write(init, "viafold/__init__.py")
                archive.write(marker, "viafold/py.typed")
            check_bindings(package, wheel)
            init.write_bytes(b"version = 2")
            with self.assertRaises(RuntimeError):
                check_bindings(package, wheel)
            init.write_bytes(b"version = 1")
            (package / "old.py").touch()
            with self.assertRaises(RuntimeError):
                check_bindings(package, wheel)
