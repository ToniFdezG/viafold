"""Prepare the rollback pair from an approved GitHub release and PyPI."""

import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_first_use import PROVENANCE, RELEASE
from check_published import verify_downloads
from check_wheel import checksum, command_digest
from collect_release import TARGETS

# File locations from the reviewed Python lock. The independently pinned
# GitHub manifest supplies all expected filenames and byte digests.
DIRECTORIES = {
    "macosx_11_0_arm64": "3a/4c/e472700edd0a5fb03b81e639fbf8da38353c357f4a18d83fa7a7806c6cd1",
    "manylinux_2_34_x86_64": "9e/b6/95c47f626d05a202b7f2b50c6331635dedf0d11c9b5ec98efba6870422c8",
    "win_amd64": "41/3b/a9ce59ac2287996e397ac88cb6497b7de0b16a29bc625709355686e8f087",
}


def stage(assets: Path, folder: Path, host: str) -> None:
    """Verify all bytes before invoking any downloaded program."""
    if folder.exists() or folder.is_symlink():
        raise FileExistsError("Choose a new directory for the rollback pair")
    archive, executable, wheels = verify_downloads(assets, PROVENANCE, host, RELEASE)
    tag = TARGETS[host][0]
    name = f"viafold-{RELEASE.version}-py3-none-{tag}.whl"
    url = f"https://files.pythonhosted.org/packages/{DIRECTORIES[tag]}/{name}"
    with tempfile.TemporaryDirectory(dir=folder.parent) as temp:
        pair = Path(temp) / "previous"
        pair.mkdir()
        wheel = pair / name
        subprocess.run(
            [
                "curl",
                "--disable",
                "--proto",
                "=https",
                "--fail",
                "--silent",
                "--show-error",
                "--max-filesize",
                str(64 << 20),
                "--max-time",
                "90",
                "--output",
                str(wheel),
                url,
            ],
            check=True,
            timeout=100,
        )
        if checksum(wheel) != wheels[name] or command_digest(wheel) != executable:
            raise ValueError(
                "The previous wheel or its command differs from the release"
            )
        for item in (archive, archive.with_suffix(".zip.sha256")):
            shutil.copyfile(item, pair / item.name)
        pair.rename(folder)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("assets", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--host", choices=TARGETS, required=True)
    args = parser.parse_args()
    stage(args.assets, args.destination, args.host)
    print(f"Verified the published {RELEASE.version} rollback pair for {args.host}.")
