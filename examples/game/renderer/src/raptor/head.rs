//! The globe, eyelid, eyebrow and surrounding feathers use the same
//! curved surface. Angles run out from the bill and up from the cheek.
use super::{ease, linear, scatter, Plumage, Point, DOWN, EYE, HEAD, HORN, PI, TAU};
use glam::{Vec2, Vec3};

fn mix(a: u32, b: u32, t: f32) -> Vec3 {
    Vec3::from(linear(a)).lerp(Vec3::from(linear(b)), t)
}

pub(super) struct Head {
    owl: bool,
    eye: Vec2,
    size: Vec2,
}

impl Head {
    pub(super) fn new(owl: bool) -> Self {
        let (eye, size) = if owl {
            (Vec2::new(0.392, 0.152), Vec2::new(0.173, 0.156))
        } else {
            (Vec2::new(0.86, 0.148), Vec2::new(0.174, 0.161))
        };
        Self { owl, eye, size }
    }

    fn proportions(&self) -> Vec3 {
        if self.owl {
            Vec3::new(0.90, 0.865, 0.895)
        } else {
            Vec3::new(0.847, 0.834, 0.803)
        }
    }

    const PIVOT: Vec3 = Vec3::new(0.214, 0.114, 0.);

    fn bill_root(&self) -> Vec2 {
        Vec2::new(if self.owl { 318. / 1000. } else { 0.291 }, 0.079)
    }

    pub(super) fn hinge(&self) -> [f32; 2] {
        let axis = Self::PIVOT.truncate();
        (axis + (self.bill_root() - axis) * self.proportions().truncate()).into()
    }

    fn orbital(&self, at: Vec2) -> Vec2 {
        (Vec2::new(at.x.abs(), at.y) - self.eye) / self.size
    }

    fn surface(&self, at: Vec2, loft: f32) -> Vec3 {
        let (side, forward) = at.x.sin_cos();
        let (up, ring) = at.y.sin_cos();
        let n = Vec3::new(ring * forward, up, ring * side);
        let q = self.orbital(at);
        let hollow = ease(1.95, 0.58, q.length());
        let shelf = ease(2.82, 0.66, q.x.abs()) * ease(1.15, 0., (q.y - 1.06 - 0.18 * q.x).abs());
        let (depth, height, width, brow) = if self.owl {
            (0.13, 0.121, 0.141, 0.004)
        } else {
            (0.111, 0.093, 0.099, 0.009)
        };
        let ruff = if self.owl {
            // Flatten the facial disc and round the lower cheek.
            0.009 * ease(0.32, 0.92, n.x) * ease(0.85, -0.21, n.y)
        } else {
            0.006 * ease(0.34, -0.58, up) * ease(0.1, 0.86, forward)
        };
        let offset = loft + ruff + shelf * brow - 0.0055 * hollow;
        let x = (depth - 0.039 * n.x.min(0.)) * n.x;
        let y = height * n.y + 0.021 * n.x.min(0.) - 0.008 * n.x.powi(2);
        Vec3::new(0.214 + x, 0.114 + y, width * n.z) + n * offset
    }

    fn pattern(&self, at: Vec2, seed: f32) -> Vec3 {
        let q = self.orbital(at);
        let distance = q.length();
        let az = at.x.abs();
        let v = at.y;
        let shadow = ease(1.56, 0.84, distance);
        let streak = (at.x * 25. + 1.1 * (v * 8.).sin()).sin() * 0.5 + 0.5;
        let ink = if self.owl {
            let fleck = ease(0.46, 0.89, seed) * ease(0.59, 1.15, v + 0.124 * az);
            let snow = mix(
                0xf5f2ed,
                0xb9c1d3,
                0.21 * streak + 0.26 * ease(0.86, 2.37, az),
            );
            let brow = ease(2.7, 1., distance) * ease(0.24, 0.88, q.y);
            snow * (1. - 0.91 * fleck) * (1. - 0.56 * shadow - 0.09 * brow)
        } else {
            let cheek = ease(0.04, -0.33, v + 0.056 * streak) * ease(1.82, 0.71, az);
            let crown = mix(0x462820, 0x98613d, 0.35 * streak + 0.38 * seed);
            let cream = mix(0xffedca, 0xbb8550, seed * 0.73);
            let slash = ease(0.34, 0.06, (az - 0.68 + v * 0.45).abs())
                * ease(0., -0.26, v)
                * ease(-1.14, -0.52, v);
            let pale = ease(0.26, 0.02, (v - 0.34 - 0.075 * az).abs()) * ease(1.7, 0.86, az);
            let mask =
                ease(0.21, 0.04, (v - 0.15 + 0.065 * (az - 0.8)).abs()) * ease(2.15, 0.98, az);
            let color = crown.lerp(cream, (cheek + 0.343 * pale * ease(0., 0.51, az)).min(1.));
            color
                .lerp(Vec3::from(linear(0x331c15)), slash.max(0.87 * mask))
                .lerp(Vec3::from(linear(0x24171a)), shadow)
        };
        let cheek = if self.owl { 0.178 } else { 0.279 };
        let base = ease(cheek, 0.038, az) * ease(0.24, 0.067, (v + 0.19).abs());
        ink * (0.78 + 0.33 * seed) * (1. - 0.92 * base)
    }

