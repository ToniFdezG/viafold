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

from ._assignment import (
    AssignmentQuery,
    AssignmentRow,
    FrequencyAssignmentQuery,
    FrequencyAssignmentRow,
)
from ._catalogue import Routes, RoutesQuery, Stops, StopsQuery
from ._types import (
    Candidate,
    Catchment,
    FacilityModel,
    FleetQuery,
    FleetRow,
    SupplyQuery,
    SupplyRow,
    FacilityPlan,
    Chain,
    ClockQuery,
    ServiceClock,
    Decay,
    DurationRow,
    ExportSummary,
    FeedCheck,
    Interpolation,
    PathwayTiming,
    JourneyMatrixQuery,
    JourneyRow,
    JourneyWindowResult,
    MatrixQuery,
    MatrixRow,
    Mode,
    Point,
    Projection,
    ReachQuery,
    Record,
    RouteQuery,
    Score,
    StopAccess,
    StopAccessQuery,
    StopBoard,
    StopBoardQuery,
    Visit,
)

PathLike = str | os.PathLike[str]
_SINGLE = {
    "alerts",
    "facilities",
    "catchment",
    "clock",
    "refresh",
    "export",
    "info",
    "snap",
    "routes",
    "stops",
    "stop_access",
    "stop_board",
    "station_path",
    "timetable",
    "route",
    "plan",
    "journey_window",
    "via",
    "reach",
}
_STREAMED = {
    "assign": "assignment_row",
    "assign_frequency": "assignment_row",
    "supply": "supply_row",
    "fleet": "fleet_row",
    "journey_matrix": "journey_row",
    "journey_durations": "duration_row",
    "matrix": "row",
    "accessibility": "score",
}
_MAX_LINE = 1 << 20


class ViafoldError(RuntimeError):
    """The graph, process or protocol could not be used."""


class QueryError(ViafoldError):
    """A rejected query. The network can accept the next request."""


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
    ViafoldError. Further checks apply when building a network.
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
        if bool(report["high"]) != (child.returncode == 2):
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


def _encode(request: Mapping[str, object]) -> bytes:
    try:
        data = (
            json.dumps(dict(request), allow_nan=False, separators=(",", ":")).encode()
            + b"\n"
        )
    except (TypeError, ValueError, RecursionError):
        raise QueryError("Expected finite JSON values") from None
    if len(data) > _MAX_LINE:
        raise QueryError("Request exceeds 1 MiB")
    return data


def _score_request(
    opportunities: Sequence[Sequence[float]],
    cutoffs: Sequence[int],
    decay: Decay | None,
    query: MatrixQuery,
) -> Record:
    request: Record = {
        "op": "accessibility",
        "query": query,
        "opportunities": opportunities,
        "cutoffs": cutoffs,
    }
    if decay is not None:
        request["decay"] = decay
    return request


def _cost_query(query: MatrixQuery | JourneyMatrixQuery) -> Record:
    return {**query, "op": "journey_matrix" if "at_s" in query else "matrix"}


