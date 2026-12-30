"""Check the license evidence distributed with each native build."""

import json
import tempfile
import tomllib
import unittest
from pathlib import Path
from typing import Any
from unittest.mock import patch

import check_notices

ROOT = Path(__file__).resolve().parents[1]
DEPENDENCIES = "licenses/rust/DEPENDENCIES.txt"
RUNTIME = "licenses/rust/COPYRIGHT-library.html"


class DistributionTerms(unittest.TestCase):
    def test_wheel_declares_the_binary_notices(self) -> None:
        project = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))[
            "project"
        ]
        self.assertIn(DEPENDENCIES, project["license-files"])
        self.assertIn(RUNTIME, project["license-files"])
        self.assertIn("MIT", project["license"].split(" AND "))
        self.assertIn("Apache-2.0", project["license"].split(" AND "))
        self.assertIn("BSD-3-Clause", project["license"].split(" AND "))
        self.assertIn("Private :: Do Not Upload", project["classifiers"])

    def test_both_matchit_grants_and_the_runtime_ship(self) -> None:
        data = (
            (ROOT / DEPENDENCIES).read_bytes()
            if (ROOT / DEPENDENCIES).is_file()
            else b""
        )
        self.assertIn(b"Ibraheem Ahmed", data)
        self.assertIn(b"Julien Schmidt", data)
        self.assertIn(
            b"Copyright notices for The Rust Standard Library",
            (ROOT / RUNTIME).read_bytes(),
        )


class RegistryNotices(unittest.TestCase):
    def test_unavailable_or_empty_terms_cannot_pass(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            with self.assertRaisesRegex(ValueError, "No license"):
                check_notices.texts(folder)
            (folder / "COPYING").write_bytes(b"")
            with self.assertRaisesRegex(ValueError, "nonempty"):
                check_notices.texts(folder)

    def test_duplicate_grants_and_nested_attribution_remain_traceable(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            (folder / "tz").mkdir()
            (folder / "tz/LICENSE").write_bytes(b"Nested\n")
            (folder / "LICENSE").write_bytes(b"Full\r\n")
            (folder / "LICENSE.second").write_bytes(b"Full\r\n")
            (folder / "README.md").write_bytes(b"Unrelated\n")
            data = check_notices.inventory(
                [
                    check_notices.Crate(
                        "example", "1.2.3", "MIT", "a" * 64, folder, ("sample",)
                    )
                ],
                {},
            )
            self.assertIn(b"tz/LICENSE", data)
            self.assertIn(b"Nested\n", data)
            self.assertIn(b"LICENSE.second", data)
            self.assertEqual(data.count(b"Full\r\n"), 1)
            self.assertNotIn(b"Unrelated", data)
            self.assertNotIn(str(folder).encode(), data)


class Inventory(unittest.TestCase):
    def setUp(self) -> None:
        self.graph = {
            ("viafold", "0.1.0"): {("a", "1")},
            ("a", "1"): set(),
            ("a", "2"): set(),
        }
        self.source: dict[str, Any] = {
            "bomFormat": "CycloneDX",
            "metadata": {
                "component": {"name": "viafold", "version": "0.1.0", "bom-ref": "root"}
            },
            "components": [
                {"name": "a", "version": str(i), "bom-ref": str(i)} for i in [1, 2]
            ],
            "dependencies": [
                {"ref": "root", "dependsOn": ["1"]},
                {"ref": "1"},
                {"ref": "2"},
            ],
        }

    def test_match_each_directed_dependency_including_both_versions(self) -> None:
        check_notices.verify_inventory(self.source, self.graph)
        self.source["dependencies"][0]["dependsOn"] = ["2"]
        with self.assertRaisesRegex(ValueError, "edges"):
            check_notices.verify_inventory(self.source, self.graph)

    def test_check_edges_offline_ignoring_order_and_machine_local_ids(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            self.enterContext(patch.object(check_notices, "OUT", folder))
            (folder / "DEPENDENCIES.txt").write_bytes(
                check_notices.inventory([], self.graph)
            )

            def check() -> None:
                check_notices.verify_reviewed_inventory(
                    json.dumps(self.source).encode()
                )

            edges = self.source["dependencies"]
            edges[0]["ref"] = "new-root-id"
            self.source["metadata"]["component"]["bom-ref"] = "new-root-id"
            self.source["components"].reverse()
            edges.reverse()
            check()
            for changed in [[], ["2"]]:
                edges[-1]["dependsOn"] = changed
                with (
                    self.subTest(targets=changed),
                    self.assertRaisesRegex(ValueError, "reviewed Cargo graph"),
                ):
                    check()
            edges[-1]["dependsOn"] = ["1"]
            self.source["components"][0]["version"] = "3"
            with self.assertRaisesRegex(ValueError, "reviewed Cargo graph"):
                check()

    def test_require_complete_unambiguous_versions_and_dependencies(self) -> None:
        components = self.source["components"]
        for version in [None, "", 3, "2"]:
            components[0]["version"] = version
            with self.subTest(version=version), self.assertRaises(ValueError):
                check_notices.inventory_graph(self.source)
        components[0]["version"] = "1"
        self.source["dependencies"].pop()
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            check_notices.inventory_graph(self.source)
        with self.assertRaisesRegex(ValueError, "Invalid dependency inventory"):
            check_notices.verify_reviewed_inventory(b"invalid JSON")

    def test_malformed_or_ambiguous_inventory_is_rejected(self) -> None:
        for missing in ("components", "dependencies", "metadata", "bomFormat"):
            with self.subTest(missing=missing), self.assertRaises(ValueError):
                check_notices.verify_inventory(
                    {k: v for k, v in self.source.items() if k != missing}, self.graph
                )
        for key in ("components", "dependencies"):
            for extra in [None, {}, self.source[key][0]]:
                with self.subTest(key=key), self.assertRaises(ValueError):
                    check_notices.verify_inventory(
                        {**self.source, key: self.source[key] + [extra]}, self.graph
                    )
        for edge in [["1", "1"], ["unknown"], "1", None]:
            self.source["dependencies"][0]["dependsOn"] = edge
            with self.subTest(edge=edge), self.assertRaises(ValueError):
                check_notices.verify_inventory(self.source, self.graph)
