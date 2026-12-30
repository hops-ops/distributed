//! Ramps and low terraces. Walls of field stones hold up a bed of earth, with slabs along
//! its edges and flagstones between them.
use super::drystone::{cuts, lump, weathered, Face, RECESS};
use super::roads::{flags, Dressing};
use super::*;

/// How wide and thick the slabs at the edges are.
const KERB: [f32; 2] = [0.30, 0.13];
/// The earth lies that far below what is walked on. The flagstones stand out of it.
const EARTH: f32 = 0.05;
const GAP: f32 = 0.008;

/// It rises along its length from a corner. `y` counts from the ground.
pub(super) struct Deck {
    origin: [f32; 2],
    length: f32,
    width: f32,
    direction: u8,
    bottom: f32,
    low: f32,
    high: f32,
}

impl From<&Ramp> for Deck {
    fn from(ramp: &Ramp) -> Self {
        let (dx, dz) = (ramp.x1 - ramp.x0, ramp.y1 - ramp.y0);
        let (origin, length, width) = match ramp.uphill {
            0 => ([ramp.x0, ramp.y0], dx, dz),
            1 => ([ramp.x1, ramp.y1], dx, dz),
            2 => ([ramp.x1, ramp.y0], dz, dx),
            _ => ([ramp.x0, ramp.y1], dz, dx),
        };
        Self {
            origin,
            length,
            width,
            direction: ramp.uphill,
            bottom: 0.,
            low: 0.,
            high: ramp.height,
        }
    }
}

impl From<&Platform> for Deck {
    fn from(platform: &Platform) -> Self {
        Self {
            origin: [platform.x0, platform.y0],
            length: platform.x1 - platform.x0,
            width: platform.y1 - platform.y0,
            direction: 0,
            bottom: if platform.height > 0. { 0. } else { -4. },
            low: platform.height,
            high: platform.height,
        }
    }
}

impl Deck {
    fn top(&self, u: f32) -> f32 {
        self.low + (self.high - self.low) * u / self.length
    }

    /// So far along it and across, and up from the ground.
    fn point(&self, [u, v]: [f32; 2], y: f32) -> Point {
        let [x, z] = self.origin;
        match self.direction {
            0 => [x + u, y, z + v],
            1 => [x - u, y, z - v],
            2 => [x - v, y, z + u],
            _ => [x + v, y, z - u],
        }
    }

    /// How far along it a place in the room is.
    fn along(&self, x: f32, z: f32) -> f32 {
        match self.direction {
            0 => x - self.origin[0],
            1 => self.origin[0] - x,
            2 => z - self.origin[1],
            _ => self.origin[1] - z,
        }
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
        // Slabs lie along the edges that drop, and earth and flagstones between them.
        let rises = self.low == self.bottom;
        let [wide, _] = KERB;
        let start = if rises { 0. } else { wide };
        let [end, side] = [self.length - wide, self.width - wide];
        for v in [[0., wide], [side, self.width]] {
            for [a, b] in pieces([0., self.length], rng) {
                self.slab(mesh, [[a, v[0]], [b, v[1]]], palette.stone, rng);
            }
        }
        let ends = [[end, self.length], [0., wide]];
        for u in &ends[..if rises { 1 } else { 2 }] {
            for [a, b] in pieces([wide, side], rng) {
                self.slab(mesh, [[u[0], a], [u[1], b]], palette.stone, rng);
            }
        }
        // The earth reaches in under the slabs.
        let [a, b] = [0.03, self.width - 0.03];
        let bed = [
            [0., a],
            [0., b],
            [self.length - 0.03, b],
            [self.length - 0.03, a],
        ];
        let bed = bed.map(|p| self.point(p, self.top(p[0]) - EARTH));
        mesh.face_as(&bed, [0.17, 0.13, 0.09], Surface::Masonry);
        let [a, b] = [[start, wide], [end, side]].map(|p| self.point(p, 0.));
        let area = [f32::min, f32::max].map(|f| [f(a[0], b[0]), f(a[2], b[2])]);
        let slope = |x: f32, z: f32| self.top(self.along(x, z)) - EARTH;
        flags(mesh, area, &slope, palette, seed ^ 0x51, dressing);
    }

