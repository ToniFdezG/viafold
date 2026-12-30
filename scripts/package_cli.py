"""Derive a standalone command ZIP from a trusted local Viafold wheel."""

import argparse
import os
import shutil
import stat
import sys
import tempfile
import tomllib
import zipfile
from pathlib import Path

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_notices
import package
from check_wheel import checksum

COMMAND = "viafold.exe" if os.name == "nt" else "viafold"
INVENTORY = "viafold.cyclonedx.json"


def notice_paths() -> list[str]:
    with (package.ROOT / "pyproject.toml").open("rb") as stream:
        return list(tomllib.load(stream)["project"]["license-files"])


def write_checksum(path: Path) -> None:
    text = f"{checksum(path)}  {path.name}\n"
    path.with_suffix(".zip.sha256").write_text(text, encoding="utf-8", newline="\n")


def entries(source: zipfile.ZipFile, version: str, command: str) -> dict[str, str]:
    """Only copy the executable and the reviewed distribution files."""
    package.check_cli(source, windows=command == "viafold.exe")
    prefix = f"viafold-{version}.dist-info/"
    notices = notice_paths()
    names = source.namelist()
    if len(set(names)) != len(names):
        raise ValueError("Duplicate wheel entries")
    inventory = prefix + "sboms/" + INVENTORY
    check_notices.verify_reviewed_inventory(source.read(inventory))
    return {
        command: f"viafold-{version}.data/scripts/{command}",
        INVENTORY: inventory,
        **package.example_entries(source),
        **package.notice_entries(source, notices, prefix + "licenses/"),
    }


def check_entries(archive: zipfile.ZipFile, names: set[str], command: str) -> None:
    """Require the complete member set and only one executable regular file."""
    if sorted(archive.namelist()) != sorted(names):
        raise ValueError("Unexpected or duplicate archive entries")
    for entry in archive.infolist():
        mode = entry.external_attr >> 16
        expected_mode = 0o755 if entry.filename == command else 0o644
        if mode != (stat.S_IFREG | expected_mode) or entry.file_size == 0:
            raise ValueError("Invalid command, notice or example entry")


def verify_pair(wheel: Path, path: Path) -> None:
    """Compare every CLI member with its wheel without executing foreign code."""
    with zipfile.ZipFile(wheel) as source, zipfile.ZipFile(path) as archive:
        version, platform = package.distribution(source, wheel.name)
        if path.name != f"viafold-{version}-{platform}.zip":
            raise ValueError("Command and wheel must match")
        command = package.command_name(platform)
        members = entries(source, version, command)
        check_entries(archive, set(members), command)
        for name, origin in members.items():
            with source.open(origin) as src, archive.open(name) as dst:
                while True:
                    block = src.read(65536)
                    if block != dst.read(65536):
                        raise ValueError(
                            f"Changed file in the standalone package: {name}"
                        )
                    if not block:
                        break


def build(wheel: Path) -> Path:
    package.verify(wheel)
    with zipfile.ZipFile(wheel) as source:
        version, platform = package.distribution(source, wheel.name)
    command = package.command_name(platform)
    target = wheel.with_name(f"viafold-{version}-{platform}.zip")
    with tempfile.TemporaryDirectory(dir=wheel.parent) as tmp:
        path = Path(tmp) / target.name
        with zipfile.ZipFile(wheel) as source, zipfile.ZipFile(path, "x") as archive:
            members = entries(source, version, command)
            for name, origin in sorted(members.items()):
                # Fixed timestamps and modes make repeated copies of one wheel
                # independent of its build time and the caller's umask.
                entry = zipfile.ZipInfo(name)
                entry.create_system = 3
                mode = 0o755 if name == command else 0o644
                entry.external_attr = (stat.S_IFREG | mode) << 16
                entry.compress_type = zipfile.ZIP_DEFLATED
                with source.open(origin) as src, archive.open(entry, "w") as dst:
                    shutil.copyfileobj(src, dst)
        verify_pair(wheel, path)
        write_checksum(path)
        path.replace(target)
        path.with_suffix(".zip.sha256").replace(target.with_suffix(".zip.sha256"))
    return target


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wheel", type=Path)
    target = build(parser.parse_args().wheel)
    print(f"{checksum(target)}  {target.name}")


if __name__ == "__main__":
    main()
