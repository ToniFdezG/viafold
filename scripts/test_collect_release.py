"""Exercise release selection without publishing or executing any package."""

import hashlib
import json
import platform
import shutil
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import check_published as published
import collect_release as collect
import package_cli
import prepare_candidate as candidate
from release_metadata import Release


class ReleaseSet(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.inputs = self.root / "incoming"
        self.output = self.root / "final"
        self.release = Release("1a" * 20)
        self.run_id = "1234567"
        self.enterContext(patch("builtins.print"))
        self.enterContext(
            patch.object(candidate, "revision", return_value=self.release.revision)
        )
        self.inspect = self.enterContext(patch.object(collect, "inspect_pair"))
        self.files: dict[str, bytes] = {}
        for host, (tag, system, machine) in collect.TARGETS.items():
            folder = self.inputs / f"viafold-{host}"
            folder.mkdir(parents=True)
            wheel = folder / f"viafold-{self.release.version}-py3-none-{tag}.whl"
            archive = folder / f"viafold-{self.release.version}-{tag}.zip"
            for path in (wheel, archive):
                self.files[path.name] = path.name.encode()
                path.write_bytes(self.files[path.name])
            package_cli.write_checksum(archive)
            with (
                patch.object(package_cli, "verify_pair"),
                patch.object(platform, "machine", return_value=machine),
                patch.object(platform, "system", return_value=system),
                patch.object(platform, "python_version", return_value="3.13.16"),
                patch.dict(
                    "os.environ",
                    {
                        "GITHUB_ACTIONS": "true",
                        "GITHUB_RUN_ID": self.run_id,
                        "GITHUB_RUN_ATTEMPT": "1",
                        "GITHUB_SHA": self.release.revision,
                    },
                ),
            ):
                candidate.record(
                    wheel, archive, self.release.revision, release=self.release
                )
        self.mac = self.inputs / "viafold-macos-15"

    def stage(self, digest: str | None = None) -> str:
        return collect.assemble(self.inputs, self.output, self.run_id, digest)

    def test_exact_files_separate_destinations_and_repeatable_receipt(self) -> None:
        digest = self.stage()
        self.assertEqual(self.inspect.call_count, 3)
        for name, data in self.files.items():
            channel = "python" if name.endswith(".whl") else "cli"
            self.assertEqual((self.output / channel / name).read_bytes(), data)
        self.assertEqual(len(list((self.output / "python").iterdir())), 3)
        cli = self.output / "cli"
        receipt = (cli / "PROVENANCE.json").read_bytes()
        self.assertEqual(hashlib.sha256(receipt).hexdigest(), digest)
        self.assertNotIn(str(self.root), receipt.decode())
        self.assertEqual(len(json.loads(receipt)["builds"]), 3)
        for line in (cli / "SHA256SUMS").read_text().splitlines():
            sha, name = line.split("  ")
            self.assertEqual(hashlib.sha256((cli / name).read_bytes()).hexdigest(), sha)
        with self.assertRaises(FileExistsError):
            self.stage(digest)
        self.output = self.root / "repeat"
        with self.assertRaisesRegex(ValueError, "approved"):
            self.stage("b" * 64)
        self.assertFalse(self.output.exists())
        self.assertEqual(self.stage(digest), digest)

    def test_refuse_tampering_even_when_outer_checks_are_rewritten(self) -> None:
        path = self.mac / "CANDIDATE.json"
        original = json.loads(path.read_bytes())
        for field, value in [
            ("kind", "preview"),
            ("revision", "ab" * 20),
            ("version", "0.2.0"),
            ("platform", "win_amd64"),
            ("system", "Linux"),
            ("machine", "AMD64"),
            ("python", "3.13.16+unreviewed"),
            ("attempt", 0),
            ("run_id", "7654"),
            ("extra", "field"),
            ("sha256", {}),
        ]:
            path.write_text(
                json.dumps({**original, field: value}, sort_keys=True, indent=2) + "\n",
                encoding="utf-8",
                newline="\n",
            )
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.stage()
            self.assertFalse(self.output.exists())
        path.write_text(
            json.dumps(original, sort_keys=True, indent=2) + "\n",
            encoding="utf-8",
            newline="\n",
        )
        self.inspect.side_effect = ValueError("altered native command")
        with self.assertRaisesRegex(ValueError, "altered native command"):
            self.stage()
        self.assertFalse(self.output.exists())

    def test_reject_damaged_extra_or_missing_inputs(self) -> None:
        for path in self.mac.iterdir():
            data = path.read_bytes()
            path.write_bytes(data + b"x")
            with self.subTest(name=path.name), self.assertRaises(ValueError):
                self.stage()
            path.write_bytes(data)
        extra = self.mac / "unexpected.whl"
        extra.touch()
        with self.assertRaises(ValueError):
            self.stage()
        self.mac.rename(self.inputs / "viafold-other")
        with self.assertRaises(ValueError):
            self.stage()
        self.assertFalse(self.output.exists())

    def test_change_during_copy_never_reaches_a_destination(self) -> None:
        original = shutil.copyfile

        def replace(path: Path, target: Path) -> Path:
            if path.suffix == ".whl":
                path.write_bytes(b"other wheel")
            return original(path, target)

        with (
            patch("shutil.copyfile", side_effect=replace),
            self.assertRaises(ValueError),
        ):
            self.stage()
        self.assertFalse(self.output.exists())

    def test_reject_mixed_builds_and_paths(self) -> None:
        for bad in ("0", "-1", "12/other", "x", "0123"):
            with self.subTest(run=bad), self.assertRaises(ValueError):
                collect.assemble(self.inputs, self.output, bad, None)
        with patch.object(
            candidate, "revision", side_effect=[self.release.revision, "0" * 40]
        ):
            with self.assertRaisesRegex(ValueError, "changed"):
                self.stage()
        self.assertFalse(self.output.exists())

    def test_compare_every_public_file_with_the_reviewed_build(self) -> None:
        digest = self.stage()
        folder = self.output / "cli"
        wheels = published.release_files(folder, digest, self.release)
        expected = {
            name: hashlib.sha256(data).hexdigest()
            for name, data in self.files.items()
            if name.endswith(".whl")
        }
        self.assertEqual(wheels, expected)
        for path in folder.iterdir():
            contents = path.read_bytes()
            path.write_bytes(contents + b"x")
            with self.subTest(path=path.name), self.assertRaises(ValueError):
                published.release_files(folder, digest, self.release)
            path.write_bytes(contents)
        with self.assertRaises(ValueError):
            published.release_files(folder, digest, Release("ef" * 20))
        with self.assertRaises(ValueError):
            published.release_files(folder, "a" * 64, self.release)
        (folder / "extra.zip").touch()
        with self.assertRaises(ValueError):
            published.release_files(folder, digest, self.release)

    def test_check_pypi_resolution_before_installing(self) -> None:
        digest = self.stage()
        wheels = published.release_files(self.output / "cli", digest, self.release)
        paths = [
            f'{{url="https://files.pythonhosted.org/packages/ab/{name}", hash="sha256:{sha}"}}'
            for name, sha in wheels.items()
        ]
        lock = self.root / "uv.lock"
        text = f"""[[package]]
name = "trips"
source = {{virtual = "."}}

[[package]]
name = "viafold"
version = "{self.release.version}"
source = {{registry = "https://pypi.org/simple"}}
wheels = [{", ".join(paths)}]
"""
        lock.write_text(text, encoding="utf-8")
        published.check_lock(lock, wheels, self.release)
        for case in (
            text.replace("pypi.org", "example.org"),
            text.replace("files.pythonhosted.org", "example.org"),
            text.replace("sha256:", "sha256:f", 1),
            text.replace("win_amd64", "win32"),
            text.replace(paths[0], paths[1]),
            text.replace(paths[1] + ", ", ""),
            text.replace(self.release.version, "0.2.0", 1),
            text + "sdist = {}\n",
            text + '[[package]]\nname = "another"\n',
        ):
            lock.write_text(case, encoding="utf-8")
            with self.subTest(case=case), self.assertRaises(ValueError):
                published.check_lock(lock, wheels, self.release)
