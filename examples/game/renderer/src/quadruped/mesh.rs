//! UV.x packs a joint number and a local coordinate around a cross section.
//! UV.y follows its length or carries the jaw weight on cat and goat heads.
//! The torso uses both components for joint weights. On a whisker
//! the two values instead locate its root in three dimensions.
use super::*;
use std::f32::consts::{PI, TAU};

pub(super) type Point = [f32; 3];
pub(super) type Color = [f32; 3];
pub(super) const BODY: u8 = 0;
pub(super) const BEARD: u8 = 1;
pub(super) const HEAD: u8 = 2;
pub(super) const EAR: u8 = 3;
pub(super) const EYE: u8 = 4;
pub(super) const NOSE: u8 = 5;
pub(super) const JAW: u8 = 6;
pub(super) const TAIL: u8 = 7;
pub(super) const COLLAR: u8 = 8;
pub(super) const BRASS: u8 = 9;
pub(super) const LEG: u8 = 10;
pub(super) const PAW: u8 = 14;
pub(super) const HORN: u8 = 18;
pub(super) const TAG: u8 = 19;
pub(super) const TONGUE: u8 = 20;
pub(super) const HAIR: u8 = 21;
pub(super) const FACE: u8 = 22;
pub(super) const TOOTH: u8 = 23;
pub(super) const PENDANT: u8 = 24;
pub(super) const LOWER_CANINE: u8 = 25;

pub(crate) struct Animal {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
    pub normals: Vec<f32>,
    pub chart: Vec<f32>,
    pub fibre: Vec<f32>,
    pub(super) breed: Breed,
    pub(super) detail: bool,
}

pub(super) fn rgb(hex: u32) -> Color {
    [16, 8, 0].map(|i| (((hex >> i) & 255) as f32 / 255.).powf(2.2))
}

pub(super) fn tint(a: Color, factor: f32) -> Color {
    a.map(|v| v * factor)
}

pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub(super) fn ease(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn spline(keys: &[[f32; 4]], t: f32) -> [f32; 4] {
    // At a closed tip the radius must reach exactly zero. Rounding
    // through the cubic can otherwise leave a microscopic final ring.
    if t == 1. {
        return keys[keys.len() - 1];
    }
    let x = t * (keys.len() - 1) as f32;
    let i = (x as usize).min(keys.len() - 2);
    let u = x - i as f32;
    let a = keys[i.saturating_sub(1)];
    let b = keys[i];
    let c = keys[i + 1];
    let d = keys[(i + 2).min(keys.len() - 1)];
    std::array::from_fn(|j| {
        let s = (c[j] - a[j]) * 0.5;
        let e = (d[j] - b[j]) * 0.5;
        b[j] + u * (s + u * (3. * (c[j] - b[j]) - 2. * s - e + u * (s + e - 2. * (c[j] - b[j]))))
    })
}

// Solve a loft section at a physical X coordinate.
pub(super) fn section(keys: &[[f32; 4]], x: f32) -> [f32; 4] {
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..13 {
        let mid = (lo + hi) * 0.5;
        if spline(keys, mid)[0] < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    spline(keys, (lo + hi) * 0.5)
}

// All the points in a row share the same centre and tangent. Keep
// that frame even when a horn doubles back on itself.
struct Ring {
    center: [f32; 4],
    tangent: Point,
    length: f32,
    planar: f32,
}

impl Ring {
    fn at(keys: &[[f32; 4]], t: f32) -> Self {
        let a = spline(keys, (t - 0.002).max(0.));
        let b = spline(keys, (t + 0.002).min(1.));
        let tangent = std::array::from_fn(|i| b[i] - a[i]);
        let [dx, dy, dz] = tangent;
        let h = dx.hypot(dy);
        Self {
            center: spline(keys, t),
            tangent,
            length: h.hypot(dz).max(1e-8),
            planar: h.max(1e-8),
        }
    }

    fn point(&self, flat: f32, u: f32, gain: f32) -> Point {
        let [x, y, z, r] = self.center;
        let [dx, dy, dz] = self.tangent;
        let (h, mag) = (self.planar, self.length);
        let (s, c) = (u * TAU).sin_cos();
        if r == 0. {
            return [x, y, z];
        }
        let r = (r * gain).max(0.00003);
        let w = r * flat * s;
        [
            x - dy * r * c / h - dx * dz * w / (mag * h),
            y + dx * r * c / h - dy * dz * w / (mag * h),
            z + h * w / mag,
        ]
    }
}

impl Animal {
    pub(super) fn empty(breed: Breed, detail: bool) -> Self {
        // These buffers live with the shared geometry. Reserve their
        // final size up front so the long coat neither copies megabytes
        // at spawn nor retains the spare capacity from repeated doubling.
        let (points, faces) = if detail {
            (108_000, 80_000)
        } else {
            (8_000, 16_000)
        };
        Self {
            positions: Vec::with_capacity(3 * points),
            colors: Vec::with_capacity(3 * points),
            uv: Vec::with_capacity(2 * points),
            indices: Vec::with_capacity(3 * faces),
            normals: Vec::with_capacity(3 * points),
            chart: Vec::with_capacity(2 * points),
            fibre: Vec::with_capacity(2 * points),
            breed,
            detail,
        }
    }

    pub fn build(breed: Breed, detail: bool) -> Self {
        let mut mesh = Self::empty(breed, detail);
        mesh.skin();
        mesh.tail();
        mesh.head();
        mesh.groom();
        mesh
    }

    pub(super) fn patch(
        &mut self,
        joint: u8,
        grid: [u32; 2],
        mut sample: impl FnMut(f32, f32) -> (Point, Color),
    ) {
        self.rows(joint, grid, |_| (), |t, u, _| sample(t, u));
    }

    pub(super) fn rows<R>(
        &mut self,
        joint: u8,
        grid: [u32; 2],
        row: impl Fn(f32) -> R,
        mut sample: impl FnMut(f32, f32, &R) -> (Point, Color),
    ) {
        let [rows, cols] = if self.detail {
            grid
        } else {
            grid.map(|n| n.div_ceil(2).max(3))
        };
        let first = (self.positions.len() / 3) as u32;
        for i in 0..=rows {
            let t = i as f32 / rows as f32;
            let profile = row(t);
            for j in 0..=cols {
                let u = j as f32 / cols as f32;
                let (p, c) = sample(t, u, &profile);
                self.positions.extend(p);
                self.colors.extend(c);
                self.uv.extend([joint as f32 + (u - 0.5) * 0.8, t]);
            }
        }
        self.stitch(first, rows, cols, joint == HEAD);
    }

    // A pole or the folded edge of a paw collapses one side of each
    // boundary quad. Keep both UVs but only send its nonzero triangle.
    fn stitch(&mut self, first: u32, rows: u32, cols: u32, mirror: bool) {
        let points = self.positions.as_chunks::<3>().0;
        let same = |l: u32, r: u32| points[l as usize] == points[r as usize];
        let stride = cols + 1;
        for i in 0..rows {
            for j in 0..cols {
                let a = first + stride * i + j;
                let b = a + stride;
                // Mirror the diagonal on the second half of the skull.
                // On the distant mesh a broad triangle would otherwise
                // cut through one eyelid just before the fold.
                let (upper, lower) = if mirror && j >= cols / 2 {
                    (a + 1, b)
                } else {
                    (a, b + 1)
                };
                if !(i == 0 && same(a, a + 1) || j + 1 == cols && same(a + 1, b + 1)) {
                    self.indices.extend([a, a + 1, lower]);
                }
                if !(i + 1 == rows && same(b, b + 1) || j == 0 && same(a, b)) {
                    self.indices.extend([b + 1, b, upper]);
                }
            }
        }
    }

    pub(super) fn oval(&mut self, joint: u8, center: Point, radius: Point, hex: u32) {
        let ink = rgb(hex);
        let span = radius.into_iter().fold(0., f32::max);
        let rings = if span <= 0.006 {
            3
        } else if span <= 0.018 {
            4
        } else if span <= 0.055 {
            6
        } else {
            10
        };
        self.patch(joint, [rings, 2 * rings], |t, u| {
            let (x, r) = (PI * (t - 0.5)).sin_cos();
            let r = r.max(0.);
            let (z, y) = (TAU * u).sin_cos();
            let [x, y, z] = [x * radius[0], y * r * radius[1], z * r * radius[2]];
            let p = [center[0] + x, center[1] + y, center[2] + z];
            let color = if (PAW..PAW + 4).contains(&joint) {
                tint(ink, 0.24 + 0.59 * ease(0., 0.058, p[1]))
            } else {
                ink
            };
            (p, color)
        });
    }

    /// A swept cubic with a circular or oval section. Follow the local
    /// tangent even when a horn doubles back on itself.
    pub(super) fn sweep(
        &mut self,
        joint: u8,
        grid: [u32; 2],
        keys: &[[f32; 4]],
        flat: f32,
        mut coat: impl FnMut(f32, f32) -> (Color, f32),
    ) {
        self.rows(
            joint,
            grid,
            |t| Ring::at(keys, t),
            |t, u, ring| {
                let (ink, gain) = coat(t, u);
                let p = ring.point(flat, u, gain);
                let color = if (PAW..PAW + 4).contains(&joint) {
                    tint(ink, 0.24 + 0.59 * ease(0., 0.058, p[1]))
                } else {
                    ink
                };
                (p, color)
            },
        );
    }

    pub(super) fn line(&mut self, joint: u8, keys: &[[f32; 4]], hex: u32) {
        let c = rgb(hex);
        self.sweep(joint, [8, 5], keys, 1., |_, _| (c, 1.));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_silver_tail_stays_closed_when_the_coat_lifts() {
        for detail in [false, true] {
            let mut cat = Animal::empty(Breed(CAT), detail);
            cat.tail();
            let rings = cat.positions.len() / 3;
            cat.groom();
            let lifted = |i: usize| {
                let p = glam::Vec3::from_slice(&cat.positions[3 * i..]);
                let n = glam::Vec3::from_slice(&cat.normals[3 * i..]);
                p + 0.015 * n
            };
            let mut first = 0;
            for i in 1..rings {
                // A new cross section starts when the angle wraps.
                if cat.uv[2 * i] < cat.uv[2 * (i - 1)] {
                    assert!(lifted(first).distance(lifted(i - 1)) < 1e-6);
                    first = i;
                }
            }
            assert!(first > 0);
            assert!(lifted(first).distance(lifted(rings - 1)) < 1e-6);
        }
    }

    #[test]
    fn complete_meshes_share_joint_order_and_fit_the_geometry_budget() {
        for kind in [DOG, CAT, GOAT] {
            for detail in [false, true] {
                let model = Animal::build(Breed(kind), detail);
                let n = model.positions.len() / 3;
                let triangles = model.indices.len() / 3;
                assert_eq!(model.colors.len(), n * 3);
                assert_eq!(model.uv.len(), n * 2);
                assert_eq!(model.chart.len(), n * 2);
                assert_eq!(model.fibre.len(), n * 2);
                assert_eq!(model.normals.len(), n * 3);
                assert!(model
                    .normals
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .all(|&v| glam::Vec3::from(v).is_normalized()));
                assert!(model
                    .positions
                    .iter()
                    .all(|v| v.is_finite() && v.abs() < 1.65));
                assert!(model.colors.iter().all(|v| v.is_finite() && *v >= 0.));
                assert!(model.indices.iter().all(|&i| (i as usize) < n));
                assert!(
                    triangles < if detail { 80_000 } else { 16_000 },
                    "pet {kind}, detail {detail}, {triangles} triangles"
                );
                let mut locks = [0; 8];
                let mut curved = 0;
                let mut crossings = 0;
                for tri in model.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| i as usize);
                    let [p, q, r] =
                        [a, b, c].map(|i| glam::Vec3::from_slice(&model.positions[3 * i..]));
                    assert!((q - p).cross(r - p).length_squared() > 0.);
                    if model.fibre[2 * a + 1] < 0. {
                        continue;
                    }
                    let joint = model.uv[2 * a].round() as u8;
                    assert!(matches!(joint, BODY | BEARD | HEAD | EAR | JAW | TAIL));
                    if joint == BODY {
                        assert!(p.y.min(q.y).min(r.y) >= 0., "hair below the sole on {kind}");
                    }
                    if joint == JAW && p.z.abs() < 0.015 {
                        assert!(
                            model.normals[3 * a + 1] < -0.5,
                            "chin hair points away from the tongue"
                        );
                    }
                    let ts = [a, b, c].map(|i| model.fibre[2 * i + 1]);
                    match ts {
                        [0., 0., 1.] => (),
                        [0., 0., 0.5] => curved += 1,
                        [0., 0.5, 0.5] | [0.5, 0.5, 1.] => (),
                        _ => panic!("unexpected ribbon {ts:?}"),
                    }
                    if ts[2] == 1. {
                        locks[joint as usize] += 1;
                    }
                    // At the first triangle the base lies just under the
                    // skin. Keep its leg even when the tuft grows across
                    // the spine or reaches from the chest toward a hip.
                    if joint == BODY && ts[1] == 0. && model.uv[2 * a] > 0.001 {
                        let root = (p + q) * 0.5
                            + 0.00042 * glam::Vec3::from_slice(&model.normals[3 * a..]);
                        let limb = |v: glam::Vec3| 2 * u32::from(v.x < 0.) + u32::from(v.z < 0.);
                        if limb(root) != limb(r) && root.x.abs().min(root.z.abs()) > 1e-6 {
                            crossings += 1;
                            assert_eq!(model.uv[2 * a].to_bits() & 3, limb(root));
                        }
                    }
                    // Each tuft follows the same joints as its own root.
                    let weight = |i: usize| model.uv[2 * i + 1].abs() % 2.;
                    for i in [b, c] {
                        assert_eq!(model.uv[2 * i], model.uv[2 * a]);
                        assert_eq!(model.uv[2 * i + 1] < 0., model.fibre[2 * i + 1] > 0.);
                        assert!((weight(i) - weight(a)).abs() < 0.00002);
                        assert_eq!(
                            &model.normals[3 * i..3 * i + 3],
                            &model.normals[3 * a..3 * a + 3]
                        );
                    }
                }
                assert_eq!(crossings > 0, detail);
                assert_eq!(curved > 0, detail);
                assert_eq!(locks[BEARD as usize] > 0, detail && kind == GOAT);
                assert_eq!(locks[JAW as usize] > 0, detail && kind == DOG);
                for joint in [BODY, HEAD, EAR, TAIL] {
                    assert_eq!(locks[joint as usize] > 750, detail);
                }
                for joint in [
                    BODY, HEAD, EAR, EYE, NOSE, TAIL, COLLAR, BRASS, TAG, PENDANT,
                ] {
                    assert!(
                        model
                            .uv
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .any(|uv| uv[0].round() as u8 == joint),
                        "missing joint {joint}"
                    );
                }
                for id in PAW..PAW + 4 {
                    let low = model
                        .uv
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .zip(model.positions.as_chunks::<3>().0)
                        .filter(|(uv, _)| uv[0].round() as u8 == id)
                        .map(|(_, p)| p[1])
                        .fold(f32::MAX, f32::min);
                    assert!(low.abs() < 0.008, "pet {kind}, foot {id} at {low}");
                }
            }
        }
    }
}
