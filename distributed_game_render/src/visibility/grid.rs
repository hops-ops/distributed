//! Index templates for regular, height-sampled terrain. At both levels,
//! vertex IDs on a shared edge evaluate to the same physical samples.

const EDGE: usize = 8;
const SIDE: usize = EDGE + 1;
const POSTS: usize = SIDE * SIDE;

// The difference of the two linear interpolants at a single point.
// Keep small integer numerators to avoid residuals on planar patches.
struct Delta {
    points: [usize; 4],
    weights: [f32; 4],
    denominator: f32,
}

fn area(a: usize, b: usize, c: usize) -> i32 {
    let [x, y, z] = [a, b, c].map(|v| [(v % SIDE) as i32, (v / SIDE) as i32]);
    (y[1] - x[1]) * (z[0] - x[0]) - (y[0] - x[0]) * (z[1] - x[1])
}

fn interior_edges(indices: &[usize]) -> impl Iterator<Item = [usize; 2]> + '_ {
    // Interior edges have both windings, retain only one. Any surviving
    // outer edges cannot have a proper intersection with another edge.
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[a, b, c]| [[a, b], [b, c], [c, a]])
        .filter(|[a, b]| a < b)
}

/// A terrain meshlet covers 8×8 height cells. Detailed geometry has 81
/// vertices and 128 triangles. A coarser mesh keeps every border vertex,
/// the middle, and one peak per quadrant. No neighbour stitching is needed.
///
/// The two index lists reference one vertex order. The coarse list needs
/// only the prefix, so a missing detail page never leaves a hole.
pub struct GridMeshlet {
    order: [usize; POSTS],
    coarse_vertices: usize,
    coarse: Vec<u32>,
    fine: Vec<u32>,
    deltas: Vec<Delta>,
}

impl GridMeshlet {
    /// Height cells in each direction.
    pub const EDGE: usize = EDGE;
    /// Samples per tile, including all border vertices.
    pub const VERTICES: usize = POSTS;

    /// Prepare one reusable layout for a whole terrain sheet.
    #[must_use]
    pub fn new() -> Self {
        let mut fine = Vec::with_capacity(EDGE * EDGE * 6);
        for y in 0..EDGE {
            for x in 0..EDGE {
                let a = y * SIDE + x;
                let b = a + SIDE;
                fine.extend([a, b + 1, a + 1, a, b, b + 1]);
            }
        }
        let step = EDGE / 2;
        let mut coarse = Vec::new();
        for y in [0, step] {
            for x in [0, step] {
                let centre = (y + step / 2) * SIDE + x + step / 2;
                let mut rim = Vec::new();
                for i in 0..step {
                    if x == 0 || i == 0 {
                        rim.push((y + i) * SIDE + x);
                    }
                }
                for i in 0..step {
                    if y + step == EDGE || i == 0 {
                        rim.push((y + step) * SIDE + x + i);
                    }
                }
                for i in 0..step {
                    if x + step == EDGE || i == 0 {
                        rim.push((y + step - i) * SIDE + x + step);
                    }
                }
                for i in 0..step {
                    if y == 0 || i == 0 {
                        rim.push(y * SIDE + x + step - i);
                    }
                }
                for i in 0..rim.len() {
                    coarse.extend([centre, rim[i], rim[(i + 1) % rim.len()]]);
                }
            }
        }

        let mut order = [0; POSTS];
        let mut index = [u32::MAX; POSTS];
        let mut count = 0;
        for &i in &coarse {
            if index[i] == u32::MAX {
                index[i] = count as u32;
                order[count] = i;
                count += 1;
            }
        }
        let coarse_vertices = count;
        let mut deltas = Vec::with_capacity(POSTS - count);
        for (i, slot) in index.iter_mut().enumerate() {
            if *slot != u32::MAX {
                continue;
            }
            let delta = coarse.as_chunks::<3>().0.iter().find_map(|&points| {
                let [a, b, c] = points;
                let [u, v, w] = [area(i, b, c), area(a, i, c), area(a, b, i)];
                let total = area(a, b, c);
                (u >= 0 && v >= 0 && w >= 0).then(|| Delta {
                    points: [a, b, c, i],
                    weights: [u, v, w, -total].map(|n| n as f32),
                    denominator: total as f32,
                })
            });
            if let Some(delta) = delta {
                deltas.push(delta);
            }
            *slot = count as u32;
            order[count] = i;
            count += 1;
        }
        debug_assert_eq!(deltas.len(), POSTS - coarse_vertices);
        // The residual is linear within each triangle of the overlay of
        // the two meshes. Its extrema can occur at a grid sample OR an
        // edge crossing. Sampling the omitted posts alone misses creases.
        for [a, b] in interior_edges(&coarse) {
            for [c, d] in interior_edges(&fine) {
                let (u, v) = (area(c, d, b), area(c, d, a));
                let (w, t) = (area(a, b, d), area(a, b, c));
                if u * v < 0 && w * t < 0 {
                    debug_assert_eq!(u.abs() + v.abs(), w.abs() + t.abs());
                    deltas.push(Delta {
                        points: [a, b, c, d],
                        weights: [u.abs(), v.abs(), -w.abs(), -t.abs()].map(|n| n as f32),
                        denominator: (u.abs() + v.abs()) as f32,
                    });
                }
            }
        }
        Self {
            order,
            coarse_vertices,
            coarse: coarse.into_iter().map(|i| index[i]).collect(),
            fine: fine.into_iter().map(|i| index[i]).collect(),
            deltas,
        }
    }

