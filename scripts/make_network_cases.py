"""Generate independent small GTFS cases for identity, calendar and rule tests."""

from pathlib import Path
import sys
from zipfile import ZipFile, ZipInfo


def network(zone: str = "America/New_York") -> dict[str, str]:
    """Two lines share an interchange. Both serve two departures."""
    return {
        "agency": f"""agency_id,agency_name,agency_url,agency_timezone
ops,City Cooperative,https://example.test/ops,{zone}
""",
        "routes": """route_id,agency_id,route_short_name,route_type
L:1,ops,1,3
L:2,ops,2,2
""",
        "stops": """stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station
A,Αγορά,38.900,-77.050,0,
H,Centro,38.905,-77.040,1,
H:1,駅,38.905,-77.040,0,H
B,Musée,38.910,-77.030,0,
""",
        "trips": """route_id,service_id,trip_id,trip_headsign
L:1,S,A:1,駅
L:1,S,A:2,駅
L:2,S,B:1,Musée
L:2,S,B:2,Musée
""",
        "stop_times": """trip_id,arrival_time,departure_time,stop_id,stop_sequence
A:1,08:00:00,08:00:00,A,1
A:1,08:10:00,08:10:00,H:1,2
A:2,08:02:00,08:02:00,A,1
A:2,08:12:00,08:12:00,H:1,2
B:1,08:15:00,08:15:00,H:1,1
B:1,08:30:00,08:30:00,B,2
B:2,08:25:00,08:25:00,H:1,1
B:2,08:40:00,08:40:00,B,2
""",
        "calendar": """service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date
S,1,1,1,1,1,0,0,20260101,20261231
""",
        "calendar_dates": """service_id,date,exception_type
S,20260716,2
S,20260718,1
""",
    }


def write(folder: Path, key: str, tables: dict[str, str]) -> None:
    with ZipFile(folder / f"{key}.zip", "x") as archive:
        for name, content in tables.items():
            entry = ZipInfo(f"{name}.txt", (2026, 1, 1, 0, 0, 0))
            entry.create_system = 3
            archive.writestr(entry, content.encode("utf-8"))


