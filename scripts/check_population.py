"""Check the embedded population mask without downloading the source raster."""

import hashlib
from pathlib import Path
import shutil
from zipfile import ZipFile
import zlib

MASK = (
    Path(__file__).resolve().parents[1] / "crates/kernel/src/gtfs/gpw411.bits.deflate"
)
SOURCE = "c66c9989b13d24e2c3c39db0ddddc146819c065b4e0aa8fd8a4d528e59b09d5f"
MEMBER = "gpw_v4_population_density_adjusted_to_2015_unwpp_country_totals_rev11_2015_30_sec.tif"
PACKED = "ed553e73f30c15218baa89580bb47bdc43ce4d3a359f8f78d0c7b522882cb62a"
ROWS, COLS, STEP = 720, 1440, 30
SIZE = ROWS * COLS // 4


def verify(data: bytes) -> None:
    """Check all two-bit codes independently of the compressor version."""
    decoder = zlib.decompressobj(wbits=-15)
    try:
        packed = decoder.decompress(data, SIZE + 1)
    except zlib.error as exc:
        raise ValueError("Invalid population mask") from exc
    if (
        len(packed) != SIZE
        or not decoder.eof
        or decoder.unused_data
        or hashlib.sha256(packed).hexdigest() != PACKED
    ):
        raise ValueError("Unexpected population mask")


def extract(archive: Path, path: Path) -> None:
    """Verify the complete source ZIP before extracting the one reviewed member."""
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != SOURCE:
            raise ValueError("Unexpected GPWv4.11 archive")
        stream.seek(0)
        with ZipFile(stream) as z, z.open(MEMBER) as src, path.open("xb") as out:
            shutil.copyfileobj(src, out, length=1 << 20)


if __name__ == "__main__":
    verify(MASK.read_bytes())
    print(f"Verified {ROWS * COLS} population cells, SHA-256 of packed values {PACKED}")
