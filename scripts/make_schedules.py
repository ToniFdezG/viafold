"""Make a reproducible scheduled service on the bundled street grid.

Reuse the agency, weekday calendar and first route from make_timetables.
See licenses/journeys/NOTICE for the original fixture attribution.
"""

import argparse
from pathlib import Path
from shutil import copyfile

from make_network_cases import write
from make_timetables import TABLES

STOPS = 32
SPAN_SECONDS = 16 * 3600


def clock(seconds: int) -> str:
    return f"{seconds // 3600:02}:{seconds // 60 % 60:02}:{seconds % 60:02}"


def timetable(trips: int, overtake: bool, *, split: bool = False) -> dict[str, str]:
    """Every other trip can dwell until one second after the next one leaves."""
    if not 1 <= trips <= 8192:
        raise ValueError("expected 1 to 8192 trips")
    headway = SPAN_SECONDS // trips
    dwell = headway + 1 if overtake else 0
    if dwell >= 60:
        raise ValueError(
            "use at least 977 trips so overtaking leaves one second to reach the next stop"
        )

    def header(table: str) -> str:
        return TABLES[table].splitlines()[0]

    stops = [header("stops")]
    for pos in range(STOPS):
        fraction = pos / (STOPS - 1)
        lat = 38.900 + 0.01 * fraction
        lon = -77.050 + 0.02 * fraction
        stops.append(f"s{pos},Stop {pos},{lat},{lon}")

    departures = [header("trips")]
    calls = [header("stop_times")]
    for trip in range(trips):
        # The control separates the two groups without moving any clock.
        route = "R2" if split and trip % 2 else "R1"
        departures.append(f"{route},WKD,t{trip},0")
        for pos in range(STOPS):
            arrival = trip * headway + pos * 60
            wait = dwell if trip % 2 == 0 and 0 < pos < STOPS - 1 else 0
            calls.append(
                f"t{trip},{clock(arrival)},{clock(arrival + wait)},s{pos},{pos + 1}"
            )
    return TABLES | {
        "routes": TABLES["routes"]
        if split
        else "\n".join(TABLES["routes"].splitlines()[:2]) + "\n",
        "trips": "\n".join(departures) + "\n",
        "stops": "\n".join(stops) + "\n",
        "stop_times": "\n".join(calls) + "\n",
    }


def generate(folder: Path, trips: int, overtake: bool, *, split: bool = False) -> None:
    tables = timetable(trips, overtake, split=split)
    folder.mkdir()
    grid = Path(__file__).resolve().parents[1] / "tests" / "fixtures" / "grid.osm.pbf"
    copyfile(grid, folder / grid.name)
    write(folder, "grid", tables)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="New directory for the two inputs")
    parser.add_argument("trips", type=int, help="Departures across 16 hours")
    parser.add_argument(
        "--overtake",
        action="store_true",
        help="Reverse adjacent departures at intermediate stops",
    )
    args = parser.parse_args()
    try:
        generate(args.folder, args.trips, args.overtake)
    except (OSError, ValueError) as error:
        parser.error(str(error))
