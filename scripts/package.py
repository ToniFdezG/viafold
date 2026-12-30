"""Build a local wheel, normalize local SBOM IDs and verify the installed payload."""

import argparse
import base64
import csv
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
import zipfile
from email.parser import BytesHeaderParser
from pathlib import Path

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_notices
from release_metadata import Release, classifiers

ROOT = Path(__file__).resolve().parents[1]
CARGO = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")).resolve()


# Archive paths map to a fixed set of resources inside the wheel. Both
# formats carry the same example and the command needs no source checkout.
EXAMPLE = {
    "README.txt": "README.txt",
    "example/NOTICE.txt": "NOTICE.txt",
    "example/input/fixture.zip": "fixture.zip",
    "example/input/grid.osm.pbf": "grid.osm.pbf",
    "example/transfer.ndjson": "transfer.ndjson",
}


def verify_files(archive: zipfile.ZipFile, files: dict[str, Path], kind: str) -> None:
    """Compare packaged bytes to the checkout, independently of archive hashes."""
    for member, path in files.items():
        try:
            entry = archive.getinfo(member)
        except KeyError as exc:
            raise ValueError(f"Missing {kind} file {member}") from exc
        if (
            entry.file_size != path.stat().st_size
            or archive.read(entry) != path.read_bytes()
        ):
            raise ValueError(f"Incorrect {kind} file {member}")


def binding_entries(source: zipfile.ZipFile) -> set[str]:
    """Compare included Python modules and the typing marker to their sources."""
    folder = ROOT / "python/viafold"
    files = {
        f"viafold/{path.name}": path
        for path in [*folder.glob("*.py"), folder / "py.typed"]
    }
    verify_files(source, files, "Python")
    return set(files)


def notice_entries(
    source: zipfile.ZipFile, notices: list[str], prefix: str = ""
) -> dict[str, str]:
    """Notice paths are relative to the license directory in a wheel or the ZIP root."""
    members = {name: prefix + name for name in notices}
    if prefix and {
        name for name in source.namelist() if name.startswith(prefix)
    } != set(members.values()):
        raise ValueError("Wheel notices do not match the reviewed manifest")
    verify_files(
        source, {member: ROOT / name for name, member in members.items()}, "notice"
    )
    return members


def example_entries(
    source: zipfile.ZipFile, *, standalone: bool = False
) -> dict[str, str]:
    """Refuse an incomplete, modified or unexpected example payload."""
    prefix = "viafold/_example_data/"
    members = {
        target: target if standalone else prefix + name
        for target, name in EXAMPLE.items()
    }
    if not standalone and sorted(
        x for x in source.namelist() if x.startswith(prefix)
    ) != sorted(members.values()):
        raise ValueError("Unexpected example files")
    references = {
        "grid.osm.pbf": ROOT / "tests/fixtures/grid.osm.pbf",
        "fixture.zip": ROOT / "tests/fixtures/fixture.zip",
        "transfer.ndjson": ROOT / "examples/transfer.ndjson",
    }
    files = {
        members[target]: references.get(name, ROOT / "python" / prefix / name)
        for target, name in EXAMPLE.items()
    }
    verify_files(source, files, "example")
    return members


def build(folder: Path) -> Path:
    """Remap compiler paths before linking, including diagnostics in panic strings."""
    env = os.environ.copy()
    if "RUSTFLAGS" in env or "CARGO_ENCODED_RUSTFLAGS" in env:
        raise SystemExit("Unset custom Rust flags before creating a distribution build")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(
        f"--remap-path-prefix={path}={to}"
        for path, to in [
            (CARGO, "/cargo"),
            (ROOT, "/viafold"),
            (Path.home(), "/builder"),
        ]
    )
    subprocess.run(
        [
            "uv",
            "build",
            "--wheel",
            "--python",
            sys.executable,
            "--out-dir",
            folder,
            # Maturin 1.17.1 defaults to --compatibility off in its PEP 517
            # backend. Require an audited platform without bundling extra libraries.
            "--config-setting",
            "maturin.build-args=--compatibility=pypi --auditwheel=check",
        ],
        cwd=ROOT,
        env=env,
        check=True,
    )
    (wheel,) = folder.glob("*.whl")
    return wheel


def identity(filename: str) -> tuple[str, str]:
    match = re.fullmatch(
        r"viafold-([0-9][A-Za-z0-9.+_]*)-py3-none-([A-Za-z0-9_.]+)\.whl", filename
    )
    if not match:
        raise ValueError("Expected a versioned Viafold platform wheel")
    return match[1], match[2]


def distribution(source: zipfile.ZipFile, filename: str) -> tuple[str, str]:
    """Cross-check the native wheel name, metadata and every platform tag."""
    version, platform = identity(filename)
    prefix = f"viafold-{version}.dist-info/"
    metadata = BytesHeaderParser().parsebytes(source.read(prefix + "METADATA"))
    tags = BytesHeaderParser().parsebytes(source.read(prefix + "WHEEL"))
    if metadata.get_all("Name") != ["viafold"] or metadata.get_all("Version") != [
        version
    ]:
        raise ValueError("The package name or version differs from the wheel")
    platforms = platform.split(".")
    if len(set(platforms)) != len(platforms) or any(
        not part or part == "any" or part.startswith("linux_") for part in platforms
    ):
        raise ValueError("Expected an audited native platform")
    if sorted(tags.get_all("Tag", [])) != sorted(
        "py3-none-" + part for part in platforms
    ):
        raise ValueError("The platform tags differ from the wheel name")
    return version, platform


