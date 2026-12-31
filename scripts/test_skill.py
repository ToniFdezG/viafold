"""Exercise the portable skill, its tested outputs and the packaged CLI steps."""

import textwrap
import unittest

from check_wheel import ROOT, code_blocks, skill_examples
from release_metadata import Release

SKILL = ROOT / "skills/viafold"


class Skill(unittest.TestCase):
    def test_pinned_guides_match_the_distribution_command(self) -> None:
        release = Release("1a" * 20)
        for path in (
            ROOT / "README.md",
            ROOT / "docs/installation.md",
            ROOT / "docs/agents.md",
            SKILL / "SKILL.md",
        ):
            with self.subTest(guide=path.name):
                guide = path.read_text(encoding="utf-8")
                self.assertTrue(release.install.strip() in guide, path)
        notes = (ROOT / "RELEASES.md").read_text(encoding="utf-8")
        self.assertTrue(f"\n## {release.version}\n" in notes, "Missing release heading")

    def test_examples_are_self_contained_and_paired(self) -> None:
        matrix = (SKILL / "SKILL.md").read_text(encoding="utf-8")
        ((_, output),) = skill_examples(matrix, 1)
        self.assertEqual(output, "28500 [15, 35]\n28800 [None, None]\n")
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        blocks = code_blocks(readme)
        first = next(
            i for i, (language, _) in enumerate(blocks) if language == "python"
        )
        self.assertEqual(blocks[first : first + 2], code_blocks(matrix))
        for changed in (
            "",
            matrix.replace("```text", "```python"),
            matrix + matrix,
        ):
            with self.assertRaisesRegex(ValueError, "matching output"):
                skill_examples(changed, 1)

    def test_container_demo_uses_the_same_version_across_guides(self) -> None:
        # docker/VERSION can already name the next, unpublished candidate.
        notes = (ROOT / "RELEASES.md").read_text(encoding="utf-8")
        tag = notes.partition("\n## Docker ")[2].partition("\n")[0]
        self.assertRegex(tag, r"^[0-9]+\.[0-9]+\.[0-9]+-r[1-9][0-9]*$")
        command = f"docker run --rm --network none --read-only ghcr.io/tonifdezg/viafold:{tag} demo"
        for path in (
            ROOT / "README.md",
            ROOT / "docs/docker.md",
            ROOT / "docs/installation.md",
            SKILL / "references/command.md",
        ):
            with self.subTest(path=path):
                self.assertIn(command, path.read_text(encoding="utf-8"))

    def test_command_lines_match_the_packaged_instructions(self) -> None:
        commands = (SKILL / "references/command.md").read_text(encoding="utf-8")
        ((language, shell),) = code_blocks(commands)
        self.assertEqual(language, "sh")
        instructions = (ROOT / "python/viafold/_example_data/README.txt").read_text(
            encoding="utf-8"
        )
        self.assertEqual(len(shell.splitlines()), 2)
        self.assertIn(textwrap.indent(shell, "    "), instructions)

    def test_time_arguments_match_the_first_journey(self) -> None:
        skill = (SKILL / "SKILL.md").read_text(encoding="utf-8")
        guide = (ROOT / "docs/first-journey.md").read_text(encoding="utf-8")
        table = skill.split("## Choose the time argument\n\n")[1].split("\n\n")[0]
        self.assertIn(table, guide)
        reference = (SKILL / "references/analysis.md").read_text(encoding="utf-8")
        ((code, output),) = skill_examples(reference, 1)
        for method in ("matrix", "journey_matrix", "journey_durations", "route"):
            self.assertIn(f"`{method}(", table)
            self.assertIn(f"net.{method}(", code)
        self.assertIn("Median 27600 [26, 46]\nMedian 28500 [None, None]\n", output)
        self.assertIn("Seconds [901, 2101]\n", output)
