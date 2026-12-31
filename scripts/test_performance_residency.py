"""Never mix a page sample into the timed suite or print map paths."""

from collections.abc import Callable
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

from performance import experiment, residency, runner, sample, stream, workloads

IMAGE = (8, 17, 74)
MAP = b"""0100-0200 r-xp 00000000 08:11 74 /somewhere/my executable
Size:     8192 kB
Rss:        72 kB
Anonymous:   4 kB
Private_Dirty:  8 kB
0200-0300 r--p 00001000 08:11 74 /a file
Rss:       4 kB
Private_Dirty:     0 kB
Anonymous:    0 kB
0300-0500 rw-p 00000000 00:00 0 [heap]
Private_Clean:     0 kB
Rss:            32 kB
Anonymous:    32 kB
Private_Dirty: 32 kB
0500-0700 r--p 00000000 08:10 74 /different device
Rss: 4 kB
Anonymous: 0 kB
Private_Dirty: 0 kB
"""


class Resident(unittest.TestCase):
    def test_device_inode_and_overlapping_classes(self) -> None:
        self.assertEqual(residency.parse(MAP.splitlines(), IMAGE), (112, 76, 36, 40))

    def test_no_partial_or_incorrect_units(self) -> None:
        for broken in (
            b"",
            MAP.partition(b"Private_Dirty")[0],
            MAP.replace(b" 72 kB", b" 72 MB"),
            MAP.replace(b" 72 kB", b" -1 kB"),
            MAP.replace(b"08:11 74", b"09:11 74"),
            MAP.replace(b"Rss:", b"Anonymous:"),
            MAP.replace(b"Private_Dirty:", b"Private_Clean:"),
        ):
            with self.subTest(length=len(broken)), self.assertRaises(ValueError):
                residency.parse(broken.splitlines(), IMAGE)

    def test_only_complete_runs_contribute_to_the_summary(self) -> None:
        binary, graph = Path("viafold"), Path("network")
        samples = [
            residency.Footprint(2000 + i, 50, 93, 150) for i in (0, 40, 1000, 60)
        ]

        def replay(
            program: Path,
            source: Path,
            queries: list[bytes],
            answers: object,
            passes: int,
            *,
            after_replay: Callable[[int], None],
        ) -> dict[str, float]:
            self.assertEqual((program, source, passes), (binary, graph, sample.PASSES))
            after_replay(12)
            return {"stream_peak_rss_mib": 3.125}

        with (
            patch.object(workloads, "reference"),
            patch.object(stream, "measure", side_effect=replay),
            patch.object(residency, "capture", side_effect=samples) as capture,
        ):
            self.assertEqual(
                residency.observe(binary, graph, [b"query"]),
                "3200 | 2050 | 50 | 93 | 150",
            )
            capture.assert_called_with(12, binary)

        with (
            patch.object(workloads, "reference"),
            patch.object(stream, "measure", return_value={"stream_peak_rss_mib": 1}),
            self.assertRaises(ValueError),
        ):
            residency.observe(binary, graph, [b"query"])

    def test_unavailable_samples_never_expose_private_fields(self) -> None:
        bins = {
            role: Path("private-file") for role in ("previous", "release", "current")
        }
        with (
            patch.object(workloads, "network"),
            patch.object(sample, "build", side_effect=RuntimeError("confidential")),
        ):
            text = residency.summary(bins)
        self.assertEqual(text.count("unavailable"), 6)
        self.assertNotIn("confidential", text)
        self.assertNotIn("private-file", text)

    def test_only_requested_linux_summaries_follow_the_timed_suite(self) -> None:
        versions = dict(current="a", release="b", previous="c")
        for system, enabled, expected in (
            ("Darwin", True, False),
            ("Linux", False, False),
            ("Linux", True, True),
        ):
            with (
                self.subTest(system=system, requested=enabled),
                patch.object(experiment, "revisions", return_value=versions),
                patch.object(
                    experiment,
                    "compile_revision",
                    return_value=(Path("bin"), dict(version="0.1.0", rustc="1")),
                ),
                patch.object(experiment, "host", return_value=dict(system=system)),
                patch.object(runner, "measure", return_value=dict(suite={})) as timed,
                patch.object(residency, "summary", return_value="probe") as observe,
            ):
                order = Mock()
                order.attach_mock(timed, "timed")
                order.attach_mock(observe, "observe")
                report, extra = experiment.experiment(
                    "v0.1.0", 1, 1, sample_memory=enabled
                )
                calls = [c[0] for c in order.mock_calls]
                self.assertEqual(calls, ["timed", "observe"] if expected else ["timed"])
                self.assertEqual(extra, "probe" if expected else "")
                self.assertNotIn("probe", str(report))

    @unittest.skipUnless(sys.platform == "linux", "Linux procfs only")
    def test_live_executable_after_the_last_response(self) -> None:
        from contextlib import chdir
        import measure_process
        import subprocess

        command = Path(sys.executable)
        with tempfile.TemporaryDirectory() as work, chdir(work):
            with measure_process.command(
                [command, "-IB", "-c", "print(1,flush=True);input()"],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                timeout=10,
            ) as trial:
                child = trial.child
                assert child.stdout and child.stdin
                self.assertEqual(child.stdout.readline(), b"1\n")
                with self.assertRaises(ValueError):
                    residency.capture(child.pid, Path("/bin/sh"))
                footprint = residency.capture(child.pid, command)
                self.assertGreater(footprint.executable, 0)
                self.assertGreater(footprint.anonymous, 0)
                self.assertGreaterEqual(footprint.resident, footprint.executable)
                child.stdin.write(b"ok\n")
