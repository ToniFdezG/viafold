"""Streaming assignment inputs and discriminated row types."""

from collections.abc import Sequence
from typing import Literal, NotRequired, TypedDict

from ._types import JourneyCell, JourneyMatrixQuery


class Demand(TypedDict):
    """Positive passenger weight on indexed origin, destination and query clock."""

    origin: int
    destination: int
    sample: NotRequired[int]
    passengers: float


class AssignmentQuery(TypedDict):
    """One sparse demand table. Each row contributes its full passenger weight."""

    query: JourneyMatrixQuery
    demand: Sequence[Demand]
    by_pair: NotRequired[bool]
    by_trip: NotRequired[bool]


class _Row(TypedDict):
    type: Literal["assignment_row"]


class PairLoad(_Row):
    """Status, journey and per-traveler clocks for one input demand record."""

    kind: Literal["pair"]
    index: int
    passengers: float
    journey: JourneyCell
    riding_s: int | None
    waiting_s: int | None


_OriginStop = TypedDict("_OriginStop", {"from": str})


class LoadedSegment(_OriginStop):
    """Pooled load on a pattern segment, including date and feed."""

    feed: str
    route: str
    direction: int | None
    service_date: int
    pattern: int
    position: int
    to: str
    load: float
    distance_m: float | None


class SegmentLoad(_Row, LoadedSegment):
    kind: Literal["segment"]


class TripLoad(_Row, LoadedSegment):
    """One run if exact or the whole template when expected is true."""

    kind: Literal["trip"]
    trip: str | None
    schedule: int
    from_sequence: int
    to_sequence: int
    start_s: int | None
    departure_s: int | None
    expected: bool


class StopLoad(_Row):
    kind: Literal["stop"]
    feed: str
    stop: str
    boardings: float
    alightings: float
    first_boardings: float
    transfers_in: float


class RouteLoad(_Row):
    kind: Literal["route"]
    feed: str
    route: str
    direction: int | None
    boardings: float
    continuations: float
    passenger_hours: float
    passenger_km: float | None
    peak: LoadedSegment


class AssignmentSummary(_Row):
    """Final outcome totals. Estimated is a subset of assigned demand."""

    kind: Literal["summary"]
    requested: float
    transit: float
    direct: float
    unreachable: float
    estimates_required: float
    estimated: float
    boardings: float
    transfers: float
    passenger_hours: float
    passenger_km: float | None


AssignmentRow = (
    PairLoad | SegmentLoad | TripLoad | StopLoad | RouteLoad | AssignmentSummary
)
