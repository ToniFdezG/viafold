# /// script
# requires-python = ">=3.13"
# dependencies = ["numpy==2.5.5", "rasterio==1.5.2"]
# ///
"""Rebuild the advisory GTFS population mask.

The source is CIESIN, Columbia University (2018), GPWv4.11, UN-adjusted
population density for 2015. See THIRD_PARTY.md and the CC BY 4.0 notice.
Rebuild only with the trusted archive. Ordinary checks use the standard
library and the small mask already in the repository.
"""

import argparse
from pathlib import Path
import tempfile
import zlib

from check_population import COLS, PACKED, ROWS, STEP, extract, verify


def derive(path: Path) -> bytes:
    """Process one 15-minute row at a time, keeping missing cells separate."""
    import numpy as np
    import rasterio
    from rasterio.windows import Window

    dense = np.zeros((ROWS, COLS), dtype=bool)
    known = np.zeros_like(dense)
    with rasterio.Env(GDAL_CACHEMAX=16 << 20), rasterio.open(path) as src:
        grid = rasterio.transform.from_bounds(
            -180, -90, 180, 90, COLS * STEP, ROWS * STEP
        )
        if (
            src.count != 1
            or src.shape != (ROWS * STEP, COLS * STEP)
            or src.crs is None
            or src.crs.to_epsg() != 4326
            or src.dtypes != ("float32",)
            or not src.transform.almost_equals(grid, precision=1e-9)
            or src.nodata is None
            or src.nodata >= 0
        ):
            raise ValueError("Unexpected source geometry or data type")
        for i in range(ROWS):
            block = src.read(1, window=Window(0, i * STEP, src.width, STEP))
            block = block.reshape(STEP, COLS, STEP)
            valid = block != src.nodata
            if not np.isfinite(block).all() or ((block < 0) & valid).any():
                raise ValueError("Invalid density")
            counts = valid.sum(axis=(0, 2))
            block[~valid] = 0
            totals = block.sum(axis=(0, 2), dtype=np.float64)
            # Arithmetic mean of available samples, without area weighting.
            known[i] = counts > 0
            dense[i] = totals > 5 * counts

    # Include the eight neighbors. Only longitude wraps. Preserve no data.
    nearby = dense | np.roll(dense, 1, axis=1) | np.roll(dense, -1, axis=1)
    buffered = nearby.copy()
    buffered[1:] |= nearby[:-1]
    buffered[:-1] |= nearby[1:]
    cells = np.where(known, buffered, 2).astype("uint8")
    packed = cells[:, ::4].copy()
    for offset in range(1, 4):
        packed |= cells[:, offset::4] << (2 * offset)
    return zlib.compress(packed.tobytes(), level=9, wbits=-15)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--source",
        type=Path,
        required=True,
        help="Local 2015 UN-adjusted 30 arc-second ZIP",
    )
    parser.add_argument(
        "--output", type=Path, help="New mask path for an offline comparison"
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp, "world.tif")
        extract(args.source, path)
        data = derive(path)
    verify(data)
    if args.output is not None:
        with args.output.open("xb") as out:
            out.write(data)
    print(f"Verified {ROWS * COLS} population cells, SHA-256 of packed values {PACKED}")


if __name__ == "__main__":
    main()
