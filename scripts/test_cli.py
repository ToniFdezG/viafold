"""Exercise standalone command packages without running the test binaries."""

import csv
import io
import json
import os
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

import check_cli
import check_container
import check_notices
import package_cli
from package import ROOT, digest


class PlatformArchive(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        # A tiny reviewed graph keeps these archive checks independent of Cargo.
        notices = self.folder / "notices"
        notices.mkdir()
        (notices / "DEPENDENCIES.txt").write_bytes(
            check_notices.inventory([], {("viafold", "1.2.3"): set()})
        )
        self.enterContext(patch.object(check_notices, "OUT", notices))
        self.tag = "win_amd64" if os.name == "nt" else "manylinux_2_28_x86_64"
        self.wheel = self.folder / f"viafold-1.2.3-py3-none-{self.tag}.whl"

    def source(
        self,
        *,
        missing: str = "",
        tag: str | None = None,
        broken: str = "",
        extra: bool = False,
        command: str = package_cli.COMMAND,
    ) -> None:
        prefix = "viafold-1.2.3.dist-info/"
        binary = f"viafold-1.2.3.data/scripts/{command}"
        notices = package_cli.notice_paths()
        payload = {
            prefix + "WHEEL": f"Tag: py3-none-{tag or self.tag}\n".encode(),
            prefix + "METADATA": b"Name: viafold\nVersion: 1.2.3\n",
            prefix + "sboms/viafold.cyclonedx.json": b"{}"
            if broken == package_cli.INVENTORY
            else json.dumps(
                {
                    "bomFormat": "CycloneDX",
                    "metadata": {
                        "component": {
                            "name": "viafold",
                            "version": "1.2.3",
                            "bom-ref": "root",
                        }
                    },
                    "components": [],
                    "dependencies": [{"ref": "root"}],
                }
            ).encode(),
            binary: b"MZtest",
            "viafold/__init__.py": b"# must stay out",
            **{
                prefix + "licenses/" + name: b"wrong"
                if name == broken
                else (ROOT / name).read_bytes()
                for name in notices
                if name != missing
            },
        }
        for name in (
            "fixture.zip",
            "grid.osm.pbf",
            "NOTICE.txt",
            "transfer.ndjson",
            "README.txt",
        ):
            if name == missing:
                continue
            path = "viafold/_example_data/" + name
            payload[path] = (
                b"wrong" if name == broken else (ROOT / "python" / path).read_bytes()
            )
        if extra:
            payload["viafold/_example_data/private.zip"] = b"unexpected"
        with zipfile.ZipFile(self.wheel, "w") as archive:
            records = io.StringIO(newline="")
            table = csv.writer(records, lineterminator="\n")
            for name, data in payload.items():
                entry = zipfile.ZipInfo(name)
                entry.external_attr = (0o755 if name == binary else 0o644) << 16
                archive.writestr(entry, data)
                table.writerow([name, digest(data), len(data)])
            table.writerow([prefix + "RECORD", "", ""])
            archive.writestr(prefix + "RECORD", records.getvalue().encode())

    def test_command_inventory_notices_and_offline_example(self) -> None:
        self.source()
        result = package_cli.build(self.wheel)
        self.assertEqual(result.name, f"viafold-1.2.3-{self.tag}.zip")
        original = result.read_bytes()
        self.assertEqual(package_cli.build(self.wheel).read_bytes(), original)
        with zipfile.ZipFile(result) as archive:
            expected = {
                package_cli.COMMAND,
                "viafold.cyclonedx.json",
                *package_cli.notice_paths(),
                "README.txt",
                "example/NOTICE.txt",
                "example/input/fixture.zip",
                "example/input/grid.osm.pbf",
                "example/transfer.ndjson",
            }
            self.assertEqual(
                archive.read("example/transfer.ndjson"),
                (ROOT / "examples/transfer.ndjson").read_bytes(),
            )
            for filename in ("fixture.zip", "grid.osm.pbf"):
                self.assertEqual(
                    archive.read("example/input/" + filename),
                    (ROOT / "tests/fixtures" / filename).read_bytes(),
                )
            self.assertEqual(set(archive.namelist()), expected)
            self.assertEqual(archive.read(package_cli.COMMAND), b"MZtest")
            for name in package_cli.notice_paths():
                self.assertEqual(archive.read(name), (ROOT / name).read_bytes())
                self.assertFalse((archive.getinfo(name).external_attr >> 16) & 0o111)
        exe = check_cli.install(result, self.folder / "consumer")
        self.assertEqual(exe.read_bytes(), b"MZtest")
        self.assertTrue(os.access(exe, os.X_OK))

    def test_linux_image_requires_the_reviewed_bundle(self) -> None:
        self.tag = "manylinux_2_34_aarch64"
        self.wheel = self.folder / f"viafold-1.2.3-py3-none-{self.tag}.whl"
        self.source(command="viafold")
        bundle = self.folder / "linux"
        with patch.object(check_cli, "COMMAND", "viafold"):
            check_cli.install(package_cli.build(self.wheel), bundle)
        with self.assertRaisesRegex(ValueError, "Unexpected files"):
            check_container.check_bundle(bundle)
        for name, source in check_container.KIT.items():
            path = bundle / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(source.read_bytes())
        check_container.check_bundle(bundle)
        for name in (
            "LICENSE",
            "example/input/fixture.zip",
            "example/docker/nginx.conf",
            "example/clocks/weekday.zip",
            package_cli.INVENTORY,
        ):
            with self.subTest(name=name):
                path = bundle / name
                original = path.read_bytes()
                path.write_bytes(b"{}")
                with self.assertRaises(ValueError):
                    check_container.check_bundle(bundle)
                path.write_bytes(original)
        (bundle / "unexpected.zip").write_bytes(b"unexpected")
        with self.assertRaisesRegex(ValueError, "Unexpected files"):
            check_container.check_bundle(bundle)

    def test_require_the_exact_command_from_the_wheel_even_after_rehashing(
        self,
    ) -> None:
        self.source()
        result = package_cli.build(self.wheel)
        other = self.folder / "other"
        other.mkdir()
        archive = other / result.name
        with (
            zipfile.ZipFile(result) as origin,
            zipfile.ZipFile(archive, "x") as changed,
        ):
            for entry in origin.infolist():
                data = origin.read(entry)
                if entry.filename == package_cli.COMMAND:
                    data += b"other build"
                changed.writestr(entry, data)
        package_cli.write_checksum(archive)
        # A fresh sidecar and a valid member list cannot link two separate builds.
        check_cli.install(archive, self.folder / "unpacked")
        with self.assertRaisesRegex(ValueError, "Changed file"):
            package_cli.verify_pair(self.wheel, archive)

    def test_check_foreign_commands_without_extracting_or_running_them(self) -> None:
        for command, tag in [
            ("viafold.exe", "win_amd64"),
            ("viafold", "macosx_11_0_arm64"),
            ("viafold", "manylinux_2_34_x86_64"),
        ]:
            self.tag = tag
            self.wheel = self.folder / f"viafold-1.2.3-py3-none-{tag}.whl"
            self.source(command=command)
            result = package_cli.build(self.wheel)
            package_cli.verify_pair(self.wheel, result)
            with zipfile.ZipFile(result) as archive:
                self.assertEqual(archive.read(command), b"MZtest")
            with zipfile.ZipFile(result, "a") as archive:
                archive.writestr("unexpected", b"no")
            with self.assertRaisesRegex(ValueError, "entries"):
                package_cli.verify_pair(self.wheel, result)

    def test_refuse_a_broken_or_unreviewed_demo_even_with_matching_records(
        self,
    ) -> None:
        for name in (
            "fixture.zip",
            "grid.osm.pbf",
            "NOTICE.txt",
            "transfer.ndjson",
            "README.txt",
        ):
            for broken, missing in ((name, ""), ("", name)):
                self.source(broken=broken, missing=missing)
                with self.assertRaises((KeyError, ValueError)):
                    package_cli.build(self.wheel)
        self.source(extra=True)
        with self.assertRaises(ValueError):
            package_cli.build(self.wheel)
        self.assertEqual(list(self.folder.glob("*.zip")), [])

    def test_native_linux_tag_cannot_enter_the_distribution(self) -> None:
        for tag in ("linux_x86_64", "manylinux_2_28_x86_64.linux_x86_64", "any"):
            self.wheel = self.folder / f"viafold-1.2.3-py3-none-{tag}.whl"
            self.source(tag=tag)
            with self.assertRaisesRegex(ValueError, "platform"):
                package_cli.build(self.wheel)
        self.assertEqual(list(self.folder.glob("*.zip")), [])

    def test_multiple_compatible_linux_tags_must_all_be_declared(self) -> None:
        self.wheel = (
            self.folder
            / "viafold-1.2.3-py3-none-manylinux_2_17_x86_64.manylinux2014_x86_64.whl"
        )
        self.source(tag="manylinux_2_17_x86_64")
        with self.assertRaisesRegex(ValueError, "platform"):
            package_cli.build(self.wheel)
        self.source(
            tag="manylinux_2_17_x86_64\nTag: py3-none-manylinux2014_x86_64",
            command="viafold",
        )
        self.assertTrue(package_cli.build(self.wheel).is_file())

    def test_missing_notice_or_wrong_platform_stops_packaging(self) -> None:
        self.source(missing="LICENSE")
        with self.assertRaises((KeyError, ValueError)):
            package_cli.build(self.wheel)
        self.source(tag="other_platform")
        with self.assertRaises(ValueError):
            package_cli.build(self.wheel)
        self.assertEqual(list(self.folder.glob("*.zip")), [])

    def test_do_not_silently_drop_a_notice_from_an_older_build(self) -> None:
        self.source()
        with patch(
            "package_cli.notice_paths", return_value=["LICENSE", "THIRD_PARTY.md"]
        ):
            with self.assertRaisesRegex(ValueError, "notice"):
                package_cli.build(self.wheel)
        self.assertEqual(list(self.folder.glob("*.zip")), [])

    def test_older_notice_set_only_works_as_a_rollback_source(self) -> None:
        names = sorted(check_cli.previous_notices())
        with (
            patch("package_cli.notice_paths", return_value=names),
            patch("package_cli.package.example_entries", return_value={}),
        ):
            self.source()
            prior = package_cli.build(self.wheel)
        root = self.folder / "prior"
        with self.assertRaisesRegex(ValueError, "entries"):
            check_cli.install(prior, root)
        self.assertFalse(root.exists())
        self.assertTrue(check_cli.install(prior, root, rollback=True).is_file())
        with patch("check_cli.notice_paths", return_value=names[:-1]):
            with self.assertRaisesRegex(ValueError, "pinned"):
                check_cli.install(prior, self.folder / "wrong", rollback=True)

    def test_refuse_an_incomplete_inventory_even_with_matching_wheel_records(
        self,
    ) -> None:
        self.source(broken=package_cli.INVENTORY)
        with self.assertRaisesRegex(ValueError, "inventory"):
            package_cli.build(self.wheel)
        self.assertEqual(list(self.folder.glob("*.zip")), [])

    def test_require_the_reviewed_notice_even_with_matching_wheel_records(self) -> None:
        for name in ("LICENSE", "licenses/population/CC-BY-4.0.txt"):
            with self.subTest(name=name):
                self.source(broken=name)
                with self.assertRaisesRegex(ValueError, "notice"):
                    package_cli.build(self.wheel)
        self.assertEqual(list(self.folder.glob("*.zip")), [])

    def test_reject_changed_assets_even_with_a_matching_zip_checksum(self) -> None:
        self.source()
        result = package_cli.build(self.wheel)
        for name in (
            "LICENSE",
            "example/input/fixture.zip",
            "example/transfer.ndjson",
            package_cli.INVENTORY,
        ):
            with self.subTest(name=name):
                altered = self.folder / "changed.zip"
                with (
                    zipfile.ZipFile(result) as source,
                    zipfile.ZipFile(altered, "w") as archive,
                ):
                    for entry in source.infolist():
                        data = source.read(entry)
                        if entry.filename == name:
                            data = bytes([data[0] ^ 1]) + data[1:]
                        archive.writestr(entry, data)
                package_cli.write_checksum(altered)
                destination = self.folder / name.replace("/", "-")
                with self.assertRaisesRegex(ValueError, "notice|example|inventory"):
                    check_cli.install(altered, destination)
                self.assertFalse(destination.exists())

    def test_wrong_permissions_prevent_installation(self) -> None:
        self.source()
        result = package_cli.build(self.wheel)
        altered = self.folder / "changed.zip"
        with (
            zipfile.ZipFile(result) as source,
            zipfile.ZipFile(altered, "w") as archive,
        ):
            for entry in source.infolist():
                if entry.filename == package_cli.COMMAND:
                    entry.external_attr = 0o100644 << 16
                archive.writestr(entry, source.read(entry.filename))
        package_cli.write_checksum(altered)
        with self.assertRaisesRegex(ValueError, "command"):
            check_cli.install(altered, self.folder / "consumer")
        self.assertFalse((self.folder / "consumer").exists())

    def test_reject_modified_archives_before_installing(self) -> None:
        self.source()
        result = package_cli.build(self.wheel)
        with zipfile.ZipFile(result, "a") as archive:
            archive.writestr("../outside", b"data")
        with self.assertRaisesRegex(ValueError, "checksum"):
            check_cli.install(result, self.folder / "consumer")
        package_cli.write_checksum(result)
        with self.assertRaisesRegex(ValueError, "entries"):
            check_cli.install(result, self.folder / "consumer")
        self.assertFalse((self.folder / "outside").exists())
        self.assertFalse((self.folder / "consumer").exists())
