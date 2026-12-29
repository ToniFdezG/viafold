"""Translate a request shape to an explicit unit for load experiments.

These counts describe the input. They are not predictions of execution
time or memory. Preserve duplicates and count each supplied service time.
"""

from collections.abc import Mapping


UNITS = ("calls", "endpoints", "pairs")


def _length(query: Mapping[str, object], name: str) -> int:
    values = query.get(name)
    if not isinstance(values, list) or not values:
        raise ValueError(f"Work accounting requires a nonempty {name} list")
    return len(values)


def charge(query: Mapping[str, object], unit: str) -> int:
    """Count calls, starting points or OD pairs before sending a request."""
    if unit not in UNITS:
        raise ValueError("Unknown unit of work")
    operation = query.get("op")
    if unit == "calls" or operation == "route":
        return 1
    if operation == "matrix" and "sampling" not in query:
        clocks = _length(query, "departures_s")
        reverse = False
    elif operation in ("journey_matrix", "journey_durations"):
        clocks = _length(query, "at_s")
        arrive_by = query.get("arrive_by", False)
        if not isinstance(arrive_by, bool):
            raise ValueError("Expected a boolean arrive_by flag")
        reverse = arrive_by
    else:
        raise ValueError("Use routes or explicit unsampled time or journey matrices")
    origins = _length(query, "origins")
    destinations = _length(query, "destinations")
    if unit == "endpoints":
        return clocks * (destinations if reverse else origins)
    return clocks * origins * destinations
