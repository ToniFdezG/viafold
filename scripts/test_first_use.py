"""Keep the instructions, pinned public files and notebook reproducible offline."""

import json
import textwrap
import unittest

from check_docs import check_page
from check_first_use import EXAMPLE, OUTPUT, PROVENANCE, RELEASE
from check_wheel import ROOT, checksum, code_blocks

EXAMPLES = ROOT / "python/viafold/_example_data"


class FirstUse(unittest.TestCase):
    def test_pins_match_the_publication_record_and_verifier(self) -> None:
        notes = (ROOT / "RELEASES.md").read_text(encoding="utf-8")
        release = notes.split(f"\n## {RELEASE.version}\n")[1].partition("\n## ")[0]
        self.assertIn(PROVENANCE, release)
        workflow = (ROOT / ".github/workflows/first-use.yml").read_text(
            encoding="utf-8"
        )
        self.assertIn(f"gh release download v{RELEASE.version} ", workflow)
        guide = (ROOT / "docs/python.md").read_text(encoding="utf-8")
        blocks = code_blocks(guide)
        self.assertEqual(blocks[0], ("python", EXAMPLE.read_text(encoding="utf-8")))
        self.assertEqual(blocks[1], ("text", OUTPUT))

    def test_both_shells_match_the_archive(self) -> None:
        guide = (ROOT / "docs/installation.md").read_text(encoding="utf-8")
        section = guide.split("### Try the bundled CLI example\n")[1].split("\n### ")[0]
        (posix, windows) = code_blocks(section)
        self.assertEqual((posix[0], windows[0]), ("sh", "bat"))
        readme = (EXAMPLES / "README.txt").read_text(encoding="utf-8")
        for commands in [posix[1].removeprefix('cd "$install_dir"\n'), windows[1]]:
            self.assertEqual(len(commands.splitlines()), 2)
            self.assertIn(textwrap.indent(commands, "    "), readme)

    def test_notebook_uses_bundled_files_and_has_no_saved_results(self) -> None:
        path = EXAMPLE.with_name("first-trip.ipynb")
        self.assertGreaterEqual(check_page(path), 3)
        cells = json.loads(path.read_bytes())["cells"]
        code = []
        for cell in cells:
            if cell["cell_type"] == "code":
                self.assertIsNone(cell["execution_count"])
                self.assertEqual(cell["outputs"], [])
                source = "".join(cell["source"])
                compile(source, cell["id"], "exec")
                code.append(source)
        for name in ["grid.osm.pbf", "fixture.zip"]:
            self.assertIn(checksum(EXAMPLES / name), "\n".join(code))
