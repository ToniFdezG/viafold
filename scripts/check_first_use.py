"""Exercise an existing release from native shells and two clean Python environments."""

import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_cli
from check_published import Published, install_wheel, verify_downloads
from check_wheel import CLI, WINDOWS, checksum, consumer_env, run_block
from collect_release import TARGETS

RELEASE = Published("c2ab2f8f34dcde46a8bb3ff0281569eafc223333", "0.1.0")
PROVENANCE = "9c8c6c4f99f0840e5953e74f2b81cb934e672f99036f7c7b56116b74b640db4c"
EXAMPLE = Path(__file__).resolve().parents[1] / "examples/first_matrix.py"
OUTPUT = """\
Minutes to [Transfer, Bravo]
07:55 [15, 35]
08:00 [None, None]
Arrival 2026-07-15T08:30:01-04:00
"""


def native(archive: Path, folder: Path, expected: str) -> None:
    """Extract a digest-verified ZIP without fixing up its permissions."""
    target = folder / "first trip"
    if WINDOWS:
        subprocess.run(
            [
                "powershell.exe",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$ErrorActionPreference = 'Stop'; "
                "Expand-Archive -LiteralPath $env:ARCHIVE -DestinationPath $env:TARGET",
            ],
            env={**os.environ, "ARCHIVE": str(archive), "TARGET": str(target)},
            check=True,
            timeout=90,
        )
        shell = [os.environ["COMSPEC"], "/d", "/s", "/c"]
        build = r"viafold.exe build example\input demo.viafold"
        stream = r"viafold.exe stream demo.viafold < example\transfer.ndjson"
    else:
        subprocess.run(["unzip", "-q", archive, "-d", target], check=True, timeout=60)
        shell = ["/bin/sh", "-c"]
        build = "./viafold build example/input demo.viafold"
        stream = "./viafold stream demo.viafold < example/transfer.ndjson"

    if checksum(target / CLI) != expected:
        raise ValueError("The extracted executable differs from the release")
    readme = (target / "README.txt").read_text(encoding="utf-8")
    if not all(line in readme for line in (build, stream)):
        raise ValueError("Check the shell instructions in the published archive")
    env = consumer_env(folder)
    version = subprocess.check_output(
        [target / CLI, "--version"], env=env, cwd=target, text=True, timeout=10
    )
    if version.strip() != f"viafold {RELEASE.version}":
        raise RuntimeError("Unexpected CLI version")
    subprocess.run([*shell, build], cwd=target, env=env, check=True, timeout=60)
    data = subprocess.check_output([*shell, stream], cwd=target, env=env, timeout=30)
    check_cli.verify_results(data)
    print(f"{shell[0]} returned both rows, the end record and both journeys.")


def notebook(digest: str, wheels: dict[str, str]) -> None:
    """Add plotting and kernel tools only to the disposable CPython 3.13 run."""
    with tempfile.TemporaryDirectory(prefix="viafold notebook ") as tmp:
        work = Path(tmp).resolve()
        install_wheel(work, RELEASE, Path(sys.executable), digest, wheels)
        subprocess.run(
            [
                "uv",
                "run",
                "--no-cache",
                "--no-config",
                "--no-python-downloads",
                "--python",
                sys.executable,
                "--no-build",
                "--frozen",
                "--with",
                "nbclient==0.11.0",
                "--with",
                "ipykernel==7.4.0",
                "--with",
                "matplotlib==3.11.2",
                "python",
                "-IB",
                Path(__file__).with_name("check_notebook.py").resolve(),
                EXAMPLE.with_name("first-trip.ipynb"),
            ],
            cwd=work / "trips",
            env={
                **os.environ,
                "JUPYTER_CONFIG_DIR": str(work / "jupyter"),
                "IPYTHONDIR": str(work / "ipython"),
                "MPLCONFIGDIR": str(work / "matplotlib"),
            },
            check=True,
            timeout=210,
        )


def check(
    folder: Path, host: str, minimum: Path, current: Path, with_notebook: bool
) -> None:
    archive, digest, wheels = verify_downloads(folder, PROVENANCE, host, RELEASE)
    with tempfile.TemporaryDirectory(prefix="viafold zip ") as tmp:
        native(archive, Path(tmp).resolve(), digest)

    code = EXAMPLE.read_text(encoding="utf-8")
    for interpreter, version in ((minimum, "3.11"), (current, "3.15")):
        with tempfile.TemporaryDirectory(prefix="viafold wheel ") as tmp:
            work = Path(tmp).resolve()
            python, env = install_wheel(work, RELEASE, interpreter, digest, wheels)
            actual = subprocess.check_output(
                [
                    python,
                    "-IB",
                    "-c",
                    "import platform; print(platform.python_version())",
                ],
                cwd=work,
                env=env,
                text=True,
                timeout=10,
            ).strip()
            if not actual.startswith(f"{version}."):
                raise ValueError(f"Expected Python {version}")
            run_block(code, OUTPUT, work, python=python, env=env)
            print(f"Verified the first matrix and arrival on Python {actual}.")

    if with_notebook:
        notebook(digest, wheels)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--host", choices=TARGETS, required=True)
    parser.add_argument("--minimum", type=Path, required=True)
    parser.add_argument("--current", type=Path, required=True)
    parser.add_argument("--notebook", action="store_true")
    args = parser.parse_args()
    check(args.folder.resolve(), args.host, args.minimum, args.current, args.notebook)
