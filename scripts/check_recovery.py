"""Rehearse release recovery from verified local files, with no registry writes."""

import argparse
from itertools import combinations
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
from typing import Any
from zipfile import ZipFile

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_first_use import PROVENANCE, RELEASE
from check_published import release_files
from check_wheel import checksum, consumer_env

Digests = dict[str, str]


def unique_keys(items: list[tuple[str, Any]]) -> dict[str, Any]:
    value = dict(items)
    if len(value) != len(items):
        raise ValueError("Duplicate key in the PyPI inventory")
    return value


def inventory(record: bytes, approved: Digests) -> Digests:
    """Check a snapshot of the PyPI version endpoint against the GitHub record."""
    data = json.loads(record, object_pairs_hook=unique_keys)
    if (
        not isinstance(data, dict)
        or not isinstance(data.get("info"), dict)
        or data["info"].get("name") != "viafold"
        or data["info"].get("version") != RELEASE.version
        or data["info"].get("yanked") is not False
        or not isinstance(data.get("urls"), list)
    ):
        raise ValueError("Expected the pinned, available Viafold release")
    found: Digests = {}
    for entry in data["urls"]:
        if not isinstance(entry, dict):
            raise ValueError("Invalid PyPI file")
        name = entry.get("filename")
        if (
            not isinstance(name, str)
            or name in found
            or name not in approved
            or entry.get("packagetype") != "bdist_wheel"
            or entry.get("yanked") is not False
            or not isinstance(entry.get("digests"), dict)
            or entry["digests"].get("sha256") != approved[name]
        ):
            raise ValueError("Unexpected, duplicate, withdrawn or changed distribution")
        found[name] = approved[name]
    return found


def originals(folder: Path, expected: Digests) -> None:
    if (
        folder.is_symlink()
        or not folder.is_dir()
        or {p.name for p in folder.iterdir()} != expected.keys()
    ):
        raise ValueError("Unexpected recovery files")
    for name, digest in expected.items():
        path = folder / name
        if path.is_symlink() or not path.is_file() or checksum(path) != digest:
            raise ValueError("Missing or changed recovery file")


def stage_missing(
    folder: Path, approved: Digests, visible: Digests, destination: Path
) -> None:
    """Create one disposable copy of just the missing original bytes."""
    if destination.exists() or destination.is_symlink():
        raise FileExistsError("Choose a new rehearsal directory")
    if not visible.items() <= approved.items():
        raise ValueError("Published files conflict with the approved inventory")
    originals(folder, approved)
    missing = {k: v for k, v in approved.items() if k not in visible}
    with tempfile.TemporaryDirectory(dir=destination.parent) as temp:
        stage = Path(temp) / "missing"
        stage.mkdir()
        for name in missing:
            shutil.copyfile(folder / name, stage / name)
        originals(stage, missing)
        stage.rename(destination)


def rehearse(assets: Path, wheels: Path, snapshot: Path) -> int:
    approved = release_files(assets, PROVENANCE, RELEASE)
    if inventory(snapshot.read_bytes(), approved) != approved:
        raise ValueError("Start this rehearsal from a complete, verified PyPI snapshot")
    count = 0
    with tempfile.TemporaryDirectory() as work:
        for size in range(len(approved) + 1):
            for names in combinations(approved, size):
                visible = {name: approved[name] for name in names}
                recovered = Path(work) / str(count)
                stage_missing(wheels, approved, visible, recovered)
                retry = {p.name: checksum(p) for p in recovered.iterdir()}
                if visible.keys() & retry.keys() or (visible | retry) != approved:
                    raise ValueError("Recovery would replace or omit a file")
                count += 1
    originals(wheels, approved)
    return count


def write_wheel(directory: Path, version: str) -> Path:
    wheel = directory / f"example_rehearsal-{version}-py3-none-any.whl"
    prefix = f"example_rehearsal-{version}.dist-info/"
    with ZipFile(wheel, "w") as data:
        data.writestr(
            prefix + "METADATA",
            f"Metadata-Version: 2.3\nName: example-rehearsal\nVersion: {version}\n\n",
        )
        data.writestr(
            prefix + "WHEEL",
            "Wheel-Version: 1.0\nGenerator: rehearsal\nRoot-Is-Purelib: true\nTag: py3-none-any\n",
        )
        data.writestr(prefix + "RECORD", "")
    return wheel


def resolve(uv: str, folder: Path, index: Path, requirement: str) -> str:
    folder.mkdir()
    (folder / "pyproject.toml").write_text(
        '[project]\nname = "rehearsal"\nversion = "1"\nrequires-python = ">=3.11"\n'
        f'dependencies = ["example-rehearsal{requirement}"]\n',
        encoding="utf-8",
    )
    subprocess.run(
        [
            uv,
            "lock",
            "--offline",
            "--quiet",
            "--no-cache",
            "--no-config",
            "--no-build",
            "--no-python-downloads",
            "--python",
            sys.executable,
            "--default-index",
            index.as_uri(),
        ],
        env=consumer_env(folder),
        cwd=folder,
        timeout=30,
        check=True,
    )
    lock = tomllib.loads((folder / "uv.lock").read_text(encoding="utf-8"))
    packages = [
        item["version"]
        for item in lock["package"]
        if item["name"] == "example-rehearsal"
    ]
    (version,) = packages
    return str(version)


def withdrawal() -> None:
    uv = shutil.which("uv")
    if not uv:
        raise RuntimeError("uv is required to exercise a synthetic withdrawal")
    with tempfile.TemporaryDirectory() as work:
        root = Path(work).resolve()
        index = root / "simple"
        folder = index / "example-rehearsal"
        folder.mkdir(parents=True)
        good = write_wheel(folder, "1.2.3")
        bad = write_wheel(folder, "1.2.4")
        for label, yanked in (
            ("visible", ""),
            ("withdrawn", ' data-yanked="simulation"'),
        ):
            (folder / "index.html").write_text(
                f'<!doctype html>\n<a href="{good.name}#sha256={checksum(good)}">{good.name}</a>\n'
                f'<a href="{bad.name}#sha256={checksum(bad)}"{yanked}>{bad.name}</a>\n',
                encoding="utf-8",
            )
            choices = {
                ">=1.2.3,<1.3": "1.2.3" if yanked else "1.2.4",
                "==1.2.4": "1.2.4",
                "==1.2.3": "1.2.3",
            }
            for number, (req, expected) in enumerate(choices.items()):
                version = resolve(uv, root / f"{label}-{number}", index, req)
                if version != expected:
                    raise ValueError(f"Unexpected {label} resolution for {req}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("assets", type=Path)
    parser.add_argument("wheels", type=Path)
    parser.add_argument("snapshot", type=Path)
    args = parser.parse_args()
    count = rehearse(args.assets, args.wheels, args.snapshot)
    withdrawal()
    print(
        f"Verified {count} upload states and 6 offline resolutions. No changes to either registry."
    )
