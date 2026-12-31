"""Simulate a maintenance update and fail closed on missing advisory data."""

import contextlib
import io
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from urllib.parse import parse_qs

import check_advisories as review

ACTION = "owner/step"
SHA = "c" * 40
ANNOTATION = "a" * 40
ID = "GHSA-1234-5678-90ab"
REF = f"{ACTION}@{SHA}"
PIN = f"- uses: {REF} # v1.2.3\n"
JOB = {"jobs": {"check": {"steps": [{"uses": REF}]}}}


class AdvisoryCheck(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        jobs = self.root / ".github/workflows"
        jobs.mkdir(parents=True)
        (jobs / "test.yml").write_text(PIN, encoding="utf-8")
        (self.root / "pyproject.toml").write_text(
            '[project]\ndependencies = []\n[build-system]\nrequires = ["maturin==1.0.0"]\n',
            encoding="utf-8",
        )
        self.lock = self.root / "Cargo.lock"
        self.packages = f"""[[package]]
name = "viafold"
version = "1.0.0"
dependencies = ["direct"]
[[package]]
name = "direct"
version = "1.2.3"
source = "{review.REGISTRY}"
dependencies = ["transitive"]
[[package]]
name = "transitive"
version = "1.2.3+ref"
source = "{review.REGISTRY}"
"""
        self.lock.write_text(self.packages, encoding="utf-8")

    def test_patch_removes_transitive_finding_and_keeps_action_pinned(self) -> None:
        requests = set()

        def fetch(path: str) -> object:
            if path == f"repos/{ACTION}/git/ref/tags/v1.2.3":
                return {"object": {"type": "tag", "sha": ANNOTATION}}
            if path == f"repos/{ACTION}/git/tags/{ANNOTATION}":
                return {"object": {"type": "commit", "sha": SHA}}
            self.assertTrue(path.startswith("advisories?"))
            query = parse_qs(path.split("?")[1])
            system, kind = query["ecosystem"][0], query["type"][0]
            self.assertEqual(query["is_withdrawn"], ["false"])
            packages = query["affects"][0].split(",")
            self.assertNotIn("viafold@1.0.0", packages)
            for name in packages:
                requests.add((system, kind, name))
            return [{"ghsa_id": ID}] if "transitive@1.2.3+ref" in packages else []

        console = io.StringIO()
        with (
            patch.object(review, "import_module") as loader,
            contextlib.redirect_stdout(console),
        ):
            loader.return_value.safe_load.return_value = JOB
            self.assertEqual(review.check(self.root, fetch), 1)
            self.assertEqual(console.getvalue().count(ID), 1)
            self.lock.write_text(
                self.packages.replace("1.2.3+ref", "1.2.4"), encoding="utf-8"
            )
            self.assertEqual(review.check(self.root, fetch), 0)
        self.assertIn(("actions", "reviewed", "owner/step@1.2.3"), requests)
        self.assertIn(("rust", "malware", "direct@1.2.3"), requests)
        self.assertIn(("rust", "reviewed", "transitive@1.2.4"), requests)
        self.assertIn(("pip", "reviewed", "maturin@1.0.0"), requests)

    def test_unmapped_pins_and_moved_tags(self) -> None:
        for bad in (
            PIN.replace(SHA, "main"),
            PIN.split("#")[0],
            PIN.replace(SHA, "b" * 40),
            PIN + PIN,
        ):
            with self.subTest(line=bad), self.assertRaises(ValueError):
                review.pins(bad, JOB)
        with patch.object(review, "import_module") as loader:
            loader.return_value.safe_load.return_value = JOB
            with self.assertRaises(ValueError):
                review.check(
                    self.root, lambda _: {"object": {"type": "commit", "sha": "b" * 40}}
                )

    def test_include_all_batches_and_pages(self) -> None:
        names = {f"crate-{i}@1.0.0" for i in range(56)}
        seen = set()

        def fetch(path: str) -> object:
            fields = parse_qs(path.split("?")[1])
            items = fields["affects"][0].split(",")
            self.assertLessEqual(len(items), 25)
            seen.update(items)
            if fields["page"] == ["1"]:
                return [{"ghsa_id": ID}] * 100
            return [{"ghsa_id": "GHSA-9876-1234-1234"}]

        self.assertEqual(
            review.alerts("rust", names, fetch), {ID, "GHSA-9876-1234-1234"}
        )
        self.assertEqual(seen, names)

    def test_unknown_sources_and_new_runtime_dependencies_require_review(self) -> None:
        self.lock.write_text(
            self.packages.replace(review.REGISTRY, "another"), encoding="utf-8"
        )
        with self.assertRaises(ValueError):
            review.crates(self.lock)
        py = self.root / "pyproject.toml"
        py.write_text(
            py.read_text(encoding="utf-8").replace("[]", '["extra"]'), encoding="utf-8"
        )
        with self.assertRaises(ValueError):
            review.build_tools(py)

    def test_failure_is_distinct_from_a_clean_inventory_and_a_finding(self) -> None:
        for error in (subprocess.TimeoutExpired("private", 1), ValueError("private")):
            console = io.StringIO()
            with (
                patch.object(review, "check", side_effect=error),
                contextlib.redirect_stderr(console),
            ):
                self.assertEqual(review.main(), 2)
            self.assertNotIn("private", console.getvalue())
        with self.assertRaises(ValueError):
            review.alerts(
                "actions", {"owner/step@1.0.0"}, lambda _: {"message": "private"}
            )
        with self.assertRaises(ValueError):
            review.alerts("pip", {"tool@1.0.0"}, lambda _: [{"ghsa_id": "::warning::"}])
