"""A measurement must follow the engine even when the Python driver is larger."""

from contextlib import chdir, redirect_stdout
import io
import json
from pathlib import Path
import resource
import subprocess
import sys
import tempfile
import unittest

from unittest.mock import patch

import measure
import measure_process
from performance import sample


@unittest.skipUnless(sys.platform == "linux", "Linux process accounting")
class PeakMemory(unittest.TestCase):
    def test_graph_peak_follows_child_allocations_instead_of_the_launcher(self) -> None:
        # Keep the parent larger than both child processes across exec.
        parent = bytearray(b"p") * (64 << 20)
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            command = folder / "build"
            peaks = []
            for mib in (1, 21):
                code = (
                    "import sys; "
                    f"data = bytearray(b'x') * ({mib} << 20); "
                    "from pathlib import Path; Path(sys.argv[2]).write_bytes(data[:1])"
                )
                command.write_text(code, encoding="utf-8")
                with chdir(folder):
                    result = sample.build(
                        Path(sys.executable), folder, folder / f"{mib}.viafold"
                    )
                peaks.append(result.metrics["build_rss_mib"])
            self.assertEqual(parent[-1:], b"p")
            self.assertLess(peaks[1], 64)
            self.assertGreater(peaks[1] - peaks[0], 10)

    def test_peak_includes_server_shutdown_and_excludes_the_launcher(self) -> None:
        parent = bytearray(b"p") * (64 << 20)
        # The parent can send SIGINT as soon as the pipe becomes readable.
        # Keep it pending until the child waits, even with an inherited mask.
        code = (
            "import signal\n"
            "shutdown = {signal.SIGINT}\n"
            "signal.pthread_sigmask(signal.SIG_BLOCK, shutdown)\n"
            "signal.signal(signal.SIGINT, signal.SIG_DFL)\n"
            "print('ready', flush=True)\n"
            "signal.sigwait(shutdown)\n"
            "data = bytearray(b'x') * (24 << 20)\n"
        )
        with measure_process.command(
            [sys.executable, "-c", code],
            server=True,
            stdout=subprocess.PIPE,
        ) as trial:
            assert trial.child.stdout is not None
            self.assertEqual(trial.child.stdout.readline(), b"ready\n")
        self.assertEqual(parent[-1:], b"p")
        self.assertTrue(24 < trial.cost.peak_bytes / 2**20 < 64)

    def test_invalid_reports_cannot_fall_back_to_the_launcher(self) -> None:
        with measure_process.meter() as meter:
            assert meter.report is not None
            for report in ("0", "", "1\n2", "-5"):
                meter.report.write_text(report)
                with self.assertRaises(RuntimeError):
                    meter.peak_bytes(resource.getrusage(resource.RUSAGE_SELF))

    def test_inventory_cost_excludes_large_caller_and_previous_children(self) -> None:
        parent = bytearray(b"p") * (64 << 20)
        with tempfile.TemporaryDirectory() as work, chdir(work):
            Path("stream").write_text(
                "import sys\n"
                "for line in sys.stdin:\n"
                '    print(\'{"type":"info"}\', flush=True)\n'
            )
            workload = Path("requests")
            workload.write_bytes(b'{"op":"info"}\n')
            args = ["measure", "stream", str(workload), "--binary", sys.executable]
            output = io.StringIO()
            with patch.object(sys, "argv", args), redirect_stdout(output):
                measure.main()
            self.assertEqual(parent[-1:], b"p")
            self.assertTrue(
                0 < json.loads(output.getvalue())["child_peak_rss_mib"] < 64
            )


class ProcessLifetime(unittest.TestCase):
    def test_premature_server_exit_is_not_a_valid_measurement(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "Server exited before shutdown"):
            with measure_process.command(
                [sys.executable, "-c", "pass"], server=True
            ) as trial:
                trial.child.wait(timeout=5)

    def test_partial_listening_line_has_a_deadline(self) -> None:
        code = (
            "import sys, time\n"
            "sys.stderr.write('Listening on http://127.0.0.1:42')\n"
            "sys.stderr.flush()\n"
            "time.sleep(20)\n"
        )
        with (
            self.assertRaises(TimeoutError),
            measure_process.command(
                [sys.executable, "-c", code],
                stderr=subprocess.PIPE,
                timeout=5,
            ) as trial,
        ):
            measure_process._port(trial.child, 0.3)
        self.assertIsNotNone(trial.child.returncode)

    def test_failing_command_returns_no_cost_or_private_details(self) -> None:
        with (
            self.assertRaisesRegex(
                RuntimeError, r"^Measured command failed \(exit 7\)$"
            ),
            measure_process.command(
                [sys.executable, "-c", "import sys; sys.exit(7)", "private"]
            ),
        ):
            pass
