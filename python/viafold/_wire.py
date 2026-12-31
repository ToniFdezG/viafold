"""Shared request and response framing for the stream and HTTP clients."""

import json
from collections.abc import Mapping
from typing import NamedTuple

from ._types import Record

STREAMED = {
    "assign": "assignment_row",
    "assign_frequency": "assignment_row",
    "supply": "supply_row",
    "fleet": "fleet_row",
    "journey_matrix": "journey_row",
    "journey_durations": "duration_row",
    "matrix": "row",
    "accessibility": "score",
}
SINGLE = {
    "alerts",
    "facilities",
    "catchment",
    "clock",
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
LOCAL = {"export", "refresh"}


# Never display a remote recovery message, a path or a graph's producer.
# Older commands have no separate exit status for graph failures.
GRAPH_EXITS = {
    10: "graph_missing",
    11: "graph_archive",
    12: "graph_version",
    13: "graph_unreadable",
}
_RECOVERY = {
    "graph_missing": "Check the graph path or build the saved graph first.",
    "graph_archive": "For GTFS, use viafold.build with an OSM PBF and the ZIP, then open the saved graph.",
    "graph_version": "Use a compatible version or rebuild from the original inputs.",
    "graph_unreadable": "Check the file, permissions and size limit. Use a verified graph copy.",
    "engine_interrupted": "Discard partial output and reconnect before starting another request.",
    "invalid_query": "Check the operation, fields, types and size of the request.",
    "query_failed": "Discard partial output and check the request and service policy.",
    "unknown_graph": "Use a graph ID configured on this server.",
}


class ViafoldError(RuntimeError):
    """A failed operation with a stable code and a suggested recovery step."""

    code = "viafold_error"

    def __init__(self, *args: object, code: str | None = None) -> None:
        super().__init__(*args)
        if code is not None:
            self.code = code

    @property
    def recovery(self) -> str:
        """A local suggestion only. Viafold never retries a failed request."""
        return _RECOVERY.get(
            self.code, "Check the operation and the local Viafold configuration."
        )


class QueryError(ViafoldError):
    """A rejected query. The network can accept the next request."""

    code = "query_failed"


class _MatrixShape(NamedTuple):
    """The axes promised by a single request. Never retain point coordinates."""

    origins: int
    columns: int
    clocks: tuple[int, ...]
    percentiles: tuple[int, ...]
    arrive_by: bool

    @property
    def rows(self) -> int:
        return self.origins * len(self.clocks) * (len(self.percentiles) or 1)

    def verify(self, index: int, record: Record) -> None:
        # Matrix rows are clock-major. Journey rows are origin-major.
        if self.percentiles:
            pair, rank = divmod(index, len(self.percentiles))
            sample, origin = divmod(pair, self.origins)
            clock = record.get("departure_s")
            values = record.get("minutes")
            extra = (
                type(record.get("percentile")) is int
                and record["percentile"] == self.percentiles[rank]
            )
        else:
            origin, sample = divmod(index, len(self.clocks))
            clock = record.get("at_s")
            values = record.get(
                "cells" if record["type"] == "journey_row" else "duration_s"
            )
            extra = record.get("arrive_by") is self.arrive_by
        if not (
            index < self.rows
            and type(record.get("sample")) is int
            and record["sample"] == sample
            and type(record.get("origin")) is int
            and record["origin"] == origin
            and type(clock) is int
            and clock == self.clocks[sample]
            and isinstance(values, list)
            and len(values) == self.columns
            and extra
        ):
            raise ViafoldError(
                "Matrix row does not match the request", code="engine_interrupted"
            )


def _integer_axis(values: object, limit: int) -> tuple[int, ...]:
    # Match the JSON encoder's integer value even for IntEnum members.
    if not isinstance(values, (tuple, list)) or not 1 <= len(values) <= limit:
        return ()
    result = []
    for value in values:
        if not isinstance(value, int) or isinstance(value, bool):
            return ()
        result.append(int.__int__(value))
    return tuple(result)


def _matrix_shape(op: str, body: Mapping[str, object]) -> _MatrixShape | None:
    if op not in ("matrix", "journey_matrix", "journey_durations"):
        return None
    origins, destinations = body.get("origins"), body.get("destinations")
    clocks = (
        _integer_axis(body.get("departures_s"), 1440)
        if op == "matrix"
        else _integer_axis(body.get("at_s"), 64)
    )
    # Leave invalid requests to the command. An error may follow partial output.
    if not (
        isinstance(origins, (tuple, list))
        and 1 <= len(origins) <= 4096
        and isinstance(destinations, (tuple, list))
        and 1 <= len(destinations) <= 4096
        and clocks
    ):
        return None
    ranks: tuple[int, ...] = ()
    if op == "matrix":
        sampling = body.get("sampling", {})
        if not isinstance(sampling, dict):
            return None
        ranks = _integer_axis(sampling.get("percentiles", (50,)), 5)
        if not ranks:
            return None
        ranks = tuple(sorted(ranks))
    return _MatrixShape(
        len(origins),
        len(destinations),
        clocks,
        ranks,
        body.get("arrive_by") is True,
    )


def encode(request: Mapping[str, object], *, local: bool) -> tuple[str, bytes]:
    """Validate the operation before sending any bytes to Viafold."""
    body = dict(request)
    op = body.get("op")
    if not isinstance(op, str) or not (
        op in SINGLE or op in STREAMED or (local and op in LOCAL)
    ):
        raise QueryError("Unknown operation", code="invalid_query")
    try:
        data = json.dumps(body, allow_nan=False, separators=(",", ":")).encode() + b"\n"
    except (TypeError, ValueError, RecursionError):
        raise QueryError("Expected finite JSON values", code="invalid_query") from None
    if len(data) > 1 << 20:
        raise QueryError("Request exceeds 1 MiB", code="invalid_query")
    return op, data


class Reply:
    """Check one wire reply. A failed operation may follow partial output."""

    def __init__(self, op: str, request: Mapping[str, object] | None = None) -> None:
        self._shape = _matrix_shape(op, request) if request is not None else None
        self._op = op
        self._row = STREAMED.get(op)
        self._count = 0
        self._summary = False
        self.complete = False

    def read(self, data: bytes) -> Record | None:
        if self.complete:
            raise ViafoldError("Unexpected data after the final record")
        if not data.endswith(b"\n"):
            raise ViafoldError(
                "Viafold stopped before completing the response",
                code="engine_interrupted",
            )
        try:
            record = json.loads(data)
        except (ValueError, RecursionError):
            raise ViafoldError("Invalid response from Viafold") from None
        if not isinstance(record, dict) or not isinstance(record.get("type"), str):
            raise ViafoldError("Missing record type")
        kind = record["type"]
        if kind == "error":
            self.complete = True
            if record.get("code") == "invalid_query":
                raise QueryError("Invalid Viafold request", code="invalid_query")
            raise QueryError(record.get("message", "Query failed"))
        if self._row is None and kind == self._op:
            self.complete = True
            return record
        if self._row is not None and kind == "end":
            if type(record.get("rows")) is not int or record["rows"] != self._count:
                raise ViafoldError("Wrong number of rows")
            if self._shape is not None and self._count != self._shape.rows:
                raise ViafoldError(
                    "Incomplete matrix response", code="engine_interrupted"
                )
            if self._row == "assignment_row" and not self._summary:
                raise ViafoldError("Missing assignment summary")
            self.complete = True
            return None
        if kind != self._row or self._summary:
            raise ViafoldError("Unexpected response type")
        if self._shape is not None:
            self._shape.verify(self._count, record)
        self._summary = kind == "assignment_row" and record.get("kind") == "summary"
        self._count += 1
        return record
