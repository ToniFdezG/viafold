"""Synchronous standard-library adapter to one local Viafold stream."""

import json
import os
import subprocess
from collections.abc import Generator, Mapping, Sequence
from importlib.metadata import distribution
from pathlib import Path
from threading import Lock
from types import TracebackType
from typing import Literal, NamedTuple, Self, Unpack, cast

from ._queries import Queries, _score_request
from ._types import (
    Decay,
    ExportSummary,
    FeedCheck,
    JourneyMatrixQuery,
    MatrixQuery,
    Record,
)
from ._wire import GRAPH_EXITS, Reply, ViafoldError, encode

PathLike = str | os.PathLike[str]


def _check_startup(child: subprocess.Popen[bytes]) -> None:
    """A pipe can close just before the process status becomes available."""
    try:
        status = child.wait(timeout=0.25)
    except subprocess.TimeoutExpired:
        return
    if status in GRAPH_EXITS:
        raise ViafoldError(
            "Could not open the saved graph", code=GRAPH_EXITS[status]
        ) from None


def executable() -> Path:
    """Locate the binary installed by this wheel, independent of PATH."""
    package = distribution("viafold")
    for item in package.files or ():
        if item.name in {"viafold", "viafold.exe"}:
            path = Path(str(package.locate_file(item)))
            if path.is_file() and os.access(path, os.X_OK):
                return path.resolve()
    raise ViafoldError(
        "No bundled Viafold executable found. Reinstall the platform wheel."
    )


def _binary(override: PathLike | None) -> Path:
    return executable() if override is None else Path(override).resolve(strict=True)


