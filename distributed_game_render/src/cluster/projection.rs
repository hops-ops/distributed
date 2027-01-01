//! Project a sphere without dividing by a nearly zero clip W. A sphere that
//! crosses the eye can still miss whole columns. Test against each tile edge
//! in homogeneous space. The two axis ranges enclose its exact projection.
//! The same test works with a shifted lens, camera roll or subpixel jitter.
use super::{CELLS, DEPTH_STEP, GRID, TILES};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Box3 {
    lo: [u8; 3],
    hi: [u8; 3],
}

impl Box3 {
    pub(super) const EMPTY: Self = Self {
        lo: [255; 3],
        hi: [0; 3],
    };

    pub(super) fn words(self) -> [u8; 8] {
        let [x, y, z] = self.lo;
        let [u, v, w] = self.hi;
        [x, y, z, 0, u, v, w, 0]
    }

    pub(super) fn contains(self, cell: [u8; 3], air: bool) -> bool {
        (0..if air { 2 } else { 3 }).all(|i| (self.lo[i]..=self.hi[i]).contains(&cell[i]))
    }

    pub(super) fn visit(&self, counts: &mut [u16; CELLS], air: bool) {
        let [x0, y0, z0] = self.lo.map(usize::from);
        let [x1, y1, z1] = self.hi.map(usize::from);
        let planes = if air { GRID[2]..=GRID[2] } else { z0..=z1 };
        for z in planes {
            for y in y0..=y1 {
                let offset = z * TILES + y * GRID[0];
                for count in &mut counts[offset + x0..=offset + x1] {
                    *count += 1;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Edge {
    ndc: f32,
    norm: f32,
}

fn length([x, y, z]: [f32; 3]) -> f32 {
    (x * x + y * y + z * z).sqrt()
}

fn planes<const N: usize>(axis: [f32; 3], w: [f32; 3]) -> [Edge; N] {
    std::array::from_fn(|i| {
        let ndc = 2. * i as f32 / (N - 1) as f32 - 1.;
        let norm = length(std::array::from_fn(|k| axis[k] - ndc * w[k]));
        Edge { ndc, norm }
    })
}

fn padding(x: f32, w: f32) -> f32 {
    // Include a shared boundary in both bins. The CPU and WGSL dot products
    // may be rounded differently, especially at rebased room boundaries.
    1.0e-5 * (1. + w.abs() + x.abs())
}

fn interval(edges: &[Edge], x: f32, w: f32, radius: f32) -> Option<(u8, u8)> {
    let pad = padding(x, w);
    let lo = edges[1..]
        .iter()
        .position(|e| x - e.ndc * w <= radius * e.norm + pad)?;
    let hi = edges[..edges.len() - 1]
        .iter()
        .rposition(|e| x - e.ndc * w >= -radius * e.norm - pad)?;
    (lo <= hi).then_some((lo as u8, hi as u8))
}

fn slice(w: f32) -> u8 {
    ((w / DEPTH_STEP) as u8).min(GRID[2] as u8 - 1)
}

#[derive(Default)]
pub(super) struct Projection {
    matrix: [f32; 16],
    x: [Edge; GRID[0] + 1],
    y: [Edge; GRID[1] + 1],
    w: f32,
    norm_bound: [f32; 2],
}

impl Projection {
    pub(super) fn new(matrix: [f32; 16]) -> Self {
        let row = |r: usize| [matrix[r], matrix[r + 4], matrix[r + 8]];
        Self {
            matrix,
            x: planes(row(0), row(3)),
            y: planes(row(1), row(3)),
            w: length(row(3)),
            // Since |ndc| <= 1, each component of axis - ndc * w is
            // bounded in magnitude by |axis| + |w| for every tile edge.
            norm_bound: [0, 1]
                .map(|i| length(std::array::from_fn(|k| row(i)[k].abs() + row(3)[k].abs()))),
        }
    }

    pub(super) fn center(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let m = &self.matrix;
        [0, 1, 3].map(|i| x * m[i] + y * m[i + 4] + z * m[i + 8] + m[i + 12])
    }

    pub(super) fn cell(&self, point: [f32; 3]) -> [u8; 3] {
        let [x, y, w] = self.center(point);
        let tile = |v: f32, count: usize| {
            (((v / w * 0.5 + 0.5) * count as f32) as u8).min(count as u8 - 1)
        };
        [tile(x, GRID[0]), tile(y, GRID[1]), slice(w)]
    }

    fn depth_radius(&self, w: f32, radius: f32) -> f32 {
        radius * self.w + 1.0e-5 * (w.abs() + 1.)
    }

    // Same decision as bounds().is_some(), usually without scanning tiles.
    pub(super) fn visible(&self, [x, y, w]: [f32; 3], radius: f32) -> bool {
        if w + self.depth_radius(w, radius) <= 0. {
            return false;
        }
        let in_axis = |v: f32, edges: &[Edge], bound: f32| {
            if v.abs() <= w && w.is_finite() {
                return true;
            }
            // Outside the largest possible reach of *any* edge.
            let pad = padding(v, w);
            if v.abs() - w.abs() > radius * bound + pad {
                return false;
            }
            // Both outer planes pass. At the first passing right edge,
            // the preceding edge must pass as a left edge, so a tile exists.
            if v - w <= radius * edges[edges.len() - 1].norm + pad
                && v + w >= -radius * edges[0].norm - pad
            {
                return true;
            }
            // A shifted lens or an eye-crossing sphere can still hit an
            // interior edge. Keep the full interval test for these cases.
            interval(edges, v, w, radius).is_some()
        };
        in_axis(x, &self.x, self.norm_bound[0]) && in_axis(y, &self.y, self.norm_bound[1])
    }

    pub(super) fn bounds(&self, [x, y, w]: [f32; 3], radius: f32) -> Option<Box3> {
        let depth = self.depth_radius(w, radius);
        if w + depth <= 0. {
            return None;
        }
        let (x0, x1) = interval(&self.x, x, w, radius)?;
        let (y0, y1) = interval(&self.y, y, w, radius)?;
        Some(Box3 {
            lo: [x0, y0, slice(w - depth)],
            hi: [x1, y1, slice(w + depth)],
        })
    }
}