def stations(folder: Path, base: dict[str, str]) -> None:
    """One-way entrances, isolated exit, parallel stairs and slower elevator."""
    line = base | {
        "stops": """stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,wheelchair_boarding,stop_access
S,Origin,38.900,-77.050,1,,1,
N,North entrance,38.900,-77.050,2,S,0,
G,Concourse,38.900,-77.050,3,S,0,
A,Departure,38.900,-77.050,0,S,0,0
H,Centro,38.905,-77.040,1,,1,
E,Entrance,38.905,-77.040,2,H,1,
H:1,Arrival,38.905,-77.040,0,H,0,
H:2,Departure,38.905,-77.040,0,H,1,
H:3,Bus stop,38.905,-77.040,0,H,0,1
D,Destination,38.910,-77.030,1,,1,
B,Arrival,38.910,-77.030,0,D,1,
O,Exit,38.910,-77.030,2,D,0,
""",
        "trips": """route_id,service_id,trip_id,trip_headsign,wheelchair_accessible
L:1,S,A:1,Centro,1
L:1,S,A:2,Centro,2
L:2,S,B:1,Musée,1
L:2,S,B:2,Musée,1
""",
        "stop_times": base["stop_times"].replace("15:00,H:1", "15:00,H:2").replace("25:00,H:1", "25:00,H:2"),
        "pathways": """pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional,length,traversal_time,stair_count,max_slope,min_width,signposted_as,reversed_signposted_as
north,N,G,6,0,4,5,,,1.20,To trains,
stairs,G,A,2,1,7,10,-10,,,Platform A,Exit
lift,G,A,5,1,0,45,,,1.3,Elevator to A,Elevator up
east,E,H:1,1,0,25,,,,1,Trains,
transfer,H:1,H:2,1,1,100,245,,0.03,1.20,Platform 2,Platform 1
short,H:1,H:2,4,1,30,30,,,,Escalator,Escalator
exit,B,O,7,0,8,7,,,1.3,Way out,
""",
    }
    line["stop_times"] = line["stop_times"].replace("08:02:00", "07:02:00").replace(
        "08:12:00", "07:12:00"
    )
    write(folder, "pathways", line)
    # The first connection has 300 seconds. A 61-second margin after
    # the published minimum misses it by exactly one second.
    write(folder, "station_change", line | {
        "transfers": "from_stop_id,to_stop_id,transfer_type,min_transfer_time\nH:1,H:2,2,240\n"
    })
    # Keep the indoor times but place both gates clear of their street
    # projections. Only a passenger at the published point starts inside.
    write(folder, "station_entrances", line | {
        "stops": line["stops"]
        .replace("N,North entrance,38.900,-77.050,", "N,North entrance,38.90012073,-77.04960031,")
        .replace("O,Exit,38.910,-77.030,", "O,Exit,38.90987133,-77.03050031,")
    })
    # Only the street can connect the one-way exit to the other station.
    # Place the exit on the approach in make_station_streets.py.
    write(folder, "station_street_transfer", line | {
        "stops": line["stops"].split("H,Centro,")[0]
        + """H,West,38.905,-77.040,1,,1,
E,West exit,38.905040,-77.039600,2,H,1,
H:1,Arrival,38.905,-77.040,0,H,1,0
J,East,38.905,-77.038,1,,1,
F,East entrance,38.905,-77.038,2,J,1,
H:2,Departure,38.905,-77.038,0,J,1,0
D,Destination,""" + line["stops"].split("D,Destination,")[1],
        "pathways": line["pathways"].split("east,E,")[0]
        + """out,H:1,E,7,0,6,6,,,1.20,To street,
in,F,H:2,6,0,9,9,,,1.20,To trains,
exit,B,O,7,0,8,7,,,1.3,Way out,
""",
    })
    write(folder, "station_fractional", line | {
        "pathways": line["pathways"].replace("1,1,100,245,", "1,1,239.2,,")
    })
    # Two walks just below a 239-second transfer boundary. Rounding
    # either split separately loses the departure. The entry stairs
    # have a count and two positions but no length or traversal time.
    write(folder, "station_clock", line | {
        "stops": line["stops"].replace("Concourse,38.900,", "Concourse,38.90010,")
        + "J,Junction,38.905,-77.040,3,H,0,\n",
        "pathways": line["pathways"]
        .replace("2,1,7,10,-10", "2,1,,,-31")
        .replace("transfer,H:1,H:2,1,1,100,245,", "transfer,H:1,J,1,1,119.4,,")
        .replace("short,H:1,H:2,4,1,30,30,", "short,J,H:2,1,1,119.6,,"),
    })
    # Two regular platforms 2.5 levels apart. Untimed lifts are
    # distinct from the fixed clock in the original fixture.
    stops = "\n".join(
        row + "," + {"stop_id": "level_id", "H:1": "low", "H:2": "high"}.get(
            row.partition(",")[0], ""
        )
        for row in line["stops"].splitlines()
    ) + "\n"
    levels = line | {
        "stops": stops.replace("Origin,38.900,", "Origin,38.90010,")
        .replace("Concourse,38.900,-77.050,3", "Concourse,,,3"),
        "levels": "level_id,level_index\nlow,-1\nhigh,1.5\n",
        "pathways": line["pathways"]
        .replace("east,E,H:1,1,0,25", "east,E,H:1,1,0,37.1856")
        .replace("lift,G,A,5,1,0,45", "lift,G,A,5,1,0,")
        .replace("2,1,7,10,-10", "2,1,,,-10")
        .replace("short,H:1,H:2,4,1,30,30,", "short,H:1,H:2,5,1,0,,"),
    }
    write(folder, "station_levels", levels)
    write(folder, "station_duplicate_level", levels | {
        "levels": levels["levels"] + "low,2\n",
    })
    write(folder, "indoor", line | {
        "stops": line["stops"].replace("Concourse,38.900,-77.050,3", "Concourse,,,3"),
        "pathways": line["pathways"]
        .replace("2,1,7,10,-10", "2,1,,,-10")
        .replace("7,0,8,7,", "7,0,,,")
        + "unpriced,G,N,1,0,,,,,,,,\n",
    })
    # A later departure shares a route and platforms with a vehicle
    # marked inaccessible. B:1 has an unknown declaration.
    write(folder, "vehicle_rules", base | {
        "trips": line["trips"].replace("A:1,Centro,1", "A:1,Centro,2")
        .replace("A:2,Centro,2", "A:2,Centro,1")
        .replace("B:1,Musée,1", "B:1,Musée,0"),
        "stops": """stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,wheelchair_boarding
A,Αγορά,38.900,-77.050,0,,1
H,Centro,38.905,-77.040,1,,1
H:1,駅,38.905,-77.040,0,H,0
B,Musée,38.910,-77.030,0,,1
""",
    })
    for name, old, new in [
        ("pathway_unknown", "lift,G,A", "lift,G,Z"),
        ("pathway_duplicate", "lift,G,A", "stairs,G,A"),
        ("pathway_gate", "exit,B,O,7,0", "exit,B,O,7,1"),
        ("pathway_negative", "0,45,", "0,-1,"),
        ("pathway_direct", "east,E,H:1", "east,E,H:3"),
    ]:
        write(folder, name, line | {"pathways": line["pathways"].replace(old, new)})
    write(folder, "pathway_blocked", line | {"stops": line["stops"].replace(
        "Departure,38.900,-77.050,0,S,0", "Departure,38.900,-77.050,0,S,2")})


