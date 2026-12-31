"""Run blocked, alternating pairs on fixed inputs. Compiler time is outside the trial."""

from collections.abc import Callable, Iterator
from hashlib import sha256
import http.client
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from typing import TypeVar

from compare_http import fingerprint

from . import sample, stream, workloads
from .result import BASELINES, Failure, Pairs, Record, Trial, cases

FAILURES = (
    OSError,
    ValueError,
    RuntimeError,
    subprocess.SubprocessError,
    http.client.HTTPException,
)
Batch = dict[str, Trial]
_Result = TypeVar("_Result")


def launch(binary: Path, folder: Path, queries: dict[str, list[bytes]]) -> Batch:
    with TemporaryDirectory() as work:
        try:
            graph = sample.build(binary, folder, Path(work) / "input.viafold")
        except FAILURES:
            return {key: Failure("build") for key in queries}
        batch: Batch = {}
        for key, items in queries.items():
            try:
                expected = workloads.reference(binary, graph.path, items)
                cli = stream.measure(binary, graph.path, items, expected, sample.PASSES)
            except FAILURES:
                batch[key] = Failure("stream")
                continue
            try:
                server = sample.serve(binary, graph, items, expected)
                server.metrics.update(cli)
                batch[key] = server
            except FAILURES:
                batch[key] = Failure("http")
        return batch


def pairs(
    baseline: Path, candidate: Path, repeats: int, run: Callable[[Path], _Result]
) -> Iterator[tuple[_Result, _Result]]:
    """Keep the two launches adjacent and return baseline first in each pair."""
    if repeats < 2 or repeats % 2:
        raise ValueError("use a positive even pair count")
    for i in range(repeats):
        if i % 2:
            later, earlier = run(candidate), run(baseline)
        else:
            earlier, later = run(baseline), run(candidate)
        yield earlier, later


def measure(binaries: dict[str, Path]) -> Record:
    """Only derived fields are public. Keep job output independent of host paths."""
    binary_hashes = {key: fingerprint(path) for key, path in binaries.items()}
    queries = {op: workloads.requests(op) for op in workloads.OPERATIONS}
    suite: Record = {
        "protocol": 2,
        "seed": workloads.SEED,
        "clients": sample.CLIENTS,
        "pairs": sample.REPEATS,
        "requests": workloads.COUNT,
        "passes": sample.PASSES,
        "requests_sha256": {
            op: sha256(b"\n".join(items)).hexdigest() for op, items in queries.items()
        },
        "inputs": {},
    }
    outcomes: Record = {}
    for service in workloads.SERVICES:
        with TemporaryDirectory() as root:
            folder = Path(root) / "input"
            suite["inputs"][service] = workloads.network(folder, service)
            observed: dict[str, dict[str, Pairs]] = {
                op: {key: [] for key in BASELINES} for op in queries
            }
            for key in BASELINES:
                baseline = binaries["current" if key == "control" else key]
                for left, right in pairs(
                    baseline,
                    binaries["current"],
                    sample.REPEATS,
                    lambda binary: launch(binary, folder, queries),
                ):
                    for op in queries:
                        observed[op][key].append((left[op], right[op]))
            actual = {p.name: fingerprint(p) for p in folder.iterdir()}
            if actual != suite["inputs"][service]:
                raise RuntimeError("inputs changed during measurement")
        outcomes[service] = {op: cases(groups) for op, groups in observed.items()}
    if binary_hashes != {key: fingerprint(path) for key, path in binaries.items()}:
        raise RuntimeError("executable changed during measurement")
    return dict(suite=suite, results=outcomes)