    pub(super) fn build(&self, m: &mut Plumage) {
        let start = m.positions.len();
        let distant = m.distant;
        m.grid(HEAD, [37, 62], [17, 32], |t, u| {
            let azimuth = if t == 0. || t == 1. {
                0.
            } else {
                (u - 0.5) * TAU
            };
            let at = Vec2::new(azimuth, (t - 0.5) * PI);
            (
                self.surface(
                    at,
                    if distant {
                        0.0028 * ease(0.85, 1.62, self.orbital(at).length())
                    } else {
                        0.
                    },
                )
                .into(),
                (self.pattern(at, 0.43) * 0.88).into(),
            )
        });
        for side in [-1., 1.] {
            self.eye(m, side);
        }
        if !distant {
            self.down(m);
        }
        self.bill(m);
        // Keep the skull, cere and orbital rings on a single scale, with
        // the pivot in the same place for both species.
        let axis = Self::PIVOT;
        let factor = self.proportions();
        for p in m.positions[start..].as_chunks_mut::<3>().0 {
            *p = (axis + (Vec3::from(*p) - axis) * factor).into();
        }
    }

    fn eye(&self, m: &mut Plumage, side: f32) {
        // Concentrate the last three rings around the margin of
        // the lid, with their outside edge turned under the skull.
        let rings: &[f32] = if m.distant {
            &[0.34, 0.57, 0.74, 0.859, 0.933, 1.066]
        } else {
            &[0.176, 0.344, 0.506, 0.648, 0.762, 0.852, 0.912, 0.97, 1.066]
        };
        let spokes = if m.distant { 14 } else { 28 };
        let tilt = if self.owl { 0.18 } else { 0.14 };
        let height = if self.owl { 0.0086 } else { 0.006 };
        let mut point = |r: f32, i: u32| {
            let (s, c) = (TAU * i as f32 / spokes as f32).sin_cos();
            let q = Vec2::new(c, tilt * c - 0.81 * s) * r;
            let a = self.eye + q * self.size;
            let at = Vec2::new(side * a.x, a.y);
            let fold = ease(0.921, 1.056, r);
            let offset = if m.distant {
                0.0031 - 0.008 * fold
            } else {
                0.00146 - 0.0042 * fold
            };
            let p = self.surface(at, offset + height * (1. - r * r).max(0.));
            let id = (m.positions.len() / 3) as u32;
            m.positions.extend(p.to_array());
            m.colors.extend(self.pattern(at, 0.4).to_array());
            m.uv.extend([f32::from(EYE) + 0.4 * q.x, 0.5 + 0.5 * q.y]);
            id
        };
        let centre = point(0., 0);
        let mut prev: Option<u32> = None;
        for &r in rings {
            let first = point(r, 0);
            for i in 1..spokes {
                point(r, i);
            }
            for i in 0..spokes {
                let j = (i + 1) % spokes;
                if let Some(a) = prev {
                    m.indices
                        .extend([a + i, a + j, first + j, first + j, first + i, a + i]);
                } else {
                    m.indices.extend([centre, first + j, first + i]);
                }
            }
            prev = Some(first);
        }
    }

