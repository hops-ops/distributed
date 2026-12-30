//! A lower bound for the land surface used to hide distant trees.
//! Visible terrain and collision detection stay at full resolution.
use super::{axis, Survey, COAST, GROVE, GROVE_RADIUS, SEA, SIDE, TILE};

const STEP: usize = 4;
const CELLS: usize = (SIDE - 1) / STEP;
const _: () = assert!(TILE.is_multiple_of(STEP));
// Keep two planting intervals beyond the last trunks for wind and crowns.
const LIMIT: f32 = GROVE * (GROVE_RADIUS + 2) as f32;
const WIDTH: usize = CELLS + 1;

pub struct Ridges {
    edges: [f32; WIDTH],
    tops: Vec<f32>,
}

impl Ridges {
    /// Produce one pair of triangles per dry cell. The vertex shader reads
    /// the rectangle in render coordinates followed by four heights.
    pub fn build(survey: &Survey) -> (Self, Vec<[f32; 8]>) {
        let edges = std::array::from_fn(|i| axis((i * STEP) as i32 - COAST));
        let mut tops = vec![SEA; CELLS * CELLS];
        let mut floor = vec![f32::INFINITY; WIDTH * WIDTH];
        let mut dry = Vec::with_capacity(survey.patches.len());
        for &patch in &survey.patches {
            let x = (patch & 65535) as usize;
            let y = (patch >> 16) as usize;
            for j in (y..y + TILE).step_by(STEP) {
                for i in (x..x + TILE).step_by(STEP) {
                    let [u, v] = [i / STEP, j / STEP];
                    let [left, right, low, high] = [edges[u], edges[u + 1], edges[v], edges[v + 1]];
                    if left > LIMIT || right < -LIMIT || low > LIMIT || high < -LIMIT {
                        continue;
                    }
                    let (corners, top) = fit(survey, i, j);
                    tops[v * CELLS + u] = top;
                    // Sharing the lower edge of adjacent planes closes gaps.
                    // Both triangles are still below their cell's plane.
                    let k = v * WIDTH + u;
                    for (index, h) in [k, k + 1, k + WIDTH, k + WIDTH + 1]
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
            let k = v * WIDTH + u;
            let [a, b, c, d] = [
                floor[k],
                floor[k + 1],
                floor[k + WIDTH],
                floor[k + WIDTH + 1],
            ];
            // Omitted patches are wholly underwater. A segment from above
            // the sea to a dry cell cannot enter land across a missing edge.
            if a.min(b).min(c).min(d) > SEA + 0.1 {
                cells.push([edges[u], -edges[v], edges[u + 1], -edges[v + 1], a, b, c, d]);
            }
        }
        (Self { edges, tops }, cells)
    }

    /// The complete near plane must lie above the visible terrain. A ray
    /// starting inside land can meet a lowered surface without crossing the
    /// real one. Keep frustum and size culling alone for such cameras.
    pub fn clear(&self, [x, h, z]: [f64; 3], radius: f64) -> bool {
        if ![x, h, z, radius].into_iter().all(f64::is_finite)
            || radius <= 0.
            || x.abs().max(z.abs()) + radius > f64::from(LIMIT)
        {
            return false;
        }
        let range = |p| {
            let i = self.edges.partition_point(|&a| f64::from(a) < p - radius);
            let end = self.edges.partition_point(|&a| f64::from(a) <= p + radius);
            i.saturating_sub(1)..end.min(CELLS)
        };
        let cols = range(x);
        range(-z).all(|j| {
            cols.clone()
                .all(|i| f64::from(self.tops[j * CELLS + i]) < h - radius)
        })
    }
}

/// Fit the mean corner slopes in metres, accounting for grid spacing
/// changes. Slide the plane below all fine posts. On each fine triangle
/// the two surfaces are affine, so the bound extends to its interior.
fn fit(survey: &Survey, i: usize, j: usize) -> ([f32; 4], f32) {
    let height = |a: usize, b: usize| survey.posts[b * SIDE + a];
    let dx = (height(i + STEP, j) - height(i, j) + height(i + STEP, j + STEP)
        - height(i, j + STEP))
        * 0.5;
    let dy = (height(i, j + STEP) - height(i, j) + height(i + STEP, j + STEP)
        - height(i + STEP, j))
        * 0.5;
    let pos = |k: usize| axis(k as i32 - COAST);
    let [left, low] = [pos(i), pos(j)];
    let slope = [dx / (pos(i + STEP) - left), dy / (pos(j + STEP) - low)];
    let mut bottom = f32::INFINITY;
    let mut top = SEA;
    for b in j..=j + STEP {
        for a in i..=i + STEP {
            let h = height(a, b);
            top = top.max(h);
            bottom = bottom.min(h - slope[0] * (pos(a) - left) - slope[1] * (pos(b) - low));
        }
    }
    // Round inward even at the far end of the chart.
    let h = bottom - 0.035;
    ([h, h + dx, h + dy, h + dx + dy], top)
}

#[cfg(test)]
mod tests {
    use super::*;

    // This tile straddles the 6 m to 18 m grid change on both axes.
    const X: usize = 608;
    const Y: usize = 144;

    fn tile(elevation: impl Fn(usize, usize) -> f32) -> Survey {
        let mut posts = vec![SEA - 1.; SIDE * SIDE];
        for j in 0..=TILE {
            for i in 0..=TILE {
                posts[(Y + j) * SIDE + X + i] = elevation(i, j);
            }
        }
        Survey {
            posts,
            patches: vec![(Y << 16 | X) as u32],
            trees: vec![],
        }
    }

    #[test]
    fn joined_triangles_stay_below_every_fine_triangle_on_both_grid_spacings() {
        let survey = tile(|i, j| 40. + (i * i + j * i + (i + j) % 3) as f32 * 0.2);
        let (_, cells) = Ridges::build(&survey);
        assert_eq!(cells.len(), 4);
        let pos = |k: usize| axis(k as i32 - COAST);
        for (index, [x0, z0, x1, z1, a, b, c, d]) in cells.iter().copied().enumerate() {
            let i = X + (index % 2) * STEP;
            let j = Y + (index / 2) * STEP;
            assert_eq!(
                [x0, z0, x1, z1],
                [pos(i), -pos(j), pos(i + STEP), -pos(j + STEP)]
            );
            // Each triangle stays below the same plane, even where the
            // large diagonal cuts across the diagonals of the fine grid.
            let (plane, _) = fit(&survey, i, j);
            for (actual, bound) in [a, b, c, d].into_iter().zip(plane) {
                assert!(actual <= bound && actual > SEA);
            }
            for v in j..=j + STEP {
                for u in i..=i + STEP {
                    let x = (pos(u) - x0) / (x1 - x0);
                    let y = (-pos(v) - z0) / (z1 - z0);
                    let h = plane[0] * (1. - x - y) + plane[1] * x + plane[2] * y;
                    assert!(h + 0.03 < survey.posts[v * SIDE + u]);
                }
            }
        }
        assert_eq!([cells[0][5], cells[0][7]], [cells[1][4], cells[1][6]]);
        assert_eq!([cells[0][6], cells[0][7]], [cells[2][4], cells[2][5]]);
    }

    #[test]
    fn skip_wet_cells_and_cameras_touching_the_coast_or_neighbouring_land() {
        let survey = tile(|i, j| if i == 2 && j == 2 { 10. } else { SEA - 1. });
        let (ridges, cells) = Ridges::build(&survey);
        assert!(cells.is_empty());
        // Centre above the adjacent, submerged cell, near corner over land.
        let x = f64::from(axis((X + STEP) as i32 - COAST)) + 0.25;
        let z = -f64::from(axis((Y + 1) as i32 - COAST));
        assert!(ridges.clear([x, 4., z], 0.2));
        assert!(!ridges.clear([x, 4., z], 0.3));
        assert!(ridges.clear([x, 11., z], 0.3));
        assert!(!ridges.clear([x, f64::from(SEA) + 0.1, z], 0.2));
        assert!(!ridges.clear([f64::from(LIMIT), 100., z], 0.3));
        assert!(!ridges.clear([0., 100., 0.], f64::NAN));
    }
}
