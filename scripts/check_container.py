"""Check a trusted local Linux image against the CLI and its reviewed inputs."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_cli
import check_notices
import package
import package_cli
from release_metadata import version

ROOT = Path(__file__).resolve().parents[1]
BUNDLE = "/opt/viafold"
KIT = {
    f"example/docker/{name}": ROOT / "docker" / name
    for name in (
        "compose.yaml",
        "compose.graphs.yaml",
        "graphs.json",
        "demo-certs",
        "nginx.conf",
    )
} | {
    f"example/clocks/{name}": ROOT / "tests/fixtures" / name
    for name in ("weekday.zip", "mixed_clock.zip")
}


def docker(*args: str, data: bytes = b"") -> bytes:
    return subprocess.check_output(["docker", *args], input=data, timeout=90)


def check_bundle(folder: Path) -> None:
    """Compare every notice and example with the source, then verify the SBOM."""
    files = {path: ROOT / path for path in package_cli.notice_paths()}
    example = ROOT / "python/viafold/_example_data"
    files.update({path: example / name for path, name in package.EXAMPLE.items()})
    files.update(KIT)
    expected = {*files, "viafold", package_cli.INVENTORY}
    entries = set()
    for path in folder.rglob("*"):
        if path.is_symlink() or not (path.is_dir() or path.is_file()):
            raise ValueError("Unexpected link or special file in the bundle")
        if path.is_file():
            entries.add(path.relative_to(folder).as_posix())
    if expected != entries:
        raise ValueError("Unexpected files in the installed bundle")
    for name, source in files.items():
        if (folder / name).read_bytes() != source.read_bytes():
            raise ValueError(f"Changed file in the installed bundle: {name}")
    check_notices.verify_reviewed_inventory(
        (folder / package_cli.INVENTORY).read_bytes()
    )


def check(
    image: str, arch: str, native: Path | None, previous: str | None = None
) -> None:
    (record,) = json.loads(docker("image", "inspect", "--", image))
    config = record["Config"]
    if (
        record["Os"] != "linux"
        or record["Architecture"] != arch
        or config["User"] != "65532:65532"
        or config["Entrypoint"] != [f"{BUNDLE}/viafold"]
        or config["WorkingDir"] != "/graph"
        or config.get("ExposedPorts")
    ):
        raise ValueError("Check the platform, user, command and network defaults")
    image_id = record["Id"]
    readers = [image_id, image_id]
    if previous:
        (old,) = json.loads(docker("image", "inspect", "--", previous))
        if old["Os"] != "linux" or old["Architecture"] != arch or old["Id"] == image_id:
            raise ValueError("Rollback needs a different image on the same platform")
        readers = [old["Id"], *readers, old["Id"]]
    settings = [
        "--pull=never",
        "--platform",
        f"linux/{arch}",
        "--network=none",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--read-only",
        "--cpus=1",
        "--memory=256m",
        "--memory-swap=256m",
        "--pids-limit=64",
    ]

    with tempfile.TemporaryDirectory() as work:
        root = Path(work).resolve()
        bundle = root / "bundle"
        container = docker("create", *settings, image_id).decode().strip()
        try:
            docker("cp", f"{container}:{BUNDLE}", str(bundle))
        finally:
            docker("rm", container)
        check_bundle(bundle)
        command = native or bundle / "viafold"
        expected = f"viafold {version()}"
        if (
            docker("run", "--rm", *settings, image_id).decode().strip() != expected
            or subprocess.check_output(
                [command, "--version"], text=True, timeout=15
            ).strip()
            != expected
        ):
            raise ValueError("The installed command version differs from Cargo.toml")

        requests = (ROOT / "examples/transfer.ndjson").read_bytes()
        local = root / "local.viafold"
        subprocess.run(
            [command, "build", bundle / "example/input", local], check=True, timeout=60
        )
        reference = subprocess.check_output(
            [command, "stream", local], input=requests, timeout=60
        )
        check_cli.verify_results(reference)
        if docker("run", "--rm", *settings, image_id, "demo") != reference:
            raise ValueError("The in-memory example differs from the native command")

        # Only the builder can write the new volume. Two independent consumers
        # must be able to reopen it without permission changes or a rebuild.
        volume = docker("volume", "create").decode().strip()
        mount = f"type=volume,source={volume},target=/graph"
        try:
            docker(
                "run",
                "--rm",
                *settings,
                "--mount",
                mount,
                readers[0],
                "build",
                f"{BUNDLE}/example/input",
                "demo.viafold",
            )
            for reader in readers:
                reply = docker(
                    "run",
                    "--rm",
                    "-i",
                    *settings,
                    "--mount",
                    mount + ",readonly",
                    reader,
                    "stream",
                    "demo.viafold",
                    data=requests,
                )
                if reply != reference:
                    raise ValueError("Container output differs from the native command")
        finally:
            docker("volume", "rm", volume)
    print(f"Verified the linux/{arch} bundle and five offline records twice.")
    if previous:
        print("Verified upgrade and rollback on the original read-only graph.")
    print("NDJSON SHA-256", hashlib.sha256(reference).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("image", help="Trusted local image to inspect and run")
    parser.add_argument("--arch", choices=("amd64", "arm64"), required=True)
    parser.add_argument("--native", type=Path, help="Host CLI on a different platform")
    parser.add_argument("--previous", help="Trusted local image for a rollback test")
    args = parser.parse_args()
    check(args.image, args.arch, args.native, args.previous)
