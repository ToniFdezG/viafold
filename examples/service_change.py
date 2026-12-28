"""How many jobs can a traveler reach before and after a line closure?

Use the synthetic grid and fixture.zip from docs/first-journey.md.
"""

import sys
from pathlib import Path

import viafold

DATE = 20260715
ORIGIN = (-77.05, 38.9)
TRANSFER = (-77.04, 38.905)
BRAVO = (-77.03, 38.91)


def compare(network: viafold.Network) -> None:
    readings = network.clock(
        date=DATE,
        times=[
            {"local": "2026-07-15T07:55:00"},
            {"local": "2026-07-15T08:30:00"},
            {"local": "2026-07-15T08:30:01"},
        ],
    )["times"]
    start, early, on_time = [reading["at_s"] for reading in readings]
    limits: viafold.Limits = {"walk_minutes": 5, "trip_minutes": 60, "rides": 2}
    closed: viafold.Limits = {
        **limits,
        "route_filter": {"exclude": [{"feed": "fixture", "route": "R2"}]},
    }
    # Keep weights in the same order as destinations. Apply the cutoff
    # to the underlying seconds before displaying whole minutes.
    for scenario, rules in [("Both lines", limits), ("R2 closed", closed)]:
        for score in network.accessibility(
            date=DATE,
            departures_s=[start],
            origins=[ORIGIN],
            destinations=[TRANSFER, BRAVO],
            limits=rules,
            opportunities=[[3, 5]],
            cutoffs=[15, 16, 35, 36],
        ):
            print(scenario, score["values"])

    # This request uses the original service. Inspect the status before
    # reading times, since a missing journey has no departure or arrival.
    for row in network.journey_matrix(
        date=DATE,
        at_s=[early, on_time],
        arrive_by=True,
        origins=[ORIGIN],
        destinations=[BRAVO],
        limits=limits,
    ):
        cell = row["cells"][0]
        if cell["status"] == "found":
            print(row["at_s"], "leave at", cell["departure_s"])
        else:
            print(row["at_s"], cell["status"])


if __name__ == "__main__":
    with viafold.Network(Path(sys.argv[1])) as graph:
        compare(graph)
