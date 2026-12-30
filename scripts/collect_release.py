"""Verify the exact files from one platform run before either publication."""

import argparse
import json
from pathlib import Path
import re
import shutil
import sys
import tempfile
import zipfile

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_project_page
from check_wheel import checksum
import package
import package_cli
import prepare_candidate as candidate
from release_metadata import REPO, Release

# Review a changed platform tag or architecture before distributing it.
TARGETS = {
    "ubuntu-24.04": ("manylinux_2_34_x86_64", "Linux", "x86_64"),
    "macos-15": ("macosx_11_0_arm64", "Darwin", "arm64"),
    "windows-2025": ("win_amd64", "Windows", "AMD64"),
}


def encode(record: dict[str, object]) -> bytes:
    return (json.dumps(record, sort_keys=True, indent=2) + "\n").encode()


def inspect_pair(wheel: Path, archive: Path, release: Release) -> None:
    """Check all records and the rendered page without installing the wheel."""
    package.verify(wheel)
    with zipfile.ZipFile(wheel) as source:
        package.reviewed_members(source, wheel.name, release=release)
    package_cli.verify_pair(wheel, archive)
    check_project_page.check(wheel, release=release)


def verify(
    folder: Path, host: str, run_id: str, release: Release, *, stage: Path | None = None
) -> dict[str, object]:
    """Derive paths from the reviewed build matrix, never from downloaded JSON."""
    if not re.fullmatch(r"[1-9][0-9]*", run_id):
        raise ValueError("Invalid platform run ID")
    tag, system, machine = TARGETS[host]
    base = f"viafold-{release.version}"
    wheel = folder / f"{base}-py3-none-{tag}.whl"
    archive = folder / f"{base}-{tag}.zip"
    sidecar = archive.with_suffix(".zip.sha256")
    sums = folder / "SHA256SUMS"
    manifest = folder / "CANDIDATE.json"
    files = {wheel, archive, sidecar, sums, manifest}
    if (
        folder.is_symlink()
        or not folder.is_dir()
        or set(folder.iterdir()) != files
        or any(p.is_symlink() or not p.is_file() for p in files)
    ):
        raise ValueError(f"Unexpected platform files for {host}")
    raw = manifest.read_bytes()
    record = json.loads(raw)
    if not isinstance(record, dict):
        raise ValueError("Expected a candidate record")
    python, attempt = record.get("python"), record.get("attempt")
    if (
        not isinstance(python, str)
        or not re.fullmatch(r"3\.13\.[0-9]+", python)
        or type(attempt) is not int
        or attempt < 1
    ):
        raise ValueError(f"Unexpected build interpreter or attempt for {host}")
    if stage is not None:
        # Inspect the bytes that will leave staging, including the copied sidecar.
        wheel = shutil.copyfile(wheel, stage / "python" / wheel.name)
        archive = shutil.copyfile(archive, stage / "cli" / archive.name)
        sidecar = shutil.copyfile(sidecar, stage / "cli" / sidecar.name)
    digests = {path.name: checksum(path) for path in (wheel, archive)}
    expected: dict[str, object] = {
        "kind": "distribution",
        "revision": release.revision,
        "run_id": run_id,
        "attempt": attempt,
        "version": release.version,
        "platform": tag,
        "system": system,
        "machine": machine,
        "python": python,
        "sha256": digests,
    }
    # Exact canonical bytes also reject duplicate keys and unreviewed fields.
    lines = [f"{value}  {name}\n".encode() for name, value in digests.items()]
    if (
        raw != encode(expected)
        or sums.read_bytes() != b"".join(lines)
        or sidecar.read_bytes() != lines[1]
    ):
        raise ValueError(f"Unexpected record or checksums for {host}")
    inspect_pair(wheel, archive, release)
    print(f"{checksum(manifest)}  viafold-{host}/CANDIDATE.json")
    return expected


def assemble(inputs: Path, destination: Path, run_id: str, approved: str | None) -> str:
    """Separate the checked files by channel and expose only a complete set."""
    release = Release(candidate.revision())
    if destination.exists() or destination.is_symlink():
        raise FileExistsError("Choose a new release directory")
    if set(inputs.iterdir()) != {inputs / f"viafold-{host}" for host in TARGETS}:
        raise ValueError("Expected one artifact for every platform")
    destination.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        staged = Path(tmp) / "verified"
        cli, python = staged / "cli", staged / "python"
        cli.mkdir(parents=True)
        python.mkdir()
        builds = {
            host: verify(
                inputs / f"viafold-{host}", host, run_id, release, stage=staged
            )
            for host in TARGETS
        }
        record = cli / "PROVENANCE.json"
        record.write_bytes(
            encode(
                {
                    "source": f"{REPO}/commit/{release.revision}",
                    "workflow": f"{REPO}/actions/runs/{run_id}",
                    "builds": builds,
                }
            )
        )
        digest = checksum(record)
        if approved is not None and approved != digest:
            raise ValueError("Release set differs from the approved provenance")
        (cli / "SHA256SUMS").write_bytes(
            b"".join(
                f"{checksum(p)}  {p.name}\n".encode() for p in sorted(cli.iterdir())
            )
        )
        if candidate.revision() != release.revision:
            raise ValueError("The checkout changed during verification")
        if destination.exists() or destination.is_symlink():
            raise FileExistsError("Release destination already exists")
        staged.rename(destination)
    print(f"{digest}  PROVENANCE.json")
    return digest


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("--run-id", required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check-host", choices=TARGETS)
    mode.add_argument("--out-dir", type=Path)
    parser.add_argument("--approved-sha256")
    args = parser.parse_args()
    if args.check_host:
        if args.approved_sha256 is not None:
            parser.error("Use --approved-sha256 with --out-dir")
        verify(args.inputs, args.check_host, args.run_id, Release(candidate.revision()))
    else:
        assemble(args.inputs, args.out_dir, args.run_id, args.approved_sha256)
