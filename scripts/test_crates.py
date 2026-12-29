"""Verify the paired Rust source distributions independently of the checkout."""

import io
from pathlib import Path
import tarfile
import tempfile
from typing import Any
import unittest

import check_crates as crates


class PackageTests(unittest.TestCase):
    def test_require_the_exact_internal_api_and_preview_guards(self) -> None:
        good: dict[str, Any] = {
            "package": {
                "name": "viafold",
                "version": "0.1.0",
                "publish": False,
                "license": "MIT",
            },
            "dependencies": {"viafold-kernel": {"version": "=0.1.0"}},
        }
        crates.check_manifest(good, "viafold", "0.1.0")
        for field in ("version", "license", "publish", "name"):
            with self.subTest(field=field), self.assertRaises(ValueError):
                bad = {**good, "package": {**good["package"], field: "other"}}
                crates.check_manifest(bad, "viafold", "0.1.0")
        for dep in [
            {"version": "0.1.0"},
            {"version": "=0.1.0", "path": "crates/kernel"},
            {"version": "=0.1.1"},
        ]:
            with self.subTest(dep=dep), self.assertRaises(ValueError):
                crates.check_manifest(
                    {**good, "dependencies": {"viafold-kernel": dep}},
                    "viafold",
                    "0.1.0",
                )

    def test_failure_does_not_leave_partly_extracted_sources(self) -> None:
        for entries in (
            [],
            ["f", "f"],
            ["f", "../escape"],
            ["unknown"],
            ["f", "extra"],
            ["symlink"],
        ):
            with self.subTest(entries=entries), tempfile.TemporaryDirectory() as work:
                tmp = Path(work)
                path = tmp / "crate.crate"
                with tarfile.open(path, "w:gz") as archive:
                    for name in entries:
                        link = name == "symlink"
                        info = tarfile.TarInfo("crate/" + ("f" if link else name))
                        info.size = 0 if link else 1
                        if link:
                            info.type = tarfile.SYMTYPE
                            info.linkname = "../escape"
                        archive.addfile(info, io.BytesIO(b"x"))
                folder = tmp / "unpacked"
                with self.assertRaises(ValueError):
                    crates.extract(path, folder, {"f"})
                self.assertFalse(folder.exists())

    def test_archive_cannot_omit_a_notice(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            (folder / "src").mkdir()
            (folder / "src/lib.rs").touch()
            with self.assertRaisesRegex(ValueError, "notice"):
                crates.verify_sources(folder, folder, {"src/lib.rs"})
