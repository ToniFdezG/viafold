"""Verify the installed framing rules and the loopback client."""

import http.client
import json
import select
import shutil
import socket
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from email.message import Message
from enum import IntEnum
from pathlib import Path
from threading import Barrier
from unittest.mock import patch

import viafold
from viafold._admission import admitted
from viafold._wire import Reply, encode


ROOT = Path(__file__).resolve().parents[1]
SAMPLE = [
    json.loads(line)
    for line in (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()
]
MATRIX, ROUTE = [
    {key: value for key, value in query.items() if key != "op"} for query in SAMPLE[:2]
]


INVENTORY = b'{"op":"info"}'


def complete_inventory(hold: http.client.HTTPConnection) -> object:
    hold.send(INVENTORY)
    with hold.getresponse() as response:
        if response.status != 200:
            raise ValueError(f"Unexpected inventory status {response.status}")
        return json.loads(response.read())


class Framing(unittest.TestCase):
    def test_assignment_requires_exactly_one_final_summary(self) -> None:
        row = b'{"type":"assignment_row","kind":"pair"}\n'
        total = b'{"type":"assignment_row","kind":"summary"}\n'
        for op in ("assign", "assign_frequency"):
            with self.subTest(op=op):
                missing = Reply(op)
                missing.read(row)
                with self.assertRaises(viafold.ViafoldError):
                    missing.read(b'{"type":"end","rows":1}\n')
                self.assertFalse(missing.complete)
                for extra in (row, total):
                    after = Reply(op)
                    after.read(total)
                    with self.assertRaises(viafold.ViafoldError):
                        after.read(extra)
                valid = Reply(op)
                self.assertEqual(valid.read(row), json.loads(row))
                self.assertEqual(valid.read(total), json.loads(total))
                self.assertIsNone(valid.read(b'{"type":"end","rows":2}\n'))
                self.assertTrue(valid.complete)

    def test_malformed_streams_and_query_failures_remain_distinct(self) -> None:
        row = b'{"type":"row"}\n'
        for invalid in (
            b'{"type":"end","rows":true}\n',
            b'{"type":"end","rows":0}\n',
            b'{"type":"info"}\n',
            b'{"type":"end","rows":1}',
            b'{"type":3}\n',
            b"[]\n",
            b"{\n",
            b"",
        ):
            state = Reply("matrix")
            self.assertEqual(state.read(row), json.loads(row))
            with self.assertRaises(viafold.ViafoldError):
                state.read(invalid)
            self.assertFalse(state.complete)
        failed = Reply("matrix")
        failed.read(row)
        with self.assertRaises(viafold.QueryError):
            failed.read(b'{"type":"error","message":"cancelled"}\n')
        self.assertTrue(failed.complete)
        with self.assertRaises(viafold.ViafoldError):
            failed.read(row)

    def test_matrix_order_width_and_axis_snapshot(self) -> None:
        clocks = [28500, 28500]
        ranks = [90, 10]
        query = {
            **SAMPLE[0],
            "origins": tuple(MATRIX["origins"] * 2),
            "departures_s": clocks,
            "sampling": {"percentiles": ranks},
        }
        reply, _ = encode(query, local=True)
        clocks[1] += 60
        ranks.clear()
        for sample in range(2):
            for origin in range(2):
                for percentile in (10, 90):
                    row = dict(
                        type="row",
                        sample=sample,
                        origin=origin,
                        departure_s=28500,
                        percentile=percentile,
                        network_has_frequencies=True,
                        minutes=[0, None],
                    )
                    self.assertEqual(reply.read(json.dumps(row).encode() + b"\n"), row)
        self.assertIsNone(reply.read(b'{"type":"end","rows":8}\n'))
        self.assertTrue(reply.complete)

    def test_json_integer_enums_preserve_the_expected_rows(self) -> None:
        class Axis(IntEnum):
            CLOCK = 28500
            MEDIAN = 50

        for field in (
            {"departures_s": [Axis.CLOCK]},
            {"sampling": {"percentiles": [Axis.MEDIAN]}},
        ):
            with self.subTest(field=field):
                reply, _ = encode(SAMPLE[0] | field, local=True)
                with self.assertRaises(viafold.ViafoldError):
                    reply.read(b'{"type":"end","rows":0}\n')

    def test_rows_cannot_shift_between_requests(self) -> None:
        axes = dict(sample=0, origin=0)
        first = dict(
            type="row",
            departure_s=28500,
            percentile=50,
            network_has_frequencies=False,
            minutes=[15, 35],
            **axes,
        )
        for diff in (
            dict(origin=True),
            dict(sample=1),
            dict(sample=False),
            dict(minutes=[15]),
            dict(departure_s=28800),
            dict(percentile=10),
        ):
            with self.subTest(diff=diff):
                reply, _ = encode(SAMPLE[0], local=True)
                with self.assertRaises(viafold.ViafoldError) as failed:
                    reply.read(json.dumps(first | diff).encode() + b"\n")
                self.assertEqual(failed.exception.code, "engine_interrupted")
                self.assertFalse(reply.complete)
        stream, _ = encode(SAMPLE[0], local=True)
        stream.read(json.dumps(first).encode() + b"\n")
        with self.assertRaises(viafold.QueryError):
            stream.read(b'{"type":"error","message":"interrupted"}\n')
        self.assertTrue(stream.complete)

    def test_journey_rows_must_match_their_deadlines_and_shape(self) -> None:
        for op, kind, key in (
            ("journey_matrix", "journey_row", "cells"),
            ("journey_durations", "duration_row", "duration_s"),
        ):
            q = dict(
                op=op,
                date=20260715,
                arrive_by=True,
                at_s=[30600, 30601],
                origins=MATRIX["origins"] * 2,
                destinations=MATRIX["destinations"],
            )
            results = (
                [{"status": "unreachable"}] * 2 if key == "cells" else [None, None]
            )
            base = {
                "type": kind,
                "origin": 0,
                "sample": 0,
                "at_s": 30600,
                "arrive_by": True,
                key: results,
            }
            if key == "duration_s":
                base.update(estimated=[], estimates_required=[])
            for diff in (
                dict(arrive_by=1),
                dict(arrive_by=False),
                dict(at_s=30601),
                {key: []},
            ):
                with self.subTest(op=op, diff=diff):
                    reply, _ = encode(q, local=False)
                    with self.assertRaises(viafold.ViafoldError):
                        reply.read(json.dumps(base | diff).encode() + b"\n")
                    self.assertFalse(reply.complete)
            reply, _ = encode(q, local=False)
            for origin in range(2):
                for sample in range(2):
                    row = dict(base, origin=origin, sample=sample, at_s=30600 + sample)
                    self.assertEqual(reply.read(json.dumps(row).encode() + b"\n"), row)
            with self.assertRaises(viafold.ViafoldError):
                reply.read(json.dumps(base).encode() + b"\n")
            self.assertFalse(reply.complete)

    def test_one_reply_does_not_consume_the_following_query(self) -> None:
        state = Reply("route")
        data = b'{"type":"route","candidate":null}\n'
        self.assertIsNone(state.read(data)["candidate"])
        self.assertTrue(state.complete)
        with self.assertRaises(viafold.ViafoldError):
            state.read(data)


class ClientLimits(unittest.TestCase):
    def test_limit_validation_precedes_socket_creation(self) -> None:
        with patch("http.client.HTTPConnection") as factory:
            for values in (
                {"wait_for_admission": 1},
                {"port": True},
                {"port": 0},
                {"port": 65536},
                {"port": "example.invalid"},
                {"timeout_s": 0},
                {"timeout_s": float("nan")},
                {"timeout_s": float("inf")},
                {"max_connections": 0},
                {"max_connections": 1.5},
                {"max_connections": True},
                {"max_record_bytes": 0},
                {"max_record_bytes": sys.maxsize},
            ):
                with self.assertRaises(ValueError):
                    viafold.HttpNetwork(**values)
            with viafold.HttpNetwork() as client:
                for request in (
                    {"op": "export", "file": "x"},
                    {"op": "refresh"},
                    {"op": "info", "v": float("nan")},
                    {"op": "info", "v": "x" * (1 << 20)},
                ):
                    with self.assertRaises(viafold.QueryError):
                        list(client.records(request))
            factory.assert_not_called()
        with patch("viafold._server.subprocess.Popen") as launch:
            for options in (
                {"max_connections": 0},
                {"max_connections": 65536},
                {"shutdown_timeout_s": 0},
                {"shutdown_timeout_s": 86401},
                {"shutdown_timeout_s": True},
                {"connection_timeout_s": 0},
                {"connection_timeout_s": 86401},
                {"workers": 0},
                {"workers": 9},
                {"max_record_bytes": sys.maxsize},
                {"workers": 2, "routing_threads": 1},
                {"routing_threads": 9},
                {"query_timeout_s": 0},
                {"query_timeout_s": 86401},
                {"queue_timeout_ms": 0},
                {"wait_for_admission": "false"},
                {"queue_timeout_ms": 10001},
                {"max_queued": 1},
                {"queue_timeout_ms": 1000, "max_queued": 0},
                {"queue_timeout_ms": 1000, "max_queued": 65536},
                {"queue_timeout_ms": 1000, "max_queued": True},
                {"startup_timeout_s": False},
                {"refresh_s": 0},
                {"max_age_s": -1},
            ):
                with self.assertRaises(ValueError):
                    with viafold.serve("unused.viafold", **options):
                        self.fail("invalid options")
            launch.assert_not_called()

    def test_transport_status_is_not_a_null_journey_or_an_implicit_retry(self) -> None:
        for status, body, error in (
            (
                503,
                b'{"error":"snapshot unavailable"}',
                viafold.SnapshotUnavailableError,
            ),
            (
                503,
                b'{"error":"request worker unavailable"}',
                viafold.WorkerUnavailableError,
            ),
            (500, b'{"error":"request worker unavailable"}', viafold.ViafoldError),
            (503, b'{"error":"all query slots busy"}', viafold.BusyError),
            (503, b'{"error":"all query slots busy"} extra', viafold.ViafoldError),
            (400, b'{"error":"sensitive"}', viafold.QueryError),
            (413, b'{"error":"sensitive"}', viafold.QueryError),
            (408, b"", viafold.ViafoldError),
            (302, b"", viafold.ViafoldError),
        ):
            with (
                self.subTest(status=status),
                patch("http.client.HTTPConnection") as create,
            ):
                conn = create.return_value
                response = conn.getresponse.return_value.__enter__.return_value
                response.status = status
                headers = Message()
                headers["Content-Length"] = str(len(body))
                headers["Connection"] = "close"
                response.headers = headers
                response.read.return_value = body
                response.length = 0
                with (
                    viafold.HttpNetwork() as client,
                    self.assertRaises(error) as failure,
                ):
                    client.info()
                self.assertIs(type(failure.exception), error)
                self.assertNotIn("sensitive", str(failure.exception))
                self.assertEqual(conn.request.call_count, 1)
                conn.close.assert_called_once()

    def test_a_short_refusal_is_a_transport_failure(self) -> None:
        with (
            patch("http.client.HTTPConnection") as create,
            viafold.HttpNetwork() as client,
        ):
            conn = create.return_value
            response = conn.getresponse.return_value.__enter__.return_value
            response.status = 503
            response.read.return_value = b'{"error":"all query slots busy"}'
            response.length = 1
            with self.assertRaises(viafold.ViafoldError) as failure:
                client.info()
            self.assertIs(type(failure.exception), viafold.ViafoldError)
            self.assertEqual(failure.exception.code, "engine_interrupted")
            conn.request.assert_called_once()
            conn.close.assert_called_once()

    def test_short_matrix_discards_the_connection_despite_a_matching_end(self) -> None:
        queries = [
            SAMPLE[0],
            *[
                {
                    "op": op,
                    "date": 20260715,
                    "at_s": [28500, 28800],
                    "origins": MATRIX["origins"],
                    "destinations": MATRIX["destinations"],
                }
                for op in ("journey_matrix", "journey_durations")
            ],
        ]
        for query in queries:
            with (
                self.subTest(op=query["op"]),
                patch("http.client.HTTPConnection") as create,
                viafold.HttpNetwork() as client,
            ):
                conn = create.return_value
                response = conn.getresponse.return_value.__enter__.return_value
                response.status = 200
                response.getheader.return_value = "application/x-ndjson"
                response.readline.return_value = b'{"type":"end","rows":0}\n'
                response.read.return_value = b""
                response.length = 0
                with self.assertRaises(viafold.ViafoldError):
                    list(client.records(query))
                conn.close.assert_called_once()
                self.assertEqual(client._pool._idle, [])

    def test_bad_framing_discards_the_connection(self) -> None:
        for line, tail, length in (
            (b"", b"", None),
            (b'{"type":"route"}\n', b"", None),
            (b'{"type":"info"}\n', b"x", None),
            (b'{"type":"info"}\n', b"", 3),
        ):
            with (
                patch("http.client.HTTPConnection") as create,
                viafold.HttpNetwork() as client,
            ):
                conn = create.return_value
                response = conn.getresponse.return_value.__enter__.return_value
                response.status = 200
                response.getheader.return_value = "application/x-ndjson"
                response.readline.return_value = line
                response.read.return_value = tail
                response.length = length
                with self.assertRaises(viafold.ViafoldError):
                    client.info()
                conn.close.assert_called_once()
                self.assertEqual(client._pool._idle, [])

    def test_connection_errors_are_redacted_and_release_capacity(self) -> None:
        with (
            patch("http.client.HTTPConnection") as create,
            viafold.HttpNetwork(max_connections=1) as client,
        ):
            conn = create.return_value
            conn.request.side_effect = TimeoutError("do not expose")
            for _ in range(2):
                with self.assertRaises(viafold.ViafoldError) as failure:
                    client.info()
                self.assertIs(type(failure.exception), viafold.ViafoldError)
                self.assertNotIn("do not expose", str(failure.exception))
            self.assertEqual(create.call_count, 2)
            self.assertEqual(conn.close.call_count, 2)


class Recovery(unittest.TestCase):
    def test_diagnostics_preserve_runtime_error_arguments(self) -> None:
        self.assertEqual(viafold.ViafoldError().args, ())
        self.assertEqual(viafold.QueryError("message", 2).args, ("message", 2))
        self.assertEqual(viafold.QueryError("message").code, "query_failed")

    def test_graph_advice_is_local_and_requires_a_complete_known_refusal(self) -> None:
        for code, expected in (
            ("graph_archive", "graph_archive"),
            ("engine_interrupted", "viafold_error"),
            ("private", "viafold_error"),
            ("graph_missing, graph_version", "viafold_error"),
            (None, "viafold_error"),
        ):
            with (
                self.subTest(code=code),
                patch("http.client.HTTPConnection") as create,
                viafold.HttpNetwork() as client,
            ):
                conn = create.return_value
                response = conn.getresponse.return_value.__enter__.return_value
                response.status = 503
                response.read.return_value = b'{"error":"snapshot unavailable"}'
                response.length = 0
                response.getheader.side_effect = lambda name: (
                    code if name == "Viafold-Error" else "private"
                )
                with self.assertRaises(viafold.SnapshotUnavailableError) as failure:
                    client.info()
                self.assertEqual(failure.exception.code, expected)
                self.assertNotIn("private", failure.exception.recovery)
                self.assertNotIn("private", str(failure.exception))
                conn.request.assert_called_once()
                conn.close.assert_called_once()

    def test_graph_errors_on_all_readers_then_a_successful_replacement(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            graph = folder / "private.viafold"
            manifest = folder / "private.json"
            manifest.write_text(
                json.dumps(
                    {
                        "memory_bytes": 64 << 20,
                        "graphs": [
                            dict(
                                id="demo",
                                file=graph.name,
                                resident_bytes=12 << 20,
                                load_bytes=4 << 20,
                                query_bytes=8 << 20,
                            )
                        ],
                    }
                ),
                encoding="utf-8",
            )
            feed = (ROOT / "tests/fixtures/fixture.zip").read_bytes()
            # Never include the untrusted producer string in a diagnostic.
            future = (
                b"\x89VIAFOLD" + bytes([255]) * 4 + bytes(4) + b"private" + bytes(41)
            )
            with viafold.serve_graphs(manifest) as pool:
                view = pool.network("demo")
                for data, code, hint in [
                    (None, "graph_missing", "path"),
                    (feed, "graph_archive", "build"),
                    (future, "graph_version", "version"),
                    (b"private", "graph_unreadable", "copy"),
                ]:
                    if data is not None:
                        graph.write_bytes(data)
                    for open_reader in (viafold.Network, viafold.serve):
                        with (
                            self.subTest(code=code, reader=open_reader),
                            self.assertRaises(viafold.ViafoldError) as error,
                        ):
                            with open_reader(graph):
                                self.fail("unexpectedly opened a graph")
                        self.assertEqual(error.exception.code, code)
                        self.assertIn(hint, error.exception.recovery)
                        self.assertNotIn("private", str(error.exception))
                    with self.assertRaises(viafold.SnapshotUnavailableError) as failure:
                        view.info()
                    self.assertEqual(failure.exception.code, code)
                    self.assertIn(hint, failure.exception.recovery)
                    self.assertNotIn("private", str(failure.exception))
                    self.assertFalse(view.ready())

                source = folder / "input"
                source.mkdir()
                shutil.copyfile(
                    ROOT / "tests/fixtures/grid.osm.pbf", source / "grid.osm.pbf"
                )
                (source / "fixture.zip").write_bytes(feed)
                replacement = folder / "new.viafold"
                viafold.build(source, replacement)
                replacement.replace(graph)
                with viafold.Network(graph) as cli, viafold.serve(graph) as http:
                    for client in (view, cli, http):
                        with self.assertRaises(viafold.QueryError) as rejection:
                            list(
                                client.records(
                                    {"op": "info", "private": [-77.049876, 38.909876]}
                                )
                            )
                        self.assertEqual(rejection.exception.code, "invalid_query")
                        self.assertIn("request", rejection.exception.recovery)
                        self.assertNotIn("private", str(rejection.exception))
                        self.assertNotIn("77.049876", str(rejection.exception))
                        rows = list(client.matrix(**MATRIX))
                        self.assertEqual(
                            [r["minutes"] for r in rows], [[15, 35], [None, None]]
                        )
                self.assertTrue(view.ready())

    def test_incomplete_stream_and_transport_errors_discard_all_rows(self) -> None:
        reply = Reply("matrix")
        reply.read(b'{"type":"row","minutes":[null]}\n')
        with self.assertRaises(viafold.ViafoldError) as eof:
            reply.read(b"")
        self.assertEqual(eof.exception.code, "engine_interrupted")
        self.assertIn("partial", eof.exception.recovery)
        self.assertFalse(reply.complete)
        with (
            patch("http.client.HTTPConnection") as create,
            viafold.HttpNetwork() as client,
        ):
            conn = create.return_value
            conn.getresponse.side_effect = http.client.RemoteDisconnected("private")
            with self.assertRaises(viafold.ViafoldError) as failure:
                client.info()
            self.assertEqual(failure.exception.code, "engine_interrupted")
            self.assertNotIn("private", str(failure.exception))
            self.assertEqual(conn.request.call_count, 1)
            conn.close.assert_called_once()


class Graphs(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        folder = Path(tmp.name)
        cls.folder = folder
        cls.manifest = folder / "private directory.json"
        definitions = []
        cls.answers = {}
        cls.calls = [
            {"op": "clock", "date": 20260715, "times": [{"at_s": 28800}]},
            *SAMPLE,
        ]
        for graph_id, feed in [("early", "weekday"), ("late-1", "mixed_clock")]:
            source = folder / graph_id
            source.mkdir()
            shutil.copyfile(
                ROOT / "tests/fixtures/grid.osm.pbf", source / "grid.osm.pbf"
            )
            shutil.copyfile(ROOT / f"tests/fixtures/{feed}.zip", source / "shared.zip")
            graph = folder / f"private-{graph_id}.viafold"
            viafold.build(source, graph)
            with viafold.Network(graph) as pipe:
                cls.answers[graph_id] = [list(pipe.records(q)) for q in cls.calls]
            definitions.append(
                dict(
                    id=graph_id,
                    file=graph.name,
                    resident_bytes=12 << 20,
                    load_bytes=4 << 20,
                    query_bytes=8 << 20,
                )
            )
        definitions.append({**definitions[0], "id": "stale", "file": "private-missing"})
        cls.manifest.write_text(
            json.dumps(dict(memory_bytes=128 << 20, graphs=definitions)),
            encoding="utf-8",
        )

    def test_graph_selection_survives_socket_reuse_and_handshakes(self) -> None:
        self.assertNotEqual(self.answers["early"][0], self.answers["late-1"][0])
        for confirmed in (False, True):
            with viafold.serve_graphs(
                self.manifest,
                workers=4,
                routing_threads=6,
                max_connections=12,
                queue_timeout_ms=5000,
                wait_for_admission=confirmed,
                refresh_s=5,
            ) as pool:
                views = [pool.network(k) for k in self.answers]
                first = None
                for view in views:
                    self.assertFalse(view.ready())
                    self.assertFalse(view.ready())
                    self.assertEqual(
                        list(view.records(self.calls[0])),
                        self.answers[view.graph_id][0],
                    )
                    self.assertTrue(view.ready())
                    self.assertEqual(len(pool._idle), 1)
                    if first is None:
                        first = pool._idle[0]
                    self.assertIs(pool._idle[0], first)
                    self.assertIsNotNone(first.sock)
                start = Barrier(8, timeout=10)

                def exercise(offset: int) -> None:
                    start.wait()
                    for i in range(24):
                        view = views[(i + offset) % 2]
                        call = (i // 2 + offset) % len(self.calls)
                        self.assertEqual(
                            list(view.records(self.calls[call])),
                            self.answers[view.graph_id][call],
                        )

                with ThreadPoolExecutor(8) as clients:
                    list(clients.map(exercise, range(8)))
                with viafold.HttpNetwork(
                    pool.port, graph_id="late-1", wait_for_admission=confirmed
                ) as other:
                    self.assertEqual(other.info(), views[1].info())
                    self.assertEqual(other.graph_id, "late-1")
                    self.assertTrue(other.ready())
                unknown = pool.network("private-name")
                for call in (unknown.info, unknown.ready):
                    with self.assertRaises(viafold.UnknownGraphError) as err:
                        call()
                    self.assertNotIn("private", str(err.exception))
                with self.assertRaises(viafold.SnapshotUnavailableError):
                    pool.network("stale").info()
                self.assertTrue(views[1].ready())
            self.assertTrue(views[0].closed)
            with self.assertRaises(viafold.ViafoldError):
                views[0].info()

    def test_fixed_server_rejects_graph_selection_in_both_upload_modes(self) -> None:
        with viafold.serve(self.folder / "private-early.viafold") as fixed:
            for confirmed in (False, True):
                with viafold.HttpNetwork(
                    fixed.port, graph_id="early", wait_for_admission=confirmed
                ) as named:
                    for call in (named.info, named.ready):
                        with self.assertRaises(viafold.QueryError):
                            call()
            self.assertTrue(fixed.ready())
            self.assertIsNone(fixed.graph_id)

    def test_server_can_bound_one_graph_without_blocking_others(self) -> None:
        plan = json.loads(self.manifest.read_text(encoding="utf-8"))
        plan["graphs"][0]["admission"] = dict(workers=1, max_queued=0)
        limited = self.folder / "bounded.json"
        limited.write_text(json.dumps(plan), encoding="utf-8")
        with viafold.serve_graphs(
            limited,
            workers=2,
            queue_timeout_ms=5000,
            wait_for_admission=True,
        ) as server:
            first = server.network("early")
            other = server.network("late-1")
            with closing(
                http.client.HTTPConnection("127.0.0.1", server.port, timeout=5)
            ) as hold:
                self.assertTrue(admitted(hold, len(INVENTORY), "early"))
                with self.assertRaises(viafold.BusyError) as busy:
                    first.info()
                self.assertEqual(busy.exception.source, "server")
                self.assertEqual(
                    list(other.records(self.calls[0])), self.answers["late-1"][0]
                )
                self.assertFalse(first.ready())
                expected = complete_inventory(hold)
            self.assertEqual(first.info(), expected)
            self.assertTrue(first.ready())

    def test_graph_views_share_one_limit_and_abort_independently(self) -> None:
        with viafold.serve_graphs(self.manifest, workers=2) as server:
            with viafold.HttpGraphs(server.port, max_connections=1) as pool:
                a = pool.network("early")
                b = pool.network("late-1")
                rows = a.matrix(**MATRIX)
                try:
                    next(rows)
                    for call in (b.info, b.ready):
                        with self.assertRaises(viafold.BusyError) as exc:
                            call()
                        self.assertEqual(exc.exception.source, "client")
                finally:
                    rows.close()
                self.assertEqual(b.info(), server.network("late-1").info())
            self.assertTrue(a.closed)
            self.assertTrue(b.closed)
            self.assertTrue(server.network("late-1").ready())


class Loopback(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.folder = Path(tmp.name)
        cls.graph = cls.folder / "transit example.viafold"
        for name in ("grid.osm.pbf", "fixture.zip"):
            shutil.copyfile(ROOT / "tests/fixtures" / name, cls.folder / name)
        viafold.build(cls.folder, cls.graph)

    def test_independent_readers_share_one_graph(self) -> None:
        with viafold.Network(self.graph) as pipe:
            expected = [list(pipe.records(item)) for item in SAMPLE]
        with viafold.serve(
            self.graph,
            workers=4,
            routing_threads=6,
            queue_timeout_ms=5000,
            query_timeout_s=10,
            shutdown_timeout_s=2,
        ) as client:
            start = Barrier(8, timeout=10)

            def repeat(offset: int) -> None:
                start.wait()
                for step in range(24):
                    i = (step + offset) % len(SAMPLE)
                    self.assertEqual(list(client.records(SAMPLE[i])), expected[i])

            with ThreadPoolExecutor(max_workers=8) as pool:
                list(pool.map(repeat, range(8)))
            self.assertFalse(client.closed)
            with viafold.HttpNetwork(client.port) as second:
                self.assertEqual(second.info(), client.info())
                self.assertEqual(second.route(**ROUTE), client.route(**ROUTE))
        self.assertTrue(client.closed)
        self.assertTrue(second.closed)
        with self.assertRaises(viafold.ViafoldError):
            client.info()

    def test_grid_readers_keep_their_own_speed_clock_and_cutoffs(self) -> None:
        def request(mode: viafold.Mode, zoom: int, reader: int) -> viafold.ReachQuery:
            query: viafold.ReachQuery = {
                "origin": ROUTE["origin"],
                "date": ROUTE["date"],
                "at_s": ROUTE["at_s"] + (reader % 2) * 300,
                "mode": mode,
                "zoom": zoom,
                "cutoffs": [4 + reader, 20],
                "limits": {
                    "walk_kmh": 3.6 + (reader // 2) * 0.6,
                    "walk_minutes": 20,
                    "threads": 1 + reader % 4,
                    "seed": 91,
                },
            }
            if mode == "transit":
                query["sampling"] = {"window_minutes": 2, "percentiles": [90, 10, 50]}
            return query

        # Transit and walking link to the same streets. Cycling and
        # driving use separate entries. Fill more than nine keys and
        # revisit the first after the intervening requests.
        first: list[viafold.Mode] = ["transit", "walk"] * 4
        modes: list[viafold.Mode] = ["walk", "bike", "drive"]
        waves = [[request(mode, 12, i) for i, mode in enumerate(first)]]
        for zoom in (12, 11, 10, 9):
            for mode in modes:
                waves.append([request(mode, zoom, i) for i in range(8)])
        waves.append(waves[0])
        with viafold.Network(self.graph) as pipe:
            expected = [[pipe.reach(**q) for q in wave] for wave in waves]
        self.assertEqual(expected[0], expected[-1])

        with (
            viafold.serve(
                self.graph, workers=8, routing_threads=8, queue_timeout_ms=5000
            ) as client,
            ThreadPoolExecutor(max_workers=8) as pool,
        ):
            gate = Barrier(8, timeout=10)

            def read(query: viafold.ReachQuery) -> viafold.Record:
                gate.wait()
                return client.reach(**query)

            for wave, reference in zip(waves, expected, strict=True):
                self.assertEqual(list(pool.map(read, wave)), reference)
            self.assertTrue(client.ready())

    def test_queue_capacity_is_independent_of_workers_and_bounded_by_sockets(
        self,
    ) -> None:
        for queued, connections, capacity in (
            (None, None, 4),
            (1, None, 3),
            (6, None, 8),
            (6, 3, 3),
            (65535, None, 128),
        ):
            with self.subTest(queued=queued, connections=connections):
                with viafold.serve(
                    self.graph,
                    workers=2,
                    queue_timeout_ms=5000,
                    max_queued=queued,
                    max_connections=connections,
                ) as client:
                    self.assertEqual(client._pool._capacity, capacity)
                    self.assertIsNotNone(client.route(**ROUTE))

    def test_inherited_partial_iterators_never_read_another_row(self) -> None:
        # Simulate the child PID without forking a multithreaded process.
        with viafold.Network(self.graph) as pipe:
            partial = pipe.matrix(**MATRIX)
            next(partial)
            with patch("os.getpid", return_value=-1):
                with self.assertRaisesRegex(viafold.ViafoldError, "child process"):
                    next(partial)
        with viafold.serve(self.graph) as client:
            partial = client.matrix(**MATRIX)
            next(partial)
            with (
                patch("os.getpid", return_value=-1),
                patch.object(client._pool, "_lock") as lock,
                self.assertRaisesRegex(viafold.ViafoldError, "child process"),
            ):
                next(partial)
            lock.__enter__.assert_not_called()

    def test_partial_iterator_releases_only_its_own_connection(self) -> None:
        with viafold.serve(self.graph, workers=2) as client:
            a = client.matrix(**MATRIX)
            b = client.matrix(**MATRIX)
            try:
                self.assertEqual(next(a), next(b))
                with (
                    patch("viafold._http.encode") as encode,
                    self.assertRaises(viafold.BusyError) as busy,
                ):
                    client.info()
                encode.assert_not_called()
                self.assertEqual(busy.exception.source, "client")
                a.close()
                self.assertEqual(client.route(**ROUTE)["arrival_s"], 30601)
                client.close()
                with self.assertRaises(viafold.ViafoldError):
                    client.info()
                self.assertEqual([row["minutes"] for row in b], [[None, None]])
            finally:
                a.close()
                b.close()

    def test_close_a_full_pool_while_readers_hold_their_first_row(self) -> None:
        callers = 16
        for confirmed in (False, True):
            with (
                self.subTest(confirmed=confirmed),
                viafold.serve(
                    self.graph,
                    workers=2,
                    queue_timeout_ms=5000,
                    max_queued=2,
                    wait_for_admission=confirmed,
                    timeout_s=10,
                ) as client,
            ):
                start = Barrier(callers, timeout=10)
                # Keep every admitted iterator open until all callers have
                # either read a row or received an explicit refusal.
                close_pool = Barrier(callers, action=client.close, timeout=10)

                def read() -> str:
                    start.wait()
                    with closing(client.matrix(**MATRIX)) as rows:
                        try:
                            first = next(rows)
                        except viafold.BusyError as busy:
                            return busy.source
                        finally:
                            close_pool.wait()
                        self.assertTrue(client.closed)
                        self.assertEqual(first["minutes"], [15, 35])
                        self.assertEqual(
                            [row["minutes"] for row in rows], [[None, None]]
                        )
                        return "complete"

                with ThreadPoolExecutor(max_workers=callers) as executor:
                    attempts = [executor.submit(read) for _ in range(callers)]
                    results = [attempt.result() for attempt in attempts]
                self.assertCountEqual(results, ["complete"] * 4 + ["client"] * 12)
                self.assertEqual(client._pool._active, 0)
                self.assertEqual(client._pool._idle, [])
                with self.assertRaisesRegex(viafold.ViafoldError, "closed"):
                    client.info()

    def test_bounded_admission_and_no_implicit_retry(self) -> None:
        with viafold.serve(self.graph) as client:
            with closing(
                http.client.HTTPConnection("127.0.0.1", client.port, timeout=5)
            ) as hold:
                self.assertTrue(admitted(hold, len(INVENTORY)))
                with self.assertRaises(viafold.BusyError) as busy:
                    client.info()
                self.assertEqual(busy.exception.source, "server")
                with viafold.HttpNetwork(client.port, wait_for_admission=True) as other:
                    with patch(
                        "viafold._http.encode",
                        return_value=("info", b'{"op":"info"}'.ljust(1 << 20)),
                    ):
                        with self.assertRaises(viafold.BusyError) as refusal:
                            other.info()
                    self.assertEqual(refusal.exception.source, "server")
                expected = complete_inventory(hold)
            self.assertEqual(client.info(), expected)

    def test_confirmed_uploads_are_thread_safe_and_keep_the_same_results(self) -> None:
        with viafold.serve(
            self.graph,
            workers=2,
            queue_timeout_ms=5000,
            max_queued=6,
            wait_for_admission=True,
        ) as client:
            expected = client.info()
            barrier = Barrier(8, timeout=10)

            def run(offset: int) -> None:
                barrier.wait()
                for _ in range(8):
                    self.assertEqual(client.info(), expected)
                    self.assertEqual(
                        [row["minutes"] for row in client.matrix(**MATRIX)],
                        [[15, 35], [None, None]],
                    )

            with ThreadPoolExecutor(max_workers=8) as pool:
                list(pool.map(run, range(8)))
            with patch(
                "viafold._http.encode",
                return_value=("info", b'{"op":"info"}'.ljust(1 << 20)),
            ):
                self.assertEqual(client.info(), expected)
            self.assertEqual(client.info(), expected)

    def test_missing_graph_and_interrupted_start_leave_no_child(self) -> None:
        with self.assertRaises(viafold.ViafoldError) as error:
            with viafold.serve(self.folder / "private-name.viafold"):
                self.fail("A failed startup must not yield a handle")
        self.assertNotIn("private-name", str(error.exception))
        with (
            patch("viafold._server._read_port") as receiver,
            self.assertRaisesRegex(viafold.ViafoldError, "Timed out"),
        ):
            with viafold.serve(self.graph, startup_timeout_s=0.05):
                self.fail("No listening address was reported")
        child = receiver.call_args.args[0]
        self.assertIsNotNone(child.poll())
        self.assertTrue(child.stderr.closed)

    def test_read_only_surface_and_recovery(self) -> None:
        with viafold.serve(self.graph) as client:
            with self.assertRaises(viafold.QueryError):
                client.route(**{**ROUTE, "at_s": -1})
            with self.assertRaises(viafold.QueryError) as error:
                list(client.records({"op": "info", "private_field": 123}))
            self.assertNotIn("private_field", str(error.exception))
            for op in ("export", "refresh", "unknown"):
                self.assertFalse(hasattr(client, op))
                with self.assertRaises(viafold.QueryError):
                    list(client.records({"op": op}))
            self.assertFalse(hasattr(client, "export_matrix"))
            original = client.info()
            with patch("os.getpid", return_value=-1):
                with self.assertRaisesRegex(viafold.ViafoldError, "child process"):
                    client.info()
            self.assertEqual(client.info(), original)
            with viafold.HttpNetwork(client.port, max_record_bytes=8) as small:
                with self.assertRaisesRegex(viafold.ViafoldError, "max_record_bytes"):
                    small.info()
            self.assertEqual(client.info(), original)

    def test_operator_updates_remain_read_only(self) -> None:
        updates = [("fixture", 20260715, ROOT / "tests/fixtures/delayed.pb")]
        with viafold.serve(self.graph, updates=updates, refresh_s=5) as client:
            self.assertEqual(client.info()["snapshots"][0]["changed"], 1)
            self.assertEqual(client.alerts()[0]["alert"]["header"][0]["text"], "Obras")
            with self.assertRaises(viafold.QueryError):
                client.route(**ROUTE)
            trip = client.route(**ROUTE, allow_estimates=True)
            self.assertEqual(trip["arrival_s"], 30721)

    def test_idle_socket_reuse_and_discard_on_abandonment(self) -> None:
        with viafold.serve(self.graph, workers=2) as client:
            client.info()
            self.assertEqual(len(client._pool._idle), 1)
            first = client._pool._idle[0]
            self.assertIsNotNone(first.sock)
            client.info()
            self.assertIs(client._pool._idle[0], first)
            partial = client.matrix(**MATRIX)
            next(partial)
            self.assertEqual(client._pool._idle, [])
            partial.close()
            self.assertIsNone(first.sock)
            client.info()
            second = client._pool._idle[0]
            self.assertIsNot(first, second)
            self.assertIsNotNone(second.sock)
        self.assertIsNone(second.sock)

    def test_idle_deadline_disposes_of_an_expired_socket_before_sending(self) -> None:
        with viafold.serve(
            self.graph, workers=2, max_connections=1, connection_timeout_s=1
        ) as client:
            info = client.info()
            first = client._pool._idle[0]
            stream = first.sock
            self.assertIsNotNone(stream)
            assert stream is not None
            self.assertTrue(select.select([stream], [], [], 5)[0])
            self.assertEqual(stream.recv(1, socket.MSG_PEEK), b"")
            self.assertEqual(client.info(), info)
            self.assertIsNone(first.sock)
            self.assertIsNot(client._pool._idle[0], first)
            reader = client.matrix(**MATRIX)
            try:
                next(reader)
                with self.assertRaises(viafold.BusyError) as busy:
                    client.info()
                self.assertEqual(busy.exception.source, "client")
            finally:
                reader.close()
            self.assertEqual(client.info(), info)

    def test_public_concurrent_example(self) -> None:
        result = subprocess.run(
            [sys.executable, "-IB", ROOT / "examples/parallel_queries.py", self.graph],
            capture_output=True,
            text=True,
            check=True,
            timeout=30,
        )
        with viafold.Network(self.graph) as pipe:
            expected = []
            for at in (28500, 28738, 28739, 28800):
                trip = pipe.route(**{**ROUTE, "at_s": at})
                arrival = None if trip is None else trip["arrival_s"]
                expected.append(f"{at} {arrival}")
        self.assertEqual(result.stdout.splitlines(), expected)
        self.assertEqual(result.stderr, "")

    def test_protocol_examples_match_the_stream(self) -> None:
        manual = (ROOT / "docs/protocol.md").read_text(encoding="utf-8")
        with viafold.serve(self.graph) as client, viafold.Network(self.graph) as pipe:
            for block in manual.split("```json\n")[1:]:
                for line in block.split("```", 1)[0].splitlines():
                    request = json.loads(line)
                    if "op" in request:
                        self.assertEqual(
                            list(client.records(request)), list(pipe.records(request))
                        )


if __name__ == "__main__":
    unittest.main()