    fn down(&self, m: &mut Plumage) {
        let mut random = scatter(407);
        // Equal-area placement keeps the crown as dense as the cheeks.
        for i in 0..3360 {
            let at = Vec2::new(
                TAU * ((i as f32 * 0.618034 + 0.008 * random()).fract() - 0.5),
                (1. - 2. * ((i as f32 + 0.5) / 3360.)).asin(),
            );
            let q = self.orbital(at);
            if q.length() < 1.057 {
                continue;
            }
            let seed = random();
            let s = at.x.signum();
            let mut v = Vec2::new(0.69 + 0.34 * at.y.cos(), -0.47 + 0.59 * at.y.sin());
            if self.owl {
                let flow = (q + Vec2::new(0.72, -0.28)).normalize_or_zero();
                v = v.lerp(
                    flow,
                    ease(1.49, 0.71, at.x.abs()) * ease(1.46, 0.73, at.y.abs()),
                );
            }
            // The forehead grows from the bridge toward the crown,
            // turning out over each eye and down into the cheek.
            let part = ease(0.352, 0., at.x.abs());
            v.x *= s * (1. - part);
            v.x += 0.17 * (random() - 0.5);
            v.y += (2. * ease(0.02, 0.29, at.y) - 1.) * part;
            v.y += 0.38 * (seed - 0.5);
            let heading = v.normalize_or_zero();
            let widen = Vec2::new(1. / at.y.cos().max(0.23), 1.);
            let length = ease(0.95, 3.7, q.length()) * (0.093 + 0.092 * random()) + 0.048;
            let dir = heading * widen * length;
            let across = Vec2::new(-heading.y, heading.x) * widen * (0.019 + 0.021 * random());
            let lift = (0.0025 + 0.0045 * random()) * ease(0.82, 2.04, q.length());
            let pigment = self.pattern(at, seed);
            let tip_color = self.pattern(at + dir, 0.54 * seed + 0.22);
            let bend = (random() - 0.5) * 0.83;
            m.patch(DOWN, 2, 1, |t, u| {
                let tip =
                    at + dir * t + across * ((u * 2. - 1.) * (1. - 0.93 * t * t) + bend * t * t);
                let mut pos = self.surface(tip, -0.00025 + lift * t);
                // Loose feathers at the lower cheek overlap the throat.
                let down = ease(-0.27, -0.88, at.y) * ease(2.06, 0.81, at.x.abs());
                pos.y -= (0.007 + 0.009 * seed) * down * t * t;
                (
                    pos.into(),
                    (pigment.lerp(tip_color, 0.68 * t) * (0.87 + 0.25 * t)).into(),
                )
            });
        }

        // Rictal bristles point down over the base of an owl's bill.
        // On the hawk they fan away from the exposed nares.
        for side in [-1., 1.] {
            for _ in 0..45 {
                let u = random();
                let v = random();
                let root = if self.owl {
                    Vec2::new(side * (0.05 + 0.15 * u), 0.189 - 0.33 * v)
                } else {
                    Vec2::new(side * (0.135 + 0.16 * u), 0.23 - 0.36 * v)
                };
                let (reach, fall, flare) = if self.owl {
                    (0.015 - 0.008 * u, 0.016 + 0.009 * v, 0.011 * (u + 0.04))
                } else {
                    (0.011 - 0.007 * u, 0.008 + 0.009 * v, 0.019 * u)
                };
                let p = self.surface(root, -0.0007);
                // The disc slopes away from the outside edge of each
                // shaft. Bury the root under the triangulated skin.
                let root_depth = Vec3::X * 0.0015;
                let extent = 0.57 + 0.58 * random();
                let arc = (random() - 0.5) * 0.014;
                let tone = if self.owl {
                    mix(0xd6d3ca, 0xfefefd, random())
                } else {
                    mix(0x37251c, 0x8e5c36, random())
                };
                // The neck can bow independently of these rigid whiskers.
                m.panel((DOWN, 1), [2, 1], [2, 1], |t, across| {
                    let width = (across - 0.5) * 0.0014 * (1. - 0.94 * t);
                    let travel = Vec3::new(
                        reach * t * (1.38 - 0.38 * t),
                        -fall * t * (0.62 + 0.38 * t),
                        side * (flare + arc * t) * t,
                    );
                    (
                        (p + travel * extent + Vec3::Z * width - root_depth * (1. - t).powi(2))
                            .into(),
                        (tone * (0.97 + 0.12 * t)).into(),
                    )
                });
            }
        }
    }

