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


class ModeCapacity(TypedDict):
    """Passenger capacity for an uppercase transit mode across feeds."""

    kind: Literal["mode"]
    mode: str
    capacity: float


class RouteCapacity(TypedDict):
    """Feed-local line, optionally restricted to one direction."""

    kind: Literal["route"]
    feed: str
    route: str
    direction: NotRequired[Literal[0, 1]]
    capacity: float


class TripCapacity(TypedDict):
    """Vehicle capacity for a scheduled trip or frequency template."""

    kind: Literal["trip"]
    feed: str
    trip: str
    capacity: float


CapacityRule = ModeCapacity | RouteCapacity | TripCapacity


class VehicleCapacity(TypedDict, total=False):
    """Provide a positive default, a nonempty rule list or both."""

    default: float
    rules: Sequence[CapacityRule]


class Occupancy(TypedDict):
    """Nominal capacity, factor and excess on a single occupied run segment."""

    capacity: float | None
    load_factor: float | None
    excess: float | None


class Crowding(TypedDict):
    """Counts of occupied run segments and maximum assessed load factor."""

    assessed: int
    over_capacity: int
    missing_capacity: int
    pooled: int
    peak_load_factor: float | None


class AssignmentQuery(TypedDict):
    """One sparse demand table. Each row contributes its full passenger weight."""

    query: JourneyMatrixQuery
    demand: Sequence[Demand]
    by_pair: NotRequired[bool]
    by_trip: NotRequired[bool]
    capacity: NotRequired[VehicleCapacity]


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
    occupancy: NotRequired[Occupancy]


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
    crowding: NotRequired[Crowding]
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
    crowding: NotRequired[Crowding]


AssignmentRow = (
    PairLoad | SegmentLoad | TripLoad | StopLoad | RouteLoad | AssignmentSummary
)


class FrequencyAssignmentQuery(TypedDict):
    """Use at_s as band starts and opt in with allow_estimates=True."""

    query: JourneyMatrixQuery
    window_s: int
    demand: Sequence[Demand]
    by_pair: NotRequired[bool]


class FrequencyTime(TypedDict):
    """Mean seconds and expected boardings, without a particular run."""

    status: Literal["found"]
    total_s: float
    walking_s: float
    waiting_s: float
    riding_s: float
    boardings: float
    estimated: bool


class UnreachableFrequency(TypedDict):
    """No suitable line or permitted direct walk within the limits."""

    status: Literal["unreachable"]


class FrequencyPair(_Row):
    """Result for one frequency assignment demand record."""

    kind: Literal["pair"]
    index: int
    passengers: float
    journey: FrequencyTime | UnreachableFrequency


FrequencyAssignmentRow = (
    FrequencyPair | SegmentLoad | StopLoad | RouteLoad | AssignmentSummary
)
