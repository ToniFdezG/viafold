"""Exercise the cross-platform handoff using small, independent OCI layouts."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from typing import Any

import container_index as index
from release_metadata import version as cli_version


REVISION = "1" * 40
VERSION = "0.1.0-r1"


class ContainerIndex(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.inputs = self.root / "incoming"
        self.output = self.root / "candidate"
        self.image("amd64")
        self.image("arm64")

    def image(
        self,
        arch: str,
        *,
        revision: str = REVISION,
        version: str = VERSION,
        user: str = "65532:65532",
        actual: str | None = None,
        external: bool = False,
    ) -> Path:
        root = self.inputs / arch
        blobs = root / "blobs/sha256"
        blobs.mkdir(parents=True, exist_ok=True)

        def blob(kind: str, data: bytes) -> dict[str, Any]:
            checksum = hashlib.sha256(data).hexdigest()
            (blobs / checksum).write_bytes(data)
            return {
                "mediaType": "application/vnd.oci.image." + kind,
                "digest": "sha256:" + checksum,
                "size": len(data),
            }

        config = {
            "architecture": actual or arch,
            "os": "linux",
            "config": {
                "User": user,
                "Entrypoint": ["/opt/viafold/viafold"],
                "WorkingDir": "/graph",
                "Cmd": ["--version"],
                "Labels": {
                    "org.opencontainers.image.source": "https://github.com/ToniFdezG/viafold",
                    "org.opencontainers.image.revision": revision,
                    "org.opencontainers.image.version": version,
                    "org.opencontainers.image.description": "Viafold example",
                },
            },
        }
        layer = blob("layer.v1.tar+gzip", b"sample layer")
        if external:
            layer["urls"] = ["https://example.invalid/layer"]
        manifest = {
            "schemaVersion": 2,
            "mediaType": "application/vnd.oci.image.manifest.v1+json",
            "config": blob("config.v1+json", json.dumps(config).encode()),
            "layers": [layer],
        }
        descriptor = blob("manifest.v1+json", json.dumps(manifest).encode())
        descriptor["annotations"] = {"org.opencontainers.image.ref.name": "checked"}
        (root / "oci-layout").write_text('{"imageLayoutVersion":"1.0.0"}')
        (root / "index.json").write_text(
            json.dumps({"schemaVersion": 2, "manifests": [descriptor]})
        )
        return blobs / str(layer["digest"])[7:]

    def build(self) -> str:
        return index.assemble(self.inputs, self.output, REVISION, VERSION)

    def test_image_tag_identifies_the_cli_version_and_container_revision(self) -> None:
        base, _, suffix = index.VERSION_FILE.read_text().strip().partition("-r")
        self.assertEqual(base, cli_version())
        self.assertRegex(suffix, r"^[1-9][0-9]*$")

    def test_digest_commits_to_both_platforms_and_only_referenced_files(self) -> None:
        (self.inputs / "amd64/blobs/sha256/extra").write_bytes(b"ignore")
        digest = self.build()
        blobs = self.output / "blobs/sha256"
        raw = (blobs / digest[7:]).read_bytes()
        self.assertEqual("sha256:" + hashlib.sha256(raw).hexdigest(), digest)
        desc = json.loads((self.output / "index.json").read_bytes())["manifests"][0]
        self.assertEqual(desc["digest"], digest)
        self.assertEqual(
            desc["annotations"]["org.opencontainers.image.ref.name"], "viafold"
        )
        result = json.loads(raw)
        self.assertEqual(
            result["annotations"]["org.opencontainers.image.revision"], REVISION
        )
        self.assertEqual(
            [child["platform"] for child in result["manifests"]],
            [{"os": "linux", "architecture": arch} for arch in ("amd64", "arm64")],
        )
        self.assertEqual(len(list(blobs.iterdir())), 6)
        self.assertEqual(
            digest, index.assemble(self.inputs, self.root / "again", REVISION, VERSION)
        )

    def test_reject_mixed_builds_or_unsafe_defaults(self) -> None:
        cases: tuple[dict[str, Any], ...] = (
            {"actual": "amd64"},
            {"revision": "2" * 40},
            {"version": "0.1.0-r2"},
            {"user": "0"},
            {"external": True},
        )
        for i, change in enumerate(cases):
            with self.subTest(change=change):
                self.output = self.root / f"attempt-{i}"
                self.image("arm64", **change)
                with self.assertRaises(ValueError):
                    self.build()
                self.assertFalse((self.output / "index.json").exists())

    def test_validate_even_the_second_copy_of_a_shared_layer(self) -> None:
        self.image("arm64").write_bytes(b"broken layer")
        with self.assertRaisesRegex(ValueError, "digest"):
            self.build()

    def test_reject_invalid_version_and_incomplete_platform_set(self) -> None:
        with self.assertRaises(ValueError):
            index.assemble(self.inputs, self.output, REVISION, "latest")
        (self.inputs / "arm64").rename(self.root / "other")
        with self.assertRaises(ValueError):
            self.build()

    def test_reject_a_symlink_in_the_blob_store(self) -> None:
        layer = self.image("amd64")
        real = layer.rename(self.root / "outside")
        try:
            layer.symlink_to(real)
        except OSError:
            self.skipTest("Creating links requires privileges on this host")
        with self.assertRaises(ValueError):
            self.build()
