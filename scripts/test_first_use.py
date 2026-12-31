"""Keep the instructions, pinned public files and notebook reproducible offline."""

import json
from pathlib import Path
import subprocess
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

    @unittest.skipUnless(Path("/bin/bash").is_file(), "Needs the workflow shell")
    def test_platform_arguments_in_system_bash(self) -> None:
        # macOS still ships Bash 3.2. With nounset it rejects empty arrays.
        workflow = (ROOT / ".github/workflows/first-use.yml").read_text(
            encoding="utf-8"
        )
        script = textwrap.dedent(workflow.rsplit("        run: |\n", 1)[1])
        probe = r"""
        uv() {
            case "$1 $2" in
                "python install") ;;
                "python find") printf 'python home/%s\n' "$4" ;;
                "run "*) printf '%s\n' "$@" ;;
                *) exit 2 ;;
            esac
        }
        """
        for os_name, host in [
            ("macOS", "macos-15"),
            ("Windows", "windows-2025"),
            ("Linux", "ubuntu-24.04"),
        ]:
            with self.subTest(runner=os_name):
                args = subprocess.check_output(
                    ["/bin/bash", "--noprofile", "--norc", "-c", probe + script],
                    text=True,
                    env={"RUNNER_OS": os_name, "HOST_IMAGE": host, "PATH": ""},
                    timeout=5,
                ).splitlines()
                expected = [
                    "--host",
                    host,
                    "--minimum",
                    "python home/3.11",
                    "--current",
                    "python home/3.15",
                ]
                if os_name == "Linux":
                    expected.append("--notebook")
                self.assertEqual(args[args.index("cli") + 1 :], expected)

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
