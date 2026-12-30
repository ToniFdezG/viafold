"""Keep a deliberate boundary between a private preview and a public wheel."""

from email.parser import BytesHeaderParser
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import check_wheel
import release_metadata as metadata


class ReleaseMetadata(unittest.TestCase):
    def setUp(self) -> None:
        self.revision = "ab" * 20
        self.release = metadata.Release(self.revision)
        self.preview = (check_wheel.ROOT / "python/PYPI.md").read_text(encoding="utf-8")
        self.raw = (
            "Name: viafold\n"
            f"Version: {self.release.version}\n"
            "Classifier: Private :: Do Not Upload\n"
            "Classifier: Programming Language :: Rust\n"
            f"Project-URL: API, {metadata.REPO}/blob/main/docs/python.md\n\n"
            + self.preview
        ).encode()

    def test_readme_cli_badge_matches_the_release(self) -> None:
        readme = (metadata.ROOT / "README.md").read_text(encoding="utf-8")
        tag = f"v{self.release.version}"
        link = f'<a href="{metadata.REPO}/releases/tag/{tag}">'
        self.assertIn(link, readme)
        badge = readme.partition(link)[2].partition("</a>")[0]
        self.assertIn(f'src="https://img.shields.io/badge/CLI-{tag}-', badge)
        self.assertIn(f"CLI {tag}", badge)

    def test_only_the_installation_and_source_links_change_in_the_page(self) -> None:
        preview = check_wheel.demonstration(self.preview)
        for data in (self.raw, self.raw.replace(b"\n", b"\r\n")):
            result = self.release.convert(data)
            headers = BytesHeaderParser().parsebytes(result)
            self.assertEqual(
                headers.get_all("Classifier"), ["Programming Language :: Rust"]
            )
            self.assertIn(self.revision, headers["Project-URL"])
            page = result.decode().split("\n\n", 1)[1]
            self.assertNotIn("preview", page.lower())
            self.assertIn(self.revision, page)
            blocks = check_wheel.demonstration(page, release=self.release)
            self.assertEqual(blocks[1:], preview[1:])
            self.assertIn(f'uv add "viafold=={self.release.version}"', blocks[0][1])
            with self.assertRaises(ValueError):
                check_wheel.demonstration(page)
            with self.assertRaises(ValueError):
                check_wheel.demonstration(self.preview, release=self.release)
        self.assertIn("Private :: Do Not Upload", self.raw.decode())

    def test_fail_closed_on_drift_or_an_already_unguarded_input(self) -> None:
        guard = b"Classifier: Private :: Do Not Upload\n"
        for changed in (
            self.raw.replace(guard, b""),
            self.raw.replace(guard, guard * 2),
            self.raw.replace(guard, guard + b"Classifier: Private :: Local\n"),
            self.raw.replace(b"08:30:01", b"08:30:02"),
            self.raw.replace(b"Version: ", b"Version: 7"),
            self.release.convert(self.raw),
        ):
            with self.assertRaises(ValueError):
                self.release.convert(changed)
        for wrong in ("", "main", "0123456", "g" * 40, "a" * 41):
            with self.assertRaises(ValueError):
                metadata.Release(wrong)

    def test_preview_cannot_lose_the_guard_even_if_source_and_wheel_agree(self) -> None:
        for classifiers in ([], [metadata.GUARD] * 2, ["Private :: Other"]):
            with self.assertRaises(ValueError):
                metadata.classifiers(classifiers, None)
        self.assertEqual(metadata.classifiers([metadata.GUARD], None), [metadata.GUARD])
        self.assertEqual(metadata.classifiers([metadata.GUARD], self.release), [])

    def test_exercise_pinned_resolution_in_an_isolated_local_directory(self) -> None:
        with (
            tempfile.TemporaryDirectory() as work,
            patch("check_wheel.subprocess.run") as run,
        ):
            folder = Path(work)
            check_wheel.add_to_project(
                "uv", folder, {}, folder / "dist/test.whl", release=self.release
            )
            init, add = [call.args[0] for call in run.call_args_list]
            self.assertEqual(init[1], "init")
            self.assertEqual(add[1:3], ["add", f"viafold=={self.release.version}"])
            self.assertIn("--find-links", add)
            self.assertIn("--no-build", add)
            self.assertIn("--no-index", add)
            self.assertIn("--offline", add)
            self.assertNotIn("./dist/test.whl", add)

    @unittest.skipUnless(os.name == "posix", "Check the shell adapter on POSIX")
    def test_only_the_windows_review_may_compile_the_markdown_extension(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            uv = Path(work) / "uv"
            uv.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n', encoding="utf-8")
            uv.chmod(0o755)
            for system in ("Windows_NT", "Windows", "Linux", "macOS"):
                with self.subTest(system=system):
                    key = "OS" if system == "Windows_NT" else "RUNNER_OS"
                    args = subprocess.check_output(
                        [
                            check_wheel.ROOT / "scripts/with_release_tools",
                            "review file.py",
                        ],
                        env={"PATH": work, key: system},
                        text=True,
                        timeout=5,
                    ).splitlines()
                    self.assertIn("--no-build", args)
                    self.assertEqual(args[-3:], ["python", "-IB", "review file.py"])
                    if system in ("Windows_NT", "Windows"):
                        self.assertEqual(args.count("--no-binary-package"), 1)
                        pos = args.index("--no-binary-package")
                        self.assertEqual(args[pos + 1], "comrak")
                        self.assertIn("comrak==0.0.16", args)
                    else:
                        self.assertNotIn("--no-binary-package", args)
