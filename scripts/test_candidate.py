"""Only complete, identified local previews can become a candidate."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import package
import prepare_candidate as candidate
from release_metadata import Release


class Candidate(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.output = self.root / "artifact folder"
        self.rev = "abcdef01" * 5
        self.enterContext(patch("builtins.print"))
        self.verify_pair = self.enterContext(patch("package_cli.verify_pair"))

    @staticmethod
    def build(
        folder: Path, previous: Path | None, *, release: Release | None = None
    ) -> tuple[Path, Path]:
        wheel = folder / "viafold-1.0.0-py3-none-macosx_11_0_arm64.whl"
        archive = folder / "viafold-1.0.0-macosx_11_0_arm64.zip"
        wheel.write_bytes(b"wheel")
        archive.write_bytes(b"cli")
        archive.with_suffix(".zip.sha256").write_text(
            f"{hashlib.sha256(b'cli').hexdigest()}  {archive.name}\n", encoding="utf-8"
        )
        return wheel, archive

    def test_checksums_describe_exact_bytes_and_reviewed_revision(self) -> None:
        with (
            patch.object(candidate, "revision", return_value=self.rev),
            patch.object(candidate, "assemble", self.build),
        ):
            candidate.prepare(self.output, None)
        manifest = json.loads((self.output / "CANDIDATE.json").read_bytes())
        self.verify_pair.assert_called_once()
        self.assertEqual(manifest["revision"], self.rev)
        self.assertEqual(manifest["kind"], "preview")
        self.assertEqual(manifest["version"], "1.0.0")
        self.assertEqual(manifest["platform"], "macosx_11_0_arm64")
        lines = (self.output / "SHA256SUMS").read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(lines), 2)
        for line in lines:
            value, name = line.split("  ")
            self.assertEqual(Path(name).name, name)
            self.assertEqual(
                value, hashlib.sha256((self.output / name).read_bytes()).hexdigest()
            )
            self.assertEqual(manifest["sha256"][name], value)
        self.assertNotIn(str(self.root), json.dumps(manifest))

    def test_require_the_exact_distribution_commit_before_building(self) -> None:
        with (
            patch.object(candidate, "revision", return_value=self.rev),
            patch.object(candidate, "assemble") as assemble,
        ):
            for commit in ("main", self.rev[:7], "0" * 40, ""):
                with self.subTest(commit=commit), self.assertRaises(ValueError):
                    candidate.prepare(self.output, None, distribution_revision=commit)
                self.assertFalse(self.output.exists())
            assemble.assert_not_called()

    def test_building_dist_keeps_generated_files_out_of_the_source_tree(self) -> None:
        def clean() -> str:
            visible = [
                path.name for path in self.root.iterdir() if path.name != "target"
            ]
            if visible:
                raise ValueError("Build from a clean checkout")
            return self.rev

        with (
            patch.object(package, "ROOT", self.root),
            patch.object(candidate, "revision", side_effect=clean),
            patch.object(candidate, "assemble", self.build),
        ):
            candidate.prepare(self.root / "dist", None)
        self.assertTrue((self.root / "dist" / "CANDIDATE.json").is_file())

    def test_no_partial_output_or_overwriting(self) -> None:
        with (
            patch.object(candidate, "revision", side_effect=[self.rev, "0" * 40]),
            patch.object(candidate, "assemble", self.build),
        ):
            with self.assertRaisesRegex(ValueError, "changed"):
                candidate.prepare(self.output, None)
        self.assertEqual(list(self.root.iterdir()), [])
        with (
            patch.object(candidate, "revision", return_value=self.rev),
            patch.object(candidate, "assemble", side_effect=RuntimeError),
        ):
            with self.assertRaises(RuntimeError):
                candidate.prepare(self.output, None)
        self.assertEqual(list(self.root.iterdir()), [])
        self.output.mkdir()
        (self.output / "keep").write_bytes(b"previous")
        with self.assertRaises(FileExistsError):
            candidate.prepare(self.output, None)
        self.assertEqual((self.output / "keep").read_bytes(), b"previous")

    def test_require_the_matching_command_and_sidecar(self) -> None:
        wheel, archive = self.build(self.root, None)
        archive.write_bytes(b"other command")
        with self.assertRaisesRegex(ValueError, "checksum"):
            candidate.record(wheel, archive, self.rev)
        changed = archive.rename(self.root / "viafold-2.0.0-macosx_11_0_arm64.zip")
        with self.assertRaisesRegex(ValueError, "match"):
            candidate.record(wheel, changed, self.rev)

    def test_reject_dirty_sources_and_ambiguous_baselines(self) -> None:
        with patch.object(candidate, "git", return_value=" M src/lib.rs"):
            with self.assertRaisesRegex(ValueError, "clean"):
                candidate.revision()
        with self.assertRaises(ValueError):
            candidate.previous_pair(self.root)
        wheel, archive = self.build(self.root, None)
        self.assertEqual(candidate.previous_pair(self.root), (wheel, archive))
        (self.root / "another.whl").touch()
        with self.assertRaises(ValueError):
            candidate.previous_pair(self.root)