def validate_gtfs(source: PathLike, *, binary: PathLike | None = None) -> FeedCheck:
    """Check one trusted ZIP without building a network.

    A nonzero high count blocks compilation. An unreadable archive raises
    ViafoldError. The bundled command reports population coverage
    separately. Earlier binary overrides may omit it. Further checks
    apply when building a network.
    """
    child = subprocess.run(
        [_binary(binary), "validate", source],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    if child.returncode not in {0, 2}:
        raise ViafoldError("Could not inspect the GTFS archive.")
    try:
        report = json.loads(child.stdout)
        if not isinstance(report, dict) or type(report.get("high")) is not int:
            raise ValueError
        if report["high"] < 0 or bool(report["high"]) != (child.returncode == 2):
            raise ValueError
        if binary is None or "population" in report:
            coverage = report.get("population")
            if not isinstance(coverage, dict):
                raise ValueError
            for key in ("checked", "flagged", "uncovered"):
                count = coverage.get(key)
                if type(count) is not int or count < 0:
                    raise ValueError
            if coverage["flagged"] > coverage["checked"]:
                raise ValueError
    except ValueError as exc:
        raise ViafoldError("Invalid GTFS check response.") from exc
    return cast(FeedCheck, report)


def build(
    source: PathLike,
    graph: PathLike,
    *,
    binary: PathLike | None = None,
    profile: Literal["standard", "step_free", "wheelchair"] = "standard",
    pedestrian_boundaries: bool = False,
) -> tuple[str, ...]:
    """Build a new graph from a trusted directory and return any build warnings.

    Existing targets are preserved. The output must end in .viafold.
    The chosen walking and transit access profile applies to every query.
    Enable pedestrian_boundaries to include eligible OSM pedestrian perimeters.
    This adds no crossings through polygon interiors.
    """
    return _build(
        source, graph, binary, profile, pedestrian_boundaries, reuse=False
    ).warnings


class CachedBuild(NamedTuple):
    """Result of a managed import. Warnings can include input file names."""

    status: Literal["created", "reused", "rebuilt"]
    warnings: tuple[str, ...]


def build_cached(
    source: PathLike,
    graph: PathLike,
    *,
    binary: PathLike | None = None,
    profile: Literal["standard", "step_free", "wheelchair"] = "standard",
    pedestrian_boundaries: bool = False,
) -> CachedBuild:
    """Open or refresh one graph after verifying all input bytes and settings.

    Choose a dedicated .viafold file in a private directory. Keep the
    trusted inputs stable throughout the call. Concurrent imports at
    the same path wait on a sibling .lock file. A changed import replaces
    only a managed graph. Ordinary or corrupt files raise ViafoldError.
    """
    return _build(source, graph, binary, profile, pedestrian_boundaries, reuse=True)


def _build(
    source: PathLike,
    graph: PathLike,
    binary: PathLike | None,
    profile: str,
    pedestrian_boundaries: bool,
    *,
    reuse: bool,
) -> CachedBuild:
    if not isinstance(pedestrian_boundaries, bool):
        raise ViafoldError("pedestrian_boundaries must be a boolean.")
    flags = [] if profile == "standard" else ["--profile", profile]
    if pedestrian_boundaries:
        flags.append("--pedestrian-boundaries")
    if reuse:
        flags.append("--reuse")
    child = subprocess.run(
        [_binary(binary), "build", source, graph, *flags],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE if reuse else subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        check=False,
    )
    if child.returncode:
        if reuse:
            raise ViafoldError(
                "Graph cache failed. Check the trusted inputs and use a dedicated .viafold file."
            )
        raise ViafoldError(
            "Graph build failed. Check the trusted inputs and use a new .viafold file."
        )
    warnings = tuple(child.stderr.decode("utf-8", errors="replace").splitlines())
    if not reuse:
        return CachedBuild("created", warnings)
    try:
        report = json.loads(child.stdout)
        if not isinstance(report, dict) or report.get("status") not in (
            "created",
            "reused",
            "rebuilt",
        ):
            raise ValueError
        return CachedBuild(report["status"], warnings)
    except ValueError as exc:
        raise ViafoldError("Invalid graph cache response.") from exc


class Network(Queries):
    """One graph, one child process, one active query at a time.

    Use a context manager. Consume every row before sending another query.
    Abandoning a partial stream closes the handle to avoid stale responses.
    Create a fresh handle after forking.
    """

    def __init__(
        self,
        graph: PathLike,
        *,
        binary: PathLike | None = None,
        output_dir: PathLike | None = None,
        updates: Sequence[tuple[str, int, PathLike]] = (),
        max_age_s: int | None = None,
    ) -> None:
        self._owner = os.getpid()
        self._active = Lock()
        self._closed = False
        command: list[PathLike] = [_binary(binary), "stream", graph]
        if output_dir is not None:
            command.extend(["--output-dir", output_dir])
        for feed, date, path in updates:
            command.extend(["--updates", feed, str(date), path])
        if max_age_s is not None:
            command.extend(["--max-age-s", str(max_age_s)])
        self._child = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
        self._starting = True
        try:
            self.info()
        except BaseException:
            self.close()
            raise
        finally:
            self._starting = False

    def _check_owner(self) -> None:
        if os.getpid() != self._owner:
            raise ViafoldError("Open a new Network in the child process")

    @property
    def closed(self) -> bool:
        """Whether this handle has already been closed."""
        return self._closed

    def __enter__(self) -> Self:
        self._check_owner()
        if self.closed:
            raise ViafoldError("The network is closed")
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        self.close()

    def close(self) -> None:
        """Release the graph and reap the child even if a response was interrupted."""
        self._check_owner()
        if self._closed:
            return
        self._closed = True
        child = self._child
        if self._active.locked() and child.poll() is None:
            child.terminate()
        try:
            child.communicate(timeout=3)
        except (subprocess.TimeoutExpired, BrokenPipeError):
            child.kill()
            child.communicate()

    def records(self, request: Mapping[str, object]) -> Generator[Record, None, None]:
        """Yield data records and verify the terminal count for a streamed query.

        This accepts complete wire requests, including op. Domain failures
        raise QueryError. Treat all earlier rows of a failed query as invalid.
        """
        self._check_owner()
        if self.closed:
            raise ViafoldError("The network is closed")
        op, data = encode(request, local=True)
        reply = Reply(op, request)
        if not self._active.acquire(blocking=False):
            raise ViafoldError("Finish the current query before starting another")
        try:
            assert self._child.stdin is not None
            assert self._child.stdout is not None
            self._child.stdin.write(data)
            self._child.stdin.flush()
            while not reply.complete:
                record = reply.read(self._child.stdout.readline())
                if record is not None:
                    yield record
                    self._check_owner()
        except (OSError, ViafoldError) as error:
            if self._starting and not reply.complete:
                _check_startup(self._child)
            if isinstance(error, OSError):
                raise ViafoldError(
                    "Cannot communicate with Viafold", code="engine_interrupted"
                ) from None
            raise
        finally:
            # A fork can happen while user code owns a row. The child
            # must leave the parent process and its lock alone.
            if os.getpid() == self._owner:
                try:
                    if not reply.complete:
                        self.close()
                finally:
                    self._active.release()

    def refresh(self) -> list[Record]:
        """Replace configured GTFS-Realtime snapshots together. Keep the old view on failure."""
        return cast(list[Record], self._one({"op": "refresh"})["snapshots"])

    def export_journey_durations(
        self, file: str, **query: Unpack[JourneyMatrixQuery]
    ) -> ExportSummary:
        """Write elapsed seconds and status to Parquet or CSV in the output directory."""
        return self._export(file, {**query, "op": "journey_durations"})

    def export_journey_matrix(
        self, file: str, **query: Unpack[JourneyMatrixQuery]
    ) -> ExportSummary:
        """Write journey clocks and status to Parquet or CSV in the configured output directory."""
        return self._export(file, {**query, "op": "journey_matrix"})

    def _export(self, file: str, query: Record) -> ExportSummary:
        result = self._one({"op": "export", "file": file, "query": query})
        return cast(ExportSummary, {k: result[k] for k in ("format", "rows", "nulls")})

    def export_matrix(self, file: str, **query: Unpack[MatrixQuery]) -> ExportSummary:
        """Write every OD cell directly to a new .parquet or .csv in output_dir."""
        return self._export(file, {**query, "op": "matrix"})

    def export_accessibility(
        self,
        file: str,
        *,
        opportunities: Sequence[Sequence[float]],
        cutoffs: Sequence[int],
        decay: Decay | None = None,
        **query: Unpack[MatrixQuery],
    ) -> ExportSummary:
        """Write unrounded scores directly to a new table in output_dir."""
        return self._export(file, _score_request(opportunities, cutoffs, decay, query))
