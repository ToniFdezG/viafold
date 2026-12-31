"""A measurement must follow the engine even when the Python driver is larger."""

from contextlib import chdir
from pathlib import Path
import resource
import subprocess
import sys
import tempfile
import unittest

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
        code = (
            "import signal\n"
            "def finish(*args):\n"
            "    data = bytearray(b'x') * (24 << 20)\n"
            "    raise SystemExit(0)\n"
            "signal.signal(signal.SIGINT, finish)\n"
            "print('ready', flush=True)\n"
            "signal.pause()\n"
        )
        with (
            measure_process.meter() as meter,
            subprocess.Popen(
                [*meter.prefix, sys.executable, "-c", code],
                start_new_session=True,
                stdout=subprocess.PIPE,
            ) as server,
        ):
            assert server.stdout is not None
            try:
                self.assertEqual(server.stdout.readline(), b"ready\n")
            finally:
                usage = sample._finish(server)
            self.assertEqual(parent[-1:], b"p")
            self.assertTrue(24 < meter.peak_bytes(usage) / 2**20 < 64)

    def test_invalid_reports_cannot_fall_back_to_the_launcher(self) -> None:
        with measure_process.meter() as meter:
            assert meter.report is not None
            for report in ("0", "", "1\n2", "-5"):
                meter.report.write_text(report)
                with self.assertRaises(RuntimeError):
                    meter.peak_bytes(resource.getrusage(resource.RUSAGE_SELF))