    fn bill(&self, m: &mut Plumage) {
        // Top ridge, cutting edge and recurved tip. The cere sits behind
        // the hard keratin of the hook, wider and lower than its apex.
        let root = self.bill_root();
        let base = root.x;
        let (length, width) = if self.owl {
            (0.058, 0.016)
        } else {
            (0.098, 0.024)
        };
        let at = |t: f32, u: f32| -> Point {
            let (s, c) = (TAU * u).sin_cos();
            let turn = ease(0.42, 1., t);
            let x = base + length * (1.83 * t - 0.93 * t * t - 0.132 * turn * turn);
            let y = 0.088 + 0.007 * t - length * 0.197 * turn - 0.014 * turn * turn;
            let taper = 1. - 0.997 * t.powf(1.37);
            let breadth = width * taper * (1. - 0.21 * s);
            let ridge = if self.owl { 0.02 } else { 0.028 } * (1. - 0.985 * t * t);
            let height = if s > 0. { ridge } else { 0.23 * ridge };
            let (nx, ny) = (turn * 2.14).sin_cos();
            [x + s * nx * height, y + s * ny * height, breadth * c]
        };
        m.grid(HORN, [22, 20], [11, 10], |t, u| {
            let dark = if self.owl { 0x161d25 } else { 0x242634 };
            let wax = if self.owl { 0x676b6f } else { 0xd4a34d };
            let edge = (TAU * u).sin();
            let upper = mix(wax, dark, ease(0.304, 0.46, t - 0.036 * edge));
            let seam = (1. - 0.66 * ease(0.31, 0., (edge + 0.07).abs())) * (1. - 0.61 * t);
            (at(t, u), (upper * seam).into())
        });
        // The lower mandible fits behind the hook and meets the cutting edge.
        m.panel((HORN, 1), [11, 16], [6, 8], |t, u| {
            let (s, c) = (TAU * u).sin_cos();
            let tip = 1. - ease(0.86, 1., t);
            let p = [
                base + length * t * if self.owl { 0.705 } else { 0.747 },
                root.y + 0.0065 * t + 0.0085 * s * (1. - 0.74 * t) * tip,
                width * 0.91 * c * (1. - 0.73 * t) * tip,
            ];
            let bill = if self.owl { 0x141a20 } else { 0x242632 };
            (p, mix(0xb49464, bill, ease(0., 0.64, t)).into())
        });
        // The tongue sits on the inside of the lower bill. Keep the
        // base buried in the cheek and taper its tip before the hook.
        m.panel((HORN, 3), [9, 10], [4, 6], |t, u| {
            let (s, c) = (TAU * u).sin_cos();
            let r = 1. - t * t;
            let p = [
                base + length * (0.07 + 0.55 * t),
                0.0871 + r * (0.0033 * s - 0.00064 * (1. - c * c)),
                width * 0.6 * c * r,
            ];
            (p, mix(0x271416, 0x9a5247, t * 0.74).into())
        });
        // A flexible fold connects the lower bill to the cere at
        // the corners. The cheeks hide the back of the mouth.
        m.panel((HORN, 2), [5, 14], [3, 8], |t, u| {
            let (s, c) = (TAU * u).sin_cos();
            let pleat = 4. * t * (1. - t);
            let end = if self.owl {
                0.356 - 0.002 * t
            } else {
                0.345 - 0.006 * t
            };
            let p = [
                end - (0.46 * (end - base) * (1. - c) + 0.0049 * pleat),
                0.092 - 0.0083 * t,
                width * s * (0.68 - 0.30 * t) * (1. - 0.14 * pleat),
            ];
            let lip = if self.owl { 0x433737 } else { 0x704339 };
            let rim = ease(0.87, 0.319, c) * (1. - 0.36 * pleat);
            (p, mix(0x1a0a0f, lip, rim).into())
        });
        if !self.owl && !m.distant {
            for side in [0.075, 0.425] {
                m.oval(HORN, at(0.307, side), [0.0042, 0.002, 0.0019], 0x321d12);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_probe::depth;

    #[test]
    fn the_rigid_bristles_are_rooted_in_the_face() {
        for owl in [false, true] {
            let mut m = Plumage::default();
            Head::new(owl).build(&mut m);
            let uv = m.uv.as_chunks::<2>().0;
            let points = m.positions.as_chunks::<3>().0;
            let face = |i: usize| {
                let [x, y, z] = points[i];
                Vec3::new(y, z, x)
            };
            let skin: Vec<_> = m
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|tri| uv[tri[0] as usize][0].round() == f32::from(HEAD))
                .map(|tri| tri.map(|i| face(i as usize)))
                .filter(|tri| tri.iter().any(|q| q.z > Head::PIVOT.x))
                .collect();
            let mut roots = [0; 2];
            for (i, &[u, t]) in uv.iter().enumerate() {
                if u.round() != f32::from(DOWN) || t != 2. {
                    continue;
                }
                let p = face(i);
                let bone = skin
                    .iter()
                    .filter_map(|tri| depth(tri, p))
                    .reduce(f32::max)
                    .unwrap();
                assert!(p.z + 0.0005 < bone, "{owl} {p:?} {bone}");
                roots[usize::from(p.y > 0.)] += 1;
            }
            assert!(roots[0] > 0 && roots[0] == roots[1]);
        }
    }

    #[test]
    fn mouth_anchors_sit_inside_both_halves_of_the_bill() {
        // The two ends of the lining follow their own mandible rigidly.
        // Vertical rays in the bind pose measure the seal at every seam vertex.
        for (owl, distant) in crate::raptor::LEVELS {
            let mut m = Plumage {
                distant,
                ..Default::default()
            };
            Head::new(owl).build(&mut m);
            let uv = m.uv.as_chunks::<2>().0;
            let points = m.positions.as_chunks::<3>().0;
            let project = |i: u32| {
                let [x, y, z] = points[i as usize];
                Vec3::new(x, z, y)
            };
            for (end, shell) in [(4., 0.), (5., 2.)] {
                let faces: Vec<_> = m
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|tri| {
                        let [u, v] = uv[tri[0] as usize];
                        u.round() == f32::from(HORN) && (shell..=shell + 1.).contains(&v)
                    })
                    .map(|tri| tri.map(project))
                    .collect();
                let mut count = 0;
                for (i, &[u, v]) in uv.iter().enumerate() {
                    if u.round() != f32::from(HORN) || v != end {
                        continue;
                    }
                    let p = project(i as u32);
                    let (min, max) = faces
                        .iter()
                        .filter_map(|t| depth(t, p))
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), y| {
                            (a.min(y), b.max(y))
                        });
                    assert!(
                        min + 0.0005 < p.z && p.z < max - 0.0005,
                        "{owl} {distant} {end} {p:?}"
                    );
                    count += 1;
                }
                assert!(count > 0);
            }
        }
    }

    #[test]
    fn the_lens_stays_clear_of_the_skull_and_its_rim_returns_under_the_feathers() {
        for owl in [false, true] {
            let head = Head::new(owl);
            let (s, c) = head.eye.x.sin_cos();
            let forward = Vec3::new(c, head.eye.y.tan(), s).normalize();
            let across = forward.cross(Vec3::Y).normalize();
            let up = across.cross(forward);
            for distant in [false, true] {
                let mut m = Plumage {
                    distant,
                    ..Default::default()
                };
                head.build(&mut m);
                let p = m.positions.as_chunks::<3>().0;
                let uv = m.uv.as_chunks::<2>().0;
                let project = |a: Vec3| Vec3::new(across.dot(a), up.dot(a), forward.dot(a));
                let faces = m.indices.as_chunks::<3>().0;
                let skull: Vec<_> = faces
                    .iter()
                    .filter(|f| uv[f[0] as usize][0].round() == f32::from(HEAD))
                    .map(|f| f.map(|i| project(Vec3::from(p[i as usize]))))
                    .filter(|tri| tri.iter().any(|v| v.z > 0.15))
                    .collect();
                let mut inside = [0; 2];
                for (i, &[u, v]) in uv.iter().enumerate() {
                    if u.round() != f32::from(EYE) || p[i][2] < 0. {
                        continue;
                    }
                    let x = (u - f32::from(EYE)) * 2.5;
                    let y = 2. * v - 1. - x * if owl { 0.18 } else { 0.14 };
                    let r = x.hypot(y / 0.81);
                    // A closed lid loses most of the dome in raptor.wgsl.
                    let pos = Vec3::from(p[i]);
                    let dome = (1. - r * r).max(0.);
                    let retreat = dome * (0.6 + 0.4 * dome) * if owl { 0.0069 } else { 0.0047 };
                    let point = project(pos - (pos - Head::PIVOT).normalize() * retreat);
                    let bone = skull
                        .iter()
                        .filter_map(|t| depth(t, point))
                        .reduce(f32::max)
                        .unwrap();
                    if r < 0.88 {
                        assert!(point.z > bone + 0.0005);
                        inside[0] += 1;
                    } else if r > 1.04 {
                        assert!(point.z < bone - 0.0005);
                        inside[1] += 1;
                    }
                }
                assert!(inside.into_iter().all(|n| n > 0));
            }
        }
    }
}