    /// Source vertex indices, in row-major order in the 9×9 source tile,
    /// for the always-resident base and separately paged detail.
    #[must_use]
    pub fn vertices(&self) -> (&[usize], &[usize]) {
        self.order.split_at(self.coarse_vertices)
    }

    /// Triangle list indexing the resident base.
    #[must_use]
    pub fn coarse(&self) -> &[u32] {
        &self.coarse
    }

    /// Triangle list indexing the base followed by the detail vertices.
    #[must_use]
    pub fn fine(&self) -> &[u32] {
        &self.fine
    }

    /// Largest absolute elevation residual anywhere on the two triangulated
    /// surfaces. Assumes uniformly spaced samples on each axis, spacing may
    /// differ by axis.
    #[must_use]
    pub fn error(&self, source: &[f32; POSTS]) -> f32 {
        let mut worst = 0_f32;
        for d in &self.deltas {
            let [a, b, c, e] = d.points.map(|v| source[v]);
            let [u, v, w, t] = d.weights;
            let residual = u * a + v * b + w * c + t * e;
            worst = worst.max(residual.abs() / d.denominator);
        }
        worst
    }
}

impl Default for GridMeshlet {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_detail_fills_the_tile_with_identical_outer_edges_and_consistent_winding() {
        let meshlet = GridMeshlet::new();
        let (base, extra) = meshlet.vertices();
        assert_eq!(base.len() + extra.len(), POSTS);
        assert_eq!(meshlet.fine().len(), 128 * 3);
        assert_eq!(meshlet.coarse().len(), 40 * 3);
        assert!(meshlet.coarse().iter().all(|&i| (i as usize) < base.len()));
        let edges = |indices: &[u32]| {
            let mut edges = std::collections::BTreeSet::new();
            let mut area = 0;
            for triangle in indices.as_chunks::<3>().0 {
                let [a, b, c] = [0, 1, 2].map(|k| meshlet.order[triangle[k] as usize]);
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    if !edges.remove(&(v, u)) {
                        assert!(edges.insert((u, v)));
                    }
                }
                let [a, b, c] = [a, b, c].map(|i| [(i % SIDE) as i32, (i / SIDE) as i32]);
                let size = (b[1] - a[1]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[1] - a[1]);
                assert!(size > 0);
                area += size;
            }
            assert_eq!(area, (2 * EDGE * EDGE) as i32);
            edges
        };
        let outer = edges(meshlet.fine());
        assert_eq!(outer.len(), 4 * EDGE);
        assert_eq!(outer, edges(meshlet.coarse()));
    }

    #[test]
    fn a_crease_across_a_fine_triangle_can_hide_between_grid_samples() {
        let meshlet = GridMeshlet::new();
        let mut peaks = [0.; POSTS];
        peaks[2 * SIDE + 2] = 4.;
        // Bake a coarse elevation field at every fine sample. The coarse
        // and fine triangles disagree only between the posts.
        for d in meshlet.deltas.iter().take(meshlet.vertices().1.len()) {
            let [a, b, c, i] = d.points;
            let [u, v, w, _] = d.weights;
            peaks[i] = (u * peaks[a] + v * peaks[b] + w * peaks[c]) / d.denominator;
        }
        assert!(meshlet.error(&peaks) > 0.);
    }

    #[test]
    fn the_error_is_zero_for_a_plane_and_detects_every_omitted_peak() {
        let meshlet = GridMeshlet::new();
        let slope = std::array::from_fn(|i| (i % SIDE + 4 * (i / SIDE)) as f32);
        assert_eq!(meshlet.error(&slope), 0.);
        for &i in meshlet.vertices().1 {
            let mut hill = slope;
            hill[i] -= 2.;
            assert_eq!(meshlet.error(&hill), 2.);
        }
    }
}
