// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Advisory GTFS check using a Viafold derivative of CIESIN GPWv4.11,
//! UN-adjusted density for 2015. See licenses/population/CC-BY-4.0.txt
//! and scripts/make_population.py for attribution and the transformation.

use std::sync::OnceLock;

const WIDTH: usize = 1440;
const HEIGHT: usize = 720;
const SIZE: usize = WIDTH * HEIGHT / 4;
const DATA: &[u8] = include_bytes!("gpw411.bits.deflate");

/// One shared, immutable two-bit mask. Only standalone diagnostics need it.
pub(super) struct Grid(Box<[u8]>);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Cell {
    Sparse,
    Populated,
    Unknown,
    InvalidPosition,
}

impl Grid {
    pub(super) fn earth() -> &'static Self {
        static GRID: OnceLock<Grid> = OnceLock::new();
        GRID.get_or_init(|| {
            let bytes = miniz_oxide::inflate::decompress_to_vec_with_limit(DATA, SIZE)
                .expect("verified embedded population mask");
            assert_eq!(bytes.len(), SIZE);
            Grid(bytes.into_boxed_slice())
        })
    }

    /// Quarter-degree cells include their southern and western edges.
    /// Both representations of the antimeridian belong to column zero.
    pub(super) fn cell(&self, lon: f64, lat: f64) -> Cell {
        let Some(i) = index(lon, lat) else {
            return Cell::InvalidPosition;
        };
        match self.0[i / 4] >> (2 * (i % 4)) & 3 {
            0 => Cell::Sparse,
            1 => Cell::Populated,
            2 => Cell::Unknown,
            _ => unreachable!("invalid code in verified population mask"),
        }
    }
}

fn index(lon: f64, lat: f64) -> Option<usize> {
    if !(-180.0..=180.0).contains(&lon) || !(-90.0..=90.0).contains(&lat) {
        return None;
    }
    // Floor signed quarter-degrees before adding the integer offset.
    // Adding the offset to a floating coordinate can round over an edge.
    let x = (lon * 4.0).floor() as i32 + 720;
    let y = (lat * 4.0).floor() as i32 + 360;
    let col = x as usize % WIDTH;
    let row = HEIGHT - 1 - (y as usize).min(HEIGHT - 1);
    Some(row * WIDTH + col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_do_not_alias_another_row_or_wrap_across_a_pole() {
        for (lon, lat, row, col) in [
            (-180., 90., 0, 0),
            (180., 90., 0, 0),
            (180_f64.next_down(), 90., 0, WIDTH - 1),
            (-180., -90., HEIGHT - 1, 0),
            (0., 0., 359, 720),
            (0_f64.next_down(), 0_f64.next_down(), 360, 719),
            (-0.25, 0.25, 358, 719),
            ((-0.25_f64).next_down(), 0.25_f64.next_down(), 359, 718),
        ] {
            assert_eq!(index(lon, lat), Some(row * WIDTH + col));
        }
        for (x, y) in [
            (180_f64.next_up(), 0.),
            ((-180_f64).next_down(), 0.),
            (1., 90_f64.next_up()),
            (1., (-90_f64).next_down()),
            (f64::NAN, 0.),
            (0., f64::INFINITY),
        ] {
            assert_eq!(Grid::earth().cell(x, y), Cell::InvalidPosition);
        }
    }

    #[test]
    fn every_cell_center_maps_to_its_north_first_value() {
        let grid = Grid::earth();
        let mut counts = [0; 3];
        for i in 0..WIDTH * HEIGHT {
            let lon = (i % WIDTH) as f64 * 0.25 - 179.875;
            let lat = 89.875 - (i / WIDTH) as f64 * 0.25;
            assert_eq!(index(lon, lat), Some(i));
            let kind = match grid.cell(lon, lat) {
                Cell::Sparse => 0,
                Cell::Populated => 1,
                Cell::Unknown => 2,
                Cell::InvalidPosition => panic!("invalid cell center"),
            };
            counts[kind] += 1;
        }
        assert_eq!(counts, [138268, 127822, 770710]);
        assert_eq!(grid.cell(-91.875, 1.375), Cell::Sparse);
        assert_eq!(grid.cell(-79.125, 1.375), Cell::Populated);
        assert_eq!(grid.cell(0., 0.), Cell::Unknown);
    }
}
