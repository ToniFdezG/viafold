"""One page on the selected graph snapshot. All IDs are local to a feed."""

from typing import Literal, TypedDict

from ._types import Point


class CatalogueCursor(TypedDict):
    """Last key of a non-final page, returned as next."""

    feed: str
    id: str


class Near(TypedDict):
    """Inclusive radius, in metres, from a longitude and latitude."""

    point: Point
    radius_m: float


class _Filters(TypedDict, total=False):
    feed: str
    id: str
    text: str
    date: int
    max_results: int
    after: CatalogueCursor


class StopsQuery(_Filters, total=False):
    """Use a feed with an exact id or route. A west > east box wraps."""

    route: str
    bbox: tuple[float, float, float, float] | list[float]
    near: Near


class CatalogueStop(TypedDict):
    """Published location and street linkage. Distance is straight-line."""

    feed: str
    id: str
    name: str | None
    point: list[float] | None
    distance_m: float | None
    linked: bool
    mapped_station: bool
    wheelchair_boarding: bool | None


class Stops(TypedDict):
    """Locations in distance order when requested, then by feed and ID."""

    type: Literal["stops"]
    stops: list[CatalogueStop]
    next: CatalogueCursor | None


class RoutesQuery(_Filters, total=False):
    """Use a feed with an exact id or stop. Supply an uppercase mode."""

    stop: str
    mode: str


class CatalogueRoute(TypedDict):
    """A line and its matching scheduled trips and frequency templates."""

    feed: str
    id: str
    short_name: str | None
    long_name: str | None
    agency_id: str | None
    agency_name: str | None
    route_type: int
    mode: str | None
    patterns: int
    scheduled_trips: int
    frequency_templates: int
    example_trip: str | None


class Routes(TypedDict):
    """One row per line in feed and ID order."""

    type: Literal["routes"]
    routes: list[CatalogueRoute]
    next: CatalogueCursor | None
