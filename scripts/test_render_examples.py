"""Only contour order and the starting vertex may vary between renderings."""

import unittest

from render_examples import Ring, ordered_polygons, ordered_ring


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
