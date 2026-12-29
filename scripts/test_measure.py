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
        child.wait.return_value = 0
        child.stdout = io.BytesIO(b'{"type":"info","feeds":["private-value"]}\n')
        output = io.StringIO()
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "inventory.ndjson"
            path.write_bytes(b'{"op":"info"}\n')
            args = ["measure", str(path), str(path), "--repeats", "0"]
            with (
                patch("measure.sys.argv", args),
                patch("measure.subprocess.Popen") as process,
                contextlib.redirect_stdout(output),
            ):
                process.return_value.__enter__.return_value = child
                measure.main()
        child.stdin.write.assert_called_once_with(b'{"op":"info"}\n')
        report = json.loads(output.getvalue())
        self.assertEqual(report["passes_including_first"], 1)
        self.assertIsNone(report["warm_pass_median_ms"])
        self.assertEqual(report["journeys_per_pass"], 0)
        self.assertEqual(report["matrix_rows_per_pass"], 0)
        self.assertNotIn("private-value", output.getvalue())

    def test_inventory_cannot_finish_a_route_or_partial_matrix(self) -> None:
        for query, prefix in [
            (b'{"op":"route"}', b""),
            (b'{"op":"info"}', b'{"type":"row"}\n'),
        ]:
            child = MagicMock()
            child.stdout = io.BytesIO(prefix + b'{"type":"info"}\n')
            with self.assertRaises(RuntimeError):
                measure.replay(child, [query])
