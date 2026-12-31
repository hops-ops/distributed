//! What stands in a trench to step on. Walls of field stones hold up a bed of earth, with
//! slabs along its edges and flagstones between them.
use super::drystone::{cuts, lump, weathered, Face, RECESS};
use super::roads::{flags, Dressing};
use super::*;

/// How wide and thick the slabs at the edges are.
const KERB: [f32; 2] = [0.30, 0.13];
/// The earth lies that far below what is walked on. The flagstones stand out of it.
const EARTH: f32 = 0.05;
const GAP: f32 = 0.008;

/// How deep a trench is (m).
const DEEP: f32 = 4.;

/// `y` counts from the ground, and its top is what is walked on.
pub(super) struct Pier {
    origin: [f32; 2],
    length: f32,
    width: f32,
    top: f32,
}

impl From<&Platform> for Pier {
    fn from(platform: &Platform) -> Self {
        Self {
            origin: [platform.x0, platform.y0],
            length: platform.x1 - platform.x0,
            width: platform.y1 - platform.y0,
            top: platform.height,
        }
    }
}

impl Pier {
    /// So far along it and across, and up from the ground.
    fn point(&self, [u, v]: [f32; 2], y: f32) -> Point {
        let [x, z] = self.origin;
        [x + u, y, z + v]
    }

    pub(super) fn lay(
        &self,
        mesh: &mut Architecture,
        palette: &Palette,
        seed: u32,
        dressing: &mut Dressing,
    ) {
        let rng = &mut Random::new(seed);
        let corners = [
            [0., 0.],
            [self.length, 0.],
            [self.length, self.width],
            [0., self.width],
        ];
        for i in 0..4 {
            self.side(mesh, [corners[i], corners[(i + 1) % 4]], palette.stone, rng);
            self.corner(mesh, corners[i], palette.stone, rng);
        }
        // Slabs lie along the edges, and earth and flagstones between them.
        let [wide, _] = KERB;
        let [end, side] = [self.length - wide, self.width - wide];
        for v in [[0., wide], [side, self.width]] {
            for [a, b] in pieces([0., self.length], rng) {
                self.slab(mesh, [[a, v[0]], [b, v[1]]], palette.stone, rng);
            }
        }
        for u in [[end, self.length], [0., wide]] {
            for [a, b] in pieces([wide, side], rng) {
                self.slab(mesh, [[u[0], a], [u[1], b]], palette.stone, rng);
            }
        }
        // The earth reaches in under the slabs.
        let level = self.top - EARTH;
        let ([a, b], [c, d]) = ([0.03; 2], [self.length - 0.03, self.width - 0.03]);
        let bed = [[a, b], [a, d], [c, d], [c, b]].map(|p| self.point(p, level));
        mesh.face_as(&bed, [0.17, 0.13, 0.09], Surface::Masonry);
        let [x, z] = self.origin;
        let area = [[x + wide, z + wide], [x + end, z + side]];
        flags(mesh, area, &|_, _| level, palette, seed ^ 0x51, dressing);
    }

    /// The wall between two of its corners.
    fn side(&self, mesh: &mut Architecture, ends: [[f32; 2]; 2], stone: Color, rng: &mut Random) {
        let top = self.top - KERB[1];
        let way: [f32; 2] = std::array::from_fn(|k| ends[1][k] - ends[0][k]);
        let length = way[0].hypot(way[1]);
        let way = way.map(|v| v / length);
        // To the left of the way from one to the other is its inside.
        let place = |[t, y, back]: Point| {
            let t = t + 0.5 * length;
            let back = back + 0.02;
            let on = [0, 1].map(|k| ends[0][k] + t * way[k] + back * [-way[1], way[0]][k]);
            self.point(on, y)
        };
        let foot = -DEEP - 0.4;
        let dark = [
            [-0.5 * length, foot],
            [0.5 * length, foot],
            [0.5 * length, top],
            [-0.5 * length, top],
        ];
        let dark = dark.map(|[t, y]| place([t, y, RECESS]));
        mesh.face_as(&dark, tint(stone, 0.26), Surface::Masonry);
        let face = Face {
            length,
            foot: [foot, -DEEP - 0.2],
            top: [top; 2],
            // Stones that hold back earth are large.
            size: 1.7,
            stone,
        };
        face.lay(mesh, rng, place);
    }

