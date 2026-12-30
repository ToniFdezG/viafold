"""Build and test one local Python and CLI candidate. Never upload files."""

import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_cli
import check_project_page
import check_wheel
import package
import package_cli
from release_metadata import Release


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=package.ROOT, text=True).strip()


def revision() -> str:
    if git("status", "--porcelain", "--untracked-files=normal"):
        raise ValueError("Build from a clean checkout")
    return git("rev-parse", "HEAD")


def previous_pair(folder: Path) -> tuple[Path, Path]:
    wheels = list(folder.glob("*.whl"))
    archives = list(folder.glob("*.zip"))
    if len(wheels) != 1 or len(archives) != 1:
        raise ValueError("Supply one earlier wheel and one command archive")
    check_pair(wheels[0], archives[0])
    return wheels[0], archives[0]


def assemble(
    folder: Path, previous: Path | None, *, release: Release | None = None
) -> tuple[Path, Path]:
    """Run the same consumer checks locally and on the target OS."""
    pair = previous_pair(previous) if previous is not None else None
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        wheel = package.package(
            package.build(Path(temp) / "raw"), folder, release=release
        )
    archive = package_cli.build(wheel)
    check_project_page.check(wheel, release=release)
    check_cli.check(archive, None)
    check_wheel.check(wheel, None, release=release)
    if pair:
        check_cli.check(archive, pair[1])
        check_wheel.check(wheel, pair[0], release=release)
    return wheel, archive


def check_pair(wheel: Path, archive: Path) -> tuple[str, str]:
    version, tag = package.identity(wheel.name)
    if archive != wheel.with_name(f"viafold-{version}-{tag}.zip"):
        raise ValueError("Command and wheel must match")
    return version, tag


def record(
    wheel: Path, archive: Path, commit: str, *, release: Release | None = None
) -> None:
    """Identify both tested artifacts without recording local paths."""
    version, tag = check_pair(wheel, archive)
    if release and (release.revision != commit or release.version != version):
        raise ValueError("Distribution version or revision changed")
    checksums = {path.name: check_wheel.checksum(path) for path in (wheel, archive)}
    sidecar = archive.with_suffix(".zip.sha256")
    if (
        sidecar.read_text(encoding="utf-8")
        != f"{checksums[archive.name]}  {archive.name}\n"
    ):
        raise ValueError("Invalid archive checksum")
    package_cli.verify_pair(wheel, archive)
    metadata: dict[str, object] = {
        "kind": "distribution" if release else "preview",
        "revision": commit,
        "version": version,
        "platform": tag,
        "python": platform.python_version(),
        "system": platform.system(),
        "machine": platform.machine(),
        "sha256": checksums,
    }
    if release and os.environ.get("GITHUB_ACTIONS") == "true":
        if os.environ["GITHUB_SHA"] != commit:
            raise ValueError("Actions revision differs from the checkout")
        metadata["run_id"] = os.environ["GITHUB_RUN_ID"]
        metadata["attempt"] = int(os.environ["GITHUB_RUN_ATTEMPT"])
    text = "".join(f"{digest}  {name}\n" for name, digest in checksums.items())
    (wheel.parent / "SHA256SUMS").write_text(text, encoding="utf-8", newline="\n")
    (wheel.parent / "CANDIDATE.json").write_text(
        json.dumps(metadata, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(text, end="")
    print(f"{check_wheel.checksum(wheel.parent / 'CANDIDATE.json')}  CANDIDATE.json")


def prepare(
    destination: Path,
    previous: Path | None,
    *,
    distribution_revision: str | None = None,
) -> None:
    """Move a complete result into a new directory only after all checks pass."""
    if destination.exists() or destination.is_symlink():
        raise FileExistsError("Choose a new directory for the candidate")
    commit = revision()
    release = None
    if distribution_revision is not None:
        if distribution_revision != commit:
            raise ValueError("Distribution revision must match the clean checkout")
        release = Release(commit)
    destination.parent.mkdir(exist_ok=True, parents=True)
    # A new dist/ has the checkout root as its parent. Keep partial
    # artifacts in Git-ignored build storage during the second source check.
    staging = destination.parent
    if destination.is_relative_to(package.ROOT):
        staging = package.ROOT / "target"
        staging.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=staging) as temp:
        folder = Path(temp, "verified")
        folder.mkdir()
        wheel, archive = assemble(folder, previous, release=release)
        if revision() != commit:
            raise ValueError("The checkout changed during the build")
        record(wheel, archive, commit, release=release)
        if destination.exists() or destination.is_symlink():
            raise FileExistsError("Candidate destination already exists")
        folder.rename(destination)
    print(f"Verified the local candidate at {commit}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument(
        "--out-dir",
        required=True,
        type=Path,
        help="New output directory outside version control",
    )
    parser.add_argument(
        "--previous",
        type=Path,
        help="Directory with an earlier compatible wheel and standalone ZIP",
    )
    parser.add_argument(
        "--distribution-revision",
        help="Full reviewed commit for distribution metadata. Omit for a guarded preview.",
    )
    args = parser.parse_args()
    prepare(
        args.out_dir.absolute(),
        args.previous,
        distribution_revision=args.distribution_revision,
    )
