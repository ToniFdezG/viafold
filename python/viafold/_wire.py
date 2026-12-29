"""Shared request and response framing for the stream and HTTP clients."""

import json
from collections.abc import Mapping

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


class ViafoldError(RuntimeError):
    """The graph, process or protocol could not be used."""


class QueryError(ViafoldError):
    """A rejected query. The network can accept the next request."""


def encode(request: Mapping[str, object], *, local: bool) -> tuple[str, bytes]:
    """Validate the operation before sending any bytes to Viafold."""
    body = dict(request)
    op = body.get("op")
    if not isinstance(op, str) or not (
        op in SINGLE or op in STREAMED or (local and op in LOCAL)
    ):
        raise QueryError("Unknown operation")
    try:
        data = json.dumps(body, allow_nan=False, separators=(",", ":")).encode() + b"\n"
    except (TypeError, ValueError, RecursionError):
        raise QueryError("Expected finite JSON values") from None
    if len(data) > 1 << 20:
        raise QueryError("Request exceeds 1 MiB")
    return op, data


class Reply:
    """Check one wire reply. A failed operation may follow partial output."""

    def __init__(self, op: str) -> None:
        self._op = op
        self._row = STREAMED.get(op)
        self._count = 0
        self._summary = False
        self.complete = False

    def read(self, data: bytes) -> Record | None:
        if self.complete:
            raise ViafoldError("Unexpected data after the final record")
        if not data.endswith(b"\n"):
            raise ViafoldError("Viafold stopped before completing the response")
        try:
            record = json.loads(data)
        except (ValueError, RecursionError):
            raise ViafoldError("Invalid response from Viafold") from None
        if not isinstance(record, dict) or not isinstance(record.get("type"), str):
            raise ViafoldError("Missing record type")
        kind = record["type"]
        if kind == "error":
            self.complete = True
            raise QueryError(record.get("message", "Query failed"))
        if self._row is None and kind == self._op:
            self.complete = True
            return record
        if self._row is not None and kind == "end":
            if type(record.get("rows")) is not int or record["rows"] != self._count:
                raise ViafoldError("Wrong number of rows")
            if self._row == "assignment_row" and not self._summary:
                raise ViafoldError("Missing assignment summary")
            self.complete = True
            return None
        if kind != self._row or self._summary:
            raise ViafoldError("Unexpected response type")
        self._summary = kind == "assignment_row" and record.get("kind") == "summary"
        self._count += 1
        return record
