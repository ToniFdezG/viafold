"""Black-box checks against the installed package and binary. Run Python with -I."""

import importlib.metadata
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import viafold

ROOT = Path(__file__).resolve().parents[1]
SAMPLE = (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()
MATRIX, ROUTE, DEADLINE = [json.loads(line) for line in SAMPLE]
for query in (MATRIX, ROUTE, DEADLINE):
    del query["op"]


class BundledExample(unittest.TestCase):
    def test_first_matrix_from_an_empty_directory(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            output = subprocess.check_output(
                [sys.executable, "-IB", ROOT / "examples/first_matrix.py"],
                cwd=work,
                text=True,
                timeout=30,
            )
            self.assertEqual(list(Path(work).iterdir()), [])
        self.assertEqual(
            output.splitlines(),
            [
                "Minutes to [Transfer, Bravo]",
                "07:55 [15, 35]",
                "08:00 [None, None]",
                "Arrival 2026-07-15T08:30:01-04:00",
            ],
        )

    def test_bundled_files_match_the_published_example(self) -> None:
        package = Path(viafold.__file__).parent / "_example_data"
        self.assertEqual(
            (package / "transfer.ndjson").read_bytes(),
            (ROOT / "examples/transfer.ndjson").read_bytes(),
        )
        self.assertIn(
            "viafold stream", (package / "README.txt").read_text(encoding="utf-8")
        )
        for name in ("grid.osm.pbf", "fixture.zip"):
            self.assertEqual(
                (package / name).read_bytes(),
                (ROOT / "tests/fixtures" / name).read_bytes(),
            )
        self.assertIn(
            "Apache-2.0", (package / "NOTICE.txt").read_text(encoding="utf-8")
        )

    def test_example_reuses_one_graph_and_matches_the_cli(self) -> None:
        with viafold.example_network() as network:
            pid = network._child.pid
            replies = [list(network.records(json.loads(raw))) for raw in SAMPLE]
            self.assertEqual(pid, network._child.pid)
            self.assertEqual(
                [row["minutes"] for row in replies[0]], [[15, 35], [None, None]]
            )
            self.assertEqual(replies[1][0]["candidate"]["arrival_s"], 30601)
            self.assertEqual(replies[2][0]["candidate"]["departure_s"], 28738)
        self.assertTrue(network.closed)

    def test_independent_contexts_clean_up_after_early_exit(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch("tempfile.tempdir", tmp):
            with viafold.example_network() as first:
                with self.assertRaisesRegex(RuntimeError, "caller stopped"):
                    with viafold.example_network() as second:
                        self.assertNotEqual(first._child.pid, second._child.pid)
                        raise RuntimeError("caller stopped")
                self.assertTrue(second.closed)
                self.assertEqual(first.info()["stops"], 3)
            self.assertTrue(first.closed)
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_failed_build_leaves_no_graph(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch("tempfile.tempdir", tmp):
            with self.assertRaises(FileNotFoundError):
                with viafold.example_network(binary=Path(tmp) / "missing"):
                    self.fail("unexpected network")
            self.assertEqual(list(Path(tmp).iterdir()), [])


class Wheel(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.folder = Path(tmp.name)
        cls.graph = cls.folder / "transit example.viafold"
        for name in ("grid.osm.pbf", "fixture.zip"):
            shutil.copyfile(ROOT / "tests/fixtures" / name, cls.folder / name)
        viafold.build(cls.folder, cls.graph)

    def test_analysis_tutorial(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            output = subprocess.check_output(
                [
                    sys.executable,
                    "-IB",
                    ROOT / "examples/analyze_transfer.py",
                    self.graph,
                ],
                cwd=work,
                text=True,
                timeout=30,
            )
            self.assertEqual(list(Path(work).iterdir()), [])
        self.assertEqual(
            output.splitlines(),
            [
                "Contour (min) 40",
                "Contour (min) 20",
                "Contour (min) 5",
                "Passengers R1 12.0",
                "Passengers R2 12.0",
                "Vehicles 2 peak 1",
                "Parquet rows 4 nulls 2",
            ],
        )

    def test_graph_cache_checks_inputs_before_reuse(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp)
            for name in ("grid.osm.pbf", "fixture.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, src / name)
            graph = src / "space in name.viafold"
            built: viafold.CachedBuild = viafold.build_cached(src, graph)
            self.assertEqual(built.status, "created")
            self.assertIsInstance(built.warnings, tuple)
            with self.assertRaises(viafold.ViafoldError):
                viafold.build(src, graph)
            with viafold.Network(graph) as original:
                self.assertEqual(viafold.build_cached(src, graph).status, "reused")
                self.assertIsNotNone(original.route(**ROUTE))
                before = (src / "fixture.zip").stat()
                shutil.copyfile(ROOT / "tests/fixtures/night.zip", src / "fixture.zip")
                os.utime(
                    src / "fixture.zip", ns=(before.st_atime_ns, before.st_mtime_ns)
                )
                self.assertEqual(viafold.build_cached(src, graph).status, "rebuilt")
                self.assertIsNotNone(original.route(**ROUTE))
                with viafold.Network(graph) as updated:
                    self.assertIsNone(updated.route(**ROUTE))
            changed = viafold.build_cached(
                src, graph, profile="step_free", pedestrian_boundaries=True
            )
            self.assertEqual(changed.status, "rebuilt")
            read = viafold.build_cached(
                src, graph, profile="step_free", pedestrian_boundaries=True
            )
            self.assertEqual(read.status, "reused")
            self.assertEqual(read.warnings, changed.warnings)
            saved = graph.read_bytes()
            (src / "fixture.zip").write_bytes(b"partial")
            with self.assertRaises(viafold.ViafoldError) as failure:
                viafold.build_cached(src, graph)
            self.assertNotIn(str(src), str(failure.exception))
            self.assertEqual(graph.read_bytes(), saved)
            with self.assertRaises(viafold.ViafoldError):
                viafold.build_cached(src, graph, pedestrian_boundaries=1)
        with self.assertRaises(viafold.ViafoldError):
            viafold.build_cached(self.folder, self.graph)

    def test_invalid_cached_build_reply_is_an_error(self) -> None:
        for response in (
            b"",
            b"null",
            b'{"status":"missing"}',
            b'{"status":[]}',
            b"not json",
        ):
            with patch(
                "subprocess.run",
                return_value=subprocess.CompletedProcess([], 0, response, b""),
            ):
                with self.assertRaisesRegex(
                    viafold.ViafoldError, "Invalid graph cache response"
                ):
                    viafold.build_cached("source", "new.viafold")

    def test_catalogue_pages_and_dated_lines(self) -> None:
        with viafold.Network(self.graph) as net:
            query: viafold.StopsQuery = {
                "near": {"point": [-77.05, 38.9], "radius_m": 3000},
                "bbox": (-78, 38, -77, 39),
                "date": 20260715,
                "max_results": 2,
            }
            first: viafold.Stops = net.stops(**query)
            self.assertEqual([s["id"] for s in first["stops"]], ["A", "X"])
            self.assertEqual(first["stops"][0]["distance_m"], 0)
            cursor = first["next"]
            assert cursor is not None
            self.assertEqual(cursor, {"feed": "fixture", "id": "X"})
            query["after"] = cursor
            last = net.stops(**query)
            self.assertEqual([s["id"] for s in last["stops"]], ["B"])
            self.assertIsNone(last["next"])
            lines: viafold.Routes = net.routes(
                feed=cursor["feed"],
                stop=cursor["id"],
                text="Route",
                mode="BUS",
                date=20260715,
                max_results=1,
            )
            line = lines["routes"][0]
            self.assertEqual((line["id"], line["scheduled_trips"]), ("R1", 1))
            trip = line["example_trip"]
            assert trip is not None
            calls = net.timetable(feed=line["feed"], trip=trip, date=20260715)
            assert calls is not None
            self.assertEqual(calls["route"], line["id"])
            self.assertEqual(net.routes(date=20260718)["routes"], [])
            with self.assertRaises(viafold.QueryError):
                net.stops(route=line["id"])
            with self.assertRaises(viafold.QueryError):
                net.routes(after=cursor)
            self.assertEqual(len(net.routes()["routes"]), 2)

    def test_supply_and_fleet_stream_on_one_graph(self) -> None:
        with viafold.Network(self.graph) as net:
            bands: list[viafold.SupplyRow] = list(
                net.supply(
                    date=20260715,
                    bands=[(28800, 29700)],
                    by="route",
                    route_filter={"include": [{"feed": "fixture", "route": "R1"}]},
                )
            )
            self.assertEqual(len(bands), 1)
            row = bands[0]
            assert row["kind"] == "band"
            self.assertEqual(row["first_s"], 28800)
            self.assertEqual(row["running_s"], [600.0] * 3)
            self.assertIsNone(row["mean_headway_s"])
            grid: viafold.FleetGrid = {"start_s": 28800, "end_s": 30601, "step_s": 300}
            records = list(net.fleet(date=20260715, include_runs=True, grid=grid))
            self.assertEqual(
                [r["kind"] for r in records],
                ["run", "run", "summary", "summary", "summary"],
            )
            run = records[0]
            assert run["kind"] == "run"
            self.assertEqual((run["from"], run["to"]), ("A", "X"))
            network = records[-1]
            assert network["kind"] == "summary"
            self.assertEqual(network["grid"], grid)
            self.assertIsNone(network["route"])
            self.assertEqual(network["in_service"], [1, 1, 0, 1, 1, 1, 0])
            self.assertEqual(network["running_s"], 1500)
            self.assertEqual(list(net.supply(date=20260718)), [])
            self.assertEqual(len(list(net.fleet(date=20260715))), 3)
            with self.assertRaises(viafold.QueryError):
                list(net.supply(date=20260715, bands=[(0, 200), (199, 201)]))
            with self.assertRaises(viafold.QueryError):
                list(net.fleet(date=20260715, grid={**grid, "step_s": 0}))
            self.assertEqual(len(list(net.fleet(date=20260718))), 1)

    def test_slack_after_the_feed_minimum(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            for name in ("grid.osm.pbf", "specific_change.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, folder / name)
            graph = folder / "changes.viafold"
            viafold.build(folder, graph)
            with viafold.Network(graph) as net:
                for query in [ROUTE, DEADLINE]:
                    for mode, margin, found in [
                        ("after_walk", 1, True),
                        ("after_minimum", 0, True),
                        ("after_minimum", 1, False),
                    ]:
                        policy = {
                            "transfer_slack_mode": mode,
                            "transfer_slack_s": margin,
                        }
                        self.assertEqual(
                            net.route(**query, policy=policy) is not None, found
                        )
                    with self.assertRaises(viafold.QueryError):
                        net.route(**query, policy={"transfer_slack_mode": "unknown"})

    def test_walking_preference_is_optional_and_reports_waiting(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            for name in ("grid.osm.pbf", "loop.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, folder / name)
            graph = folder / "loop.viafold"
            viafold.build(folder, graph)
            query = {
                "origin": [-77.04, 38.905],
                "destination": [-77.03, 38.91],
                "date": 20260715,
                "at_s": 27000,
                "limits": {"walk_minutes": 30, "trip_minutes": 90},
            }
            with viafold.Network(graph) as net:
                policy: viafold.Policy = {"direct_walk_s": 0, "board_slack_s": 0}
                default = net.route(**query, policy=policy)
                self.assertIsNotNone(default)
                self.assertEqual(default["journey"]["walkingSeconds"], 1426)
                policy["prefer_less_walking"] = True
                trip = net.route(**query, policy=policy)
                self.assertIsNotNone(trip)
                self.assertEqual(trip["arrival_s"], default["arrival_s"])
                self.assertEqual(trip["journey"]["walkingSeconds"], 2)
                self.assertEqual(trip["journey"]["waitingSeconds"], 2039)
                self.assertEqual(
                    net.plan(**query, policy=policy, max_options=1), [trip]
                )
                lines = (ROOT / "examples/walk-ties.ndjson").read_bytes()
                via_cli = subprocess.check_output(
                    [viafold.executable(), "stream", graph], input=lines, timeout=15
                )
                replies = [json.loads(row)["candidate"] for row in via_cli.splitlines()]
                self.assertEqual(replies, [default, trip])
                with self.assertRaises(viafold.QueryError):
                    net.route(**query, policy=policy, mode="bike")

    def test_wait_policy_applies_only_to_an_estimated_ride(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            for name in ("grid.osm.pbf", "headway_dwell.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, folder / name)
            graph = folder / "headways.viafold"
            viafold.build(folder, graph)
            query = {
                **ROUTE,
                "destination": [-77.04, 38.905],
                "at_s": 28800,
            }
            with viafold.Network(graph) as net:
                for rule, arrival in [
                    ("half_headway", 29552),
                    ("full_headway", 29702),
                ]:
                    policy = {"frequency_wait": rule, "board_slack_s": 0}
                    with self.assertRaises(viafold.QueryError):
                        net.route(**query, policy=policy)
                    result = net.route(**query, policy=policy, allow_estimates=True)
                    assert result is not None
                    self.assertTrue(result["estimated"])
                    self.assertEqual(result["arrival_s"], arrival)
                    (ride,) = [
                        leg for leg in result["journey"]["legs"] if leg.get("trip")
                    ]
                    self.assertTrue(ride["quality"]["expected_wait"])
                    self.assertEqual(ride["quality"]["frequency_wait"], rule)
                with self.assertRaises(viafold.QueryError):
                    net.route(**query, policy={"frequency_wait": "private-value"})

    def test_service_quality_records_keep_single_call_exclusions(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            for name in ("grid.osm.pbf", "single_call.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, folder / name)
            graph = folder / "quality.viafold"
            viafold.build(folder, graph)
            with viafold.Network(graph) as net:
                for records in (
                    list(net.supply(date=20260715)),
                    list(net.fleet(date=20260715)),
                ):
                    notice = records[0]
                    self.assertEqual(notice["kind"], "excluded")
                    self.assertEqual(notice["single_calls"], 1)

    def test_service_clock_resolves_both_sides_of_a_fold(self) -> None:
        with viafold.Network(self.graph) as net:
            with self.assertRaisesRegex(viafold.QueryError, "ambiguous"):
                net.clock(date=20261101, times=[{"local": "2026-11-01T01:30:00"}])
            result: viafold.ServiceClock = net.clock(
                date=20261101,
                times=[
                    {"instant": "2026-11-01T01:30:00-04:00"},
                    {"instant": "2026-11-01T01:30:00-05:00"},
                    {"at_s": 5400},
                    {"unix_s": 1793514600},
                ],
            )
            self.assertEqual(result["origin_unix_s"], 1793509200)
            self.assertEqual(
                [r["at_s"] for r in result["times"]], [1800, 5400, 5400, 5400]
            )
            self.assertEqual(result["times"][1]["utc"], "2026-11-01T06:30:00Z")
            self.assertEqual(result["times"][3]["local"], "2026-11-01T01:30:00-05:00")

    def test_frequency_assignment_is_pooled_and_opt_in(self) -> None:
        q: viafold.FrequencyAssignmentQuery = json.loads(
            (ROOT / "examples/frequency-assignment.json").read_text()
        )
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            for name in ("grid.osm.pbf", "frequency_assignment.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, folder / name)
            graph = folder / "bands.viafold"
            viafold.build(folder, graph)
            with viafold.Network(graph) as net:
                data: list[viafold.FrequencyAssignmentRow] = list(
                    net.assign_frequency(**q)
                )
                pair = data[0]
                assert pair["kind"] == "pair"
                journey = pair["journey"]
                assert journey["status"] == "found"
                self.assertTrue(journey["estimated"])
                self.assertEqual(journey["waiting_s"], 550)
                self.assertEqual(journey["total_s"], 2092)
                self.assertNotIn("departure_s", journey)
                self.assertEqual(
                    sorted(r["load"] for r in data if r["kind"] == "segment"),
                    [4, 8, 8, 12],
                )
                summary = data[-1]
                assert summary["kind"] == "summary"
                self.assertEqual(summary["transfers"], 12)
                self.assertEqual(summary["boardings"], 24)
                q["query"]["allow_estimates"] = False
                with self.assertRaises(viafold.QueryError):
                    list(net.assign_frequency(**q))
                q["query"]["allow_estimates"] = True
                self.assertEqual(data, list(net.assign_frequency(**q)))

    def test_weighted_passenger_assignment(self) -> None:
        q: viafold.AssignmentQuery = json.loads(
            (ROOT / "examples/assignment.json").read_text()
        )
        with viafold.Network(self.graph) as net:
            loads: list[viafold.AssignmentRow] = list(net.assign(**q))
            summary = loads[-1]
            assert summary["kind"] == "summary"
            self.assertEqual(summary["requested"], 30.25)
            self.assertEqual(summary["boardings"], 31.25)
            self.assertEqual(summary["transfers"], 13.0)
            self.assertEqual(
                [
                    (r["from"], r["to"], r["load"])
                    for r in loads
                    if r["kind"] == "segment"
                ],
                [("A", "X", 14.25), ("X", "B", 17.0)],
            )
            self.assertEqual(
                [(r["trip"], r["start_s"]) for r in loads if r["kind"] == "trip"],
                [("T1", 28800), ("T2", 29700)],
            )
            self.assertEqual(
                [r["peak"]["load"] for r in loads if r["kind"] == "route"],
                [14.25, 17.0],
            )
            self.assertEqual(
                [r["waiting_s"] for r in loads if r["kind"] == "pair"],
                [599, 299, 599, 1199, 0, None, None],
            )
            with self.assertRaises(viafold.QueryError):
                list(
                    net.assign(
                        query=q["query"],
                        demand=[{"origin": 0, "destination": 1, "passengers": -1.0}],
                    )
                )
            pooled = list(net.assign(query=q["query"], demand=q["demand"]))
            self.assertEqual(
                pooled, [r for r in loads if r["kind"] not in ("pair", "trip")]
            )

    def test_vehicle_capacity_by_run_and_route(self) -> None:
        q: viafold.AssignmentQuery = json.loads(
            (ROOT / "examples/assignment.json").read_text()
        )
        policy: viafold.VehicleCapacity = {
            "default": 20.0,
            "rules": [
                {"kind": "mode", "mode": "BUS", "capacity": 19.0},
                {
                    "kind": "route",
                    "feed": "fixture",
                    "route": "R1",
                    "direction": 0,
                    "capacity": 15.0,
                },
                {"kind": "trip", "feed": "fixture", "trip": "T2", "capacity": 16.0},
            ],
        }
        with viafold.Network(self.graph) as net:
            q["capacity"] = policy
            rows = list(net.assign(**q))
            runs = [r["occupancy"] for r in rows if r["kind"] == "trip"]
            self.assertEqual([r["capacity"] for r in runs], [15.0, 16.0])
            self.assertEqual([r["excess"] for r in runs], [0.0, 1.0])
            total = rows[-1]
            assert total["kind"] == "summary"
            self.assertEqual(total["crowding"]["over_capacity"], 1)
            self.assertEqual(total["crowding"]["peak_load_factor"], 17.0 / 16.0)
            q["by_trip"] = False
            self.assertEqual(
                list(net.assign(**q)), [r for r in rows if r["kind"] != "trip"]
            )
            q["capacity"] = {"default": 0.0}
            with self.assertRaises(viafold.QueryError):
                list(net.assign(**q))
            del q["capacity"]
            self.assertNotIn("crowding", list(net.assign(**q))[-1])

    def test_site_selection_and_local_supply(self) -> None:
        matrix = {**MATRIX, "departures_s": [28500]}
        clock = {**matrix, "at_s": [28500]}
        del clock["departures_s"]
        model: viafold.MaxCover = {
            "kind": "max_cover",
            "count": 1,
            "cutoff_s": 2100,
            "exact_node_limit": 100,
        }
        with viafold.Network(self.graph) as net:
            self.assertEqual(
                net.facilities(query=matrix, demand=[5], model=model, existing=[0])[
                    "covered_before"
                ],
                5,
            )
            plan = net.facilities(query=clock, demand=[5], model=model)
            self.assertEqual(plan["costs"]["resolution_s"], 1)
            self.assertEqual(plan["nearest_s"], [901])
            self.assertEqual(plan["sites"], [0])
            self.assertGreater(plan["exact_nodes"], 0)
            ratios = net.catchment(
                query=clock, demand=[5], supply=[10, 20], cutoff_s=2100
            )
            self.assertEqual(ratios["index"], [2])
            self.assertEqual(ratios["unreached_supply"], 20)
            weights = net.catchment(
                query=matrix,
                demand=[5],
                supply=[10, 20],
                cutoff_s=900,
                decay={"kind": "exponential"},
            )
            self.assertAlmostEqual(weights["index"][0], 6.0)
            with self.assertRaises(viafold.QueryError):
                net.facilities(query=MATRIX, demand=[5], model=model)
            self.assertEqual(net.info()["profile"], "standard")

    def test_route_filter_is_local_to_the_call(self) -> None:
        skip: viafold.RouteFilter = {"exclude": [{"feed": "fixture", "route": "R2"}]}
        limits = {**ROUTE["limits"], "route_filter": skip}
        with viafold.Network(self.graph) as net:
            self.assertIsNone(net.route(**{**ROUTE, "limits": limits}))
            self.assertEqual(net.plan(**{**DEADLINE, "limits": limits}), [])
            self.assertIsNone(
                net.via(
                    **{**ROUTE, "limits": limits},
                    visits=[{"point": [-77.04, 38.905], "stay_s": 1}],
                )
            )
            matrix = {**MATRIX, "limits": limits}
            self.assertEqual(
                [r["minutes"] for r in net.matrix(**matrix)], [[15, None], [None, None]]
            )
            scores = list(
                net.accessibility(**matrix, opportunities=[[3, 5]], cutoffs=[16, 36])
            )
            self.assertEqual(scores[0]["values"], [3, 3])
            self.assertEqual(net.route(**ROUTE)["arrival_s"], 30601)
            self.assertEqual(list(net.matrix(**MATRIX))[0]["minutes"], [15, 35])

    def test_pedestrian_ring_changes_only_the_requested_graph(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp)
            shutil.copyfile(ROOT / "tests/fixtures/areas.osm.pbf", src / "grid.osm.pbf")
            rejected = src / "invalid.viafold"
            with self.assertRaises(viafold.ViafoldError):
                viafold.build(src, rejected, pedestrian_boundaries="false")
            self.assertFalse(rejected.exists())
            for enabled, edge_count in ((False, 446), (True, 460)):
                graph = src / f"{enabled}.viafold"
                viafold.build(
                    src, graph, profile="step_free", pedestrian_boundaries=enabled
                )
                with viafold.Network(graph) as net:
                    info = net.info()
                    self.assertEqual(info["profile"], "step_free")
                    self.assertEqual(info["directed_edges"], edge_count)
                    route = net.route(
                        mode="walk",
                        origin=(-77.030, 38.903),
                        destination=(-77.018, 38.903),
                        date=20260715,
                        at_s=28800,
                        limits={"max_snap_m": 5, "walk_minutes": 30},
                    )
                    if enabled:
                        self.assertIsNotNone(route)
                        self.assertEqual(route["arrival_s"], 29929)
                        self.assertEqual(route["snaps"][1]["connector_ms"], 0)
                    else:
                        self.assertIsNone(route)

    def test_station_profiles_use_the_same_paths_in_each_interface(self) -> None:
        fixtures = ROOT / "tests/fixtures"
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp)
            for name in ("grid.osm.pbf", "pathways.zip"):
                shutil.copyfile(fixtures / name, src / name)
            self.assertGreater(
                viafold.validate_gtfs(fixtures / "pathway_unknown.zip")["high"], 0
            )
            with self.assertRaises(viafold.ViafoldError):
                viafold.build(src, src / "broken.viafold", profile="invalid")
            self.assertFalse((src / "broken.viafold").exists())
            for profile in ("standard", "step_free", "wheelchair"):
                graph = src / (profile + ".viafold")
                viafold.build(src, graph, profile=profile)
                with viafold.Network(graph) as net:
                    info = net.info()
                    self.assertEqual(info["profile"], profile)
                    self.assertEqual(info["pathways"], 7)
                    t = net.timetable(date=ROUTE["date"], feed="pathways", trip="A:1")
                    self.assertTrue(t["wheelchair_accessible"])
                    self.assertTrue(t["calls"][0]["wheelchair_boarding"])
                    self.assertIsNone(
                        net.station_path(feed="pathways", origin="A", destination="N")
                    )
                    with self.assertRaises(viafold.QueryError):
                        net.station_path(feed="unknown", origin="A", destination="N")
                    step_free = net.station_path(
                        feed="pathways", origin="N", destination="A", step_free=True
                    )
                    comparison = net.station_path(
                        feed="pathways",
                        origin="N",
                        destination="A",
                        step_free=True,
                        pathway_timing="otp",
                    )
                    self.assertEqual(comparison["seconds"], 140)
                    self.assertEqual(comparison["steps"][1]["duration_ms"], 135_000)
                    self.assertEqual(
                        comparison["steps"][1]["time_source"],
                        "traversal_time_with_wait",
                    )
                    self.assertEqual(step_free["seconds"], 50)
                    self.assertEqual(step_free["steps"][1]["sign"], "Elevator to A")
                    fastest = net.station_path(
                        feed="pathways", origin="N", destination="A"
                    )
                    self.assertEqual(
                        fastest["seconds"], 15 if profile == "standard" else 50
                    )
                    via_otp = net.route(**ROUTE, policy={"pathway_timing": "otp"})
                    self.assertEqual(
                        via_otp["journey"]["legs"][0]["stationSteps"][1]["duration_ms"],
                        10000 if profile == "standard" else 135000,
                    )
                    access = net.stop_access(
                        point=ROUTE["origin"], walk_minutes=5, pathway_timing="otp"
                    )
                    self.assertEqual(
                        next(s["seconds"] for s in access["stops"] if s["id"] == "A"),
                        16 if profile == "standard" else 141,
                    )
                    at_gate = net.stop_access(
                        point=ROUTE["origin"], walk_minutes=5, exact_entrances=True
                    )
                    self.assertTrue(at_gate["stops"][0]["at_entrance"])
                    self.assertEqual(at_gate["stops"][0]["seconds"], fastest["seconds"])
                    direct = net.route(**ROUTE, policy={"exact_entrances": True})
                    self.assertTrue(all(s["at_entrance"] for s in direct["snaps"]))
                    self.assertEqual(
                        direct["arrival_s"], 30607 if profile == "standard" else 31207
                    )
                    candidate = net.route(**ROUTE)
                    self.assertEqual(
                        candidate["arrival_s"],
                        30608 if profile == "standard" else 31208,
                    )
                    self.assertEqual(
                        candidate["journey"]["legs"][0]["stationSteps"],
                        fastest["steps"],
                    )
                    self.assertEqual(
                        list(net.matrix(**MATRIX))[0]["minutes"][1],
                        35 if profile == "standard" else 45,
                    )

    def test_check_gtfs_respects_coverage_contract_and_earlier_overrides(self) -> None:
        earlier = {"high": 0, "medium": 0, "low": 0, "unknown": 0, "issues": []}
        valid = {"checked": 2, "flagged": 1, "uncovered": 1}
        with patch("viafold._client.subprocess.run") as run:
            run.return_value.returncode = 0
            run.return_value.stdout = json.dumps(earlier).encode()
            self.assertEqual(
                viafold.validate_gtfs("feed.zip", binary=sys.executable), earlier
            )
            with self.assertRaises(viafold.ViafoldError):
                viafold.validate_gtfs("feed.zip")
            for bad in (
                None,
                {},
                valid | {"checked": True},
                valid | {"flagged": 3},
                valid | {"uncovered": -1},
            ):
                run.return_value.stdout = json.dumps(
                    earlier | {"population": bad}
                ).encode()
                with self.assertRaises(viafold.ViafoldError):
                    viafold.validate_gtfs("feed.zip", binary=sys.executable)

    def test_feed_check_precedes_graph_build(self) -> None:
        fixtures = ROOT / "tests/fixtures"
        self.assertEqual(viafold.validate_gtfs(fixtures / "weekday.zip")["high"], 0)
        coverage = viafold.validate_gtfs(fixtures / "population.zip")
        self.assertEqual(
            coverage["population"], {"checked": 5, "flagged": 1, "uncovered": 1}
        )
        self.assertEqual(coverage["medium"], 1)
        self.assertEqual(coverage["issues"][0]["line"], 6)
        report = viafold.validate_gtfs(fixtures / "invalid_records.zip")
        self.assertEqual(
            report["population"], {"checked": 4, "flagged": 0, "uncovered": 0}
        )
        self.assertEqual(report["high"], 70)
        self.assertEqual(report["medium"], 70)
        self.assertEqual(len(report["issues"]), 64)
        self.assertEqual(report["issues"][0]["field"], "stop_lat")
        self.assertNotIn("private", json.dumps(report).lower())
        with self.assertRaises(viafold.ViafoldError):
            viafold.validate_gtfs(fixtures / "grid.osm.pbf")

    def test_replace_realtime_snapshots_without_reloading_the_base(self) -> None:
        fixtures = ROOT / "tests/fixtures"
        with viafold.Network(self.graph) as static:
            self.assertEqual(static.alerts(), [])
            with self.assertRaises(viafold.QueryError):
                static.refresh()
        with tempfile.TemporaryDirectory() as tmp:
            snapshot = Path(tmp) / "source.pb"
            shutil.copyfile(fixtures / "delayed.pb", snapshot)
            updates = [("fixture", 20260715, snapshot)]
            with viafold.Network(self.graph, updates=updates) as net:
                child = net._child
                self.assertEqual(net.info()["snapshots"][0]["changed"], 1)
                self.assertEqual(net.alerts()[0]["alert"]["header"][0]["text"], "Obras")
                self.assertEqual(
                    net.route(**ROUTE, allow_estimates=True)["arrival_s"], 30721
                )
                with self.assertRaises(viafold.QueryError):
                    net.route(**ROUTE)
                shutil.copyfile(fixtures / "mixed.pb", snapshot)
                with self.assertRaises(viafold.QueryError):
                    net.refresh()
                self.assertEqual(list(net.matrix(**MATRIX))[0]["minutes"], [15, 37])
                shutil.copyfile(fixtures / "cancel.pb", snapshot)
                self.assertEqual(net.refresh()[0]["cancelled"], 1)
                self.assertIsNone(net.route(**ROUTE))
                self.assertEqual(net.alerts(), [])
                shutil.copyfile(fixtures / "reset.pb", snapshot)
                self.assertEqual(net.refresh()[0]["changed"], 0)
                self.assertEqual(net.route(**ROUTE)["arrival_s"], 30601)
                self.assertIs(net._child, child)
            with self.assertRaises(viafold.ViafoldError):
                viafold.Network(self.graph, updates=[("unknown", 20260715, snapshot)])

    def test_isolated_wheel_and_preserved_file(self) -> None:
        self.assertTrue(sys.flags.isolated)
        self.assertFalse(Path(viafold.__file__).is_relative_to(ROOT / "python"))
        version = importlib.metadata.version("viafold")
        binary = viafold.executable()
        output = subprocess.check_output([binary, "--version"], text=True).strip()
        self.assertEqual(output, f"viafold {version}")
        self.assertIn(b"viafold serve", subprocess.check_output([binary, "--help"]))
        self.assertTrue((Path(viafold.__file__).parent / "py.typed").exists())
        before = self.graph.read_bytes()
        with self.assertRaises(viafold.ViafoldError):
            viafold.build(self.folder, self.graph)
        self.assertEqual(self.graph.read_bytes(), before)
        with self.assertRaises(viafold.ViafoldError):
            viafold.Network(self.folder / "does not exist")

    def test_one_graph_for_all_operations(self) -> None:
        with patch.dict(os.environ, PATH=""):
            with viafold.Network(self.graph) as net:
                child = net._child
                inventory = net.info()
                self.assertEqual(inventory["feeds"], ["fixture"])
                self.assertEqual(inventory["dropped_trips"][0]["feed"], "fixture")
                self.assertEqual(inventory["dropped_trips"][0]["negative_time"], 0)
                self.assertGreater(inventory["linked_stops"], 0)
                self.assertTrue(inventory["osm_stairs"])
                snap = net.snap([ROUTE["origin"], [0, 0]])
                self.assertIsNotNone(snap[0])
                self.assertIsNone(snap[1])
                access = net.stop_access(point=ROUTE["origin"], walk_minutes=5)
                self.assertEqual(access["matched"], 1)
                self.assertEqual(access["stops"][0]["id"], "A")
                self.assertEqual(access["stops"][0]["seconds"], 1)
                self.assertEqual(access["snap"]["connector_ms"], 0)
                self.assertEqual(
                    net.stop_access(
                        point=ROUTE["origin"], walk_minutes=5, stairs_time_factor=2.5
                    ),
                    access,
                )
                with self.assertRaises(viafold.QueryError):
                    net.stop_access(point=ROUTE["origin"], stairs_time_factor=0.5)
                offset = net.stop_access(
                    point=[-77.0496, 38.899877], walk_intersections=True
                )
                self.assertGreater(offset["snap"]["connector_ms"], 13000)
                egress = net.stop_access(
                    point=ROUTE["destination"], direction="from_stops", walk_minutes=5
                )
                self.assertEqual(egress["stops"][0]["id"], "B")
                self.assertEqual(net.stop_access(point=[0, 0])["status"], "unlinked")
                with self.assertRaises(viafold.QueryError):
                    net.stop_access(point=ROUTE["origin"], max_results=0)
                board = net.stop_board(
                    feed="fixture", stop="X", date=20260715, start_s=29400, end_s=29701
                )
                self.assertEqual(board["matched"], 1)
                self.assertEqual(board["entries"][0]["time_s"], 29700)
                self.assertEqual(board["entries"][0]["trip"], "T2")
                arrivals = net.stop_board(
                    feed="fixture",
                    stop="X",
                    date=20260715,
                    start_s=29400,
                    end_s=29701,
                    event="arrival",
                )
                self.assertEqual(arrivals["entries"][0]["time_s"], 29400)
                with self.assertRaises(viafold.QueryError):
                    net.stop_board(
                        feed="fixture",
                        stop="unknown",
                        date=20260715,
                        start_s=0,
                        end_s=1,
                    )
                self.assertTrue(
                    net.timetable(date=ROUTE["date"], feed="fixture", trip="T1")
                )
                self.assertEqual(net.route(**ROUTE)["arrival_s"], 30601)
                self.assertEqual(net.route(**DEADLINE)["departure_s"], 28738)
                self.assertTrue(net.plan(**ROUTE, max_options=2))
                visit = {
                    "point": [-77.04, 38.905],
                    "stay_s": 210,
                    "start_from_s": 29410,
                    "start_by_s": 29420,
                }
                self.assertIsNotNone(net.via(**DEADLINE, visits=[visit]))
                rows = list(net.matrix(**MATRIX))
                self.assertEqual([r["minutes"] for r in rows], [[15, 35], [None, None]])
                scores = list(
                    net.accessibility(
                        **MATRIX, opportunities=[[3, 5]], cutoffs=[16, 36]
                    )
                )
                self.assertEqual(scores[0]["values"], [3, 8])
                features = net.reach(
                    date=ROUTE["date"],
                    at_s=ROUTE["at_s"],
                    origin=ROUTE["origin"],
                    cutoffs=[10, 40],
                    zoom=12,
                )
                self.assertEqual(features["collection"]["type"], "FeatureCollection")
                self.assertEqual(list(net.records({"op": "info"})), [inventory])
                self.assertIs(child, net._child)
                self.assertIsNone(child.poll())
        self.assertIsNotNone(child.poll())
        self.assertTrue(net.closed)
        net.close()
        with self.assertRaises(viafold.ViafoldError):
            net.info()

    def test_export_is_opt_in_and_reuses_the_graph(self) -> None:
        with viafold.Network(self.graph) as net:
            with self.assertRaises(viafold.QueryError):
                net.export_matrix("unavailable.csv", **MATRIX)
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            with viafold.Network(self.graph, output_dir=out) as net:
                child = net._child
                report = net.export_matrix("times.parquet", **MATRIX)
                self.assertEqual(report, {"format": "parquet", "rows": 4, "nulls": 2})
                content = (out / "times.parquet").read_bytes()
                self.assertEqual((content[:4], content[-4:]), (b"PAR1", b"PAR1"))
                for bad in [
                    "../bad.csv",
                    "sub/bad.csv",
                    str(out / "absolute.csv"),
                    "bad.zip",
                    "times.parquet",
                    r"bad\path.csv",
                    ".csv",
                    "...",
                ]:
                    with self.assertRaises(viafold.QueryError):
                        net.export_matrix(bad, **MATRIX)
                self.assertEqual((out / "times.parquet").read_bytes(), content)
                totals = net.export_accessibility(
                    "jobs.csv", **MATRIX, opportunities=[[3.5, 5]], cutoffs=[16, 36]
                )
                self.assertEqual(totals, {"format": "csv", "rows": 4, "nulls": 0})
                self.assertTrue(
                    (out / "jobs.csv").read_text().splitlines()[2].endswith(",36,8.5")
                )
                self.assertEqual(len(list(out.iterdir())), 2)
                self.assertEqual(net.route(**ROUTE)["arrival_s"], 30601)
                self.assertIs(net._child, child)

    def test_extended_clocks_preserve_the_service_date(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            for name in ("grid.osm.pbf", "night.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, directory / name)
            graph = directory / "night.viafold"
            viafold.build(directory, graph)
            with viafold.Network(graph) as net:
                request = {**DEADLINE, "date": 20260717, "at_s": 88201}
                with self.assertRaises(viafold.QueryError):
                    net.route(**request)
                request["limits"] = {**DEADLINE["limits"], "extended_hours": True}
                trip = net.route(**request)
                self.assertEqual(trip["journey"]["clockDate"], "2026-07-17")
                self.assertEqual(trip["journey"]["arrivalTime"], "24:30:01")

    def test_journey_windows_replay_and_report_rejected_clocks(self) -> None:
        query: viafold.RouteQuery = {**ROUTE, "at_s": 28737}
        with viafold.Network(self.graph) as net:
            result: viafold.JourneyWindowResult = net.journey_window(
                **query, through_s=28739, step_s=1, max_results=3
            )
            self.assertEqual(result["distinct"], 1)
            self.assertFalse(result["truncated"])
            self.assertEqual(
                result["samples"],
                [{"status": "found", "rank": 1}] * 2 + [{"status": "unreachable"}],
            )
            choice: viafold.WindowChoice = result["choices"][0]
            self.assertEqual(choice["at_s"], 28738)
            self.assertEqual(choice["candidate"], net.route(**{**query, "at_s": 28738}))
            with self.assertRaises(viafold.QueryError):
                net.journey_window(**query, through_s=28739, step_s=0, max_results=3)
            self.assertEqual(net.info()["feeds"], ["fixture"])

    def test_journey_clocks_preserve_deadlines_and_estimated_only_cells(self) -> None:
        query = {k: v for k, v in MATRIX.items() if k != "departures_s"}
        query.update(at_s=[30600, 30601, 30600], arrive_by=True)
        with tempfile.TemporaryDirectory() as tmp:
            with viafold.Network(self.graph, output_dir=tmp) as net:
                rows = list(net.journey_matrix(**query))
                self.assertEqual(len(rows), 3)
                self.assertEqual(rows[0]["cells"][1], {"status": "unreachable"})
                self.assertEqual(rows[2]["cells"], rows[0]["cells"])
                cell = rows[1]["cells"][1]
                self.assertEqual(cell["status"], "found")
                self.assertEqual(cell["departure_s"], 28738)
                self.assertEqual(cell["arrival_s"], 30601)
                self.assertEqual(cell["walking_s"], 2)
                self.assertEqual(cell["boardings"], 2)
                self.assertFalse(cell["estimated"])
                compact = list(net.journey_durations(**query))
                self.assertEqual(len(compact), len(rows))
                for short, full in zip(compact, rows, strict=True):
                    self.assertEqual(short["type"], "duration_row")
                    self.assertEqual(
                        short["duration_s"],
                        [c.get("duration_s") for c in full["cells"]],
                    )
                    self.assertEqual(short["estimated"], [])
                    self.assertEqual(short["estimates_required"], [])
                    for axis in ("origin", "sample", "at_s", "arrive_by"):
                        self.assertEqual(short[axis], full[axis])
                summary = net.export_journey_matrix("clocks.parquet", **query)
                self.assertEqual(
                    net.export_journey_durations("seconds.parquet", **query), summary
                )
                self.assertEqual(
                    (Path(tmp) / "seconds.parquet").read_bytes()[:4], b"PAR1"
                )
                self.assertEqual(summary, {"format": "parquet", "rows": 6, "nulls": 2})
                self.assertEqual(
                    (Path(tmp) / "clocks.parquet").read_bytes()[:4], b"PAR1"
                )
                with self.assertRaises(viafold.QueryError):
                    list(net.journey_matrix(**{**query, "cell_budget": 1}))
                with self.assertRaises(viafold.QueryError):
                    list(net.journey_durations(**{**query, "cell_budget": 1}))
                self.assertEqual(net.info()["feeds"], ["fixture"])
            source = ROOT / "tests/fixtures/delayed.pb"
            with viafold.Network(
                self.graph, updates=[("fixture", 20260715, source)]
            ) as live:
                query.update(at_s=[28500], arrive_by=False)
                first = list(live.journey_matrix(**query))[0]["cells"][1]
                self.assertEqual(first, {"status": "estimates_required"})
                permissive = list(live.journey_matrix(**query, allow_estimates=True))[
                    0
                ]["cells"][1]
                self.assertTrue(permissive["estimated"])
                strict = list(live.journey_durations(**query))[0]
                self.assertEqual(strict["estimates_required"], [1])
                self.assertIsNone(strict["duration_s"][1])
                self.assertEqual(strict["estimated"], [])
                relaxed = list(live.journey_durations(**query, allow_estimates=True))[0]
                self.assertEqual(relaxed["duration_s"][1], permissive["duration_s"])
                self.assertEqual(relaxed["estimated"], [1])
                self.assertEqual(relaxed["estimates_required"], [])

    def test_keep_one_boarding_across_trip_ids(self) -> None:
        fixtures = ROOT / "tests/fixtures"
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp)
            for name in ("grid.osm.pbf", "split.zip"):
                shutil.copyfile(fixtures / name, src / name)
            graph = src / "through.viafold"
            viafold.build(src, graph)
            with viafold.Network(graph) as net:
                limits = {**ROUTE["limits"], "rides": 1, "walk_minutes": 3}
                self.assertEqual(net.info()["through_trips"], 3)
                trip = net.route(**{**ROUTE, "limits": limits})
                journey = trip["journey"]
                self.assertEqual(journey["boardings"], 1)
                self.assertEqual(journey["transfers"], 0)
                self.assertEqual(journey["ridingSeconds"], 1680)
                rides = [leg for leg in journey["legs"] if leg["type"] == "transit"]
                self.assertEqual(
                    [r["trip"]["id"] for r in rides], ["A:2", "B:1", "C:1"]
                )
                self.assertEqual([r["staySeated"] for r in rides], [False, True, True])
                self.assertEqual(
                    [r.get("onboardDwellSeconds") for r in rides], [None, 30, 0]
                )
                self.assertEqual(
                    [
                        r["minutes"][1]
                        for r in net.matrix(**{**MATRIX, "limits": limits})
                    ],
                    [35, 30],
                )

    def test_combine_adjacent_service_dates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            for name in ("grid.osm.pbf", "cross_calendar.zip"):
                shutil.copyfile(ROOT / "tests/fixtures" / name, directory / name)
            graph = directory / "service.viafold"
            viafold.build(directory, graph)
            with viafold.Network(graph) as net:
                limits = {**ROUTE["limits"], "adjacent_days": True}
                params = {**ROUTE, "date": 20260717, "limits": limits, "at_s": 85800}
                trip = net.route(**params)
                self.assertEqual(trip["arrival_s"], 87601)
                rides = [
                    leg for leg in trip["journey"]["legs"] if leg["type"] == "transit"
                ]
                self.assertEqual(
                    [r["serviceDate"] for r in rides], ["2026-07-17", "2026-07-18"]
                )
                self.assertEqual(rides[1]["serviceOffsetS"], 86400)
                self.assertEqual(
                    net.route(**{**params, "arrive_by": True, "at_s": 87601})[
                        "departure_s"
                    ],
                    86458,
                )
                matrix = {
                    **MATRIX,
                    "date": 20260717,
                    "limits": limits,
                    "departures_s": [85800, 86400, 86460],
                }
                self.assertEqual(
                    [r["minutes"][1] for r in net.matrix(**matrix)], [30, 20, None]
                )

    def test_public_example(self) -> None:
        out = subprocess.check_output(
            [sys.executable, "-IB", ROOT / "examples/transfer.py", self.graph],
            text=True,
            cwd=self.folder,
            timeout=15,
        )
        self.assertEqual(
            out.splitlines(), ["[15, 35]", "[null, null]", "28738 30601 False"]
        )

    def test_service_change_example(self) -> None:
        out = subprocess.check_output(
            [sys.executable, "-IB", ROOT / "examples/service_change.py", self.graph],
            text=True,
            cwd=self.folder,
            timeout=15,
        )
        self.assertEqual(
            out.splitlines(),
            [
                "Both lines [0.0, 3.0, 3.0, 8.0]",
                "R2 closed [0.0, 3.0, 3.0, 3.0]",
                "30600 unreachable",
                "30601 leave at 28738",
            ],
        )

    def test_invalid_queries_can_recover(self) -> None:
        with viafold.Network(self.graph) as net:
            for request in [
                {"op": "snap", "points": []},
                {"op": "info", "a_private_field": 5},
                {"op": "route", "date": float("nan")},
                {"op": "missing"},
                {"op": "info", "text": "a" * (1 << 20)},
                {"op": "matrix", **MATRIX, "cell_budget": 1},
            ]:
                with self.assertRaises(viafold.QueryError) as error:
                    list(net.records(request))
                self.assertNotIn("a_private_field", str(error.exception))
                self.assertTrue(net.info()["stops"])

    def test_partial_read_or_child_exit_cannot_desynchronize_next_query(self) -> None:
        with viafold.Network(self.graph) as net:
            rows = net.matrix(**MATRIX)
            self.assertEqual(next(rows)["minutes"], [15, 35])
            with self.assertRaises(viafold.ViafoldError):
                net.info()
            rows.close()
            self.assertTrue(net.closed)
            self.assertIsNotNone(net._child.poll())
        with viafold.Network(self.graph) as net:
            net._child.terminate()
            net._child.wait(timeout=3)
            with self.assertRaises(viafold.ViafoldError) as interrupted:
                net.info()
            self.assertTrue(net.closed)
            self.assertEqual(interrupted.exception.code, "engine_interrupted")
            self.assertIn("partial", interrupted.exception.recovery)

    def test_short_matrix_with_a_consistent_end_count_closes_the_stream(self) -> None:
        with patch("subprocess.Popen") as create:
            child = create.return_value
            child.stdout.readline.side_effect = [
                b'{"type":"info"}\n',
                b'{"type":"row","sample":0,"origin":0,"departure_s":28500,'
                b'"minutes":[15,35],"percentile":50,"network_has_frequencies":false}\n',
                b'{"type":"end","rows":1}\n',
            ]
            with viafold.Network(self.graph) as net:
                rows = net.matrix(**MATRIX)
                self.assertEqual(next(rows)["minutes"], [15, 35])
                with self.assertRaises(viafold.ViafoldError):
                    next(rows)
                self.assertTrue(net.closed)
                child.communicate.assert_called_once()

    def test_assignment_without_a_summary_closes_the_stream(self) -> None:
        for op in ("assign", "assign_frequency"):
            with self.subTest(op=op), patch("subprocess.Popen") as create:
                child = create.return_value
                child.stdout.readline.side_effect = [
                    b'{"type":"info"}\n',
                    b'{"type":"assignment_row","kind":"pair"}\n',
                    b'{"type":"end","rows":1}\n',
                ]
                with viafold.Network(self.graph) as net:
                    with self.assertRaises(viafold.ViafoldError):
                        list(net.records({"op": op}))
                    self.assertTrue(net.closed)
                    child.communicate.assert_called_once()

    def test_all_manual_requests_match_installed_cli(self) -> None:
        manual = (ROOT / "docs/protocol.md").read_text(encoding="utf-8")
        with viafold.Network(self.graph) as net:
            for block in manual.split("```json\n")[1:]:
                for line in block.split("```", 1)[0].splitlines():
                    request = json.loads(line)
                    if "op" not in request:
                        continue
                    cli = subprocess.check_output(
                        [viafold.executable(), "stream", self.graph],
                        input=line.encode() + b"\n",
                        timeout=15,
                    )
                    expected = [json.loads(record) for record in cli.splitlines()]
                    if expected[-1]["type"] == "end":
                        expected.pop()
                    self.assertEqual(list(net.records(request)), expected)


if __name__ == "__main__":
    unittest.main()
