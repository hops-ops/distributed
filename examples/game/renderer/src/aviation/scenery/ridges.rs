//! A lower bound for the land surface used to hide distant trees.
//! Visible terrain and collision detection stay at full resolution.
use super::{
    axis, easting, Survey, COAST, GROVE, GROVE_RADIUS, HEIGHT, SEA, TILE, WEST, WEST_GROVE, WIDTH,
};

const STEP: usize = 4;
const COLS: usize = (WIDTH - 1) / STEP;
const ROWS: usize = (HEIGHT - 1) / STEP;
const STRIDE: usize = COLS + 1;
const _: () = assert!(TILE.is_multiple_of(STEP));
// Keep two planting intervals beyond the last trunks for wind and crowns.
const LIMIT: f32 = GROVE * (GROVE_RADIUS + 2) as f32;
const WEST_LIMIT: f32 = -GROVE * (WEST_GROVE + 2) as f32;

fn east_at(i: usize) -> f32 {
    easting(i as i32 - WEST)
}

fn north_at(j: usize) -> f32 {
    axis(j as i32 - COAST)
}

pub struct Ridges {
    east: [f32; STRIDE],
    north: [f32; ROWS + 1],
    tops: Vec<f32>,
}

impl Ridges {
    /// Produce one pair of triangles per dry cell. The vertex shader reads
    /// the rectangle in render coordinates followed by four heights.
    pub fn build(survey: &Survey) -> (Self, Vec<[f32; 8]>) {
        let east = std::array::from_fn(|i| east_at(i * STEP));
        let north = std::array::from_fn(|j| north_at(j * STEP));
        let mut tops = vec![SEA; COLS * ROWS];
        let mut floor = vec![f32::INFINITY; STRIDE * (ROWS + 1)];
        let mut dry = Vec::with_capacity(survey.patches.len());
        for &patch in &survey.patches {
            let x = (patch & 65535) as usize;
            let y = (patch >> 16) as usize;
            for j in (y..y + TILE).step_by(STEP) {
                for i in (x..x + TILE).step_by(STEP) {
                    let [u, v] = [i / STEP, j / STEP];
                    if east[u] > LIMIT
                        || east[u + 1] < WEST_LIMIT
                        || north[v] > LIMIT
                        || north[v + 1] < -LIMIT
                    {
                        continue;
                    }
                    let (corners, top) = fit(survey, i, j);
                    tops[v * COLS + u] = top;
                    // Sharing the lower edge of adjacent planes closes gaps.
                    // Both triangles are still below their cell's plane.
                    let k = v * STRIDE + u;
                    for (index, h) in [k, k + 1, k + STRIDE, k + STRIDE + 1]
                        .into_iter()
                        .zip(corners)
                    {
                        floor[index] = floor[index].min(h);
                    }
                    if top > SEA {
                        dry.push((u, v));
                    }
                }
            }
        }
        let mut cells = Vec::with_capacity(dry.len());
        for (u, v) in dry {
            let k = v * STRIDE + u;
            let [a, b, c, d] = [
                floor[k],
                floor[k + 1],
                floor[k + STRIDE],
                floor[k + STRIDE + 1],
            ];
            // Omitted patches are wholly underwater. A segment from above
            // the sea to a dry cell cannot enter land across a missing edge.
            if a.min(b).min(c).min(d) > SEA + 0.1 {
                cells.push([east[u], -north[v], east[u + 1], -north[v + 1], a, b, c, d]);
            }
        }
        (Self { east, north, tops }, cells)
    }

    /// The complete near plane must lie above the visible terrain. A ray
    /// starting inside land can meet a lowered surface without crossing the
    /// real one. Keep frustum and size culling alone for such cameras.
    pub fn clear(&self, [x, h, z]: [f64; 3], radius: f64) -> bool {
        if ![x, h, z, radius].into_iter().all(f64::is_finite)
            || radius <= 0.
            || x - radius < f64::from(WEST_LIMIT)
            || x + radius > f64::from(LIMIT)
            || z.abs() + radius > f64::from(LIMIT)
        {
            return false;
        }
        let range = |edges: &[f32], p: f64| {
            let i = edges.partition_point(|&a| f64::from(a) < p - radius);
            let end = edges.partition_point(|&a| f64::from(a) <= p + radius);
            i.saturating_sub(1)..end.min(edges.len() - 1)
        };
        let cols = range(&self.east, x);
        range(&self.north, -z).all(|j| {
            cols.clone()
                .all(|i| f64::from(self.tops[j * COLS + i]) < h - radius)
        })
    }
}

