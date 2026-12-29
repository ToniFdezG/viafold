"""Typed read-only operations shared by both Viafold transports."""

from abc import ABC, abstractmethod
from collections.abc import Generator, Mapping, Sequence
from typing import Unpack, cast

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


class Queries(ABC):
    """Provide one iterator of checked records to support all queries."""

    @abstractmethod
    def records(self, request: Mapping[str, object]) -> Generator[Record, None, None]:
        """Yield data records and verify the terminal count for a streamed query."""

    def _one(self, request: Record) -> Record:
        (record,) = self.records(request)
        return record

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

    def matrix(self, **query: Unpack[MatrixQuery]) -> Generator[MatrixRow, None, None]:
        """Yield one row of minutes at a time. Unreachable cells are None."""
        return cast(
            Generator[MatrixRow, None, None], self.records({**query, "op": "matrix"})
        )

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
