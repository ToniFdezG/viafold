"""Package and test a matching pair of offline Rust preview archives."""

import argparse
from collections.abc import Mapping
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from typing import Any

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_cli import verify_results
from check_wheel import ROOT, checksum, consumer_env
from package_cli import COMMAND, notice_paths

KERNEL = Path("crates/kernel")
PATCH = 'patch.crates-io.viafold-kernel.path="crates/kernel"'


def manifest(path: Path) -> dict[str, Any]:
    with path.open("rb") as stream:
        return tomllib.load(stream)


def check_manifest(data: Mapping[str, Any], name: str, version: str) -> None:
    meta = data["package"]
    if (
        meta["name"] != name
        or meta["version"] != version
        or meta.get("publish") is not False
        or meta.get("license") != "MIT"
    ):
        raise ValueError("Unexpected package identity, license or upload guard")
    if name == "viafold" and data["dependencies"]["viafold-kernel"] != {
        "version": "=" + version
    }:
        raise ValueError("Expected an exact dependency on the matching kernel")


def tracked_files(folder: Path) -> set[str]:
    """Use only tracked source paths selected by the package manifest."""
    include = manifest((ROOT / folder) / "Cargo.toml")["package"]["include"]
    names = subprocess.check_output(
        ["git", "ls-files", "-z", "--", "Cargo.toml", *include], cwd=ROOT / folder
    )
    return {os.fsdecode(name) for name in names.split(b"\0") if name}


def stage(folder: Path, destination: Path) -> set[str]:
    names = tracked_files(folder)
    notices = set(notice_paths()) | {"licenses/SHA256SUMS"}
    for name in sorted(names | notices):
        source = ROOT / (Path() if name in notices else folder) / name
        if not source.is_file() or source.is_symlink():
            raise ValueError("Use regular tracked files for the distribution")
        target = destination / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
    return names | notices


def extract(path: Path, folder: Path, expected: set[str]) -> None:
    """Accept an exact inventory of regular files from this local Cargo run."""
    if any(
        Path(name).anchor or ".." in Path(name).parts or "\\" in name
        for name in expected
    ):
        raise ValueError("Unsafe source path")
    prefix = path.stem + "/"
    with tarfile.open(path, "r:gz") as archive:
        if sorted(archive.getnames()) != sorted(prefix + name for name in expected):
            raise ValueError("Missing, extra or duplicate source entry")
        if not all(item.isfile() for item in archive.getmembers()):
            raise ValueError("Unexpected non-file entry")
        for item in archive.getmembers():
            target = folder / item.name.removeprefix(prefix)
            target.parent.mkdir(parents=True, exist_ok=True)
            data = archive.extractfile(item)
            if data is None:
                raise ValueError("Missing archive data")
            with data, target.open("xb") as output:
                shutil.copyfileobj(data, output)


def verify_sources(source: Path, folder: Path, names: set[str]) -> None:
    if not set(notice_paths()).issubset(names):
        raise ValueError("Missing distribution notice")
    for name in names:
        copy = "Cargo.toml.orig" if name == "Cargo.toml" else name
        if (source / name).read_bytes() != (folder / copy).read_bytes():
            raise ValueError(f"Package changed {name}")


def package(work: Path) -> tuple[Path, list[Path]]:
    """Patch only registry resolution. Both source manifests keep publish disabled."""
    source = work / "source"
    packages = {Path(): "viafold", KERNEL: "viafold-kernel"}
    shutil.copyfile(ROOT / "rust-toolchain.toml", work / "rust-toolchain.toml")
    files = {folder: stage(folder, source / folder) for folder in packages}
    shutil.copyfile(ROOT / "Cargo.lock", source / "Cargo.lock")
    version = manifest(source / "Cargo.toml")["package"]["version"]
    target = work / "build"
    subprocess.run(
        [
            "cargo",
            "package",
            "--locked",
            "--offline",
            "--workspace",
            "--no-verify",
            "--target-dir",
            str(target),
            "--config",
            PATCH,
        ],
        cwd=source,
        check=True,
    )
    extracted = work / "unpacked"
    paths: list[Path] = []
    for folder, name in packages.items():
        path = target / "package" / f"{name}-{version}.crate"
        contents = extracted / folder
        inventory = files[folder] | {"Cargo.lock", "Cargo.toml.orig"}
        extract(path, contents, inventory)
        verify_sources(source / folder, contents, files[folder])
        check_manifest(manifest(contents / "Cargo.toml"), name, version)
        paths.append(path)
    locked = manifest(source / "Cargo.lock")
    kernel = manifest(extracted / KERNEL / "Cargo.lock")
    if manifest(extracted / "Cargo.lock") != locked or any(
        entry not in locked["package"] for entry in kernel["package"]
    ):
        raise ValueError("Unexpected dependency resolution in the package")
    return extracted, paths


def test_archives(root: Path, work: Path) -> None:
    """Build only from the extracted sources and run the installed command."""
    env = {**os.environ, "CARGO_TARGET_DIR": str(work / "build")}

    def cargo(cwd: Path, *args: str) -> None:
        subprocess.run(
            ["cargo", "--locked", "--offline", *args], cwd=cwd, env=env, check=True
        )

    cargo(root / KERNEL, "test")
    cargo(root, "--config", PATCH, "test")
    install = work / "installed"
    cargo(
        root,
        "--config",
        PATCH,
        "install",
        "--debug",
        "--path",
        ".",
        "--root",
        str(install),
    )
    command = install / "bin" / COMMAND
    fixture = work / "input"
    fixture.mkdir()
    for name in ("fixture.zip", "grid.osm.pbf"):
        shutil.copyfile(root / "tests/fixtures" / name, fixture / name)
    graph = work / "demo.viafold"
    consumer = consumer_env(work)
    subprocess.run(
        [command, "build", fixture, graph],
        cwd=work,
        env=consumer,
        check=True,
        timeout=60,
    )
    original = checksum(graph)
    result = subprocess.check_output(
        [command, "stream", graph],
        cwd=work,
        env=consumer,
        input=(root / "examples/transfer.ndjson").read_bytes(),
        timeout=60,
    )
    verify_results(result)
    if original != checksum(graph):
        raise RuntimeError("The installed command modified the graph")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out-dir", type=Path, help="Keep a verified pair in a new directory"
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="viafold crates ") as tmp:
        work = Path(tmp).resolve()
        root, paths = package(work)
        test_archives(root, work)
        if args.out_dir:
            args.out_dir.mkdir()
            for path in paths:
                shutil.copyfile(path, args.out_dir / path.name)
        for path in paths:
            print(checksum(path), path.name)
        print("Checked the paired preview archives and the installed command.")


if __name__ == "__main__":
    main()
