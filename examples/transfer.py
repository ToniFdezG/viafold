"""Run with the installed package and the synthetic graph from the installation guide."""

import json
import sys
from pathlib import Path

from viafold import MatrixQuery, Network

graph = Path(sys.argv[1])
matrix: MatrixQuery = {
    "date": 20260715,
    "departures_s": [28500, 28800],
    "origins": [(-77.05, 38.9)],
    "destinations": [(-77.04, 38.905), (-77.03, 38.91)],
    "limits": {"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
}
with Network(graph) as network:
    for row in network.matrix(**matrix):
        print(json.dumps(row["minutes"]))
    journey = network.route(
        date=20260715,
        at_s=30601,
        arrive_by=True,
        origin=(-77.05, 38.9),
        destination=(-77.03, 38.91),
        limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
    )
    if journey is not None:
        print(journey["departure_s"], journey["arrival_s"], journey["estimated"])
