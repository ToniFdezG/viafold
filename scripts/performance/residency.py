"""Sample the CLI's Linux resident pages in separate, untimed replays."""

from collections.abc import Iterable
import os
from pathlib import Path
from statistics import median
import tempfile
from typing import NamedTuple

from . import runner, sample, stream, workloads


class Footprint(NamedTuple):
    resident: int
    executable: int
    anonymous: int
    dirty: int


def parse(lines: Iterable[bytes], image: tuple[int, int, int]) -> Footprint:
    """Identify executable mappings by device and inode. Paths can contain spaces."""
    totals = {b"Rss:": 0, b"Anonymous:": 0, b"Private_Dirty:": 0}
    maps = 0
    fields: set[bytes] = set()
    executable = 0
    matched = False
    for line in lines:
        parts = line.split(maxsplit=5)
        if not parts:
            continue
        key = parts[0]
        if b"-" in key:
            if len(parts) < 5 or fields:
                raise ValueError("Incomplete memory map")
            major, minor = parts[3].split(b":")
            matched = (int(major, 16), int(minor, 16), int(parts[4])) == image
            maps += 1
            fields = set(totals)
        elif key in totals:
            if (
                key not in fields
                or len(parts) != 3
                or parts[2] != b"kB"
                or not parts[1].isdigit()
            ):
                raise ValueError("Malformed resident size")
            fields.remove(key)
            amount = int(parts[1])
            totals[key] += amount
            if matched and key == b"Rss:":
                executable += amount
    if not maps or fields or not executable:
        raise ValueError("No complete executable sample")
    return Footprint(
        totals[b"Rss:"], executable, totals[b"Anonymous:"], totals[b"Private_Dirty:"]
    )


def capture(monitor: int, binary: Path) -> Footprint:
    """Read only our live executable, the single child of the GNU time launcher."""
    task = Path(f"/proc/{monitor}/task/{monitor}")
    (raw,) = (task / "children").read_bytes().split()
    child = int(raw)
    proc = Path(f"/proc/{child}")
    if os.getpgid(child) != monitor or not (proc / "exe").samefile(binary):
        raise ValueError("Cannot identify the measured process")
    stat = binary.stat()
    identity = os.major(stat.st_dev), os.minor(stat.st_dev), stat.st_ino
    with (proc / "smaps").open("rb") as f:
        return parse(f, identity)


def observe(binary: Path, graph: Path, queries: list[bytes]) -> str:
    answers = workloads.reference(binary, graph, queries)
    snapshots: list[Footprint] = []

    def collect(monitor: int) -> None:
        snapshots.append(capture(monitor, binary))

    peaks = []
    for _ in range(sample.REPEATS):
        metrics = stream.measure(
            binary, graph, queries, answers, sample.PASSES, after_replay=collect
        )
        peaks.append(metrics["stream_peak_rss_mib"] * 1024)
    if len(snapshots) != len(peaks):
        raise ValueError("Incomplete memory sample")
    columns = [median(peaks), *(median(v) for v in zip(*snapshots, strict=True))]
    return " | ".join(f"{n:g}" for n in columns)


def summary(binaries: dict[str, Path]) -> str:
    """Return only aggregate sizes for the workflow, outside the measured series."""
    lines = [
        "",
        "### Linux CLI memory in separate replays (KiB)",
        "",
        f"Median of {sample.REPEATS} fresh launches. Peak includes shutdown. Remaining columns sample the last reply before shutdown.",
        "Executable, anonymous and privately dirtied pages can overlap. Do not sum the columns.",
        "",
        "| Service | Query | Build | Peak | Resident | Executable | Anonymous | Private dirty |",
        "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    with tempfile.TemporaryDirectory() as work:
        for service in workloads.SERVICES:
            source = Path(work) / service
            workloads.network(source, service)
            for role in ("release", "previous", "current"):
                binary = binaries[role]
                graph = Path(work) / f"{service}-{role}.viafold"
                try:
                    sample.build(binary, source, graph)
                except runner.FAILURES:
                    lines.append(
                        f"| {service} | all | {role} | unavailable | — | — | — | — |"
                    )
                    continue
                for operation in workloads.OPERATIONS:
                    try:
                        data = observe(binary, graph, workloads.requests(operation))
                    except runner.FAILURES:
                        data = "unavailable | — | — | — | —"
                    lines.append(f"| {service} | {operation} | {role} | {data} |")
    return "\n".join(lines) + "\n"
