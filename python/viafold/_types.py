"""Protocol types. Points are longitude and latitude. Query clocks use elapsed service seconds."""

from collections.abc import Sequence
from typing import Any, Literal, NotRequired, Required, TypedDict

Point = tuple[float, float] | list[float]
Mode = Literal["transit", "walk", "bike", "drive"]
PathwayTiming = Literal["per_step", "walk_speed", "otp"]
Interpolation = Literal["distance", "equal_stops"]
Record = dict[str, Any]


class ExportSummary(TypedDict):
    """File format, number of analytical records, and count of missing values."""

    format: Literal["parquet", "csv"]
    rows: int
    nulls: int


class FeedIssue(TypedDict):
    """One loader diagnostic. Record numbers start at the header."""

    table: str | None
    line: int
    field: str | None
    kind: str
    priority: Literal["HIGH", "MEDIUM", "LOW", "UNKNOWN"]


class PopulationCoverage(TypedDict):
    """Stop positions with data, the sparse subset and those with no data."""

    checked: int
    flagged: int
    uncovered: int


class FeedCheck(TypedDict):
    """Complete counts and at most 64 diagnostics from one GTFS feed."""

    high: int
    medium: int
    low: int
    unknown: int
    issues: list[FeedIssue]
    population: NotRequired[PopulationCoverage]


class RouteKey(TypedDict):
    """Feed namespace and the original GTFS route_id."""

    feed: str
    route: str


class _IncludeRoutes(TypedDict):
    include: Sequence[RouteKey]


class _ExcludeRoutes(TypedDict):
    exclude: Sequence[RouteKey]


RouteFilter = _IncludeRoutes | _ExcludeRoutes


class Limits(TypedDict, total=False):
    walk_minutes: int
    trip_minutes: int
    rides: int
    walk_kmh: float
    bike_kmh: float
    bike_max_lts: int
    max_snap_m: float
    transit_modes: Sequence[str]
    route_filter: RouteFilter
    seed: int
    threads: int
    extended_hours: bool
    adjacent_days: bool


class Policy(TypedDict, total=False):
    interpolation: Interpolation
    frequency_wait: Literal["half_headway", "full_headway"]
    board_slack_s: int
    transfer_slack_s: int
    transfer_slack_mode: Literal["after_walk", "after_minimum"]
    subway_access_s: int
    walk_intersections: bool
    stairs_time_factor: float
    pathway_timing: PathwayTiming
    exact_entrances: bool
    prefer_less_walking: bool
    osm_boarding_links: bool
    direct_walk_s: int


class Sampling(TypedDict, total=False):
    window_minutes: int
    draws_per_minute: int
    percentiles: Sequence[int]


class Visit(TypedDict, total=False):
    point: Required[Point]
    stay_s: int
    start_from_s: int
    start_by_s: int


class Decay(TypedDict, total=False):
    kind: Required[
        Literal["step", "exponential", "fixed_exponential", "linear", "logistic"]
    ]
    rate: float
    width_minutes: int
    standard_deviation_minutes: float


class Query(TypedDict):
    date: int
    mode: NotRequired[Mode]
    limits: NotRequired[Limits]


class RouteQuery(Query):
    at_s: int
    origin: Point
    destination: Point
    arrive_by: NotRequired[bool]
    policy: NotRequired[Policy]
    allow_estimates: NotRequired[bool]


class JourneyMatrixQuery(Query):
    """Fixed departures or arrival deadlines on the same clock as route."""

    at_s: Sequence[int]
    origins: Sequence[Point]
    destinations: Sequence[Point]
    arrive_by: NotRequired[bool]
    policy: NotRequired[Policy]
    allow_estimates: NotRequired[bool]
    cell_budget: NotRequired[int]


class MatrixQuery(Query):
    departures_s: Sequence[int]
    origins: Sequence[Point]
    destinations: Sequence[Point]
    cell_budget: NotRequired[int]
    sampling: NotRequired[Sampling]


class ReachQuery(Query):
    at_s: int
    origin: Point
    cutoffs: Sequence[int]
    zoom: NotRequired[int]
    sampling: NotRequired[Sampling]


class Projection(TypedDict):
    street: list[float]
    gap_m: float
    connector_ms: NotRequired[int]
    at_entrance: NotRequired[bool]


class StopAccessQuery(TypedDict):
    """Walking policy for a physical platform search."""

    point: Point
    direction: NotRequired[Literal["to_stops", "from_stops"]]
    walk_minutes: NotRequired[int]
    walk_kmh: NotRequired[float]
    walk_intersections: NotRequired[bool]
    stairs_time_factor: NotRequired[float]
    pathway_timing: NotRequired[PathwayTiming]
    exact_entrances: NotRequired[bool]
    subway_access_s: NotRequired[int]
    osm_boarding_links: NotRequired[bool]
    max_snap_m: NotRequired[float | None]
    max_results: NotRequired[int]


