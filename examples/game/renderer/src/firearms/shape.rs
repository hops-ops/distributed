//! Hard-surface construction in the FPS lab frame (mm right, up, forward).
//! A section is a convex ring. Successive sections form a lathe, a casting,
//! a bent magazine or a sleeve. End faces get their own flat normals.
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub position: [f32; 3],
    pub part: f32,
    pub normal: [f32; 3],
    pub finish: f32,
    /// Exposure at the lip of a bevel, then a stable part-specific variation.
    pub detail: [f32; 2],
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
pub enum Part {
    #[default]
    Body,
    Action,
    Magazine,
    Trigger,
    Insert,
    Right,
    Left,
    Brass,
    Flash,
    Grenade,
    Palm,
    Fingers,
    Thumb,
    IndexMiddle,
    IndexTip,
    Knuckles,
    RightThumb,
    LeftSleeve,
    LeftFingers,
    LeftTips,
    LeftThumb,
    ReleaseTips,
}

impl Part {
    pub const COUNT: usize = Self::ReleaseTips as usize + 1;
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Finish {
    Alloy,
    Steel,
    Grip,
    Paint,
    Brass,
    Dark,
    Silver,
    Stripe,
    Wood,
    Cloth,
    Leather,
    Glass,
    Lamp,
    Ruby,
    Lens,
    Energy,
    Case,
    Flame,
    Shell,
    Checkering,
    Stamp,
    Objective,
}

/// The workbench and hardware view use the full cut. Software keeps the
/// same fittings, moving parts and hands. Distant replicas omit those details.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum Detail {
    #[default]
    Full,
    Compact,
    Replica,
}

#[derive(Default)]
pub struct Shape {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub part: Part,
    pub detail: Detail,
    pub seed: u32,
    random: u32,
    variation: f32,
}

pub type V = [f32; 3];

impl Shape {
    pub fn new(seed: u32, detail: Detail) -> Self {
        Self {
            seed,
            random: seed,
            detail,
            ..Self::default()
        }
    }

    fn vary(&mut self) {
        self.random = self.random.wrapping_mul(1664525).wrapping_add(1013904223);
        self.variation = (self.random >> 16) as f32 / 65535.;
    }

    fn vertex(&mut self, point: Vec3, normal: Vec3, material: Finish, rim: f32) {
        self.vertices.push(Vertex {
            position: point.into(),
            normal: normal.into(),
            finish: material as u8 as f32,
            part: self.part as u8 as f32,
            detail: [rim, self.variation],
        });
    }