def linked(folder: Path, base: dict[str, str], cross: dict[str, str]) -> None:
    """A later arrival can be the only trip that continues on this vehicle."""
    header = (
        "from_stop_id,to_stop_id,transfer_type,min_transfer_time,"
        "from_route_id,to_route_id,from_trip_id,to_trip_id\n"
    )
    link = ",,4,,,,A:2,B:1\n"
    for name, rules in {
        "through": link,
        "reboard": "H,H:1,5,,L:1,L:2,A:2,B:1\n",
        "wrong_endpoint": "A,H,4,,,,A:2,B:1\n",
        "duplicate_link": link + link.replace(",4,", ",5,"),
        "missing_trip": link.replace("B:1", ""),
    }.items():
        write(folder, name, base | {"transfers": header + rules})
    write(folder, "through_night", cross | {"transfers": header + link})
    write(folder, "through_frequency", base | {
        "transfers": header + link,
        "frequencies": "trip_id,start_time,end_time,headway_secs,exact_times\n"
        "B:1,08:15:00,08:25:00,300,1\n",
    })
    # One onward vehicle is inaccessible. An inaccessible platform
    # only matters to passengers actually entering or leaving a vehicle.
    def annotated(table: str, column: str, restricted: str) -> str:
        names, *values = base[table].splitlines()
        return names + "," + column + "\n" + "".join(
            row + (",2\n" if row.startswith(restricted) else ",1\n") for row in values
        )
    write(folder, "through_access", base | {
        "transfers": header + link + "H:1,H:1,4,,,,A:2,B:2\n",
        "trips": annotated("trips", "wheelchair_accessible", "L:2,S,B:1,"),
        "stops": annotated("stops", "wheelchair_boarding", "H:1,"),
    })
    # Two branches. The fast branch ends in a third service. At the split
    # riders must stay on board and the train changes platforms.
    write(folder, "split", base | {
        "stops": base["stops"] + "H:2,Other platform,38.906,-77.038,0,H\n"
        "J,Junction,38.907,-77.035,0,\n",
        "routes": base["routes"] + "L:3,ops,3,2\n",
        "trips": base["trips"] + "L:3,S,C:1,Musée\n",
        "transfers": header + "H,H:2,4,,L:1,L:2,A:2,B:1\n"
        "H:1,H:1,4,,,,A:2,B:2\nJ,J,4,,,,B:1,C:1\n",
        "stop_times": """trip_id,arrival_time,departure_time,stop_id,stop_sequence,pickup_type,drop_off_type
A:1,08:00:00,08:00:00,A,1,0,0
A:1,08:10:00,08:10:00,H:1,2,0,0
A:2,08:02:00,08:02:00,A,1,0,0
A:2,08:12:00,08:12:00,H:1,2,0,1
B:1,08:12:30,08:12:30,H:2,1,1,0
B:1,08:20:00,08:20:00,J,2,0,1
B:2,08:13:00,08:13:00,H:1,1,1,0
B:2,08:40:00,08:40:00,B,2,0,0
C:1,08:20:00,08:20:00,J,1,1,0
C:1,08:30:00,08:30:00,B,2,0,0
""",
    })

