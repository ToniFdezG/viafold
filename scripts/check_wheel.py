"""Install a local Viafold wheel offline, with no toolchain on PATH.

Run from a checkout. Only wheels, synthetic fixtures, the public
example and the installation probes enter the consumer directory.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from importlib.metadata import version
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from release_metadata import Release

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = os.name == "nt"
CLI = "viafold.exe" if WINDOWS else "viafold"
PYTHON = Path("Scripts/python.exe" if WINDOWS else "bin/python")
EXPECTED = ["[15, 35]", "[null, null]", "28738 30601 False"]
PREVIEW_INSTALL = """\
if [ ! -f pyproject.toml ]; then
  uv init --bare --offline
fi
uv add --offline ./dist/*.whl
"""


def checksum(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_bindings(package: Path, wheel: Path) -> None:
    """Catch obsolete modules even when two previews have the same version."""
    installed = {
        file.relative_to(package.parent).as_posix(): file.read_bytes()
        for file in package.rglob("*")
        if file.is_file() and "__pycache__" not in file.relative_to(package).parts
    }
    with zipfile.ZipFile(wheel) as archive:
        expected = {
            name: archive.read(name)
            for name in archive.namelist()
            if name.startswith("viafold/") and not name.endswith("/")
        }
    if installed != expected:
        raise RuntimeError("Installed modules or data files differ from the wheel")


def project_page(wheel: Path, *, release: Release | None = None) -> str:
    """Only run examples whose full Markdown matches this reviewed checkout."""
    with zipfile.ZipFile(wheel) as package:
        (name,) = (n for n in package.namelist() if n.endswith(".dist-info/METADATA"))
        metadata = package.read(name).decode("utf-8").replace("\r\n", "\n")
    page = metadata.partition("\n\n")[2].rstrip("\n") + "\n"
    expected = (ROOT / "python/PYPI.md").read_text(encoding="utf-8")
    if release:
        expected = release.page(expected)
    if page != expected:
        raise ValueError("The wheel description differs from python/PYPI.md")
    return page


def code_blocks(page: str) -> list[tuple[str, str]]:
    return re.findall(r"^```(\w+)\n(.*?)^```$", page, re.MULTILINE | re.DOTALL)


def demonstration(
    page: str, *, release: Release | None = None
) -> list[tuple[str, str]]:
    blocks = code_blocks(page)
    languages = [lang for lang, _ in blocks]
    if languages != ["sh", "python", "text", "python", "text", "python"]:
        raise ValueError(
            "Expected install command, two examples with output and local build"
        )
    if release and blocks[0][1] != release.install:
        raise ValueError("Expected the pinned distribution install command")
    if not release and blocks[0][1] != PREVIEW_INSTALL:
        raise ValueError("Expected guarded initialization and offline installation")
    return blocks


def run_block(
    code: str,
    expected: str,
    work: Path,
    *,
    python: Path = Path(sys.executable),
    env: dict[str, str] | None = None,
) -> None:
    """Run the exact block in a fresh interpreter, rejecting Python socket use."""
    guard = """\
import sys
def offline(event, args):
    if event.startswith("socket."):
        raise RuntimeError("network access in the project example")
sys.addaudithook(offline)
"""
    result = subprocess.run(
        [python, "-IB", "-c", guard + code],
        cwd=work,
        env=env,
        text=True,
        capture_output=True,
        timeout=30,
    )
    if result.returncode:
        raise ValueError(f"Example failed: {result.stderr}")
    if result.stdout != expected:
        raise ValueError("Example output differs from the documented result")


def skill_examples(page: str, count: int) -> list[tuple[str, str]]:
    """Keep the examples executable and pair each one with its exact output."""
    blocks = code_blocks(page)
    if [lang for lang, _ in blocks] != ["python", "text"] * count:
        raise ValueError("Expected Python examples with matching output")
    return [(blocks[i][1], blocks[i + 1][1]) for i in range(0, len(blocks), 2)]


def check_skill_examples(wheel: Path, python: Path, env: dict[str, str]) -> None:
    """Run the skill outside the checkout using only the installed package and data."""
    skill = ROOT / "skills/viafold"
    for path, count in [
        ("SKILL.md", 1),
        ("references/analysis.md", 1),
        ("references/local-data.md", 2),
    ]:
        page = (skill / path).read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            if path == "references/local-data.md":
                source = folder / "input"
                source.mkdir()
                with zipfile.ZipFile(wheel) as package:
                    for name in ("grid.osm.pbf", "fixture.zip"):
                        (source / name).write_bytes(
                            package.read("viafold/_example_data/" + name)
                        )
            for code, expected in skill_examples(page, count):
                run_block(code, expected, folder, python=python, env=env)


def check_examples(
    page: str, python: Path, env: dict[str, str], *, release: Release | None = None
) -> None:
    """Exercise the standalone example, the same session and the local-data path."""
    _, first, result, closure, counts, local = demonstration(page, release=release)
    with tempfile.TemporaryDirectory() as work:
        folder = Path(work)
        run_block(first[1], result[1], folder, python=python, env=env)
        run_block(
            first[1] + "\n" + closure[1],
            result[1] + counts[1],
            folder,
            python=python,
            env=env,
        )
        if any(folder.iterdir()):
            raise RuntimeError("The example wrote to the working directory")
        source = folder / "input"
        source.mkdir()
        fixtures = ROOT / "tests/fixtures"
        shutil.copyfile(fixtures / "grid.osm.pbf", source / "grid.osm.pbf")
        shutil.copyfile(fixtures / "fixture.zip", source / "service.zip")
        run_block(local[1], "Linked stops 3 of 3\n", folder, python=python, env=env)


def probe(expected: str, wheel: Path) -> None:
    """Run only with the new interpreter inside the disposable project."""
    import viafold

    if any(shutil.which(name) for name in ("cargo", "rustc", "viafold")):
        raise RuntimeError("Unexpected executable on the consumer PATH")
    prefix = Path(".venv").resolve(strict=True)
    binary = viafold.executable()
    if not all(
        path.resolve().is_relative_to(prefix)
        for path in (Path(sys.prefix), Path(viafold.__file__), binary)
    ):
        raise RuntimeError("The consumer did not use its isolated installation")
    check_bindings(Path(viafold.__file__).parent, wheel)
    if checksum(binary) != expected:
        raise RuntimeError("The bundled executable does not match the wheel")
    actual = subprocess.check_output([binary, "--version"], text=True, timeout=15)
    if actual.strip() != f"viafold {version('viafold')}":
        raise RuntimeError("The Python and executable versions differ")

    graph = Path("saved.viafold")
    if not graph.exists():
        viafold.build("input", graph)
    with viafold.Network(graph) as network:
        collection = network.reach(
            date=20260715, at_s=28500, origin=(-77.05, 38.9), cutoffs=[10, 40], zoom=12
        )["collection"]
        if collection["type"] != "FeatureCollection" or [
            (feature["properties"]["cutoff_minutes"], feature["geometry"]["type"])
            for feature in collection["features"]
        ] != [(40, "MultiPolygon"), (10, "MultiPolygon")]:
            raise RuntimeError("Unexpected isochrones")
    output = subprocess.check_output(
        [sys.executable, "-IB", "transfer.py", graph], text=True, timeout=30
    )
    if output.splitlines() != EXPECTED:
        raise RuntimeError("Unexpected transfer or matrix result")


def consumer_env(folder: Path) -> dict[str, str]:
    """Keep OS settings while removing the caller's tool and Python overrides."""
    env = {
        key: value
        for key, value in os.environ.items()
        if not key.upper().startswith(("UV_", "PYTHON", "RUST", "CARGO", "VIRTUAL_ENV"))
    }
    empty = folder / "empty"
    empty.mkdir()
    env["PATH"] = str(empty)
    return env


def add_to_project(
    uv: str,
    folder: Path,
    env: dict[str, str],
    local: Path,
    *,
    release: Release | None = None,
) -> None:
    """Exercise the documented uv commands without a shell or parent workspace."""

    def run(*args: str) -> None:
        subprocess.run(
            [
                uv,
                *args,
                "--offline",
                "--quiet",
                "--no-cache",
                "--no-config",
                "--no-python-downloads",
                "--python",
                sys.executable,
            ],
            env=env,
            cwd=folder,
            check=True,
            timeout=60,
        )

    if not (folder / "pyproject.toml").is_file():
        run("init", "--bare", "--no-workspace")
    package = ["./" + local.relative_to(folder).as_posix()]
    if release:
        package = [f"viafold=={release.version}", "--find-links", "./dist"]
    run(
        "add",
        *package,
        "--no-index",
        "--no-build",
        "--no-install-project",
        "--reinstall-package",
        "viafold",
    )


def command_digest(path: Path) -> str:
    """Hash the one bundled command without extracting an untrusted path."""
    with zipfile.ZipFile(path) as package:
        if path.suffix == ".whl":
            (name,) = (
                n for n in package.namelist() if n.endswith(f".data/scripts/{CLI}")
            )
        else:
            (name,) = (n for n in package.namelist() if n == CLI)
        digest = hashlib.sha256()
        with package.open(name) as stream:
            while chunk := stream.read(65536):
                digest.update(chunk)
    return digest.hexdigest()


def install(
    uv: str,
    folder: Path,
    env: dict[str, str],
    wheel: Path,
    *,
    page: str | None = None,
    release: Release | None = None,
) -> str:
    # Preview builds may share their version and filename. Keep each
    # wheel at a distinct source URL so uv can check its locked hash.
    digest = checksum(wheel)
    local = folder / (digest if page is None else "dist") / wheel.name
    local.parent.mkdir(exist_ok=True)
    if not local.exists():
        shutil.copyfile(wheel, local)
    if checksum(local) != digest:
        raise RuntimeError("The wheel changed during the copy")
    expected = command_digest(local)
    # A rollback may switch two local builds that share their version.
    # Exercise name-based resolution on the clean install only.
    clean = not (folder / "pyproject.toml").exists()
    add_to_project(uv, folder, env, local, release=release if clean else None)
    subprocess.run(
        [
            folder / ".venv" / PYTHON,
            "-IB",
            "check_wheel.py",
            "--probe",
            expected,
            local,
        ],
        env=env,
        cwd=folder,
        check=True,
        timeout=60,
    )
    if page is not None:
        check_examples(page, folder / ".venv" / PYTHON, env, release=release)
        check_skill_examples(local, folder / ".venv" / PYTHON, env)
    return expected


def keep_command(folder: Path, name: str, expected: str) -> Path:
    """Keep the original bytes available while replacing the environment."""
    command = folder / name / CLI
    command.parent.mkdir()
    shutil.copy2(folder / ".venv" / PYTHON.parent / CLI, command)
    if checksum(command) != expected:
        raise RuntimeError("The saved command differs from its wheel")
    return command


def compare_clients(
    folder: Path, env: dict[str, str], other: Path, digest: str
) -> None:
    """Run the active client against both engines and both saved graphs."""
    for name in ("saved.viafold", "candidate.viafold"):
        subprocess.run(
            [
                folder / ".venv" / PYTHON,
                "-IB",
                "check_compatibility.py",
                name,
                "transfer.ndjson",
                other,
                digest,
            ],
            cwd=folder,
            env=env,
            check=True,
            timeout=60,
        )


def check(
    wheel: Path, previous: Path | None, *, release: Release | None = None
) -> None:
    # The isolated --probe copy runs without any checkout modules.
    from package import reviewed_members, verify

    verify(wheel)
    with zipfile.ZipFile(wheel) as archive:
        reviewed_members(archive, wheel.name, release=release)
    page = project_page(wheel, release=release)
    uv = shutil.which("uv")
    if not uv:
        raise RuntimeError("uv is required to exercise the offline install")
    with tempfile.TemporaryDirectory(prefix="viafold consumer ") as tmp:
        folder = Path(tmp).resolve() / "trips"
        folder.mkdir()
        source = folder / "input"
        source.mkdir()
        for fixture in ("grid.osm.pbf", "fixture.zip"):
            shutil.copyfile(ROOT / "tests/fixtures" / fixture, source / fixture)
        shutil.copyfile(ROOT / "examples/transfer.py", folder / "transfer.py")
        shutil.copyfile(__file__, folder / "check_wheel.py")
        env = consumer_env(folder)
        graph = folder / "saved.viafold"
        if previous is None:
            install(uv, folder, env, wheel, page=page, release=release)
            print("Offline consumer install and synthetic results verified.")
            return

        shutil.copyfile(
            ROOT / "scripts/check_compatibility.py", folder / "check_compatibility.py"
        )
        shutil.copyfile(ROOT / "examples/transfer.ndjson", folder / "transfer.ndjson")
        original = install(uv, folder, env, previous)
        prior = keep_command(folder, "previous command", original)
        before = checksum(graph)
        current = install(uv, folder, env, wheel, page=page, release=release)
        if current == original:
            raise RuntimeError("Use two wheels with different executables")
        if checksum(graph) != before:
            raise RuntimeError("The upgrade modified the saved graph")
        candidate = keep_command(folder, "new command", current)
        subprocess.run(
            [candidate, "build", "input", "candidate.viafold"],
            cwd=folder,
            env=env,
            check=True,
            timeout=60,
        )
        compare_clients(folder, env, prior, original)
        if install(uv, folder, env, previous) != original or checksum(graph) != before:
            raise RuntimeError("Rollback failed to restore the previous installation")
        compare_clients(folder, env, candidate, current)
        print("Offline replacement, graph reuse and rollback verified.")


def main() -> None:
    if len(sys.argv) == 4 and sys.argv[1] == "--probe":
        probe(sys.argv[2], Path(sys.argv[3]))
        return
    if sys.flags.isolated:
        sys.path.insert(0, str(Path(__file__).resolve().parent))
    from release_metadata import Release

    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("wheel", type=Path)
    parser.add_argument("--distribution-revision", type=Release, metavar="COMMIT")
    parser.add_argument(
        "--previous", type=Path, help="Compatible earlier platform wheel"
    )
    args = parser.parse_args()
    check(args.wheel, args.previous, release=args.distribution_revision)


if __name__ == "__main__":
    main()
