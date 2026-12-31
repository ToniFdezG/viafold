"""Protect the public boundary and historical runs, independently of Actions storage."""

from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

from performance import archive, experiment, result, workloads
from performance.result import Record
from test_performance import example


def record(run: int = 1, attempt: int = 1, *, protocol: int = 2) -> Record:
    sample = example(3)
    pairs: result.Pairs = [(sample, sample)] * 4
    matched = result.summarize(pairs, pairs)
    if protocol == 1:
        for key in result.STREAM:
            del matched["metrics"][key]
    build = dict(commit="a" * 40, version="0.1.0", rustc="1.97.1", sha256="c" * 64)
    row: Record = dict(
        schema=1,
        run=run,
        attempt=attempt,
        url=archive.run_link(run, attempt),
        tag="v0.1.0",
        started="2026-12-31T12:15:00+00:00",
        host=dict(
            system="Linux",
            arch="x86_64",
            kernel="6.8",
            cpu="Example CPU",
            cpus=4,
            python="3.13.16",
            memory_mib=8192,
        ),
        builds={name: dict(build) for name in ("current", "previous", "release")},
        suite=dict(
            protocol=protocol,
            seed=1729,
            clients=2,
            pairs=4,
            requests=24,
            passes=4,
            requests_sha256={op: "b" * 64 for op in workloads.OPERATIONS},
            inputs={
                "scheduled": {"grid.osm.pbf": "c" * 64, "grid.zip": "a" * 64},
                "frequency": {
                    "grid.osm.pbf": "c" * 64,
                    "loop_frequencies.zip": "b" * 64,
                },
            },
        ),
        results={
            s: {
                op: {role: deepcopy(matched) for role in result.BASELINES}
                for op in workloads.OPERATIONS
            }
            for s in workloads.SERVICES
        },
    )
    row["series"] = experiment.series(row)
    return row


class PublicArchive(unittest.TestCase):
    def test_distinct_series_for_each_protocol_without_rewriting_history(self) -> None:
        old, new = record(protocol=1), record()
        self.assertNotEqual(old["series"], new["series"])
        for row in (old, new):
            archive.validate(row)
        with self.assertRaises(ValueError):
            archive.validate(record(protocol=3))
        for row, wrong in ((old, new), (new, old)):
            with self.assertRaises(ValueError):
                archive.validate({**row, "results": wrong["results"]})
        previous = old["results"]["scheduled"]["matrix"]["previous"]
        previous["signals"].append("stream_p95_ms")
        with self.assertRaises(ValueError):
            archive.validate(old)

    def test_expired_artifacts_and_retries_keep_earlier_results(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work) / "git"
            folder.mkdir()
            for run, attempt in [(2, 1), (1, 1), (2, 2)]:
                (folder / f"{run}-{attempt}.json").write_text(
                    json.dumps(record(run, attempt))
                )
            output = Path(work) / "public"
            archive.render(folder, output)
            index = json.loads((output / "index.json").read_text())
            self.assertEqual(
                [(i["run"], i["attempt"]) for i in index], [(2, 2), (2, 1), (1, 1)]
            )
            self.assertEqual(
                json.loads((output / "runs/1-1.json").read_text()), record(1)
            )
            self.assertTrue((output / "index.html").exists())

    def test_unknown_fields_and_impossible_results_are_not_public(self) -> None:
        original = record()
        archive.validate(original)
        for key, value in [
            ("extra", {"request": "private"}),
            ("tag", "<script>"),
            ("attempt", False),
            ("started", "2026-99-31T00:00:00+00:00"),
            ("series", "0" * 64),
        ]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                archive.validate({**original, key: value})
        for path, key, value in [
            (["host"], "cpu", "/private/home"),
            (["results", "scheduled", "arrive", "previous"], "note", "location"),
            (["results", "scheduled", "depart", "release", "coverage"], "candidate", 0),
            (
                ["results", "frequency", "matrix", "control", "metrics", "warm_p50_ms"],
                "baseline",
                [2, 1, 3],
            ),
            (
                ["results", "frequency", "matrix", "control", "metrics", "warm_p50_ms"],
                "change_pct",
                float("nan"),
            ),
        ]:
            row = deepcopy(original)
            nested = row
            for name in path:
                nested = nested[name]
            nested[key] = value
            row["series"] = experiment.series(row)
            with self.subTest(key=key), self.assertRaises(ValueError):
                archive.validate(row)

    def test_hardware_and_inputs_split_series_but_run_id_does_not(self) -> None:
        row = record()
        self.assertEqual(row["series"], record(2)["series"])
        row["host"]["cpu"] = "Other processor"
        self.assertNotEqual(row["series"], experiment.series(row))
        row = record()
        row["suite"]["inputs"]["scheduled"]["grid.zip"] = "f" * 64
        self.assertNotEqual(row["series"], experiment.series(row))

    def test_mismatched_names_and_symlinks_are_rejected(self) -> None:
        for link in (False, True):
            with tempfile.TemporaryDirectory() as work, self.subTest(link=link):
                source = Path(work) / "runs"
                source.mkdir()
                original = Path(work) / "private"
                original.write_text(json.dumps(record()))
                if link:
                    (source / "1-1.json").symlink_to(original)
                else:
                    (source / "1-2.json").write_text(original.read_text())
                with self.assertRaises(ValueError):
                    archive.render(source, Path(work) / "out")