def crowded(folder: Path, base: dict[str, str]) -> None:
    """The nearest 201 platforms on either side have no morning service."""
    tables = base.copy()
    for stop, lat, lon in (("X", 38.901, -77.050), ("Y", 38.909, -77.030)):
        tables["trips"] += f"L:1,S,early-{stop},Yard\n"
        for index in range(201):
            key = f"{stop}{index}"
            tables["stops"] += f"{key},Bay {key},{lat},{lon},0,\n"
            clock = f"01:{index // 60:02}:{index % 60:02}"
            tables["stop_times"] += f"early-{stop},{clock},{clock},{key},{index+1}\n"
    write(folder, "crowded", tables)

def frequency_assignment(folder: Path, base: dict[str, str]) -> None:
    """Three parallel choices and a scheduled transfer in the same service band."""
    line = base | {
        "routes": base["routes"] + "M,ops,M,3\nX,ops,X,3\n",
        "stops": base["stops"] + "C,Intermediate,38.902,-77.045,0,\n",
        "trips": base["trips"].replace("L:1,S,A:2,駅", "M,S,medium,駅\nX,S,slow,駅"),
        "stop_times": base["stop_times"].replace(
            "A:2,08:02:00,08:02:00,A,1\nA:2,08:12:00,08:12:00,H:1,2",
            "medium,08:00:00,08:00:00,A,1\n"
            "medium,08:05:00,08:05:30,C,2\n"
            "medium,08:11:00,08:11:00,H:1,3\n"
            "slow,08:00:00,08:00:00,A,1\n"
            "slow,08:15:00,08:15:00,H:1,2",
        ),
        "frequencies": """trip_id,start_time,end_time,headway_secs,exact_times
A:1,08:00:00,09:00:00,600,0
medium,08:00:00,09:00:00,300,1
slow,08:00:00,09:00:00,100,0
""",
    }
    write(folder, "frequency_assignment", line)
    # The first onward departure is unavailable only after arriving via line M.
    write(folder, "frequency_change", line | {
        "transfers": "from_stop_id,to_stop_id,transfer_type,from_route_id,to_trip_id\n"
                     "H:1,H:1,3,M,B:1\n",
    })


