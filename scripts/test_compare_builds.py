"""Report timing only after graph identity has been verified."""

import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import compare_builds as bench


class GraphComparisons(unittest.TestCase):
    def test_compare_every_managed_result_across_roles_and_rounds(self) -> None:
        calls: list[tuple[str, int, str | None]] = []
        change: tuple[str, int, str | None] | None = None

        def build(
            binary: Path,
            source: Path,
            profile: str,
            role: str,
            run: int,
            graph: Path,
            *,
            phase: str | None = None,
        ) -> tuple[bench.Measurement, int, bytes]:
            calls.append((role, run, phase))
            digest = (
                b"different" if calls[-1] == change or phase == "prime" else b"same"
            )
            label = f"{role}.{phase}" if phase else role
            return (
                bench.Measurement(
                    role=label, run=run, cpu_s=1.0, elapsed_s=2.0, peak_bytes=3
                ),
                4,
                digest,
            )

        with tempfile.TemporaryDirectory() as work, patch.object(bench, "build", build):
            folder = Path(work)

            def compare() -> dict[str, object]:
                return bench.compare(
                    folder, Path("before"), Path("after"), "standard", 2, True
                )

            report = compare()
            self.assertTrue(report["identical_graphs"])
            self.assertNotIn(work, str(report))
            self.assertNotIn("prime", str(report))
            self.assertEqual(
                [x[0] for x in calls[::4]],
                ["baseline", "candidate", "candidate", "baseline"],
            )
            self.assertEqual(len(calls), 16)
            for phase in ["created", "reused", "rebuilt"]:
                change = ("candidate", 1, phase)
                with self.assertRaisesRegex(RuntimeError, "differs"):
                    compare()

    def test_zero_rounds_cannot_claim_equality(self) -> None:
        with self.assertRaisesRegex(ValueError, "at least"):
            bench.compare(Path("."), Path("."), Path("."), "standard", 0)