    /// Large stones hold a corner. They lie along one side of it and then along the other.
    fn corner(&self, mesh: &mut Architecture, at: [f32; 2], stone: Color, rng: &mut Random) {
        let mut y = -DEEP - 0.3;
        let mut along = rng.sample() < 0.5;
        loop {
            let next = (y + rng.range(0.20, 0.36)).min(self.top - KERB[1]);
            if next - y < 0.08 {
                return;
            }
            let long = rng.range(0.36, 0.52);
            let short = rng.range(0.20, 0.27);
            let size = if along { [long, short] } else { [short, long] };
            let size = [size[0].min(self.length), size[1].min(0.5 * self.width)];
            along = !along;
            // Its broken corners need 0.05 on each side, and its upper edge 0.014.
            if size[0] > 0.13 {
                let far: [f32; 2] = std::array::from_fn(|k| {
                    let inward = if at[k] > 0. { -1. } else { 1. };
                    at[k] + inward * size[k]
                });
                let [a, b] = [f32::min, f32::max].map(|f| [f(at[0], far[0]), f(at[1], far[1])]);
                let rings = [(0.004, y), (0., next - 0.024), (0.014, next - 0.006)];
                self.stone(mesh, [a, b], &rings, stone, rng);
            }
            y = next;
        }
    }

    /// A slab between two corners. Its top is what is walked on.
    fn slab(&self, mesh: &mut Architecture, [a, b]: [[f32; 2]; 2], stone: Color, rng: &mut Random) {
        let ends = [a.map(|v| v + 0.5 * GAP), b.map(|v| v - 0.5 * GAP)];
        let rings = [(0.006, -KERB[1]), (0., -0.024), (0.02, 0.)];
        self.stone(
            mesh,
            ends,
            &rings.map(|(inset, y)| (inset, self.top + y)),
            stone,
            rng,
        );
    }

    /// A stone between two corners, with its own broken off. Each ring is so much smaller,
    /// and so high.
    fn stone(
        &self,
        mesh: &mut Architecture,
        [a, b]: [[f32; 2]; 2],
        rings: &[(f32, f32)],
        stone: Color,
        rng: &mut Random,
    ) {
        let [k, l, m, n] = std::array::from_fn(|_| rng.range(0.008, 0.05));
        let ring = |&(inset, y): &(f32, f32)| -> Vec<Point> {
            let [a, b] = [a.map(|v| v + inset), b.map(|v| v - inset)];
            [
                [a[0] + k, a[1]],
                [b[0] - l, a[1]],
                [b[0], a[1] + l],
                [b[0], b[1] - m],
                [b[0] - m, b[1]],
                [a[0] + n, b[1]],
                [a[0], b[1] - n],
                [a[0], a[1] + k],
            ]
            .map(|p| self.point(p, y))
            .into()
        };
        let mut rings: Vec<_> = rings.iter().map(ring).collect();
        lump(mesh, &mut rings, weathered(stone, rng));
    }
}

/// Slabs of about the same length.
fn pieces([a, b]: [f32; 2], rng: &mut Random) -> Vec<[f32; 2]> {
    let ends = cuts(b - a, 0.62, rng);
    let at = |v: f32| v + 0.5 * (a + b);
    ends.windows(2).map(|p| [at(p[0]), at(p[1])]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [f32; 4] = [-3., 2., 4., 7.];

    /// They stay in their place, and nobody walks far above or below what they see.
    #[test]
    fn a_pier_is_where_somebody_steps() {
        let [x0, x1, y0, y1] = AT;
        let height = 0.;
        let platform = Platform {
            x0,
            x1,
            y0,
            y1,
            height,
        };
        let mut mesh = Architecture::default();
        let palette = Palette::for_region(Region::Meadow);
        Pier::from(&platform).lay(&mut mesh, &palette, 19, &mut Dressing::default());
        let points = mesh.positions.as_chunks::<3>().0;
        for &[x, y, z] in points {
            assert!((AT[0] - 1e-3..=AT[1] + 1e-3).contains(&x), "{x}");
            assert!((AT[2] - 1e-3..=AT[3] + 1e-3).contains(&z), "{z}");
            assert!(y >= -DEEP - 0.5 && y <= height + 0.025, "{y}");
        }
        let triangles = mesh.indices.as_chunks::<3>().0;
        let above = |x: f32, z: f32| {
            let on = |ids: &[u32; 3]| {
                let [a, b, c] = ids.map(|i| points[i as usize]);
                let [p, q] = [b, c].map(|p| [p[0] - a[0], p[2] - a[2]]);
                let [u, v] = [x - a[0], z - a[2]];
                let all = p[0] * q[1] - p[1] * q[0];
                let s = (u * q[1] - v * q[0]) / all;
                let t = (p[0] * v - p[1] * u) / all;
                let inside = all != 0. && s >= 0. && t >= 0. && s + t <= 1.;
                inside.then_some(a[1] + s * (b[1] - a[1]) + t * (c[1] - a[1]))
            };
            triangles.iter().filter_map(on).fold(f32::MIN, f32::max)
        };
        for i in 0..400 {
            let [u, v] = [i % 20, i / 20].map(|n| (n as f32 + 0.5) / 20.);
            let (x, z) = (AT[0] + 5. * u, AT[2] + 3. * v);
            let off = above(x, z) - height;
            // Between two slabs somebody sees the wall under them.
            assert!((-0.16..0.02).contains(&off), "{x} {z}: {off}");
        }
        assert!(triangles.len() < 40_000, "{}", triangles.len());
    }
}
