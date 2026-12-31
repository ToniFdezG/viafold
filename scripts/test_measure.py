"""Exercise inventory measurements without a real graph or a running server."""

import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import MagicMock, patch

import measure


class MeasureTests(unittest.TestCase):
    def test_inventory_without_a_warm_pass(self) -> None:
        child = MagicMock()
        child.stdout = io.BytesIO(b'{"type":"info","feeds":["private-value"]}\n')
        output = io.StringIO()
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "inventory.ndjson"
            path.write_bytes(b'{"op":"info"}\n')
            args = ["measure", str(path), str(path), "--repeats", "0"]
            with (
                patch("measure.sys.argv", args),
                patch("measure.measure_process.command") as process,
                contextlib.redirect_stdout(output),
            ):
                trial = process.return_value.__enter__.return_value
                trial.child = child
                trial.started = 0.0
                trial.cost.cpu_s = 0.01
                trial.cost.peak_bytes = 12 * 2**20
                measure.main()
        child.stdin.write.assert_called_once_with(b'{"op":"info"}\n')
        report = json.loads(output.getvalue())
        self.assertEqual(report["passes_including_first"], 1)
        self.assertIsNone(report["warm_pass_median_ms"])
        self.assertEqual(report["child_peak_rss_mib"], 12.0)
        self.assertEqual(report["journeys_per_pass"], 0)
        self.assertEqual(report["matrix_rows_per_pass"], 0)
        self.assertNotIn("private-value", output.getvalue())

    def test_duration_rows_count_exact_zero_and_exclude_missing_cells(self) -> None:
        child = MagicMock()
        child.stdout = io.BytesIO(
            b'{"type":"duration_row","duration_s":[0,null,1]}\n'
            b'{"type":"end","rows":1}\n'
        )
        _, rows, found = measure.replay(child, [b'{"op":"journey_durations"}'])
        self.assertEqual((rows, found), (1, 2))

    def test_inventory_cannot_finish_a_route_or_partial_matrix(self) -> None:
        for query, prefix in [
            (b'{"op":"route"}', b""),
            (b'{"op":"info"}', b'{"type":"row"}\n'),
        ]:
            child = MagicMock()
            child.stdout = io.BytesIO(prefix + b'{"type":"info"}\n')
            with self.assertRaises(RuntimeError):
                measure.replay(child, [query])
