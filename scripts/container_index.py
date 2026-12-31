"""Join the two native, tested OCI images without rebuilding or recompressing."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
from typing import Any

VERSION_FILE = Path(__file__).resolve().parents[1] / "docker/VERSION"
PLATFORMS = ("amd64", "arm64")
OCI = "application/vnd.oci.image."
INDEX = OCI + "index.v1+json"
MANIFEST = OCI + "manifest.v1+json"
CONFIG = OCI + "config.v1+json"
LAYER = OCI + "layer.v1.tar+gzip"
LAYOUT = {"imageLayoutVersion": "1.0.0"}
LABEL = "org.opencontainers.image."
REF = LABEL + "ref.name"


def encode(value: object) -> bytes:
    return json.dumps(value, separators=(",", ":"), sort_keys=True).encode()


def copy_blob(source: Path, dest: Path, desc: dict[str, Any], kind: str) -> Path:
    """Check both copies of a shared layer before deduplicating by digest."""
    digest = desc["digest"]
    if (
        desc["mediaType"] != kind
        or not isinstance(digest, str)
        or not re.fullmatch("sha256:[0-9a-f]{64}", digest)
        or set(desc) - {"mediaType", "size", "digest", "annotations"}
    ):
        raise ValueError(f"Expected a local {kind} descriptor")
    name = digest[7:]
    blob = source / "blobs/sha256" / name
    if (
        not blob.is_file()
        or blob.resolve() != blob
        or blob.stat().st_size != desc["size"]
    ):
        raise ValueError(f"Unexpected blob or size for digest {digest}")
    with blob.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != name:
            raise ValueError(f"Content differs from digest {digest}")
    target = dest / name
    if not target.exists():
        shutil.copyfile(blob, target)
    return target


def collect(
    source: Path, blobs: Path, arch: str, labels: dict[str, str]
) -> tuple[dict[str, Any], str]:
    """Accept just the single checked image layout produced by Skopeo."""
    layout = json.loads((source / "oci-layout").read_bytes())
    index = json.loads((source / "index.json").read_bytes())
    if layout != LAYOUT or index["schemaVersion"] != 2:
        raise ValueError("Unexpected OCI layout")
    (desc,) = index["manifests"]
    if desc.get("annotations") != {REF: "checked"}:
        raise ValueError("Missing the checked image reference")
    manifest = json.loads(copy_blob(source, blobs, desc, MANIFEST).read_bytes())
    if (
        manifest["schemaVersion"] != 2
        or manifest["mediaType"] != MANIFEST
        or not manifest["layers"]
        or set(manifest) - {"schemaVersion", "mediaType", "config", "layers"}
    ):
        raise ValueError("Expected an ordinary image manifest")
    data = json.loads(copy_blob(source, blobs, manifest["config"], CONFIG).read_bytes())
    config = data["config"]
    if (
        data["os"] != "linux"
        or data["architecture"] != arch
        or config["User"] != "65532:65532"
        or config["Entrypoint"] != ["/opt/viafold/viafold"]
        or config["WorkingDir"] != "/graph"
        or config["Cmd"] != ["--version"]
        or config.get("ExposedPorts")
        or any(config["Labels"].get(k) != v for k, v in labels.items())
    ):
        raise ValueError(f"Wrong build, platform or runtime defaults for {arch}")
    description = config["Labels"][LABEL + "description"]
    if not isinstance(description, str) or not description:
        raise ValueError("Missing the image description")
    for layer in manifest["layers"]:
        copy_blob(source, blobs, layer, LAYER)
    return {
        "mediaType": MANIFEST,
        "size": desc["size"],
        "digest": desc["digest"],
        "platform": {"os": "linux", "architecture": arch},
    }, description


def assemble(inputs: Path, output: Path, revision: str, version: str) -> str:
    """Return the digest of the registry index, distinct from the layout index."""
    if not re.fullmatch("[0-9a-f]{40}", revision) or not re.fullmatch(
        r"[0-9]+\.[0-9]+\.[0-9]+-r[1-9][0-9]*", version
    ):
        raise ValueError("Expected a full revision and a versioned container tag")
    inputs = inputs.resolve()
    if {p.name for p in inputs.iterdir()} != set(PLATFORMS):
        raise ValueError("Expected only the amd64 and arm64 image artifacts")
    output.mkdir()
    blobs = output / "blobs/sha256"
    blobs.mkdir(parents=True)
    labels = {
        LABEL + "revision": revision,
        LABEL + "version": version,
        LABEL + "source": "https://github.com/ToniFdezG/viafold",
    }
    manifests = []
    for arch in PLATFORMS:
        manifest, description = collect(inputs / arch, blobs, arch, labels)
        manifests.append(manifest)
        labels[LABEL + "description"] = description
    raw = encode(
        {
            "schemaVersion": 2,
            "mediaType": INDEX,
            "manifests": manifests,
            "annotations": labels,
        }
    )
    name = hashlib.sha256(raw).hexdigest()
    (blobs / name).write_bytes(raw)
    descriptor = {
        "mediaType": INDEX,
        "size": len(raw),
        "digest": "sha256:" + name,
        "annotations": {REF: "viafold"},
    }
    (output / "oci-layout").write_bytes(encode(LAYOUT))
    (output / "index.json").write_bytes(
        encode({"schemaVersion": 2, "manifests": [descriptor]})
    )
    return "sha256:" + name


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    print(
        assemble(
            args.inputs, args.output, args.revision, VERSION_FILE.read_text().strip()
        )
    )
