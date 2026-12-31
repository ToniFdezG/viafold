"""Only publish warm latencies for complete, byte-identical CLI replays."""

from contextlib import chdir
from pathlib import Path
import sys
import tempfile
import unittest

from performance import result, stream, workloads
from test_performance import line, matrix

QUERIES = [
    b'{"op":"matrix","origins":[[0,0]],"destinations":[[1,1],[2,2]],"departures_s":[28500]}',
    b'{"op":"route"}',
]
ROWS = matrix([0, None]) + line(dict(type="end", rows=1))
ROUTE = line(dict(type="route", candidate=None))
EXPECTED = workloads.decode(QUERIES, ROWS + ROUTE)


class WarmStream(unittest.TestCase):
    def run_script(self, script: str, *, timeout: float = 10) -> dict[str, float]:
        # Run the interpreter with a disposable script in the CLI command slot.
        with tempfile.TemporaryDirectory() as work, chdir(work):
            Path("stream").write_text("import sys, time\n" + script, encoding="utf-8")
            return stream.measure(
                Path(sys.executable),
                Path("graph"),
                QUERIES,
                EXPECTED,
                2,
                timeout=timeout,
            )

    def replies(self, last: bytes = ROUTE) -> str:
        # One conditioning pass and two measured passes, two requests each.
        return (
            f"replies = [{ROWS!r}, {ROUTE!r}] * 2 + [{ROWS!r}, {last!r}]\n"
            "for query in sys.stdin.buffer:\n"
            "    sys.stdout.buffer.write(replies.pop(0))\n"
            "    sys.stdout.buffer.flush()\n"
            "if replies: sys.exit(1)\n"
        )

    def test_consumes_the_end_record_and_checks_the_final_request(self) -> None:
        stats = self.run_script(self.replies())
        self.assertEqual(set(stats), set(result.STREAM))
        self.assertTrue(all(v > 0 for v in stats.values()))
        self.assertLessEqual(stats["stream_p50_ms"], stats["stream_p95_ms"])
        for last in (
            ROUTE.replace(b"null", b"{}"),
            ROUTE[:-1] + b"\r\n",
            ROUTE + b"{}\n",
        ):
            with self.subTest(last=last), self.assertRaises(RuntimeError):
                self.run_script(self.replies(last))
        with self.assertRaises(RuntimeError):
            self.run_script(self.replies() + "sys.exit(1)\n")

    def test_changed_cells_and_missing_frames_are_rejected(self) -> None:
        different = matrix([None, 0]) + line(dict(type="end", rows=1))
        for packet in (different, matrix([0, None])):
            with self.subTest(packet=packet), self.assertRaises(RuntimeError):
                self.run_script(
                    f"sys.stdin.readline()\nsys.stdout.buffer.write({packet!r})\n"
                )

    def test_stalled_frame_terminates_the_process_group(self) -> None:
        with self.assertRaises(RuntimeError):
            self.run_script("sys.stdin.readline()\ntime.sleep(30)\n", timeout=0.25)