class AccessibleStop(TypedDict):
    """One walk. The allowance is already included in seconds."""

    feed: str
    id: str
    name: str | None
    point: list[float]
    seconds: int
    allowance_s: int
    mapped_station: bool
    at_entrance: NotRequired[bool]
    wheelchair_boarding: bool | None


class StopAccess(TypedDict):
    """Matching platforms before calendar and vehicle restrictions."""

    type: Literal["stop_access"]
    status: Literal["connected", "unlinked", "beyond_limit"]
    direction: Literal["to_stops", "from_stops"]
    snap: Projection | None
    matched: int
    truncated: bool
    stops: list[AccessibleStop]


class ServiceSecond(TypedDict):
    """Elapsed seconds since the GTFS origin."""

    at_s: int


class LocalTime(TypedDict):
    """Unambiguous local timestamp without an offset."""

    local: str


class Instant(TypedDict):
    """Whole-second timestamp with Z or an explicit numeric offset."""

    instant: str


class UnixSecond(TypedDict):
    """Unix timestamp in seconds."""

    unix_s: int


ClockInput = ServiceSecond | LocalTime | Instant | UnixSecond


class ClockQuery(TypedDict):
    """A batch of clock values with a shared service date."""

    date: int
    times: Sequence[ClockInput]


class ClockReading(TypedDict):
    """Different representations of the same instant."""

    at_s: int
    unix_s: int
    local: str
    utc: str


class ServiceClock(TypedDict):
    """Conversions in the requested order, with the agency time zone."""

    type: Literal["clock"]
    date: int
    agency_timezone: str
    origin_unix_s: int
    times: list[ClockReading]


class StopBoardQuery(TypedDict):
    """Stop, service date and half-open interval of anchor seconds."""

    date: int
    feed: str
    stop: str
    start_s: int
    end_s: int
    event: NotRequired[Literal["arrival", "departure"]]
    adjacent_days: NotRequired[bool]
    allow_estimates: NotRequired[bool]
    interpolation: NotRequired[Interpolation]
    max_results: NotRequired[int]


class FrequencyPeriod(TypedDict):
    """Frequency interval at the requested stop."""

    start_s: int
    end_s: int
    headway_s: int
    exact: bool


class EventEvidence(TypedDict):
    """Facts about an individual boarding or alighting clock."""

    missing: bool
    interpolation: NotRequired[Interpolation]
    approximate: bool
    conditional: bool
    scenario: bool
    realtime: NotRequired[bool]


class BoardEntry(TypedDict):
    """A vehicle event, or a headway period with no concrete time."""

    time_s: int | None
    period: FrequencyPeriod | None
    service_date: int
    service_offset_s: int
    trip: str
    route: str
    route_type: int
    short_name: str | None
    long_name: str | None
    headsign: str | None
    wheelchair_accessible: bool | None
    stop_sequence: int
    estimated: bool
    evidence: EventEvidence


class StopBoard(TypedDict):
    """Allowed calls at a platform in chronological order."""

    type: Literal["stop_board"]
    date: int
    feed: str
    stop: str
    name: str | None
    wheelchair_boarding: bool | None
    event: Literal["arrival", "departure"]
    matched: int
    excluded_estimates: int
    truncated: bool
    entries: list[BoardEntry]


class Candidate(TypedDict):
    departure_s: int
    arrival_s: int
    estimated: bool
    omitted_walk_shapes: list[int]
    snaps: list[Projection]
    modes: list[str]
    journey: Record


class VisitTimes(TypedDict):
    arrival_s: int
    start_s: int
    end_s: int
    departure_s: int


class Chain(TypedDict):
    departure_s: int
    arrival_s: int
    estimated: bool
    segments: list[Candidate]
    visits: list[VisitTimes]


class JourneyTime(TypedDict):
    status: Literal["found"]
    departure_s: int
    arrival_s: int
    duration_s: int
    walking_s: int
    boardings: int
    estimated: bool


class MissingJourney(TypedDict):
    status: Literal["unreachable", "estimates_required"]


JourneyCell = JourneyTime | MissingJourney


class WindowWinner(TypedDict):
    """One-based rank in the complete ordering, before the result limit."""

    status: Literal["found"]
    rank: int


WindowSample = WindowWinner | MissingJourney


class WindowChoice(TypedDict):
    """One representative at its original sampled clock."""

    at_s: int
    candidate: Candidate


class JourneyWindowResult(TypedDict):
    """Distinct winners on a discrete grid of service seconds."""

    type: Literal["journey_window"]
    from_s: int
    through_s: int
    step_s: int
    max_results: int
    arrive_by: bool
    samples: list[WindowSample]
    distinct: int
    truncated: bool
    choices: list[WindowChoice]


class JourneyRow(TypedDict):
    type: Literal["journey_row"]
    origin: int
    sample: int
    at_s: int
    arrive_by: bool
    cells: list[JourneyCell]


class DurationRow(TypedDict):
    """Seconds in destination order. Both index lists are zero-based and sorted."""

    type: Literal["duration_row"]
    origin: int
    sample: int
    at_s: int
    arrive_by: bool
    duration_s: list[int | None]
    estimated: list[int]
    estimates_required: list[int]


