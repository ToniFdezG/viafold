"""Build a local wheel, normalize local SBOM IDs and verify the installed payload."""

import argparse
import base64
import csv
import hashlib
import io
import json
import os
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


def example_entries(source: zipfile.ZipFile) -> dict[str, str]:
    """Refuse an incomplete, modified or unexpected example payload."""
    prefix = "viafold/_example_data/"
    members = {target: prefix + name for target, name in EXAMPLE.items()}
    if sorted(x for x in source.namelist() if x.startswith(prefix)) != sorted(
        members.values()
    ):
        raise ValueError("Unexpected example files")
    references = {
        "grid.osm.pbf": ROOT / "tests/fixtures/grid.osm.pbf",
        "fixture.zip": ROOT / "tests/fixtures/fixture.zip",
        "transfer.ndjson": ROOT / "examples/transfer.ndjson",
    }
    for target, member in members.items():
        name = EXAMPLE[target]
        original = references.get(name, ROOT / "python" / member)
        if source.read(member) != original.read_bytes():
            raise ValueError(f"Incorrect packaged example file {name}")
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
        ["uv", "build", "--wheel", "--python", sys.executable, "--out-dir", folder],
        cwd=ROOT,
        env=env,
        check=True,
    )
    (wheel,) = folder.glob("*.whl")
    return wheel


def digest(data: bytes) -> str:
    return (
        "sha256="
        + base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    )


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


def package(wheel: Path, folder: Path) -> Path:
    """Keep the original notice files, SBOM graph and executable permissions."""
    target = folder / wheel.name
    with zipfile.ZipFile(wheel) as source, zipfile.ZipFile(target, "x") as archive:
        names = source.namelist()
        if len(set(names)) != len(names):
            raise ValueError("Duplicate wheel entries")
        (record,) = (name for name in names if name.endswith(".dist-info/RECORD"))
        (sbom,) = (
            name for name in names if name.endswith("/sboms/viafold.cyclonedx.json")
        )
        prefix = record.removesuffix("RECORD")
        metadata = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))
        headers = BytesHeaderParser().parsebytes(source.read(prefix + "METADATA"))
        notices = metadata["project"]["license-files"]
        if headers.get_all("License-Expression") != [metadata["project"]["license"]]:
            raise ValueError(
                "Wheel terms differ from the reviewed distribution manifest"
            )
        if sorted(headers.get_all("License-File", [])) != sorted(notices):
            raise ValueError("Wheel license file declarations differ from the manifest")
        for path in notices:
            if source.read(prefix + "licenses/" + path) != (ROOT / path).read_bytes():
                raise ValueError("Missing or modified notice")
        expected = {
            f"viafold/{item.name}" for item in (ROOT / "python/viafold").glob("*.py")
        }
        if not (expected | {"viafold/py.typed"}) <= set(names):
            raise ValueError("Missing Python module or type marker")
        example_entries(source)
        check_cli(source, windows=os.name == "nt")
        table = io.StringIO(newline="")
        writer = csv.writer(table, lineterminator="\n")
        for entry in source.infolist():
            name = entry.filename
            if name == record:
                continue
            data = source.read(name)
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