def generate(folder: Path) -> None:
    base = network()
    write(folder, "weekday", base)
    # Independent checks of a sparse cell, one missing estimate and a
    # positionless indoor node. These stops are only for feed diagnostics.
    write(folder, "population", base | {
        "stops": base["stops"]
        + "Sparse,Remote,1.375,-91.875,0,\n"
        + "Unknown,Offshore,0,0,0,\n"
        + "Indoor,Concourse,,,3,H\n",
    })
    # Feeder alternatives can share both their departure and onward trip.
    # A minute of extra running time must be inclusive at a stop and the door.
    tied = base.copy()
    for route_id, trip_id, arrival in [
        ("tie", "T", "08:10:00"),
        ("plus|60", "U", "08:11:00"),
        ("plus|61", "V", "08:11:01"),
    ]:
        tied["routes"] += f"{route_id},ops,1,3\n"
        tied["trips"] += f"{route_id},S,{trip_id},駅\n"
        tied["stop_times"] += (
            f"{trip_id},08:00:00,08:00:00,A,1\n"
            f"{trip_id},{arrival},{arrival},H:1,2\n"
        )
    write(folder, "route_ties", tied)
    # Reaching the fastest feeder takes a longer access walk. A walking
    # tie preference must not extend the requested arrival margin.
    write(folder, "route_walk", tied | {
        "stops": tied["stops"] + "D,Road,38.900,-77.049,0,\n",
        "stop_times": tied["stop_times"].replace("08:00:00,A,1", "08:00:00,D,1", 2),
    })
    # A faster single vehicle ends at another stop by the destination.
    # After the egress walk the route margin compares door clocks only.
    write(folder, "route_egress", base | {
        "stops": base["stops"] + "C,Gate,38.910,-77.030,0,\n",
        "routes": base["routes"] + "L:3,ops,3,3\n",
        "trips": base["trips"] + "L:3,S,C:1,Gate\n",
        "stop_times": base["stop_times"] + (
            "C:1,08:00:00,08:00:00,A,1\n"
            "C:1,08:29:30,08:29:30,C,2\n"
        ),
    })
    crowded(folder, base)
    frequency_assignment(folder, base)
    stations(folder, base)
    cross = {k: v for k, v in base.items() if not k.startswith("calendar")}
    cross["trips"] = """route_id,service_id,trip_id,trip_headsign
L:1,west,A:1,駅
L:1,west,A:2,駅
L:2,east,B:1,Musée
L:2,east,B:2,Musée
"""
    cross["stop_times"] = """trip_id,arrival_time,departure_time,stop_id,stop_sequence
A:1,23:55:00,23:55:00,A,1
A:1,24:05:00,24:05:00,H:1,2
A:2,24:02:00,24:02:00,A,1
A:2,24:06:00,24:06:00,H:1,2
B:1,00:10:00,00:10:00,H:1,1
B:1,00:20:00,00:20:00,B,2
B:2,01:10:00,01:10:00,H:1,1
B:2,01:20:00,01:20:00,B,2
"""
    cross["calendar_dates"] = """service_id,date,exception_type
west,20260717,1
east,20260718,1
west,20260307,1
east,20260308,1
west,20261031,1
east,20261101,1
west,20261231,1
east,20270101,1
west,20260721,1
"""
    linked(folder, base, cross)
    write(folder, "cross_calendar", cross)
    # Independent reference with both lines on one long Friday service.
    rolled = cross | {
        "trips": cross["trips"].replace(",east,", ",west,"),
        "stop_times": cross["stop_times"].replace("00:10:00", "24:10:00")
        .replace("00:20:00", "24:20:00").replace("01:10:00", "25:10:00")
        .replace("01:20:00", "25:20:00"),
        "calendar_dates": "service_id,date,exception_type\nwest,20260717,1\n",
    }
    write(folder, "rolled_calendar", rolled)
    for name, tables, hour in [
        ("cross_frequency", cross, "00"), ("rolled_frequency", rolled, "24")
    ]:
        write(folder, name, tables | {
            "frequencies": "trip_id,start_time,end_time,headway_secs,exact_times\n"
                           f"B:1,{hour}:10:00,{hour}:30:00,300,0\n",
        })
    loop = base | {
        "trips": "route_id,service_id,trip_id,trip_headsign\nL:1,S,loop,Musée\n",
        "stop_times": """trip_id,arrival_time,departure_time,stop_id,stop_sequence
loop,08:08:00,08:08:30,A,42
loop,08:00:00,08:00:00,A,0
loop,08:04:00,08:04:00,H:1,15
loop,08:20:00,08:20:00,B,100
""",
    }
    write(folder, "loop", loop)
    # Force more diagnostics than fit in the public sample. Include sensitive
    # ids and values to verify that the report exposes only schema metadata.
    invalid = base["stops"] + "".join(
        f"private-id-{i},Private name,private-value,-77.043,0,\n" for i in range(70)
    )
    write(folder, "invalid_records", base | {"stops": invalid})
    write(folder, "mixed_clock", network("Asia/Tokyo"))
    # Feed-local IDs are deliberately reused. This operator only runs Sundays.
    other = {k: v for k, v in base.items() if not k.startswith("calendar")}
    other["calendar_dates"] = "service_id,date,exception_type\nS,20260719,1\n"
    other["stop_times"] = other["stop_times"].replace("08:", "09:")
    write(folder, "sunday", other)
    header = (
        "from_stop_id,to_stop_id,transfer_type,min_transfer_time,"
        "from_route_id,to_route_id,from_trip_id,to_trip_id\n"
    )
    for key, rows in {
        "station_minimum": "H,H,2,301,,,,\n",
        "station_closed": "H,H,3,,,,,\n",
        "later_inbound": "H:1,H:1,3,,,,A:1,B:1\n",
        "specific_change": "H,H,3,,,,,\nH:1,H:1,2,300,L:1,L:2,A:1,B:1\n",
        "bad_change": "H,H,2,,,,,\n",
    }.items():
        write(folder, key, base | {"transfers": header + rows})
    shifted = base["stops"] + "H:2,West,38.906,-77.038,0,H\n"
    calls = base["stop_times"].replace("15:00,H:1", "15:00,H:2").replace("25:00,H:1", "25:00,H:2")
    write(folder, "different_platforms", base | {
        "stops": shifted,
        "stop_times": calls,
        "transfers": header + "H:1,H:2,2,300,,,,\nH:2,H:1,3,,,,,\n",
    })
    # A and B have service in both directions. Each transfer has five
    # minutes, including the margin, to cross the grid diagonal.
    walking = base | {
        "stops": shifted,
        "trips": base["trips"].split("L:1,S,A:2")[0]
        + """L:2,S,B:1,East
L:2,S,return-B,West
L:1,S,return-A,Origin
""",
        "stop_times": calls.split("A:2")[0] + """B:1,08:15:00,08:15:00,H:2,1
B:1,08:30:00,08:30:00,B,2
return-B,08:00:00,08:00:00,B,1
return-B,08:10:00,08:10:00,H:2,2
return-A,08:15:00,08:15:00,H:1,1
return-A,08:30:00,08:30:00,A,2
""",
    }
    write(folder, "walking_transfer", walking)
    # Move the interchange to the two landings in the endpoint maps.
    write(folder, "landing_transfer", walking | {
        "stops": shifted.replace("38.905,-77.040", "38.911,-77.048")
        .replace("38.906,-77.038", "38.911,-77.046")
    })
    # Move H:1 about six metres past the end of the one-way spur.
    write(folder, "landing_spur", walking | {
        "stops": shifted.replace("38.905,-77.040", "38.911,-77.050070")
    })
    # On barriers.osm.pbf the platforms are opposite ends of one fixed
    # stair flight. The early connection leaves only five minutes.
    write(folder, "stair_transfer", base | {
        "stops": shifted.replace("38.905", "38.901").replace("38.906", "38.901"),
        "stop_times": calls,
    })
    # Two starts five minutes apart, the end of the period is exclusive.
    timed = base | {
        "trips": base["trips"].split("L:1,S,A:2")[0],
        "stop_times": base["stop_times"].split("A:2")[0],
        "frequencies": "trip_id,start_time,end_time,headway_secs,exact_times\nA:1,08:00:00,08:10:00,300,1\n",
    }
    write(folder, "exact_frequency", timed)
    # A two-minute layover at the first stop does not move the first
    # advertised departure or any subsequent service along this route.
    for name, exact in (("frequency_dwell", 1), ("headway_dwell", 0)):
        write(folder, name, timed | {
            "stop_times": timed["stop_times"].replace(
                "08:00:00,08:00:00,A", "07:58:00,08:00:00,A"
            ),
            "frequencies": timed["frequencies"].replace("300,1", f"300,{exact}"),
        })
    # Reverse period order deliberately. Both templates emit one departure
    # per second so a small board must count a full day without expanding it.
    write(folder, "dense_frequency", base | {
        "trips": base["trips"].split("L:2,S,B:1")[0],
        "stop_times": base["stop_times"].split("B:1")[0],
        "frequencies": "trip_id,start_time,end_time,headway_secs,exact_times\n"
        "A:2,00:00:00,24:00:00,1,1\nA:1,00:00:00,24:00:00,1,1\n",
    })
    # A local and a frequency service both pass through a closed middle stop.
    write(folder, "pass_through", base | {
        "routes": """route_id,agency_id,route_short_name,route_type,route_long_name
L:1,ops,1,3,
L:2,ops,,2,Westbound
""",
        "trips": """route_id,service_id,trip_id,trip_headsign
L:1,S,out,Musée
L:2,S,back,Αγορά
""",
        "stop_times": """trip_id,arrival_time,departure_time,stop_id,stop_sequence,pickup_type,drop_off_type
out,08:00:00,08:00:00,A,1,0,0
out,08:10:00,08:10:00,H:1,2,1,1
out,08:20:00,08:20:00,B,3,0,0
back,08:00:00,08:00:00,B,1,0,0
back,08:10:00,08:10:00,H:1,2,1,1
back,08:20:00,08:20:00,A,3,0,0
""",
        "frequencies": "trip_id,start_time,end_time,headway_secs,exact_times\nback,08:00:00,08:30:00,300,0\n",
    })


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
