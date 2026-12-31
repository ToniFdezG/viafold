"""Build the small synthetic feeds used in tests. No network or third-party packages.

The three-stop timetable comes from the original format 0.5.0 fixture.zip.
Modified for Viafold. Apache-2.0. Original attribution in licenses/journeys/NOTICE.
Viafold adds frequency service
as a separate test, retaining the weekday schedule in the original fixture.
"""

import argparse
from pathlib import Path
from zipfile import ZipFile, ZipInfo

TABLES = {
    "agency": """agency_id,agency_name,agency_url,agency_timezone
fixture,Fixture Transit,https://example.test,America/New_York
""",
    "stops": """stop_id,stop_name,stop_lat,stop_lon
A,Alpha,38.900,-77.050
X,Transfer,38.905,-77.040
B,Bravo,38.910,-77.030
""",
    "routes": """route_id,agency_id,route_short_name,route_long_name,route_type
R1,fixture,R1,First Route,3
R2,fixture,R2,Second Route,3
""",
    "trips": """route_id,service_id,trip_id,direction_id
R1,WKD,T1,0
R2,WKD,T2,0
""",
    "stop_times": """trip_id,arrival_time,departure_time,stop_id,stop_sequence
T1,08:00:00,08:00:00,A,1
T1,08:10:00,08:10:00,X,2
T2,08:15:00,08:15:00,X,1
T2,08:30:00,08:30:00,B,2
""",
    "calendar": """service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date
WKD,1,1,1,1,1,0,0,20260101,20261231
""",
}


