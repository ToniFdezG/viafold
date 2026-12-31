"""Check public CLI downloads and install the approved wheels from PyPI."""

import argparse
import hashlib
import json
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import tomllib
from typing import NamedTuple
import zipfile

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_cli
import check_wheel
from check_wheel import checksum
from collect_release import TARGETS
from prepare_candidate import revision
from release_metadata import REPO, Release

INDEX = "https://pypi.org/simple"


class Published(NamedTuple):
    """An existing distribution, independent of the current checkout version."""

    revision: str
    version: str


def release_files(
    folder: Path, approved: str, release: Release | Published
) -> dict[str, str]:
    """Use a separately reviewed digest before trusting a downloaded manifest."""
    base = f"viafold-{release.version}"
    manifest = folder / "PROVENANCE.json"
    sums = folder / "SHA256SUMS"
    expected = {manifest, sums}
    for tag, _, _ in TARGETS.values():
        expected.update(
            folder / f"{base}-{tag}{ext}" for ext in (".zip", ".zip.sha256")
        )
    if set(folder.iterdir()) != expected or any(
        p.is_symlink() or not p.is_file() for p in expected
    ):
        raise ValueError("Unexpected release assets")
    raw = manifest.read_bytes()
    if hashlib.sha256(raw).hexdigest() != approved:
        raise ValueError("Unexpected provenance digest")
    record = json.loads(raw)
    if record["source"] != f"{REPO}/commit/{release.revision}":
        raise ValueError("The release differs from the checked out revision")
    wheels = {}
    for host, (tag, _, _) in TARGETS.items():
        digests = record["builds"][host]["sha256"]
        archive = folder / f"{base}-{tag}.zip"
        sha = checksum(archive)
        line = f"{sha}  {archive.name}\n".encode()
        if (
            sha != digests[archive.name]
            or archive.with_suffix(".zip.sha256").read_bytes() != line
        ):
            raise ValueError(
                f"Unexpected public command archive or checksum for {host}"
            )
        wheel = f"{base}-py3-none-{tag}.whl"
        wheels[wheel] = digests[wheel]
    if sums.read_bytes() != b"".join(
        f"{checksum(p)}  {p.name}\n".encode() for p in sorted(expected - {sums})
    ):
        raise ValueError("Unexpected public SHA256SUMS")
    return wheels


def check_lock(
    lock: Path, wheels: dict[str, str], release: Release | Published
) -> None:
    """Check uv's universal lock before allowing a frozen, binary-only install."""
    with lock.open("rb") as stream:
        packages = tomllib.load(stream)["package"]
    if sorted(p["name"] for p in packages) != ["trips", "viafold"]:
        raise ValueError("Expected only the test project and Viafold")
    package = next(p for p in packages if p["name"] == "viafold")
    if (
        package["version"] != release.version
        or package["source"] != {"registry": INDEX}
        or "sdist" in package
        or len(package["wheels"]) != len(wheels)
    ):
        raise ValueError("Unexpected source, version or file count")
    remaining = wheels.copy()
    for entry in package["wheels"]:
        url = entry["url"]
        name = url.rsplit("/", 1)[-1]
        if (
            not url.startswith("https://files.pythonhosted.org/packages/")
            or name not in remaining
            or entry["hash"] != "sha256:" + remaining.pop(name)
        ):
            raise ValueError("The PyPI wheels differ from the approved release")


def verify_downloads(
    folder: Path, approved: str, host: str, release: Release | Published
) -> tuple[Path, str, dict[str, str]]:
    """Identify the native archive, executable digest and approved PyPI wheels."""
    tag, system, cpu = TARGETS[host]
    if (system, cpu) != (platform.system(), platform.machine()):
        raise ValueError("Check the runner operating system and CPU")
    wheels = release_files(folder, approved, release)
    archive = folder / f"viafold-{release.version}-{tag}.zip"
    digest = hashlib.sha256()
    with zipfile.ZipFile(archive) as source, source.open(check_wheel.CLI) as stream:
        while chunk := stream.read(65536):
            digest.update(chunk)
    return archive, digest.hexdigest(), wheels


def install_wheel(
    folder: Path,
    release: Release | Published,
    interpreter: Path,
    expected: str,
    wheels: dict[str, str],
) -> tuple[Path, dict[str, str]]:
    """Install from the checked lock with no other executables on PATH."""
    uv = shutil.which("uv")
    if not uv:
        raise RuntimeError("uv is required to exercise the registry installation")
    project = folder / "trips"
    project.mkdir()
    env = check_wheel.consumer_env(project)

    def run(*args: str) -> None:
        subprocess.run(
            [
                uv,
                *args,
                "--no-cache",
                "--no-config",
                "--no-python-downloads",
                "--python",
                str(interpreter),
            ],
            env=env,
            cwd=project,
            check=True,
            timeout=90,
        )

    run("init", "--bare", "--no-workspace")
    run(
        "add",
        f"viafold=={release.version}",
        "--default-index",
        INDEX,
        "--no-sync",
        "--no-build",
    )
    check_lock(project / "uv.lock", wheels, release)
    run("sync", "--frozen", "--no-build", "--no-install-project")
    python = project / ".venv" / check_wheel.PYTHON
    if checksum(python.with_name(check_wheel.CLI)) != expected:
        raise ValueError("The installed command differs from the standalone archive")
    return python, env


def check(folder: Path, approved: str, host: str) -> None:
    release = Release(revision())
    archive, expected, wheels = verify_downloads(folder, approved, host, release)
    check_cli.check(archive, None)
    with tempfile.TemporaryDirectory() as tmp:
        python, env = install_wheel(
            Path(tmp).resolve(), release, Path(sys.executable), expected, wheels
        )
        page = release.page(
            (check_wheel.ROOT / "python/PYPI.md").read_text(encoding="utf-8")
        )
        check_wheel.check_examples(page, python, env, release=release)
    print(
        f"Verified public CLI and PyPI examples on {host} with Python {platform.python_version()}."
    )
    print(f"Native command SHA-256 {expected}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--approved-sha256", required=True)
    parser.add_argument("--host", choices=TARGETS, required=True)
    args = parser.parse_args()
    check(args.folder, args.approved_sha256, args.host)
