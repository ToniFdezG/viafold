"""Exercise package-page checks without a renderer or network dependency."""

import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

from check_project_page import Page, check_target
from check_wheel import ROOT, add_to_project, demonstration, project_page, run_block

REV = "13" * 20
BLOB = "https://github.com/ToniFdezG/viafold/blob/"


class ProjectPage(unittest.TestCase):
    def test_description_must_match_the_reviewed_source(self) -> None:
        text = (ROOT / "python/PYPI.md").read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as work:
            for body in (text, text.replace("08:30:01", "08:30:00"), ""):
                wheel = Path(work) / "local.whl"
                with zipfile.ZipFile(wheel, "w") as archive:
                    archive.writestr(
                        "viafold-1.dist-info/METADATA",
                        f"Name: viafold\r\n\r\n{body}\n",
                    )
                if body != text:
                    with self.assertRaisesRegex(ValueError, "description"):
                        project_page(wheel)
                else:
                    self.assertEqual(project_page(wheel), text)

    def test_anchors_and_pins(self) -> None:
        document = "/docs/python.md#methods"
        check_target(BLOB + REV + document, REV)
        for link in [
            "docs/python.md",
            "http://localhost/",
            BLOB + "main" + document,
            BLOB + "ab" * 20 + document,
            BLOB + REV + document + "-missing",
            BLOB + REV + "/missing.md",
            BLOB + REV + "/docs/../README.md",
            BLOB + REV + "/%2E%2E/file",
        ]:
            with self.subTest(link=link), self.assertRaises(ValueError):
                check_target(link, REV)

    def test_missing_alternative_or_unlinked_badge(self) -> None:
        for image in [
            '<img src="diagram.svg">',
            '<img src="diagram.svg" alt=" ">',
            '<img src="https://img.shields.io/badge/license-MIT-007ec6" alt="MIT">',
        ]:
            with self.subTest(image=image), self.assertRaises(ValueError):
                Page().feed(image)

    def test_only_the_first_install_initializes_the_project(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            wheel = folder / "dist" / "test.whl"
            with patch("check_wheel.subprocess.run") as run:
                add_to_project("uv", folder, {}, wheel)
                (folder / "pyproject.toml").write_text("[project]\n", encoding="utf-8")
                add_to_project("uv", folder, {}, wheel)
            commands = [call.args[0] for call in run.call_args_list]
            self.assertEqual([cmd[1] for cmd in commands], ["init", "add", "add"])
            self.assertIn("--bare", commands[0])
            for cmd in commands:
                self.assertIn("--offline", cmd)
                self.assertIn("--no-python-downloads", cmd)
            for cmd in commands[1:]:
                self.assertIn("./dist/test.whl", cmd)
                self.assertIn("--no-build", cmd)
                self.assertIn("--no-index", cmd)

    def test_preview_install_must_handle_an_empty_directory(self) -> None:
        source = (ROOT / "python/PYPI.md").read_text(encoding="utf-8")
        install = demonstration(source)[0][1]
        with self.assertRaisesRegex(ValueError, "initialization"):
            demonstration(source.replace(install, "uv add --offline ./dist/*.whl\n"))

    def test_preview_install_must_work_offline(self) -> None:
        source = (ROOT / "python/PYPI.md").read_text(encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "offline"):
            demonstration(source.replace("uv add --offline ", "uv add "))

    def test_demo_fields_and_drift(self) -> None:
        source = (ROOT / "python/PYPI.md").read_text(encoding="utf-8")
        blocks = demonstration(source)
        first = (ROOT / "examples/first_matrix.py").read_text(encoding="utf-8")
        self.assertEqual(blocks[1], ("python", first))
        with self.assertRaises(ValueError):
            demonstration(source.replace("```text", "```python", 1))
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(ValueError, "output"):
                run_block("print('wrong')", "expected\n", Path(tmp))
            with self.assertRaisesRegex(ValueError, "network"):
                run_block("import socket\nsocket.socket()", "", Path(tmp))
