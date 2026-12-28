"""Check the CLI against Python zoneinfo, including non-hour UTC offsets."""

import json
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path
from zipfile import ZipFile
from zoneinfo import ZoneInfo

FIXTURES = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
# Use past transitions to avoid relying on predictions in either database.
CASES = {
    "America/New_York": (20240310, 20241103),
    "Europe/Madrid": (20240331, 20241027),
    "Australia/Lord_Howe": (20240407, 20241006),
    "Asia/Kathmandu": (20240229,),
    "UTC": (20241231,),
}


def graph(binary: Path, folder: Path, zone: str) -> Path:
    """Replace only the timezone in a disposable copy of the demo schedule."""
    shutil.copyfile(FIXTURES / "grid.osm.pbf", folder / "grid.osm.pbf")
    with (
        ZipFile(FIXTURES / "fixture.zip") as src,
        ZipFile(folder / "demo.zip", "w") as dst,
    ):
        for name in src.namelist():
            content = src.read(name)
            if name == "agency.txt":
                content = content.replace(b"America/New_York", zone.encode())
            dst.writestr(name, content)
    path = folder / "demo.viafold"
    subprocess.run([binary, "build", folder, path], check=True, timeout=30)
    return path


def verify(binary: Path, path: Path, zone: str, date: int) -> int:
    tz = ZoneInfo(zone)
    noon = datetime(date // 10000, date // 100 % 100, date % 100, 12, tzinfo=tz)
    origin = int(noon.timestamp()) - 43200
    seconds = sorted(
        {
            t + delta
            for t in range(0, 172801, 900)
            for delta in (-1, 0)
            if 0 <= t + delta < 172800
        }
    )
    times: list[dict[str, int | str]] = []
    expected = []
    for at in seconds:
        unix = origin + at
        utc = datetime.fromtimestamp(unix, timezone.utc)
        local = utc.astimezone(tz)
        values: list[dict[str, int | str]] = [
            {"at_s": at},
            {"unix_s": unix},
            {"instant": local.isoformat()},
        ]
        if local.replace(fold=0).utcoffset() == local.replace(fold=1).utcoffset():
            values.append({"local": local.replace(tzinfo=None).isoformat()})
        times.extend(values)
        expected.extend(
            [
                {
                    "at_s": at,
                    "unix_s": unix,
                    "local": local.isoformat().replace("+00:00", "Z"),
                    "utc": utc.isoformat().replace("+00:00", "Z"),
                }
            ]
            * len(values)
        )

    q = {"op": "clock", "date": date, "times": times}
    result = subprocess.run(
        [binary, "stream", path],
        input=json.dumps(q) + "\n",
        text=True,
        stdout=subprocess.PIPE,
        timeout=30,
        check=True,
    )
    data = json.loads(result.stdout)
    assert (
        data["type"] == "clock"
        and data["agency_timezone"] == zone
        and data["origin_unix_s"] == origin
    ), (zone, date)
    for index, (actual, wanted) in enumerate(zip(data["times"], expected, strict=True)):
        assert actual == wanted, (zone, date, index, actual, wanted)
    return len(times)


def main(binary: Path) -> None:
    total = 0
    for zone, dates in CASES.items():
        with tempfile.TemporaryDirectory() as d:
            path = graph(binary, Path(d), zone)
            total += sum(verify(binary, path, zone, date) for date in dates)
    print(f"Checked {total} conversions in {len(CASES)} zones against zoneinfo.")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(strict=True))