/// Fit the mean corner slopes in metres, accounting for grid spacing
/// changes. Slide the plane below all fine posts. On each fine triangle
/// the two surfaces are affine, so the bound extends to its interior.
fn fit(survey: &Survey, i: usize, j: usize) -> ([f32; 4], f32) {
    let height = |a: usize, b: usize| survey.posts[b * WIDTH + a];
    let dx = (height(i + STEP, j) - height(i, j) + height(i + STEP, j + STEP)
        - height(i, j + STEP))
        * 0.5;
    let dy = (height(i, j + STEP) - height(i, j) + height(i + STEP, j + STEP)
        - height(i + STEP, j))
        * 0.5;
    let [left, low] = [east_at(i), north_at(j)];
    let slope = [
        dx / (east_at(i + STEP) - left),
        dy / (north_at(j + STEP) - low),
    ];
    let mut bottom = f32::INFINITY;
    let mut top = SEA;
    for b in j..=j + STEP {
        let rise = slope[1] * (north_at(b) - low);
        for a in i..=i + STEP {
            let h = height(a, b);
            top = top.max(h);
            bottom = bottom.min(h - slope[0] * (east_at(a) - left) - rise);
        }
    }
    // Round inward even at the far end of the chart.
    let h = bottom - 0.035;
    ([h, h + dx, h + dy, h + dx + dy], top)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The northing crosses the 18 m to 6 m change inside this row.
    const Y: usize = 144;

    fn tile(x: usize, elevation: impl Fn(usize, usize) -> f32) -> Survey {
        let mut posts = vec![SEA - 1.; WIDTH * HEIGHT];
        for j in 0..=TILE {
            for i in 0..=TILE {
                posts[(Y + j) * WIDTH + x + i] = elevation(i, j);
            }
        }
        Survey {
            posts,
            patches: vec![(Y << 16 | x) as u32],
            trees: vec![],
            groves: Default::default(),
        }
    }

    #[test]
    fn joined_triangles_stay_below_every_fine_triangle_across_the_strait_and_both_coasts() {
        // Both shores of the 54 m strait and both edges of the 6 m grid.
        for (post, metres) in [(254, -14868.), (470, -3204.), (570, -1404.), (1038, 1404.)] {
            assert_eq!(east_at(post), metres);
            check_tile(post / TILE * TILE);
        }
    }

    fn check_tile(left: usize) {
        let survey = tile(left, |i, j| {
            40. + (i * i + j * i + (i + j) % 3) as f32 * 0.2
        });
        let (_, cells) = Ridges::build(&survey);
        assert_eq!(cells.len(), 4);
        for (index, [x0, z0, x1, z1, a, b, c, d]) in cells.iter().copied().enumerate() {
            let i = left + (index % 2) * STEP;
            let j = Y + (index / 2) * STEP;
            assert_eq!(
                [x0, z0, x1, z1],
                [
                    east_at(i),
                    -north_at(j),
                    east_at(i + STEP),
                    -north_at(j + STEP)
                ]
            );
            // Each triangle stays below the same plane, even where the
            // large diagonal cuts across the diagonals of the fine grid.
            let (plane, _) = fit(&survey, i, j);
            for (actual, bound) in [a, b, c, d].into_iter().zip(plane) {
                assert!(actual <= bound && actual > SEA);
            }
            for v in j..=j + STEP {
                for u in i..=i + STEP {
                    let x = (east_at(u) - x0) / (x1 - x0);
                    let y = (-north_at(v) - z0) / (z1 - z0);
                    let h = plane[0] * (1. - x - y) + plane[1] * x + plane[2] * y;
                    assert!(h + 0.03 < survey.posts[v * WIDTH + u]);
                }
            }
        }
        assert_eq!([cells[0][5], cells[0][7]], [cells[1][4], cells[1][6]]);
        assert_eq!([cells[0][6], cells[0][7]], [cells[2][4], cells[2][5]]);
    }

    #[test]
    fn skip_wet_cells_and_cameras_touching_the_coast_or_neighbouring_land() {
        let survey = tile(1032, |i, j| if i == 2 && j == 2 { 10. } else { SEA - 1. });
        let (ridges, cells) = Ridges::build(&survey);
        assert!(cells.is_empty());
        // Centre above the adjacent, submerged cell, near corner over land.
        let x = f64::from(east_at(1032 + STEP)) + 0.25;
        let z = -f64::from(north_at(Y + 1));
        assert!(ridges.clear([x, 4., z], 0.2));
        assert!(!ridges.clear([x, 4., z], 0.3));
        assert!(ridges.clear([x, 11., z], 0.3));
        assert!(!ridges.clear([x, f64::from(SEA) + 0.1, z], 0.2));
        assert!(!ridges.clear([f64::from(LIMIT), 100., z], 0.3));
        assert!(!ridges.clear([0., 100., 0.], f64::NAN));
    }

    #[test]
    fn western_grove_keeps_its_guard_band_without_extending_the_other_edges() {
        // The last western planting column starts at the right edge of
        // this patch. Only the two cells overlapping its crown can hide it.
        let survey = tile(88, |_, _| 12.);
        let (ridges, cells) = Ridges::build(&survey);
        assert_eq!(cells.len(), 2);
        assert!(cells
            .iter()
            .all(|c| c[0] < WEST_LIMIT && c[2] == -GROVE * WEST_GROVE as f32));
        let x = f64::from(WEST_LIMIT) + 0.25;
        let z = -f64::from(north_at(Y + 1));
        assert!(ridges.clear([x, 13., z], 0.2));
        assert!(!ridges.clear([x, 12., z], 0.2));
        assert!(!ridges.clear([x, 13., z], 0.3));
        assert!(!ridges.clear([-x, 13., z], 0.2));
        assert!(!ridges.clear([0., 13., x], 0.2));
    }
}
