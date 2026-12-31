"""Build the three Git revisions independently and record reproducibility metadata."""

from datetime import datetime, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import tarfile
import tempfile

from compare_http import fingerprint

from . import residency, runner
from .result import Record

ROOT = Path(__file__).resolve().parents[2]


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def revisions(tag: str) -> dict[str, str]:
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise ValueError("use a stable release tag")
    versions = {
        name: git("rev-parse", "--verify", ref + "^{commit}")
        for name, ref in (
            ("current", "HEAD"),
            ("previous", "HEAD^1"),
            ("release", "refs/tags/" + tag),
        )
    }
    git("merge-base", "--is-ancestor", versions["release"], versions["current"])
    return versions


def compile_revision(sha: str, folder: Path) -> tuple[Path, Record]:
    """Use only the committed tree and a new Cargo target per distinct revision."""
    folder.mkdir()
    with tempfile.TemporaryFile() as output:
        subprocess.run(
            ["git", "archive", "--format=tar", sha], cwd=ROOT, stdout=output, check=True
        )
        output.seek(0)
        with tarfile.open(fileobj=output) as source:
            source.extractall(folder, filter="data")
    target = folder / "target"
    rustc = subprocess.check_output(
        ["rustc", "--version"], cwd=folder, text=True
    ).split()[1]
    subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "--bin",
            "viafold",
            "--target-dir",
            str(target),
        ],
        cwd=folder,
        check=True,
    )
    binary = target / "release" / "viafold"
    version = subprocess.check_output(
        [binary, "--version"], cwd=folder, text=True, timeout=10
    ).strip()
    if not re.fullmatch(r"viafold [0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("unexpected binary version")
    return binary, dict(
        commit=sha, version=version.split()[1], rustc=rustc, sha256=fingerprint(binary)
    )


def host() -> Record:
    """Never include node names, paths, network identifiers or arbitrary environment."""
    if platform.system() == "Linux":
        models = re.findall(
            r"^model name\s*:\s*([^\n]+)", Path("/proc/cpuinfo").read_text(), flags=re.M
        )
        model = models[0] if models else platform.machine()
        cpus = (
            len(os.sched_getaffinity(0))
            if hasattr(os, "sched_getaffinity")
            else (os.cpu_count() or 1)
        )
    else:
        model = subprocess.check_output(
            ["sysctl", "-n", "machdep.cpu.brand_string"], text=True
        ).strip()
        cpus = os.cpu_count() or 1
    return dict(
        system=platform.system(),
        kernel=platform.release(),
        arch=platform.machine(),
        cpu=model,
        cpus=cpus,
        memory_mib=os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE") // 2**20,
        python=platform.python_version(),
    )


def series(report: Record) -> str:
    identity = [report["host"], report["suite"], report["builds"]["current"]["rustc"]]
    return sha256(
        json.dumps(identity, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def experiment(
    tag: str, run: int, attempt: int, *, sample_memory: bool = False
) -> tuple[Record, str]:
    versions = revisions(tag)
    with tempfile.TemporaryDirectory() as work:
        builds = {
            sha: compile_revision(sha, Path(work) / sha)
            for sha in dict.fromkeys(versions.values())
        }
        if builds[versions["release"]][1]["version"] != tag[1:]:
            raise ValueError("release does not match the binary")
        binaries = {key: builds[sha][0] for key, sha in versions.items()}
        started = datetime.now(timezone.utc).isoformat(timespec="seconds")
        machine = host()
        samples = runner.measure(binaries)
        report: Record = dict(
            schema=1,
            run=run,
            attempt=attempt,
            tag=tag,
            started=started,
            host=machine,
            builds={key: builds[sha][1] for key, sha in versions.items()},
            **samples,
        )
        report["series"] = series(report)
        # Reuse the builds only after the recorded suite has completed.
        details = (
            residency.summary(binaries)
            if sample_memory and machine["system"] == "Linux"
            else ""
        )
        return report, details
