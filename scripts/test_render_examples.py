"""Check contour geometry and light and dark diagram colors."""

import unittest

from render_examples import (
    DARK,
    INK,
    TEAL,
    Ring,
    ordered_polygons,
    ordered_ring,
    path,
    svg,
    with_theme,
)


def triangle(x: float, y: float, side: float) -> Ring:
    return [[x, y], [x + side, y], [x, y + side], [x, y]]


def rotate(ring: Ring) -> Ring:
    return [*ring[1:], ring[1]]


class ContourTests(unittest.TestCase):
    def test_components_holes_and_start_vertices(self) -> None:
        a, b = triangle(0, 0, 10), triangle(12, 0, 2)
        left, right = triangle(1, 1, 1)[::-1], triangle(3, 1, 1)[::-1]
        shapes = [[a, left, right], [b]]
        other = [[rotate(b)], [rotate(a), rotate(right), rotate(left)]]
        self.assertNotEqual(shapes, other)
        self.assertEqual(ordered_polygons(other), shapes)
        self.assertNotEqual(ordered_polygons([[a, left], [b, right]]), shapes)
        self.assertNotEqual(ordered_polygons([[a, left, right[::-1]], [b]]), shapes)

    def test_repeated_extreme_and_precision(self) -> None:
        ring = [[0.0, 0.0], [1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [0.0, 0.0]]
        self.assertEqual(ordered_ring(ring), ordered_ring(rotate(ring)))
        altered = [*ring[:1], [1.00001, 0.0], *ring[2:]]
        self.assertNotEqual(ordered_ring(ring), ordered_ring(altered))

    def test_invalid_rings(self) -> None:
        for ring in [[], triangle(1, 1, 1)[:-1], [*triangle(1, 1, 1), [2.0, 2.0]]]:
            with self.assertRaises(ValueError):
                ordered_ring(ring)


class PaletteTests(unittest.TestCase):
    def test_only_the_embedded_dark_palette_changes(self) -> None:
        drawing = svg("Title", "Description", 60, 30, [path("M0 10H30", TEAL)])
        themed = with_theme(drawing)
        self.assertIn(f'stroke="{TEAL}"', themed)
        self.assertIn(f"stroke: {DARK[TEAL]}", themed)
        self.assertIn("prefers-color-scheme: dark", themed)
        self.assertIn(f"text {{ fill: {DARK[INK]}", themed)
        self.assertIn(f".label {{ stroke: {DARK['white']}", themed)
        self.assertEqual(with_theme(themed), themed)
        self.assertEqual(drawing.split("<rect")[-1], themed.split("<rect")[-1])

    def test_label_contrast_on_each_background(self) -> None:
        def luminance(rgb: str) -> float:
            def linear(offset: int) -> float:
                value = int(rgb[offset : offset + 2], 16) / 255
                if value <= 0.04045:
                    return value / 12.92
                return float(((value + 0.055) / 1.055) ** 2.4)

            return 0.2126 * linear(1) + 0.7152 * linear(3) + 0.0722 * linear(5)

        for bg, fg in [
            ("white", INK),
            ("white", "#415568"),
            (TEAL, "white"),
            ("#345a7a", "white"),
            ("#d9efed", INK),
            ("#d9efed", TEAL),
            ("#eff5f7", INK),
            ("#eff5f7", "#345a7a"),
            ("#acdcd7", INK),
            ("#eff2f5", INK),
        ]:
            for palette in ({"white": "#ffffff"}, DARK):
                pair = sorted(luminance(palette.get(c, c)) for c in (bg, fg))
                self.assertGreaterEqual(
                    (pair[1] + 0.05) / (pair[0] + 0.05), 4.5, (bg, fg)
                )