    /// The wall between two of its corners.
    fn side(&self, mesh: &mut Architecture, ends: [[f32; 2]; 2], stone: Color, rng: &mut Random) {
        let top = ends.map(|p| self.top(p[0]) - KERB[1]);
        if top[0].max(top[1]) <= self.bottom {
            return;
        }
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
        let foot = self.bottom - 0.4;
        let dark = [
            [-0.5 * length, foot],
            [0.5 * length, foot],
            [0.5 * length, top[1]],
            [-0.5 * length, top[0]],
        ];
        let dark = dark.map(|[t, y]| place([t, y, RECESS]));
        mesh.face_as(&dark, tint(stone, 0.26), Surface::Masonry);
        let face = Face {
            length,
            foot: [foot, self.bottom - 0.2],
            top,
            // Stones that hold back earth are large.
            size: 1.7,
            stone,
        };
        face.lay(mesh, rng, place);
    }

    /// Large stones hold a corner. They lie along one side of it and then along the other.
    fn corner(&self, mesh: &mut Architecture, at: [f32; 2], stone: Color, rng: &mut Random) {
        let mut y = self.bottom - 0.3;
        let mut along = rng.sample() < 0.5;
        loop {
            let next = (y + rng.range(0.20, 0.36)).min(self.top(at[0]) - KERB[1]);
            // Its slope may end one earlier.
            let room = if self.high > self.low {
                self.length * (1. - (next + KERB[1] - self.low) / (self.high - self.low))
            } else {
                self.length
            };
            if next - y < 0.08 {
                return;
            }
            let long = rng.range(0.36, 0.52);
            let short = rng.range(0.20, 0.27);
            let size = if along { [long, short] } else { [short, long] };
            let size = [size[0].min(room), size[1].min(0.5 * self.width)];
            along = !along;
            // Its broken corners need 0.05 on each side, and its upper edge 0.014.
            if size[0] > 0.13 {
                let far: [f32; 2] = std::array::from_fn(|k| {
                    let inward = if at[k] > 0. { -1. } else { 1. };
                    at[k] + inward * size[k]
                });
                let [a, b] = [f32::min, f32::max].map(|f| [f(at[0], far[0]), f(at[1], far[1])]);
                let rings = [(0.004, y), (0., next - 0.024), (0.014, next - 0.006)];
                self.stone(mesh, [a, b], &rings, |_, y| y, stone, rng);
            }
            y = next;
        }
    }

    /// A slab between two corners. Its top is what is walked on.
    fn slab(&self, mesh: &mut Architecture, [a, b]: [[f32; 2]; 2], stone: Color, rng: &mut Random) {
        let ends = [a.map(|v| v + 0.5 * GAP), b.map(|v| v - 0.5 * GAP)];
        let rings = [(0.006, -KERB[1]), (0., -0.024), (0.02, 0.)];
        self.stone(mesh, ends, &rings, |u, y| self.top(u) + y, stone, rng);
    }

    /// A stone between two corners, with its own broken off. Each ring is so much smaller,
    /// and so high.
    fn stone(
        &self,
        mesh: &mut Architecture,
        [a, b]: [[f32; 2]; 2],
        rings: &[(f32, f32)],
        level: impl Fn(f32, f32) -> f32,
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
            .map(|p| self.point(p, level(p[0], y)))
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
    fn check(deck: &Deck, plane: impl Fn(f32, f32) -> f32) -> usize {
        let mut mesh = Architecture::default();
        let palette = Palette::for_region(Region::Meadow);
        deck.lay(&mut mesh, &palette, 19, &mut Dressing::default());
        let points = mesh.positions.as_chunks::<3>().0;
        for &[x, y, z] in points {
            assert!((AT[0] - 1e-3..=AT[1] + 1e-3).contains(&x), "{x}");
            assert!((AT[2] - 1e-3..=AT[3] + 1e-3).contains(&z), "{z}");
            assert!(y >= deck.bottom - 0.5 && y <= plane(x, z) + 0.025, "{y}");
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
            let off = above(x, z) - plane(x, z);
            // Between two slabs somebody sees the wall under them.
            assert!((-0.16..0.02).contains(&off), "{x} {z}: {off}");
        }
        triangles.len()
    }

    #[test]
    fn a_ramp_is_where_somebody_walks() {
        let [x0, x1, y0, y1] = AT;
        for uphill in 0..4 {
            let ramp = Ramp {
                x0,
                x1,
                y0,
                y1,
                height: 1.7,
                uphill,
                degrees: 30,
            };
            let count = check(&Deck::from(&ramp), |x, z| {
                let along = [(x + 3.) / 5., (2. - x) / 5., (z - 4.) / 3., (7. - z) / 3.];
                1.7 * along[usize::from(uphill)]
            });
            assert!(count < 9000, "{count}");
        }
        for height in [0., 1.3] {
            let platform = Platform {
                x0,
                x1,
                y0,
                y1,
                height,
            };
            let count = check(&Deck::from(&platform), |_, _| height);
            assert!(count < 40_000, "{count}");
        }
    }
}
