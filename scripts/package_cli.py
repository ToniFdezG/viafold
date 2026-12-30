"""Derive a standalone command ZIP from a trusted local Viafold wheel."""

import argparse
import os
import re
import shutil
import stat
import sys
import tempfile
import tomllib
import zipfile
from email.parser import BytesHeaderParser
from pathlib import Path

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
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


def entries(source: zipfile.ZipFile, version: str, platform: str) -> dict[str, str]:
    """Only copy the executable and the reviewed distribution files."""
    package.check_cli(source, windows=os.name == "nt")
    prefix = f"viafold-{version}.dist-info/"
    metadata = BytesHeaderParser().parsebytes(source.read(prefix + "METADATA"))
    tags = BytesHeaderParser().parsebytes(source.read(prefix + "WHEEL"))
    if metadata.get("Name") != "viafold" or metadata.get("Version") != version:
        raise ValueError("The package name or version differs from the wheel")
    if set(tags.get_all("Tag", [])) != {
        "py3-none-" + part for part in platform.split(".")
    }:
        raise ValueError("The platform tags differ from the wheel name")
    notices = notice_paths()
    expected = {prefix + "licenses/" + name for name in notices}
    names = source.namelist()
    if len(set(names)) != len(names):
        raise ValueError("Duplicate wheel entries")
    if {name for name in names if name.startswith(prefix + "licenses/")} != expected:
        raise ValueError("Wheel notices do not match the reviewed manifest")
    return {
        COMMAND: f"viafold-{version}.data/scripts/{COMMAND}",
        INVENTORY: prefix + "sboms/" + INVENTORY,
        **package.example_entries(source),
        **{notice: prefix + "licenses/" + notice for notice in notices},
    }


def build(wheel: Path) -> Path:
    match = re.fullmatch(
        r"viafold-([0-9][A-Za-z0-9.+_]*)-py3-none-([A-Za-z0-9_.]+)\.whl", wheel.name
    )
    if not match:
        raise ValueError("Expected a versioned Viafold platform wheel")
    version, platform = match.groups()
    package.verify(wheel)
    target = wheel.with_name(f"viafold-{version}-{platform}.zip")
    with tempfile.TemporaryDirectory(dir=wheel.parent) as tmp:
        path = Path(tmp) / target.name
        with zipfile.ZipFile(wheel) as source, zipfile.ZipFile(path, "x") as archive:
            members = entries(source, version, platform)
            for name, origin in sorted(members.items()):
                # Fixed timestamps and modes make repeated copies of one wheel
                # independent of its build time and the caller's umask.
                entry = zipfile.ZipInfo(name)
                entry.create_system = 3
                mode = 0o755 if name == COMMAND else 0o644
                entry.external_attr = (stat.S_IFREG | mode) << 16
                entry.compress_type = zipfile.ZIP_DEFLATED
                with source.open(origin) as src, archive.open(entry, "w") as dst:
                    shutil.copyfileobj(src, dst)
        with zipfile.ZipFile(path) as archive, zipfile.ZipFile(wheel) as source:
            for name, origin in members.items():
                with source.open(origin) as src, archive.open(name) as dst:
                    while True:
                        block = src.read(65536)
                        if block != dst.read(65536):
                            raise ValueError("Changed file in the standalone package")
                        if not block:
                            break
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