class Network:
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
        try:
            self.info()
        except BaseException:
            self.close()
            raise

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

    def _read(self) -> Record:
        assert self._child.stdout is not None
        data = self._child.stdout.readline()
        if not data.endswith(b"\n"):
            raise ViafoldError("Viafold stopped before completing the response")
        try:
            record = json.loads(data)
        except (ValueError, RecursionError):
            raise ViafoldError("Invalid response from Viafold") from None
        if not isinstance(record, dict) or not isinstance(record.get("type"), str):
            raise ViafoldError("Missing record type")
        return record

    def records(self, request: Mapping[str, object]) -> Generator[Record, None, None]:
        """Yield data records and verify the terminal count for a streamed query.

        This accepts complete wire requests, including op. Domain failures
        raise QueryError. Treat all earlier rows of a failed query as invalid.
        """
        self._check_owner()
        if self.closed:
            raise ViafoldError("The network is closed")
        body = dict(request)
        op = body.get("op")
        if not isinstance(op, str) or (op not in _SINGLE and op not in _STREAMED):
            raise QueryError("Unknown operation")
        data = _encode(body)
        if not self._active.acquire(blocking=False):
            raise ViafoldError("Finish the current query before starting another")
        complete = False
        try:
            assert self._child.stdin is not None
            self._child.stdin.write(data)
            self._child.stdin.flush()
            count = 0
            while True:
                result = self._read()
                kind = result["type"]
                if kind == "error":
                    complete = True
                    raise QueryError(result.get("message", "Query failed"))
                if op in _SINGLE and kind == op:
                    complete = True
                    yield result
                    return
                if kind == "end" and op in _STREAMED:
                    if type(result.get("rows")) is not int or result["rows"] != count:
                        raise ViafoldError("Wrong number of rows")
                    complete = True
                    return
                if kind != _STREAMED.get(op):
                    raise ViafoldError("Unexpected response type")
                count += 1
                yield result
        except OSError:
            raise ViafoldError("Cannot communicate with Viafold") from None
        finally:
            try:
                if not complete:
                    self.close()
            finally:
                self._active.release()

    def _one(self, request: Record) -> Record:
        (record,) = self.records(request)
        return record

    def refresh(self) -> list[Record]:
        """Replace configured GTFS-Realtime snapshots together. Keep the old view on failure."""
        return cast(list[Record], self._one({"op": "refresh"})["snapshots"])

    def alerts(self) -> list[Record]:
        """All alert translations and selectors. Treat operator-supplied content as plain text."""
        return cast(list[Record], self._one({"op": "alerts"})["alerts"])

    def info(self) -> Record:
        """Read graph format, services, time zone and transfer-rule counts."""
        return self._one({"op": "info"})

    def route(self, **query: Unpack[RouteQuery]) -> Candidate | None:
        """Return one second-resolution journey or None when unreachable."""
        return cast(Candidate | None, self._one({**query, "op": "route"})["candidate"])

    def plan(
        self, *, max_options: int = 5, **query: Unpack[RouteQuery]
    ) -> list[Candidate]:
        """Return bounded alternatives under the supplied routing policy."""
        return cast(
            list[Candidate],
            self._one({"op": "plan", "query": query, "max_options": max_options})[
                "candidates"
            ],
        )

    def journey_window(
        self,
        *,
        through_s: int,
        step_s: int,
        max_results: int,
        **query: Unpack[RouteQuery],
    ) -> JourneyWindowResult:
        """Sample from at_s through through_s in seconds and return distinct winners."""
        return cast(
            JourneyWindowResult,
            self._one(
                {
                    "op": "journey_window",
                    "query": query,
                    "through_s": through_s,
                    "step_s": step_s,
                    "max_results": max_results,
                }
            ),
        )

    def via(
        self,
        *,
        visits: Sequence[Visit],
        endpoint_walk_s: int | None = None,
        **query: Unpack[RouteQuery],
    ) -> Chain | None:
        """Route fixed-order stays with optional activity windows."""
        return cast(
            Chain | None,
            self._one(
                {
                    "op": "via",
                    "query": query,
                    "visits": visits,
                    "endpoint_walk_s": endpoint_walk_s,
                }
            )["trip"],
        )

    def assign(
        self, **query: Unpack[AssignmentQuery]
    ) -> Generator[AssignmentRow, None, None]:
        """Stream demand, loads and outcome totals. Read through the terminal count."""
        return cast(
            Generator[AssignmentRow, None, None],
            self.records({**query, "op": "assign"}),
        )

    def assign_frequency(
        self, **query: Unpack[FrequencyAssignmentQuery]
    ) -> Generator[FrequencyAssignmentRow, None, None]:
        """Split riders by service rate. Each transit result is an estimate."""
        return cast(
            Generator[FrequencyAssignmentRow, None, None],
            self.records({**query, "op": "assign_frequency"}),
        )

    def supply(self, **query: Unpack[SupplyQuery]) -> Generator[SupplyRow, None, None]:
        """Yield any exclusion notice and nonempty departure bands."""
        return cast(
            Generator[SupplyRow, None, None], self.records({**query, "op": "supply"})
        )

    def fleet(self, **query: Unpack[FleetQuery]) -> Generator[FleetRow, None, None]:
        """Yield optional runs, any exclusion notice, then route and network totals."""
        return cast(
            Generator[FleetRow, None, None], self.records({**query, "op": "fleet"})
        )

    def journey_matrix(
        self, **query: Unpack[JourneyMatrixQuery]
    ) -> Generator[JourneyRow, None, None]:
        """Stream origin-major route clocks, one row per requested second."""
        return cast(
            Generator[JourneyRow, None, None],
            self.records({**query, "op": "journey_matrix"}),
        )

    def journey_durations(
        self, **query: Unpack[JourneyMatrixQuery]
    ) -> Generator[DurationRow, None, None]:
        """Stream seconds with the destination indices of estimates and strict misses."""
        return cast(
            Generator[DurationRow, None, None],
            self.records({**query, "op": "journey_durations"}),
        )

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

    def matrix(self, **query: Unpack[MatrixQuery]) -> Generator[MatrixRow, None, None]:
        """Yield one row of minutes at a time. Unreachable cells are None."""
        return cast(
            Generator[MatrixRow, None, None], self.records({**query, "op": "matrix"})
        )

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

    def accessibility(
        self,
        *,
        opportunities: Sequence[Sequence[float]],
        cutoffs: Sequence[int],
        decay: Decay | None = None,
        **query: Unpack[MatrixQuery],
    ) -> Generator[Score, None, None]:
        """Aggregate opportunities using seconds without transferring a full matrix."""
        request = _score_request(opportunities, cutoffs, decay, query)
        return cast(Generator[Score, None, None], self.records(request))

    def reach(self, **query: Unpack[ReachQuery]) -> Record:
        """Return the sampled grid metadata and GeoJSON feature collection."""
        return self._one({**query, "op": "reach"})

    def snap(
        self, points: Sequence[Point], *, mode: Mode = "walk"
    ) -> list[Projection | None]:
        """Inspect street projections in input order."""
        return cast(
            list[Projection | None],
            self._one({"op": "snap", "points": points, "mode": mode})["projections"],
        )

    def facilities(
        self,
        *,
        query: MatrixQuery | JourneyMatrixQuery,
        demand: Sequence[float],
        model: FacilityModel,
        existing: Sequence[int] = (),
        improve: bool = True,
    ) -> FacilityPlan:
        """Select sites using one departure window or one detailed clock."""
        return cast(
            FacilityPlan,
            self._one(
                {
                    "op": "facilities",
                    "query": _cost_query(query),
                    "demand": demand,
                    "model": model,
                    "existing": existing,
                    "improve": improve,
                }
            ),
        )

    def catchment(
        self,
        *,
        query: MatrixQuery | JourneyMatrixQuery,
        demand: Sequence[float],
        supply: Sequence[float],
        cutoff_s: int,
        decay: Decay | None = None,
    ) -> Catchment:
        """Return two-step supply ratios with an inclusive step cutoff."""
        request: Record = {
            "op": "catchment",
            "query": _cost_query(query),
            "demand": demand,
            "supply": supply,
            "cutoff_s": cutoff_s,
        }
        if decay is not None:
            request["decay"] = decay
        return cast(Catchment, self._one(request))

    def stops(self, **query: Unpack[StopsQuery]) -> Stops:
        """Find GTFS locations. Use stop_access to test an actual walk."""
        return cast(Stops, self._one({**query, "op": "stops"}))

    def routes(self, **query: Unpack[RoutesQuery]) -> Routes:
        """Browse transit lines and count matching trips and templates."""
        return cast(Routes, self._one({**query, "op": "routes"}))

    def stop_access(self, **query: Unpack[StopAccessQuery]) -> StopAccess:
        """Find platforms in walking time order, without checking service."""
        return cast(StopAccess, self._one({**query, "op": "stop_access"}))

    def clock(self, **query: Unpack[ClockQuery]) -> ServiceClock:
        """Convert elapsed, local and absolute seconds against one service date."""
        return cast(ServiceClock, self._one({**query, "op": "clock"}))

    def stop_board(self, **query: Unpack[StopBoardQuery]) -> StopBoard:
        """List dated departures or arrivals without inventing headway times."""
        return cast(StopBoard, self._one({**query, "op": "stop_board"}))

    def station_path(
        self,
        *,
        feed: str,
        origin: str,
        destination: str,
        step_free: bool = False,
        walk_kmh: float = 3.6,
        pathway_timing: PathwayTiming = "per_step",
        max_distance_mm: int | None = None,
        max_slope: float | None = None,
        min_width_m: float | None = None,
    ) -> Record | None:
        """Directed on-station path. Supply feed-local stop IDs."""
        return cast(
            Record | None,
            self._one(
                {
                    "op": "station_path",
                    "feed": feed,
                    "from": origin,
                    "to": destination,
                    "step_free": step_free,
                    "walk_kmh": walk_kmh,
                    "pathway_timing": pathway_timing,
                    "max_distance_mm": max_distance_mm,
                    "max_slope": max_slope,
                    "min_width_m": min_width_m,
                }
            )["path"],
        )

    def timetable(
        self,
        *,
        date: int,
        feed: str,
        trip: str,
        interpolation: Interpolation = "distance",
    ) -> Record | None:
        """Inspect a scheduled trip or a headway template."""
        return cast(
            Record | None,
            self._one(
                {
                    "op": "timetable",
                    "date": date,
                    "feed": feed,
                    "trip": trip,
                    "interpolation": interpolation,
                }
            )["schedule"],
        )