    /// A camera-facing patch anchored beyond the actual crown. The
    /// surface shader evaluates the flame and smoke in millimetres.
    pub(super) fn plume(&mut self) {
        self.part = Part::Flash;
        let first = self.vertices.len() as u32;
        for [x, y] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            self.vertex(
                Vec3::new(x * 196., y * 196., 0.),
                Vec3::NEG_Z,
                Finish::Flame,
                0.,
            );
        }
        self.indices.extend([0, 2, 1, 2, 0, 3].map(|i| first + i));
    }

    /// A decimal build number on the receiver, read from either side.
    /// Front element, seated just inside the scope's retaining ring.
    /// The unit disk coordinates drive the optical curvature in the shader.
    pub(super) fn objective(&mut self, y: f32, z: f32, radius: f32) {
        let first = self.vertices.len();
        let rim: [_; 48] = std::array::from_fn(|i| {
            let (s, c) = (TAU * i as f32 / 48.).sin_cos();
            Vec3::new(c * radius, y + s * radius, z)
        });
        self.cap(&rim, Vec3::Z, Finish::Objective, false);
        for v in &mut self.vertices[first..] {
            v.detail = [v.position[0] / radius, (v.position[1] - y) / radius];
        }
    }

    /// Each quad carries its own digit and local UV. The shader draws the
    /// strokes, so changing paint cannot change the topology or depth.
    pub(super) fn stamp(&mut self, half: f32, y: f32, z: f32, width: f32) {
        if self.detail == Detail::Replica {
            return;
        }
        let pitch = width / 10.4;
        for (i, ch) in format!("{:010}", self.seed).bytes().enumerate() {
            let offset = i as f32 - 4.5 + if i < 5 { -0.2 } else { 0.2 };
            for sign in [-1., 1.] {
                let start = self.vertices.len() as u32;
                for [u, v] in [[0., 0.], [0., 1.], [1., 1.], [1., 0.]] {
                    self.vertices.push(Vertex {
                        position: [
                            sign * (half + 0.075),
                            y + (v - 0.5) * pitch * 1.55,
                            z + sign * (offset + (u - 0.5) * 0.93) * pitch,
                        ],
                        normal: [sign, 0., 0.],
                        finish: Finish::Stamp as u8 as f32,
                        part: self.part as u8 as f32,
                        detail: [u + 2. * f32::from(ch - b'0'), v],
                    });
                }
                self.indices
                    .extend([start, start + 1, start + 2, start, start + 2, start + 3]);
            }
        }
    }

    fn strip(&mut self, start: u32, n: u32) {
        for i in 0..n {
            let a = start + i;
            let b = start + (i + 1) % n;
            self.indices.extend([a, b, a + n, b, b + n, a + n]);
        }
    }

    fn cap(&mut self, points: &[Vec3], normal: Vec3, m: Finish, reverse: bool) {
        let base = self.vertices.len() as u32;
        for &p in points {
            self.vertex(p, normal, m, 0.);
        }
        for i in 2..points.len() as u32 {
            self.indices.extend(if reverse {
                [base, base + i, base + i - 1]
            } else {
                [base, base + i - 1, base + i]
            });
        }
    }

    /// Keep hard planar faces between the curved corners. The duplicated
    /// corner endpoints give the long flats their exact normals.
    pub fn block(&mut self, m: Finish, centre: V, size: V, bevel: f32) {
        let h = Vec3::from(size) * 0.5;
        let r = bevel.min(h.min_element() * 0.96);
        let p = Vec3::from(centre);
        let b = (r * 0.55).min(h.z * 0.45);
        // A typical rail tooth is only a few pixels across. Preserve its
        // exact extent and face normals without tessellating a subpixel lip.
        if self.detail == Detail::Compact && (r <= 1.25 || h.min_element() <= 2.5) {
            self.vary();
            for (u, v, n) in [
                (Vec3::X, Vec3::Y, Vec3::Z),
                (Vec3::Y, Vec3::Z, Vec3::X),
                (Vec3::Z, Vec3::X, Vec3::Y),
            ] {
                let (x, y) = (h * u, h * v);
                for side in [-1., 1.] {
                    let a = p + n * h * side;
                    self.cap(
                        &[a - x - y, a + x - y, a + x + y, a - x + y],
                        n * side,
                        m,
                        side < 0.,
                    );
                }
            }
            return;
        }
        let steps = if self.detail != Detail::Full || r < 1. {
            1
        } else {
            3
        };
        let n = (steps + 1) * 4;
        let base = self.vertices.len() as u32;
        self.vary();
        for (z, shrink, nz, edge) in [
            (-h.z, b, -1., 0.8),
            (-h.z + b, 0., 0., 0.2),
            (h.z - b, 0., 0., 0.2),
            (h.z, b, 1., 0.8),
        ] {
            let mut points = Vec::with_capacity(n);
            for corner in 0..4 {
                let middle = Vec3::new(
                    if corner == 1 || corner == 2 {
                        r - h.x
                    } else {
                        h.x - r
                    },
                    if corner >= 2 { r - h.y } else { h.y - r },
                    z,
                );
                for j in 0..=steps {
                    let t = (corner as f32 + j as f32 / steps as f32) * FRAC_PI_2;
                    let (s, c) = t.sin_cos();
                    let at = p + middle + Vec3::new(c, s, 0.) * (r - shrink);
                    self.vertex(
                        at,
                        Vec3::new(c, s, nz).normalize(),
                        m,
                        if j > 0 && j < steps { 1. } else { edge },
                    );
                    points.push(at);
                }
            }
            if nz != 0. {
                // Append caps after the four side rings to keep indexing contiguous.
                if nz < 0. {
                    continue;
                }
                let first = (0..n)
                    .map(|i| Vec3::from(self.vertices[base as usize + i].position))
                    .collect::<Vec<_>>();
                self.cap(&first, Vec3::NEG_Z, m, true);
                self.cap(&points, Vec3::Z, m, false);
            }
        }
        for j in 0..3 {
            self.strip(base + j * n as u32, n as u32);
        }
    }

    /// Superellipse cross sections, specified as [x, y, z, half-width,
    /// half-height]. Width is along u, height along v, u cross v is forward.
    pub fn loft(
        &mut self,
        m: Finish,
        uv: [Vec3; 2],
        stations: &[[f32; 5]],
        exponent: f32,
        sides: usize,
    ) {
        let [u, v] = uv;
        let axis = u.cross(v);
        let count = match self.detail {
            Detail::Replica => 8.min(sides),
            Detail::Compact if !matches!(m, Finish::Lens) => {
                let large = stations.iter().any(|r| r[3].max(r[4]) > 14.);
                sides.min(if large { 12 } else { 8 })
            }
            _ => sides,
        };
        let base = self.vertices.len() as u32;
        self.vary();
        let unit = |x: f32| x.signum() * x.abs().powf(exponent);
        let angles: Vec<_> = (0..count)
            .map(|i| {
                let (s, c) = ((i as f32 + 0.5) * TAU / count as f32).sin_cos();
                (unit(c), unit(s))
            })
            .collect();
        let point = |i: usize, a: usize| {
            let [x, y, z, w, h] = stations[i];
            let (c, s) = angles[a];
            Vec3::new(x, y, z) + u * (w * c) + v * (h * s)
        };
        let last = stations.len() - 1;
        for i in 0..=last {
            for a in 0..count {
                let p = point(i, a);
                let tangent = point(i, (a + 1) % count) - point(i, (a + count - 1) % count);
                let length = point((i + 1).min(last), a) - point(i.saturating_sub(1), a);
                let normal = tangent.cross(length).normalize_or_zero();
                self.vertex(p, normal, m, if i == 0 || i == last { 0.68 } else { 0. });
            }
            if i > 0 {
                self.strip(base + ((i - 1) * count) as u32, count as u32);
            }
        }
        for i in [0, last] {
            let points = (0..count).map(|a| point(i, a)).collect::<Vec<_>>();
            self.cap(&points, if i == 0 { -axis } else { axis }, m, i == 0);
        }
    }

    pub fn lathe(&mut self, m: Finish, x: f32, y: f32, profile: &[[f32; 2]], sides: usize) {
        let rings = profile
            .iter()
            .map(|&[f, r]| [x, y, f, r, r])
            .collect::<Vec<_>>();
        self.loft(m, [Vec3::X, Vec3::Y], &rings, 1., sides);
    }

    pub fn barrel(&mut self, m: Finish, y: f32, a: f32, b: f32, r: f32) {
        let t = 0.8_f32.min((b - a) * 0.28).min(r * 0.4);
        self.lathe(
            m,
            0.,
            y,
            &[[a, r - t], [a + t, r], [b - t, r], [b, r - t]],
            32,
        );
    }

    /// Round connecting piece. Also used for the phalanges under the gloves.
    pub fn link(&mut self, m: Finish, start: V, end: V, r: f32, tip: f32) {
        let d = Vec3::from(end) - Vec3::from(start);
        let n = d.normalize();
        let u = n.any_orthonormal_vector();
        let ring = |p: Vec3, r| [p.x, p.y, p.z, r, r];
        let a = Vec3::from(start);
        let b = Vec3::from(end);
        self.loft(
            m,
            [u, n.cross(u)],
            &[
                ring(a - n * r * 0.5, r * 0.55),
                ring(a, r),
                ring(b, tip),
                ring(b + n * tip * 0.5, tip * 0.55),
            ],
            1.,
            12,
        );
    }

    pub fn rotate(&mut self, origin: V, rotation: Quat, build: impl FnOnce(&mut Self)) {
        let first = self.vertices.len();
        build(self);
        let origin = Vec3::from(origin);
        for v in &mut self.vertices[first..] {
            v.position = (origin + rotation * (Vec3::from(v.position) - origin)).into();
            v.normal = (rotation * Vec3::from(v.normal)).into();
        }
    }

    /// Hollow rings with an open aperture. A solid cylinder would hide
    /// everything downrange as soon as the eye reached the sight.
    pub fn ring(&mut self, m: Finish, y: f32, z: f32, inner: f32, outer: f32, depth: f32) {
        let count: u32 = match self.detail {
            Detail::Full => 48,
            Detail::Compact => 24,
            Detail::Replica => 12,
        };
        let b = 0.75_f32.min((outer - inner) * 0.35).min(depth * 0.25);
        self.vary();
        for (r1, z1, r2, z2) in [
            (inner + b, 0., outer - b, 0.),
            (outer - b, 0., outer, b),
            (outer, b, outer, depth - b),
            (outer, depth - b, outer - b, depth),
            (outer - b, depth, inner + b, depth),
            (inner + b, depth, inner, depth - b),
            (inner, depth - b, inner, b),
            (inner, b, inner + b, 0.),
        ] {
            let base = self.vertices.len() as u32;
            for (r, l) in [(r1, z1), (r2, z2)] {
                for i in 0..count {
                    let (s, c) = (TAU * i as f32 / count as f32).sin_cos();
                    let normal = Vec3::new(c * (z2 - z1), s * (z2 - z1), r1 - r2).normalize();
                    self.vertex(
                        Vec3::new(c * r, y + s * r, z + l),
                        normal,
                        m,
                        if z1 != z2 && r1 != r2 { 1. } else { 0. },
                    );
                }
            }
            self.strip(base, count);
        }
    }
}
