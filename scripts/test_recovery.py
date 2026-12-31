"""Exercise partial uploads, version guards and withdrawal without sending a file."""

import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import tomllib
import unittest
from unittest.mock import patch

import check_recovery as recovery
from check_first_use import PROVENANCE, RELEASE
from check_wheel import checksum
from release_metadata import GUARD, REPO, ROOT, version


class Recovery(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.source = self.root / "verified"
        self.source.mkdir()
        self.destination = self.root / "staging"
        self.approved = {}
        for name in ("left.whl", "right.whl", "other.whl"):
            path = self.source / name
            path.write_bytes(name.encode())
            self.approved[name] = checksum(path)
        self.info = {"name": "viafold", "version": RELEASE.version, "yanked": False}
        self.files = [
            {
                "filename": name,
                "digests": {"sha256": digest},
                "packagetype": "bdist_wheel",
                "yanked": False,
            }
            for name, digest in self.approved.items()
        ]

    def test_all_subsets_preserve_the_originals(self) -> None:
        snapshot = self.root / "version.json"
        snapshot.write_text(
            json.dumps({"info": self.info, "urls": self.files}), encoding="utf-8"
        )
        with patch.object(
            recovery, "release_files", return_value=self.approved
        ) as verify:
            self.assertEqual(recovery.rehearse(self.root, self.source, snapshot), 8)
            verify.assert_called_once_with(self.root, PROVENANCE, RELEASE)
        self.assertEqual(
            {p.name: checksum(p) for p in self.source.iterdir()}, self.approved
        )

    def test_reject_stale_withdrawn_duplicate_and_unapproved_records(self) -> None:
        for info in ({"version": "9.9"}, {"name": "example"}, {"yanked": True}):
            with self.assertRaises(ValueError):
                recovery.inventory(
                    json.dumps({"info": self.info | info, "urls": self.files}).encode(),
                    self.approved,
                )
        for update in (
            {"filename": "../left.whl"},
            {"digests": {"sha256": "0" * 64}},
            {"packagetype": "sdist"},
            {"yanked": True},
            {"yanked": 0},
        ):
            record = json.dumps(
                {"info": self.info, "urls": [self.files[0] | update]}
            ).encode()
            with self.assertRaises(ValueError):
                recovery.inventory(record, self.approved)
        for record in (
            b'{"info":{}, "info":{}}',
            json.dumps({"info": self.info, "urls": self.files * 2}).encode(),
        ):
            with self.assertRaises(ValueError):
                recovery.inventory(record, self.approved)

    def test_partial_snapshot_is_only_an_input_to_the_staging_check(self) -> None:
        snapshot = self.root / "version.json"
        snapshot.write_text(
            json.dumps({"info": self.info, "urls": self.files[:1]}), encoding="utf-8"
        )
        partial = recovery.inventory(snapshot.read_bytes(), self.approved)
        with patch.object(recovery, "release_files", return_value=self.approved):
            with self.assertRaises(ValueError):
                recovery.rehearse(self.root, self.source, snapshot)
        recovery.stage_missing(self.source, self.approved, partial, self.destination)
        self.assertEqual(
            {p.name for p in self.destination.iterdir()}, {"right.whl", "other.whl"}
        )

    def test_a_link_to_matching_bytes_is_not_an_original(self) -> None:
        path = self.source / "right.whl"
        other = self.root / "elsewhere"
        path.rename(other)
        try:
            path.symlink_to(other)
        except OSError:
            self.skipTest("symbolic links unavailable")
        with self.assertRaises(ValueError):
            recovery.stage_missing(self.source, self.approved, {}, self.destination)
        self.assertFalse(self.destination.exists())

    def test_an_existing_file_is_never_replaced(self) -> None:
        self.destination.mkdir()
        keep = self.destination / "left.whl"
        keep.write_bytes(b"retain this file")
        with self.assertRaises(FileExistsError):
            recovery.stage_missing(self.source, self.approved, {}, self.destination)
        self.assertEqual(keep.read_bytes(), b"retain this file")

    def test_remote_or_local_mismatch_stops_before_exposing_any_files(self) -> None:
        for visible in (
            {"left.whl": "unknown"},
            {"new.whl": self.approved["right.whl"]},
        ):
            with self.assertRaises(ValueError):
                recovery.stage_missing(
                    self.source, self.approved, visible, self.destination
                )
            self.assertFalse(self.destination.exists())
        wheel = self.source / "other.whl"
        wheel.write_bytes(b"rebuilt")
        with self.assertRaises(ValueError):
            recovery.stage_missing(self.source, self.approved, {}, self.destination)
        wheel.unlink()
        with self.assertRaises(ValueError):
            recovery.stage_missing(self.source, self.approved, {}, self.destination)
        self.assertFalse(self.destination.exists())

    def test_copy_failure_never_exposes_a_partial_set(self) -> None:
        def corrupt(source: Path, dest: Path) -> None:
            dest.write_bytes(b"incomplete")

        with patch.object(shutil, "copyfile", corrupt), self.assertRaises(ValueError):
            recovery.stage_missing(self.source, self.approved, {}, self.destination)
        self.assertEqual(list(self.root.iterdir()), [self.source])

    @unittest.skipUnless(shutil.which("uv"), "Needs uv for a local file index")
    def test_resolve_before_and_after_a_simulated_withdrawal(self) -> None:
        recovery.withdrawal()


class Guards(unittest.TestCase):
    def test_the_manifest_workflows_and_preview_agree(self) -> None:
        target = version()
        package = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))[
            "project"
        ]
        self.assertIn(GUARD, package["classifiers"])
        self.assertIn("version", package["dynamic"])
        crate = tomllib.loads(
            (ROOT / "crates/kernel/Cargo.toml").read_text(encoding="utf-8")
        )
        self.assertEqual(crate["package"]["version"], target)
        root = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
        self.assertEqual(
            root["dependencies"]["viafold-kernel"]["version"], "=" + target
        )
        workflow = (ROOT / ".github/workflows/publish.yml").read_text(encoding="utf-8")
        setup, protected = workflow.split("\n  pypi:\n")
        self.assertIn("type: boolean\n        default: false", setup)
        self.assertIn("\npermissions: {}\n", setup)
        self.assertNotIn("id-token", setup)
        repo = REPO.removeprefix("https://github.com/")
        approval = f"inputs.publish && github.repository == '{repo}' && github.ref == 'refs/tags/v{target}'"
        self.assertIn(f"    needs: verify\n    if: {approval}\n", protected)
        self.assertIn(
            f"      name: pypi\n      url: https://pypi.org/project/viafold/{target}/\n",
            protected,
        )
        self.assertIn("      id-token: write\n", protected)
        self.assertIn("          skip-existing: false\n", protected)
        self.assertIn("          attestations: true\n", protected)
        self.assertNotIn("run:", protected)
        self.assertEqual(
            [
                line.split("@")[0].strip()
                for line in protected.splitlines()
                if "uses:" in line
            ],
            [
                "- uses: actions/download-artifact",
                "- uses: pypa/gh-action-pypi-publish",
            ],
        )

    @unittest.skipUnless(Path("/bin/bash").is_file(), "Needs the workflow shell")
    def test_both_release_gates_refuse_a_different_repository_tag_or_digest(
        self,
    ) -> None:
        good = {
            "GITHUB_REPOSITORY": REPO.removeprefix("https://github.com/"),
            "GITHUB_REF": f"refs/tags/v{version()}",
            "APPROVED": "f" * 64,
            "BUILD_RUN": "100",
        }
        for workflow in ("publish", "check-release"):
            source = (ROOT / f".github/workflows/{workflow}.yml").read_text(
                encoding="utf-8"
            )
            gate = textwrap.dedent(
                source.split("        run: |\n", 1)[1].split("\n      - ", 1)[0]
            )
            self.assertTrue(
                all(line.startswith(("test ", "[[ ")) for line in gate.splitlines())
            )
            invalid = [
                {"GITHUB_REPOSITORY": "fork/viafold"},
                {"GITHUB_REF": "refs/heads/main"},
                {"GITHUB_REF": good["GITHUB_REF"] + ".1"},
                {"APPROVED": "0" * 63},
                {"APPROVED": "z" * 64},
            ]
            if workflow == "publish":
                invalid.extend([{"BUILD_RUN": "0"}, {"BUILD_RUN": "1a"}])
            for change in [{}, *invalid]:
                with self.subTest(workflow=workflow, change=change):
                    result = subprocess.run(
                        ["/bin/bash", "-eu", "-c", gate], env=good | change, timeout=5
                    )
                    self.assertEqual(result.returncode == 0, not change)