def digest(data: bytes) -> str:
    return (
        "sha256="
        + base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    )


def command_name(platform: str) -> str:
    """Choose the command from the wheel tag even during off-host inspection."""
    return "viafold.exe" if platform.startswith("win") else "viafold"


def check_cli(source: zipfile.ZipFile, *, windows: bool) -> None:
    """Check the native command name and executable marker for this platform."""
    scripts = [
        name
        for name in source.namelist()
        if name.endswith((".data/scripts/viafold", ".data/scripts/viafold.exe"))
    ]
    suffix = "viafold.exe" if windows else "viafold"
    if len(scripts) != 1 or not scripts[0].endswith(f"/{suffix}"):
        raise ValueError("Expected one native Viafold command for this platform")
    script = scripts[0]
    if windows:
        with source.open(script) as binary:
            if binary.read(2) != b"MZ":
                raise ValueError("Missing Windows executable header")
    elif not (source.getinfo(script).external_attr >> 16) & 0o111:
        raise ValueError("Missing executable permission")


def reviewed_members(
    source: zipfile.ZipFile, filename: str, *, release: Release | None = None
) -> tuple[str, str]:
    """Check the wheel against source before normalization or a local test install."""
    version, platform = distribution(source, filename)
    names = source.namelist()
    if len(set(names)) != len(names):
        raise ValueError("Duplicate wheel entries")
    prefix = f"viafold-{version}.dist-info/"
    record = prefix + "RECORD"
    sbom = prefix + "sboms/viafold.cyclonedx.json"
    metadata = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))
    headers = BytesHeaderParser().parsebytes(source.read(prefix + "METADATA"))
    expected_classifiers = classifiers(metadata["project"]["classifiers"], release)
    if sorted(headers.get_all("Classifier", [])) != sorted(expected_classifiers):
        raise ValueError("Unexpected classifiers or preview guard")
    if release is not None and version != release.version:
        raise ValueError("Wheel differs from the release version")
    notices = metadata["project"]["license-files"]
    if headers.get_all("License-Expression") != [metadata["project"]["license"]]:
        raise ValueError("Wheel terms differ from the reviewed distribution manifest")
    if sorted(headers.get_all("License-File", [])) != sorted(notices):
        raise ValueError("Wheel license file declarations differ from the manifest")
    expected = binding_entries(source)
    expected.update(example_entries(source).values())
    expected.update(notice_entries(source, notices, prefix + "licenses/").values())
    command = command_name(platform)
    expected.update(
        {
            f"viafold-{version}.data/scripts/{command}",
            prefix + "METADATA",
            prefix + "WHEEL",
            record,
            sbom,
        }
    )
    if expected != set(names):
        raise ValueError("Unexpected or missing wheel files")
    check_cli(source, windows=command == "viafold.exe")
    check_notices.verify_reviewed_inventory(source.read(sbom))
    return record, sbom


def package(wheel: Path, folder: Path, *, release: Release | None = None) -> Path:
    """Keep the original notice files, SBOM graph and executable permissions."""
    target = folder / wheel.name
    with zipfile.ZipFile(wheel) as source, zipfile.ZipFile(target, "x") as archive:
        record, sbom = reviewed_members(source, wheel.name)
        table = io.StringIO(newline="")
        writer = csv.writer(table, lineterminator="\n")
        for entry in source.infolist():
            name = entry.filename
            if name == record:
                continue
            data = source.read(name)
            if release is not None and name.endswith(".dist-info/METADATA"):
                data = release.convert(data)
            if name == sbom:
                # The same replacement applies to both bom-ref and dependsOn.
                data = data.replace(ROOT.as_uri().encode(), b"file:./viafold")
                manifest = json.loads(data)
                check_notices.verify_inventory(
                    manifest, check_notices.expected_inventory()
                )
            for marker in (
                str(ROOT).encode(),
                str(CARGO).encode(),
                str(Path.home()).encode(),
                b"/Users/",
                b"/private/tmp/",
                b"/home/runner/",
            ):
                if marker in data:
                    raise ValueError(f"Local build path found in {name}")
            writer.writerow([name, digest(data), len(data)])
            archive.writestr(entry, data)
        writer.writerow([record, "", ""])
        archive.writestr(source.getinfo(record), table.getvalue().encode())
    verify(target)
    return target


def verify(wheel: Path) -> None:
    with zipfile.ZipFile(wheel) as archive:
        (record,) = (
            name for name in archive.namelist() if name.endswith(".dist-info/RECORD")
        )
        remaining = set(archive.namelist())
        for name, checksum, size in csv.reader(
            io.StringIO(archive.read(record).decode())
        ):
            remaining.remove(name)
            if name != record:
                data = archive.read(name)
                if checksum != digest(data) or size != str(len(data)):
                    raise ValueError(f"Invalid digest or length for {name}")
        if remaining:
            raise ValueError("Missing wheel records")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out-dir", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    output = args.out_dir.resolve()
    output.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output) as temp:
        tmp = Path(temp)
        result = package(build(tmp / "raw"), tmp)
        checksum = hashlib.sha256(result.read_bytes()).hexdigest()
        result.replace(output / result.name)
        print(f"{checksum}  {result.name}")


if __name__ == "__main__":
    main()
