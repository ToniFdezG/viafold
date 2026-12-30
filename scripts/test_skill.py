"""Exercise the portable skill, its tested outputs and the packaged CLI steps."""

import textwrap
import unittest

from check_wheel import ROOT, code_blocks, skill_examples

SKILL = ROOT / "skills/viafold"


class Skill(unittest.TestCase):
    def test_examples_are_self_contained_and_paired(self) -> None:
        matrix = (SKILL / "SKILL.md").read_text(encoding="utf-8")
        ((_, output),) = skill_examples(matrix, 1)
        self.assertEqual(output, "28500 [15, 35]\n28800 [None, None]\n")
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        self.assertEqual(code_blocks(readme)[:2], code_blocks(matrix))
        for changed in (
            "",
            matrix.replace("```text", "```python"),
            matrix + matrix,
        ):
            with self.assertRaisesRegex(ValueError, "matching output"):
                skill_examples(changed, 1)

    def test_command_lines_match_the_packaged_instructions(self) -> None:
        commands = (SKILL / "references/command.md").read_text(encoding="utf-8")
        ((language, shell),) = code_blocks(commands)
        self.assertEqual(language, "sh")
        instructions = (ROOT / "python/viafold/_example_data/README.txt").read_text(
            encoding="utf-8"
        )
        self.assertEqual(len(shell.splitlines()), 2)
        self.assertIn(textwrap.indent(shell, "    "), instructions)
