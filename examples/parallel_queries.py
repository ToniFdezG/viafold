"""Run independent departure searches against one graph on a trusted host."""

import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import viafold


def arrival(client: viafold.HttpNetwork, at_s: int) -> int | None:
    trip = client.route(
        date=20260715,
        at_s=at_s,
        origin=(-77.05, 38.9),
        destination=(-77.03, 38.91),
        limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
    )
    return None if trip is None else trip["arrival_s"]


def main(graph: Path) -> None:
    departures = [28500, 28738, 28739, 28800]
    with viafold.serve(graph, workers=4, routing_threads=4) as client:
        with ThreadPoolExecutor(max_workers=4) as pool:
            arrivals = pool.map(lambda time: arrival(client, time), departures)
            for departure, result in zip(departures, arrivals, strict=True):
                print(departure, result)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