class MatrixRow(TypedDict):
    type: Literal["row"]
    sample: int
    departure_s: int
    origin: int
    percentile: int
    network_has_frequencies: bool
    minutes: list[int | None]


class Score(TypedDict):
    type: Literal["score"]
    sample: int
    departure_s: int
    origin: int
    opportunity: int
    percentile: int
    cutoffs: list[int]
    values: list[float] | None


class MaxCover(TypedDict):
    """Cover as much demand as possible with up to count new units."""

    kind: Literal["max_cover"]
    count: int
    cutoff_s: int
    capacity: NotRequired[Sequence[float]]
    exact_node_limit: NotRequired[int]


class SetCover(TypedDict):
    """Meet a share of total demand, defaulting to full coverage."""

    kind: Literal["set_cover"]
    cutoff_s: int
    share: NotRequired[float]


class TravelObjective(TypedDict):
    """Reduce weighted total travel minutes or worst travel minutes."""

    kind: Literal["p_median", "p_center"]
    count: int


FacilityModel = MaxCover | SetCover | TravelObjective


class CostEvidence(TypedDict):
    resolution_s: Literal[1, 60]
    reachable: int
    missing: int
    estimated: int | None
    network_has_frequencies: bool | None


class FacilityPlan(TypedDict):
    """Site indices and allocations refer to the order in the cost query."""

    costs: CostEvidence
    model: Literal["max_cover", "set_cover", "p_median", "p_center"]
    sites: list[int]
    marginal: list[float]
    objective: float
    greedy: float
    exact_nodes: int | None
    covered_before: float | None
    covered: float | None
    upper_bound: float | None
    total_demand: float
    unservable: list[int]
    unservable_demand: float
    nearest: list[int | None]
    nearest_s: list[int | None]
    served: list[float]
    flows: list[list[int | float]]


class Catchment(TypedDict):
    costs: CostEvidence
    index: list[float]
    ratio: list[float]
    catchment_demand: list[float]
    unreached_supply: float


class SupplyQuery(TypedDict):
    """Departure bands on one service day. All clocks are in seconds."""

    date: int
    bands: NotRequired[Sequence[tuple[int, int]]]
    by: NotRequired[Literal["route_direction", "route", "pattern"]]
    layover_s: NotRequired[int]
    route_filter: NotRequired[RouteFilter]


class FleetGrid(TypedDict):
    """Sample from start_s inclusive to end_s exclusive."""

    start_s: int
    end_s: int
    step_s: int


class FleetQuery(TypedDict):
    """Assign vehicles across selected lines, optionally emitting each run."""

    date: int
    layover_s: NotRequired[int]
    terminal_radius_m: NotRequired[float]
    grid: NotRequired[FleetGrid]
    include_runs: NotRequired[bool]
    route_filter: NotRequired[RouteFilter]


class ExcludedCalls(TypedDict):
    """Active one-call templates excluded before time-band selection."""

    type: Literal["supply_row", "fleet_row"]
    kind: Literal["excluded"]
    single_calls: int


class ServiceBand(TypedDict):
    """One nonempty group. Running times are p10, median and p90 in seconds."""

    type: Literal["supply_row"]
    kind: Literal["band"]
    feed: str | None
    route: str
    short_name: str | None
    route_type: int
    direction: int | None
    pattern: int | None
    band: int
    start_s: int
    end_s: int
    trips: int
    headway_only: int
    estimated: int
    zero_duration: int
    first_s: int
    last_s: int
    mean_headway_s: float | None
    max_headway_s: int | None
    running_s: list[float]
    mean_distance_m: float | None
    speed_kmh: float | None
    vehicle_hours: float
    vehicle_km: float | None
    cycle_s: float | None
    assumed_return: bool | None
    vehicles: int | None


# Functional spelling retains the GTFS endpoint field "from".
VehicleRun = TypedDict(
    "VehicleRun",
    {
        "type": Literal["fleet_row"],
        "kind": Literal["run"],
        "feed": str | None,
        "route": str,
        "trip": str,
        "block": str | None,
        "linked": bool,
        "vehicle": int,
        "order": int,
        "from": str,
        "to": str,
        "departure_s": int,
        "arrival_s": int,
        "headway_only": bool,
        "estimated": bool,
    },
)


class FleetSummary(TypedDict):
    """One route or the network total, which has a null route."""

    type: Literal["fleet_row"]
    kind: Literal["summary"]
    feed: str | None
    route: str | None
    trips: int
    headway_only: int
    estimated: int
    zero_duration: int
    linked: int
    vehicles: int
    peak: int
    peak_s: int | None
    running_s: int
    idle_s: int
    conflicts: int
    grid: FleetGrid | None
    in_service: list[int]


SupplyRow = ServiceBand | ExcludedCalls
FleetRow = VehicleRun | FleetSummary | ExcludedCalls