def loop_frequencies() -> dict[str, str]:
    """Two visits to X, boarding restrictions and changing faster vehicles."""

    def clock(seconds: int) -> str:
        return f"{seconds // 3600:02}:{seconds // 60 % 60:02}:{seconds % 60:02}"

    stops = TABLES["stops"]
    for i in range(1, 20):
        if i != 10:
            stops += f"P{i},Point {i},{38.9 + i * 0.0005:.4f},{-77.05 + i * 0.001:.4f}\n"
    visits = ["A", *(f"P{i}" for i in range(1, 10)), "X", "P7", "P8", "X"]
    visits.extend(f"P{i}" for i in range(11, 20))
    visits.append("B")
    patterns = TABLES["trips"]
    calls = ["trip_id,arrival_time,departure_time,stop_id,stop_sequence,pickup_type,drop_off_type"]
    calls.extend(f"{row},0,0" for row in TABLES["stop_times"].splitlines()[1:])
    periods = ["trip_id,start_time,end_time,headway_secs,exact_times"]
    for i in range(28):
        trip = f"L{i}"
        patterns += f"R1,WKD,{trip},0\n"
        time = 7 * 3600
        # Seven profiles cross in the middle. Equal arrivals do not
        # imply equal departures because only some vehicles dwell.
        for j, stop in enumerate(visits):
            if j:
                time += 25 + (i % 7 if j <= 10 else 6 - i % 7)
            arrival = clock(time)
            if j in (5, 10, 18):
                time += i % 7
            pickup = int(j in (7, 10, 20))
            dropoff = int(j in (4, 13))
            calls.append(
                f"{trip},{arrival},{clock(time)},{stop},{j + 1},{pickup},{dropoff}"
            )
        start = 7 * 3600 + 300 * (i // 7)
        periods.append(f"{trip},{clock(start)},{clock(start + 3600)},{175 + i},0")
        periods.append(f"{trip},08:20:00,08:20:17,360,0")
    return TABLES | {
        "stops": stops,
        "trips": patterns,
        "stop_times": "\n".join(calls) + "\n",
        "frequencies": "\n".join(periods) + "\n",
    }


def sequence_cases() -> tuple[dict[str, str], dict[str, str]]:
    """Same winners for unsorted stop calls and shapes with repeated sequence values."""
    trips = """route_id,service_id,trip_id,direction_id,shape_id
R1,WKD,T1,0,out
R2,WKD,T2,0,in
"""
    times = [
        "trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled",
        "T1,08:00:00,08:00:00,A,10,0",
        "T1,08:10:00,08:10:00,X,30,1",
        "T2,08:15:00,08:15:00,X,20,0",
        "T2,08:30:00,08:30:00,B,40,1",
    ]
    shapes = [
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled",
        "out,38.900,-77.050,10,0",
        "out,38.902,-77.044,15,0.5",
        "out,38.905,-77.040,20,1",
        "in,38.905,-77.040,10,0",
        "in,38.906,-77.035,15,",
        "in,38.910,-77.030,20,1",
    ]

    def build(t: list[str], s: list[str]) -> dict[str, str]:
        return TABLES | {
            "trips": trips,
            "stop_times": "\n".join(t) + "\n",
            "shapes": "\n".join(s) + "\n",
        }

    mixed_times = [
        times[0], "T1,08:20:00,08:21:00,B,30,0.9", times[4],
        "T1,08:05:00,08:05:00,X,30,0.3", times[2], times[3], times[1],
    ]
    mixed_shapes = [
        shapes[0], "out,38.903,-77.047,15,", shapes[6],
        "in,38.907,-77.032,15,0.6", shapes[3], shapes[5],
        shapes[4], shapes[2], shapes[1],
    ]
    return build(times, shapes), build(mixed_times, mixed_shapes)


def generate(folder: Path) -> None:
    ordered, shuffled = sequence_cases()
    # Inventory counts follow retained patterns. Trips without calls and
    # backwards clocks must remain distinguishable after a graph reload.
    rejected = TABLES | {
        "stops": TABLES["stops"].replace("X,Transfer", "X ,Transfer"),
        "routes": TABLES["routes"] + "R3,fixture,R3,Unused,3\n",
        "trips": TABLES["trips"] + """R3,WKD,Empty,0
R1,WKD,Backwards,0
R2,WKD,Dwell,0
""",
        "stop_times": TABLES["stop_times"] + """Backwards,08:00:00,08:00:00,A,1
Backwards,07:59:59,08:05:00,X,2
Dwell,09:00:00,09:00:00,X,1
Dwell,09:05:00,09:04:59,B,2
""",
    }
    # A shared block changes lines and overlaps T3. The second vehicle
    # pair tests exact and nearby terminal matching at a one-minute turn.
    fleet = TABLES | {
        "stops": TABLES["stops"] + "Y,Alpha return,38.9003,-77.050\n",
        "trips": """route_id,service_id,trip_id,direction_id,block_id
R1,WKD,T1,0,run:1
R2,WKD,T2,0,run:1
R1,WKD,T3,0,run:1
R1,WKD,T4,1,
R1,WKD,T5,0,
R1,WKD,T6,1,
""",
        "stop_times": TABLES["stop_times"] + """T3,08:05:00,08:05:00,A,1
T3,08:17:00,08:17:00,X,2
T4,08:20:00,08:20:00,X,1
T4,08:32:00,08:32:00,A,2
T5,08:33:00,08:33:00,Y,1
T5,08:40:00,08:40:00,X,2
T6,08:41:00,08:41:00,X,1
T6,08:57:00,08:57:00,A,2
""",
    }
    instant = TABLES | {
        "trips": TABLES["trips"] + "R1,WKD,Turn,1\n",
        "stop_times": TABLES["stop_times"] + """Turn,08:00:00,08:00:00,X,1
Turn,08:00:00,08:00:00,A,2
""",
    }
    single_call = TABLES | {
        "trips": TABLES["trips"] + "R1,WKD,Wait,0\n",
        "stop_times": TABLES["stop_times"] + "Wait,08:00:00,08:26:00,A,1\n",
    }
    headways = TABLES | {
        "frequencies": """trip_id,start_time,end_time,headway_secs,exact_times
T1,04:00:00,05:00:00,113,0
T1,07:00:00,10:00:00,300,0
T1,21:30:00,21:31:00,600,0
"""
    }
    # This additional template is usually outside the query window.
    # Its random draw must still affect every later entry.
    headways["trips"] += "R1,WKD,Early,0\n"
    headways["stop_times"] += """Early,04:00:00,04:00:00,A,1
Early,04:30:00,04:30:00,X,2
"""
    headways["frequencies"] += "Early,04:00:00,04:45:00,190,0\n"
    # Late Friday service belongs to Friday even after midnight.
    night = TABLES | {"stop_times": TABLES["stop_times"].replace("08:", "24:")}
    # Several templates share running times, sometimes differing by one
    # second. Each period retains an independent random draw.
    dense = TABLES | {
        "frequencies": "trip_id,start_time,end_time,headway_secs,exact_times\n",
        "stops": TABLES["stops"] + "M,Market,38.901,-77.050\n",
    }
    for i in range(24):
        trip = f"F{i}"
        dense["trips"] += f"R1,WKD,{trip},0\n"
        dense["stop_times"] += (
            f"{trip},07:00:00,07:00:00,A,1\n"
            f"{trip},07:02:0{i%2},07:02:12,M,2\n"
            f"{trip},07:09:0{i%3},07:09:0{i%3},X,3\n"
        )
        dense["frequencies"] += (
            f"{trip},07:45:00,08:02:00,{300 + (i % 4) * 32},0\n"
            f"{trip},08:15:00,08:15:12,600,0\n"
        )
    # Deliberately unequal distances and an odd run time. The later
    # vehicle has complete times and can replace a faster estimated one.
    evidence = TABLES | {
        "stops": TABLES["stops"] + "M,Market,38.901,-77.050\n",
        "routes": TABLES["routes"].replace("First Route,3", "First Route,1"),
        "trips": """route_id,service_id,trip_id,direction_id,trip_headsign
R1,WKD,T1,0,Central
R1,WKD,T3,0,Park
R2,WKD,T2,0,Harbor
""",
        "stop_times": """trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint
T1,08:00:00,08:00:00,A,1,1
T1,,,M,2,0
T1,08:10:01,08:10:01,X,3,1
T3,08:02:00,08:02:00,A,1,1
T3,08:07:00,08:07:00,M,2,1
T3,08:15:00,08:15:00,X,3,1
T2,08:18:00,08:18:00,X,1,0
T2,08:30:00,08:30:00,B,2,1
""",
    }
    # The first vehicle wins at X. A later one wins at B without a transfer.
    overtaking = TABLES | {
        "trips": TABLES["trips"].replace("R2,WKD,T2", "R1,WKD,T2"),
        "stop_times": """trip_id,arrival_time,departure_time,stop_id,stop_sequence
T1,08:00:00,08:00:00,A,1
T1,08:10:00,08:10:00,X,2
T1,08:30:00,08:30:00,B,3
T2,08:05:00,08:05:00,A,1
T2,08:12:00,08:12:00,X,2
T2,08:20:00,08:20:00,B,3
""",
    }
    interchange = TABLES | {
        "stops": TABLES["stops"] + "Y,South connection,38.906,-77.038\n",
        "trips": TABLES["trips"] + "R2,WKD,T4,0\n",
        "stop_times": TABLES["stop_times"].replace("08:15:00,08:15:00,X", "08:14:47,08:14:47,Y") + """T4,08:16:00,08:16:00,Y,1
T4,08:35:00,08:35:00,B,2
""",
    }
    for name, tables in [
        ("rejected", rejected),
        ("instant", instant), ("single_call", single_call),
        ("fleet", fleet), ("fixture", TABLES), ("headways", headways), ("dense", dense),
        ("loop_frequencies", loop_frequencies()),
        ("overtaking", overtaking),
        ("ordered", ordered), ("shuffled", shuffled),
        ("evidence", evidence), ("interchange", interchange), ("night", night),
    ]:
        with ZipFile(folder / f"{name}.zip", "x") as archive:
            for table, content in tables.items():
                entry = ZipInfo(table + ".txt", (2026, 1, 1, 0, 0, 0))
                entry.create_system = 3
                archive.writestr(entry, content.encode("utf-8"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="Empty output directory")
    generate(parser.parse_args().folder)
