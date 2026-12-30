"""Check the packed advisory mask without installing GIS tools or reading feeds."""

import tempfile
import unittest
from pathlib import Path
import zlib

import check_population as mask


class PopulationMask(unittest.TestCase):
    def test_check_values_independently_of_the_compressor(self) -> None:
        data = mask.MASK.read_bytes()
        packed = zlib.decompress(data, wbits=-15)
        self.assertEqual(len(packed), mask.SIZE)
        mask.verify(zlib.compress(packed, level=1, wbits=-15))
        changed = bytes([packed[0] ^ 1]) + packed[1:]
        for damaged in (
            b"broken",
            data[:-1],
            data + b"extra",
            zlib.compress(changed, wbits=-15),
            zlib.compress(packed + b"\0", wbits=-15),
        ):
            with self.assertRaises(ValueError):
                mask.verify(damaged)

    def test_reject_other_sources_before_extracting_data(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp, "input.zip")
            path.write_bytes(b"unexpected archive")
            with self.assertRaisesRegex(ValueError, "Unexpected GPW"):
                mask.extract(path, Path(temp, "world.tif"))
