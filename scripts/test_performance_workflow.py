"""Run the workflow's shell against a temporary bare Git remote, without a token."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import unittest

from performance import archive
from performance.result import Record
from test_performance_archive import record

WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/performance.yml"


def step(job: str) -> str:
    section = WORKFLOW.read_text(encoding="utf-8").split(f"\n  {job}:\n", 1)[1]
    return textwrap.dedent(
        section.split("        run: |\n", 1)[1].split("\n\n  ", 1)[0]
    )


@unittest.skipUnless(
    shutil.which("jq") and shutil.which("bash"), "requires Bash and jq"
)
class Workflow(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.remote = self.root / "data.git"
        # Redirect only this repository to a disposable local remote. Reject any network protocol.
        self.env = dict(
            PATH=os.environ["PATH"],
            HOME=str(self.root),
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
            GIT_ALLOW_PROTOCOL="file",
            GIT_CONFIG_COUNT="1",
            GIT_CONFIG_KEY_0=f"url.{self.remote.as_uri()}.insteadOf",
            GIT_CONFIG_VALUE_0="https://github.com/ToniFdezG/viafold.git",
        )
        subprocess.run(
            ["git", "init", "--bare", "-q", self.remote], check=True, env=self.env
        )

    def invoke(self, job: str, report: Record) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory(dir=self.root) as sandbox:
            env = self.env | dict(
                GITHUB_REPOSITORY="ToniFdezG/viafold",
                GITHUB_SHA="a" * 40,
                GITHUB_RUN_ID=str(report["run"]),
                GITHUB_RUN_ATTEMPT=str(report["attempt"]),
                REPORT=archive.encode(report),
                RUNNER_TEMP=sandbox,
            )
            return subprocess.run(
                ["bash", "-c", step(job)],
                cwd=sandbox,
                env=env,
                capture_output=True,
                text=True,
                timeout=20,
            )

    def stored(self, *args: str) -> str:
        return subprocess.check_output(
            ["git", *args], cwd=self.remote, env=self.env, text=True
        ).strip()

    def test_append_and_retry_without_replacement(self) -> None:
        first = record()
        for row in (first, record(2), record(2, 2), record(2, 2)):
            done = self.invoke("archive", row)
            self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.stored("rev-list", "--count", "performance-data"), "3")
        self.assertEqual(
            self.stored("for-each-ref", "--format=%(refname)"),
            "refs/heads/performance-data",
        )
        changed = record()
        changed["started"] = "2026-12-30T12:15:00+00:00"
        self.assertNotEqual(self.invoke("archive", changed).returncode, 0)
        self.assertEqual(
            json.loads(self.stored("show", "performance-data:runs/1-1.json")), first
        )
        other = record(3)
        other["builds"]["current"]["commit"] = "b" * 40
        self.assertNotEqual(self.invoke("archive", other).returncode, 0)
        self.assertEqual(
            self.stored(
                "ls-tree", "-r", "--name-only", "performance-data"
            ).splitlines(),
            ["runs/1-1.json", "runs/2-1.json", "runs/2-2.json"],
        )

    def test_distinct_annotations_and_exit_status(self) -> None:
        report = record()
        row = report["results"]["scheduled"]["arrive"]["release"]
        row["signals"] = ["warm_p95_ms"]
        signal = self.invoke("answers", report)
        self.assertEqual(signal.returncode, 0)
        self.assertIn("::warning::", signal.stdout)
        row["coverage"].update(lost=1, candidate=0, responses=1)
        row.update(status="lost", signals=[])
        for metric in row["metrics"].values():
            metric["change_pct"] = None
        loss = self.invoke("answers", report)
        self.assertNotEqual(loss.returncode, 0)
        self.assertIn("::error::Reachable results lost", loss.stdout)
        self.assertNotIn("::warning::", loss.stdout)
