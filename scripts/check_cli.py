"""Run a trusted CLI archive and optionally rehearse a switch and rollback."""

import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_notices
from check_wheel import checksum, consumer_env
from package import EXAMPLE, example_entries, notice_entries
from package_cli import COMMAND, INVENTORY, check_entries, notice_paths


# Only the explicit rollback probe may accept the reviewed file list
# at b5646b3. Never take names to extract directly from a ZIP member.
PREVIOUS_NOTICE_SET = "c64ad8eacce378a79de9c78e3ce09f0cf1b5b888e371e7edee3abc902f3b4c79"


def previous_notices() -> set[str]:
    earlier = {
        name
        for name in notice_paths()
        if not name.startswith("licenses/rust/")
        and name != "licenses/LicenseRef-Viafold-Additional.txt"
        and name != "licenses/population/CC-BY-4.0.txt"
    }
    actual = hashlib.sha256("\n".join(sorted(earlier)).encode()).hexdigest()
    if actual != PREVIOUS_NOTICE_SET:
        raise ValueError("Review the pinned rollback inventory")
    return earlier


def install(path: Path, folder: Path, *, rollback: bool = False) -> Path:
    """Check the sidecar and extract only known files into a fresh directory."""
    expected = f"{checksum(path)}  {path.name}\n"
    if path.with_suffix(".zip.sha256").read_text(encoding="utf-8") != expected:
        raise ValueError("Invalid archive checksum")
    notices = notice_paths()
    names = {COMMAND, INVENTORY, *notices, *EXAMPLE}
    with zipfile.ZipFile(path) as archive:
        actual = sorted(archive.namelist())
        if rollback and actual != sorted(names):
            names = {COMMAND, INVENTORY, *previous_notices()}
        check_entries(archive, names, COMMAND)
        # A previous build has its own notice texts and example revision.
        if not rollback:
            notice_entries(archive, notices)
            example_entries(archive, standalone=True)
            check_notices.verify_reviewed_inventory(archive.read(INVENTORY))
        folder.mkdir()
        for name in sorted(names):
            target = folder / name
            target.parent.mkdir(exist_ok=True, parents=True)
            with archive.open(name) as source, target.open("xb") as output:
                shutil.copyfileobj(source, output)
    command = folder / COMMAND
    command.chmod(0o755)
    return command


def verify_results(output: bytes) -> None:
    first, second, end, departure, deadline = [
        json.loads(line) for line in output.splitlines()
    ]
    for row, at, minutes in [(first, 28500, [15, 35]), (second, 28800, [None, None])]:
        if (row["type"], row["departure_s"], row["minutes"]) != ("row", at, minutes):
            raise RuntimeError("Unexpected matrix output")
    if end != {"type": "end", "rows": 2}:
        raise RuntimeError("Missing or incorrect stream terminator")
    for route, start in [(departure, 28500), (deadline, 28738)]:
        trip = route["candidate"]
        if (
            route["type"] != "route"
            or trip["departure_s"] != start
            or trip["arrival_s"] != 30601
            or trip["estimated"] is not False
        ):
            raise RuntimeError("Unexpected transfer result")


def first_use(
    candidate: Path, folder: Path, env: dict[str, str], version: str
) -> bytes:
    """Ask for help and run the offline example without files or external programs."""
    manual = f"/blob/v{version}/docs/".encode()
    empty = folder / "first use"
    empty.mkdir()
    for name in ("demo", "validate", "build", "stream", "export", "serve"):
        for flag in ("--help", "-h"):
            help_text = subprocess.check_output(
                [candidate, name, flag], cwd=empty, env=env, input=b"", timeout=10
            )
            if (
                f"viafold {name}".encode() not in help_text
                or b"viafold demo" not in help_text
                or manual not in help_text
            ):
                raise RuntimeError("Missing usage, example or versioned guide")
    demo = subprocess.check_output(
        [candidate, "demo"], cwd=empty, env=env, input=b"", timeout=30
    )
    verify_results(demo)
    if any(empty.iterdir()):
        raise RuntimeError("First use left files in the working directory")
    return demo


def check(archive: Path, previous: Path | None) -> None:
    with tempfile.TemporaryDirectory(prefix="viafold cli ") as tmp:
        folder = Path(tmp).resolve()
        graph = folder / "demo.viafold"
        env = consumer_env(folder)
        candidate = install(archive, folder / "candidate")
        example = candidate.parent / "example"
        source = example / "input"
        query = (example / "transfer.ndjson").read_bytes()
        steps = [(archive, candidate)]
        if previous:
            prior = install(previous, folder / "previous", rollback=True)
            if checksum(prior) == checksum(candidate):
                raise ValueError("Use archives with different commands")
            steps = [(previous, prior), *steps, (previous, prior)]

        def run(exe: Path, *args: str, data: bytes = b"") -> bytes:
            return subprocess.check_output(
                [exe, *args], input=data, env=env, cwd=folder, timeout=60
            )

        demo = first_use(candidate, folder, env, archive.name.split("-")[1])
        original = None
        for path, command in steps:
            version = path.name.split("-")[1]
            if run(command, "--version").decode().strip() != f"viafold {version}":
                raise RuntimeError("Unexpected executable version")
            if original is None:
                run(command, "build", str(source), graph.name)
                original = checksum(graph)
            result = run(command, "stream", graph.name, data=query)
            verify_results(result)
            if command == candidate and demo != result:
                raise RuntimeError("Demo differs from the bundled example")
            if checksum(graph) != original:
                raise RuntimeError("A query modified the saved graph")
    print("Verified the installed CLI and its bundled example with an empty PATH.")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--previous", type=Path)
    args = parser.parse_args()
    check(args.archive, args.previous)


if __name__ == "__main__":
    main()
