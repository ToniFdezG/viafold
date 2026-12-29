"""Run the remaining project page calculations on the transfer tutorial graph.

Pass the path to the saved synthetic graph. The Parquet file is temporary.
"""

import sys
import tempfile
from pathlib import Path

import viafold


def analyze(network: viafold.Network) -> None:
    day = 20260715
    start = 28500
    alpha = (-77.05, 38.900)
    transfer = (-77.04, 38.905)
    bravo = (-77.03, 38.910)
    limits: viafold.Limits = {"walk_minutes": 5, "trip_minutes": 60, "rides": 2}

    contours = network.reach(
        date=day, at_s=start, origin=alpha, limits=limits, cutoffs=[5, 20, 40], zoom=12
    )
    for feature in contours["collection"]["features"]:
        print("Contour (min)", feature["properties"]["cutoff_minutes"])

    for load in network.assign(
        query={
            "date": day,
            "at_s": [start],
            "origins": [alpha],
            "destinations": [bravo],
            "limits": limits,
        },
        demand=[{"origin": 0, "destination": 0, "passengers": 12}],
    ):
        if load["kind"] == "segment":
            print("Passengers", load["route"], load["load"])

    for service in network.fleet(date=day):
        if service["kind"] == "summary" and service["route"] is None:
            print("Vehicles", service["vehicles"], "peak", service["peak"])

    saved = network.export_matrix(
        "times.parquet",
        date=day,
        departures_s=[start, 28800],
        origins=[alpha],
        destinations=[transfer, bravo],
        limits=limits,
    )
    print("Parquet rows", saved["rows"], "nulls", saved["nulls"])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as output:
        with viafold.Network(Path(sys.argv[1]), output_dir=output) as graph:
            analyze(graph)
