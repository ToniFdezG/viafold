"""Use tiny synthetic rollback pairs. No network or command execution."""

import hashlib
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import check_previous
from check_first_use import PROVENANCE, RELEASE
from check_wheel import CLI, ROOT, checksum, command_digest
from collect_release import TARGETS


class Rollback(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.inputs = self.root / "incoming"
        self.inputs.mkdir()
        self.dest = self.root / "verified"
        self.version = RELEASE.version

    def stage(self, host: str, *, corrupt: str = "") -> None:
        tag = TARGETS[host][0]
        archive = self.inputs / f"viafold-{self.version}-{tag}.zip"
        archive.write_bytes(b"synthetic archive")
        archive.with_suffix(".zip.sha256").write_text(
            f"{checksum(archive)}  {archive.name}\n", encoding="utf-8"
        )
        wheel = self.inputs / f"viafold-{self.version}-py3-none-{tag}.whl"
        with ZipFile(wheel, "w") as data:
            data.writestr(f"viafold-{self.version}.data/scripts/{CLI}", b"command")
        digest = hashlib.sha256(b"command").hexdigest()
        self.assertEqual(command_digest(wheel), digest)
        approved = "0" * 64 if corrupt == "command" else digest
        wheels = {wheel.name: checksum(wheel)}

        def download(cmd: list[str], *, check: bool, timeout: int) -> None:
            self.assertTrue(check)
            self.assertGreater(timeout, 0)
            self.assertEqual(cmd[:4], ["curl", "--disable", "--proto", "=https"])
            self.assertNotIn("--location", cmd)
            self.assertRegex(
                cmd[-1],
                r"^https://files[.]pythonhosted[.]org/packages/[a-f0-9]{2}/[a-f0-9]{2}/[a-f0-9]{60}/",
            )
            self.assertTrue(cmd[-1].endswith("/" + wheel.name))
            output = Path(cmd[cmd.index("--output") + 1])
            if corrupt == "wheel":
                output.write_bytes(b"unknown content")
            elif corrupt == "transport":
                raise TimeoutError
            else:
                shutil.copyfile(wheel, output)

        with (
            patch(
                "check_previous.verify_downloads",
                return_value=(archive, approved, wheels),
            ) as verify,
            patch("check_previous.subprocess.run", side_effect=download),
        ):
            check_previous.stage(self.inputs, self.dest, host)
        verify.assert_called_once_with(self.inputs, PROVENANCE, host, RELEASE)

    def test_only_the_matching_pair_and_sidecar_are_retained(self) -> None:
        self.assertEqual(
            set(check_previous.DIRECTORIES), {tag for tag, _, _ in TARGETS.values()}
        )
        for host in TARGETS:
            with self.subTest(host=host):
                self.inputs = self.root / ("incoming-" + host)
                self.inputs.mkdir()
                self.dest = self.root / ("verified-" + host)
                self.stage(host)
                self.assertEqual(
                    {f.name: checksum(f) for f in self.inputs.iterdir()},
                    {f.name: checksum(f) for f in self.dest.iterdir()},
                )

    def test_bad_wheel_wrong_engine_or_incomplete_download_never_stage(self) -> None:
        for reason, error in (
            ("wheel", ValueError),
            ("command", ValueError),
            ("transport", TimeoutError),
        ):
            with self.subTest(reason=reason), self.assertRaises(error):
                self.stage("macos-15", corrupt=reason)
            self.assertEqual(list(self.root.iterdir()), [self.inputs])

    def test_verify_release_before_fetching_and_preserve_existing_output(self) -> None:
        with (
            patch("check_previous.subprocess.run") as download,
            patch("check_previous.verify_downloads", side_effect=ValueError) as verify,
        ):
            with self.assertRaises(ValueError):
                check_previous.stage(self.inputs, self.dest, "ubuntu-24.04")
            self.dest.write_bytes(b"keep")
            with self.assertRaises(FileExistsError):
                check_previous.stage(self.inputs, self.dest, "ubuntu-24.04")
            self.assertEqual(self.dest.read_bytes(), b"keep")
            verify.assert_called_once()
            download.assert_not_called()

    def test_missing_or_ambiguous_commands_do_not_match(self) -> None:
        for count in (0, 2):
            wheel = self.root / f"{count}.whl"
            with ZipFile(wheel, "w") as data:
                for i in range(count):
                    data.writestr(f"{i}.data/scripts/{CLI}", b"command")
            with self.assertRaises(ValueError):
                command_digest(wheel)

    def test_workflow_uses_the_same_release_for_all_checks(self) -> None:
        workflow = (ROOT / ".github/workflows/platforms.yml").read_text(
            encoding="utf-8"
        )
        self.assertIn(f"gh release download v{self.version} ", workflow)
        self.assertIn("scripts/check_previous.py ../published ../previous ", workflow)
        for variant in ("preview", "distribution"):
            self.assertIn(
                f"scripts/prepare_candidate.py --out-dir dist/{variant} --previous ../previous",
                workflow,
            )
        self.assertIn(
            "scripts/check_contract.py dist/distribution/*.zip --previous ../previous/*.zip",
            workflow,
        )
