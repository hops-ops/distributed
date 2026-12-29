//! Guard hairs for the close mesh. Sample the actual skin by surface area,
//! carrying its normals, pigment and skeletal weights to each root. The
//! undercoat and the shadow still use the same draw and skeleton.
use super::mesh::*;
use super::{Breed, CAT, DOG, GOAT};
use glam::{vec3, Vec2, Vec3};

struct Root {
    p: Vec3,
    n: Vec3,
    uv: Vec2,
    ink: Vec3,
}

struct Guide {
    direction: Vec3,
    length: f32,
    lift: f32,
}

impl Breed {
    /// Height at the brow, drop to the nose, and the X interval where
    /// the muzzle slopes away from the eyes. The shader paints the
    /// short coat around this same curve, including eyelids and lips.
    pub(super) fn muzzle_axis(self) -> [f32; 4] {
        match self.0 {
            CAT => [0.612, 0.05, 0.411, 0.57],
            GOAT => [0.83, 0.136, 0.422, 0.651],
            _ => [0.735, 0.044, 0.397, 0.556],
        }
    }

    fn cheek_flow(self, p: Vec3, n: Vec3) -> Vec3 {
        let [height, drop, a, b] = self.muzzle_axis();
        let t = ((p.x - a) / (b - a)).clamp(0., 1.);
        let level = height - drop * t * t * (3. - 2. * t);
        let slope = drop * 6. * t * (1. - t) / (b - a);
        // Follow a constant angle around the muzzle. Its gradient
        // crossed with the surface normal runs toward the ears.
        let radial = vec3(-slope * p.z, -p.z, p.y - level);
        radial.cross(n).normalize_or(Vec3::NEG_X)
    }

    fn guide(self, part: u8, p: Vec3, n: Vec3, uv: Vec2, path: Vec3) -> Guide {
        let side = p.z.signum();
        let cat = self.0 == CAT;
        let goat = self.0 == GOAT;
        match part {
            BODY => {
                // From the spine, sweep back and down around the ribcage.
                // The throat falls straight down, the shoulders divide into
                // a trailing fringe and a short, close coat on the shins.
                let knee = self.leg(p.x < 0.)[1][1];
                let limb = uv.x * 2.5;
                let shin = limb * ease(knee + 0.126, knee - 0.047, p.y);
                let chest = ease(0.20, 0.397, p.x - 0.25 * p.z.abs());
                let mane = ease(0.13, 0.32, p.x) * ease(knee, knee + 0.14, p.y);
                let flow = vec3(-1., -0.64 * (1. - n.y.max(0.)), 0.21 * side);
                let fall = vec3(-0.31, -1., -0.13 * side);
                let direction = flow.lerp(fall, limb.max(chest).max(uv.y * 0.77));
                let bloom = match self.0 {
                    CAT => 0.031 + 0.021 * mane,
                    GOAT => 0.032 + 0.012 * mane,
                    _ => 0.036 + 0.024 * mane,
                };
                // Compress hair under the band so piping and studs remain visible.
                let band = match self.0 {
                    CAT => 0.511,
                    GOAT => 0.681,
                    _ => 0.625,
                };
                let height = p.y + (p.x - 0.303) * 0.28;
                // The tips fall down. Allow for the length of locks
                // rooted above the strap, then let the bib fan out below it.
                let gap = height - band;
                let tuck =
                    ease(-0.062, -0.023, gap) * ease(0.123, 0.032, gap) * ease(0.083, 0.68, uv.y);
                // The neck ends inside the head. Its pale throat hairs
                // should never grow out through a dark forehead.
                let [sx, sy] = self.head_bind()[1];
                let buried = ease(sx - 0.165, sx - 0.092, p.x) * ease(sy - 0.075, sy - 0.012, p.y);
                let nape = ease(0.055, 0.103, p.z.abs())
                    * ease(0.018, 0.049, gap)
                    * ease(sy + 0.023, sy - 0.023, p.y);
                let buried = buried * (1. - 0.72 * nape);
                let direction = direction.lerp(vec3(-1., -0.42, side * 0.17), nape);
                let cuff = if goat {
                    ease(0.149, 0.109, p.y) * ease(0.054, 0.079, p.y)
                } else {
                    ease(0.128, 0.088, p.y) * ease(0.048, 0.073, p.y)
                };
                let short = if cat { 0.61 } else { 0.78 };
                let length = bloom * (1. - short * shin) * (1. - 0.86 * tuck) * (1. - buried)
                    + (if goat { 0.017 } else { 0.0076 }) * cuff;
                Guide {
                    direction,
                    length: length + (if goat { 0.004 } else { 0.016 }) * nape,
                    lift: 0.29 + 0.09 * mane - 0.15 * nape
                        + (if goat { 0.074 } else { 0.156 }) * cuff,
                }
            }
            HEAD => {
                let eye = match self.0 {
                    CAT => Vec2::new(0.508, 0.621),
                    GOAT => Vec2::new(0.502, 0.842),
                    _ => Vec2::new(0.495, 0.754),
                };
                let cheek = ease(eye.x - 0.019, eye.x - 0.092, p.x);
                let hairline = ease(if cat { 0.554 } else { 0.637 }, 0.49, p.x);
                let short = ease(1.18, 2.14, self.orbit().clearance(p)) * hairline;
                let plume = if goat {
                    0.016
                } else if cat {
                    0.034
                } else {
                    0.038
                };
                let down = ease(eye.y + 0.052, eye.y - 0.078, p.y);
                // Layer the whisker pads over the ruff. Keep the underside
                // short near the buckle and sweep longer locks past it.
                let [cx, cy] = self.head_bind()[1];
                let jaw = ease(cx + 0.084, cx - 0.006, p.x) * ease(cy + 0.008, cy - 0.05, p.y);
                let nape = jaw * ease(0.046, 0.096, p.z.abs());
                let throat = if goat {
                    1.
                } else {
                    1. - 0.84 * jaw + 0.79 * nape
                };
                let jowl = if self.0 == DOG {
                    0.012
                        * ease(0.421, 0.478, p.x)
                        * ease(0.546, 0.498, p.x)
                        * ease(0.686, 0.627, p.y)
                } else {
                    0.
                };
                let drape = vec3(-1., 0.36 - down + 0.37 * nape, side * (0.56 - 0.36 * cheek));
                let direction = self.cheek_flow(p, n).lerp(drape, 0.12 + 0.32 * cheek);
                // Turn the guard hairs up alongside the horns, clear of the eyes.
                let brim = if goat { super::head::crown(p) } else { 0. };
                let length = (0.006 + plume * cheek + jowl)
                    * short
                    * throat
                    * (0.92 - 0.45 * ease(eye.y + 0.049, eye.y + 0.091, p.y));
                Guide {
                    direction: direction.lerp(vec3(-0.39, 1., 0.12 * side), brim),
                    length: length + (0.013 - length) * brim,
                    lift: 0.146 + 0.161 * cheek - 0.06 * nape + 0.57 * brim,
                }
            }
            JAW => {
                // A short fringe flows from the chin into the cheek,
                // clear of the wet edge and the floor of the mouth.
                let chin =
                    ease(0.626, 0.608, p.y) * ease(0.496, 0.527, p.x) * ease(0.627, 0.591, p.x);
                Guide {
                    direction: vec3(-1., -0.41, 0.21 * side),
                    length: 0.014 * chin,
                    lift: 0.18,
                }
            }
            EAR => {
                let arc = ((uv.x - EAR as f32) * 1.25 + 0.5) * std::f32::consts::TAU;
                let (s, c) = arc.sin_cos();
                let rim = ease(0.37, 0.092, (c - 0.555).abs()) * ease(0.96, 0.62, uv.y);
                let fringe = ease(0.2, 0.36, uv.y) * ease(0.84, 0.54, uv.y);
                let canal = ease(0.68, 0.91, c) * ease(0.16, 0.33, uv.y);
                let point = ease(0.78, 0.98, uv.y) * if cat { 0.01 } else { 0.002 };
                let direction = if goat {
                    vec3(-0.28 + rim * 0.72, -0.04 - s * rim, side)
                } else {
                    vec3(-0.16 + rim * 1.36, 1., 0.45 * side - s * rim * 1.89)
                };
                Guide {
                    direction,
                    length: (0.007 + point + rim * (0.011 + 0.021 * fringe)) * (1. - 0.97 * canal),
                    lift: 0.234 + rim * 0.32,
                }
            }
            BEARD => Guide {
                direction: vec3(-0.21, -1., 0.082 * side),
                length: 0.024 + 0.047 * ease(0.12, 0.86, uv.y),
                lift: 0.134,
            },
            TAIL => {
                let length = if cat {
                    0.027
                } else if goat {
                    0.033
                } else {
                    0.045
                };
                Guide {
                    direction: path,
                    length: length * ease(1.025, 0.805, uv.y),
                    lift: if cat { 0.261 } else { 0.36 },
                }
            }
            _ => unreachable!(),
        }
    }
}

/// A stable sequence keeps the markings, hair roots and shadows identical
/// when two players pick the same animal, even on different clients.
struct Sequence(u32);
impl Sequence {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16_777_216.
    }
}

impl Animal {
    fn position(&self, i: usize) -> Vec3 {
        Vec3::from_slice(&self.positions[3 * i..])
    }

    fn coords(&self, i: usize) -> Vec2 {
        Vec2::from_slice(&self.uv[2 * i..])
    }

    // A distant player sees one opaque coat. Place its surface partway
    // up the same guard hairs that form the silhouette in close views.
    fn outer_coat(&mut self, i: usize, p: Vec3, n: Vec3) {
        let uv = self.coords(i);
        let part = uv.x.round() as u8;
        let cover = match part {
            BODY => {
                // Inside the bend of a leg the skins may nearly touch.
                // Comb those hairs flat up to the belly and armpits.
                let fold = ease(0.066, 0.027, p.z.abs())
                    * ease(0.10, 0.166, p.x.abs())
                    * ease(0.415, 0.287, p.y);
                let ruff = ease(0.114, 0.341, p.x) * ease(0.227, 0.375, p.y);
                (0.52 + 0.31 * ruff) * (1. - fold) * ease(0.062, 0.153, p.y)
            }
            TAIL if self.breed.0 == CAT => 0.53,
            TAIL => 0.62,
            HEAD => {
                0.59 * ease(0.29, 0.36, p.x)
                    * ease(0.49, 0.426, p.x)
                    * ease(0.015, 0.053, p.z.abs())
            }
            BEARD => {
                // The chin hairs hang below the tapered core.
                let drape = ease(0.085, 0.95, uv.y);
                let q = p + vec3(-0.011, -0.049, 0.41 * p.z) * drape;
                self.positions[3 * i..3 * i + 3].copy_from_slice(q.as_ref());
                return;
            }
            _ => return,
        };
        let guide = self.breed.guide(part, p, n, uv, Vec3::ZERO);
        // The skin and shadow programs read tenths of a millimetre
        // above the root. Keep the original coordinate for the grain.
        let depth = guide.length * guide.lift * cover;
        self.uv[2 * i + 1] = 2. * (1. + (10000. * depth).round()) + uv.y;
        self.fibre[2 * i + 1] = -2. - uv.y;
    }

    pub(super) fn groom(&mut self) {
        let count = self.positions.len() / 3;
        let mut normals = vec![Vec3::ZERO; count];
        let mut areas = Vec::with_capacity(if self.detail {
            self.indices.len() / 3
        } else {
            0
        });
        let mut total = [0.; 8];
        // UV1 and UV2 hold a point in bind space on the skin. On the
        // ribbons they hold taper, random phase, root height and tip fraction.
        for p in self.positions.as_chunks::<3>().0 {
            self.chart.extend([p[0], p[1]]);
            self.fibre.extend([p[2], -1.]);
        }
        for face in self.indices.as_chunks::<3>().0 {
            let tri = face.map(|i| i as usize);
            let [a, b, c] = tri.map(|i| self.position(i));
            let part = self.coords(tri[0]).x.round() as u8;
            let mut g = (b - a).cross(c - a);
            if part == EAR && (self.breed.0 != GOAT || a.z < 0.) {
                g = -g;
            }
            for i in tri {
                normals[i] += g;
            }
            if self.detail && matches!(part, BODY | BEARD | HEAD | EAR | JAW | TAIL) {
                let mut area = g.length();
                if part == HEAD && self.breed.0 == GOAT {
                    // Spend the roots buried by the horn on a dense, short fringe.
                    let base = super::head::crown((a + b + c) / 3.);
                    area *= 1. + 8. * base * (0.9 - base);
                } else if part == BODY && self.breed.0 == GOAT {
                    // Concentrate the short fringe where it overlaps the hoof.
                    let y = (a.y + b.y + c.y) / 3.;
                    area *= 1. + 2.25 * ease(0.059, 0.081, y) * ease(0.134, 0.102, y);
                }
                if area > 1e-10 {
                    total[part as usize] += area;
                    areas.push((tri, part, area));
                }
            }
        }
        // The two edges of a swept UV chart have different texture
        // coordinates at the same position. Join their normals before
        // the winter coat displaces that skin or a crack opens at the seam.
        let mut start = 0;
        for (i, &[u, t]) in self.uv.as_chunks::<2>().0.iter().enumerate() {
            let part = u.round();
            let bare = (self.breed.0 == GOAT || t >= 2.) && (PAW..PAW + 4).contains(&(part as u8));
            if !bare && !matches!(part as u8, TAIL | JAW | HORN) {
                continue;
            }
            if u == part - 0.4 {
                start = i;
            } else if u == part + 0.4 {
                let sum = normals[i] + normals[start];
                normals[i] = sum;
                normals[start] = sum;
            }
        }
        let orbit = self.breed.orbit();
        for (i, n) in normals.iter_mut().enumerate() {
            let p = self.position(i);
            match self.coords(i).x.round() as u8 {
                EYE => *n = orbit.normal(p),
                NOSE if self.breed.0 == GOAT => self.goat_nose_hair(i, p),
                _ => {}
            }
            *n = n.normalize_or(Vec3::Y);
            if self.breed.0 != GOAT && p.y < 0.113 && p.y > 0.043 {
                *n = self.breed.ankle_normal(p, *n);
            }
            self.normals.extend(n.to_array());
            if !self.detail {
                self.outer_coat(i, p, *n);
            }
        }
        if !self.detail {
            return;
        }
        let mut seed = Sequence(0x191aa1d5);
        let mut error = [0.; 8];
        for (tri, part, area) in areas {
            let density = match part {
                HEAD => 4900.,
                TAIL => match self.breed.0 {
                    DOG => 3100.,
                    CAT => 3860.,
                    _ => 2000.,
                },
                EAR => {
                    if self.breed.0 == CAT {
                        2620.
                    } else {
                        2010.
                    }
                }
                BEARD => 1850.,
                JAW => 1040.,
                _ => 14600.,
            };
            let i = part as usize;
            error[i] += area * density / total[i];
            let samples = error[i] as usize;
            error[i] -= samples as f32;
            if samples == 0 {
                continue;
            }
            let [a, b, c] = tri.map(|i| self.position(i));
            let [i, j, k] = tri;
            let [u, v, w] = tri.map(|i| self.coords(i));
            let [ca, cb, cc] = tri.map(|i| Vec3::from_slice(&self.colors[3 * i..]));
            let path = if part == TAIL {
                // Follow the brush in the direction of increasing spline t.
                ((b - a) * (w.x - u.x) - (c - a) * (v.x - u.x))
                    * ((v.y - u.y) * (w.x - u.x) - (w.y - u.y) * (v.x - u.x)).signum()
            } else {
                Vec3::ZERO
            };
            for _ in 0..samples {
                let t = seed.unit().sqrt();
                let z = t * seed.unit();
                let (x, y) = (1. - t, t - z);
                let root = Root {
                    p: a * x + b * y + c * z,
                    n: (normals[i] * x + normals[j] * y + normals[k] * z).normalize_or(Vec3::Y),
                    uv: u * x + v * y + w * z,
                    ink: ca * x + cb * y + cc * z,
                };
                let guide = self.breed.guide(part, root.p, root.n, root.uv, path);
                if guide.length > 0.002 {
                    self.lock(root, guide, &mut seed);
                }
            }
        }
    }

    fn lock(&mut self, root: Root, guide: Guide, seed: &mut Sequence) {
        let Root { p, n, ink, mut uv } = root;
        let part = uv.x.round() as u8;
        if part == BODY {
            uv.x = super::volume::limb_binding(p, uv.x);
        }
        let flow = guide
            .direction
            .reject_from_normalized(n)
            .normalize_or(n.any_orthonormal_vector());
        let cross = flow.cross(n);
        let loose = matches!(part, BODY | HEAD);
        // Nearby hairs bunch into locks at the tips. Resolve the same
        // waves in each root's tangent plane on the back, flank and bib.
        let wave = if loose {
            vec3(
                (171. * p.x + 33. * p.y - 64. * p.z).sin(),
                (186. * p.y - 109. * p.x + 17. * p.z).sin(),
                (167. * p.z + 14. * p.x - 74. * p.y).sin(),
            )
        } else {
            Vec3::ZERO
        };
        let length_scale = if loose {
            0.915 + 0.046 * wave.dot(n)
        } else {
            1.
        };
        let length = guide.length * (0.64 + 0.65 * seed.unit()) * length_scale;
        // Leave room for the longest winter cuffs to sweep down
        // over the toes without reaching past a planted sole.
        let length = if part == BODY {
            length.min(0.46 * p.y)
        } else {
            length
        };
        let lift = guide.lift * (0.58 + 0.84 * seed.unit());
        let twist = seed.unit() - 0.5;
        let spread = if loose { 0.23 } else { 0.33 };
        let lean = 0.084 * (p.x * 82. + p.y * 68. + p.z * 44.).sin()
            + 0.124 * wave.dot(cross)
            + spread * (seed.unit() - 0.5);
        let tip = p + length * (flow + n * lift + cross * lean);
        let width = match part {
            EAR => 0.078,
            HEAD | JAW => 0.084,
            _ => 0.122,
        };
        let breadth = (length * width).clamp(0.001, 0.0052) * (0.69 + 0.58 * seed.unit());
        let wing = (cross + twist * n) * (0.5 * breadth);
        let base = p - n * 0.00042;
        // Fine tufts along the inner rim are pale against the ear lining.
        let rim = if part == EAR {
            ease(0.013, 0.027, guide.length)
        } else {
            0.
        };
        let ink = ink.lerp(vec3(0.693, 0.494, 0.31), rim * 0.49);
        // Across a stripe, the ends of these translucent hairs take on
        // some of the colour of their neighbours. Sample the pattern in
        // the skin plane so lifting a lock never moves the stripe.
        let end = p + (0.84 * length) * (flow + cross * lean);
        let tip_ink = match part {
            BODY if uv.x < 0.4 && length > 0.006 => ink.lerp(
                Vec3::from(self.breed.coat(end.to_array())),
                0.81 * (1. - 2.5 * uv.x) * ease(0.006, 0.026, length),
            ),
            HEAD if length > 0.008 => ink.lerp(
                Vec3::from(self.breed.mask(end.to_array())),
                0.61 * ease(0.008, 0.022, length),
            ),
            _ => ink,
        };
        let tint = 0.964 + 0.078 * seed.unit();
        let phase = seed.unit();
        let start = (self.positions.len() / 3) as u32;
        let mut point = |q: Vec3, side: f32, t: f32| {
            self.positions.extend(q.to_array());
            self.normals.extend(n.to_array());
            let colour = ink.lerp(tip_ink, 0.055 + 0.945 * t) * (tint * (0.939 + 0.152 * t));
            self.colors.extend(colour.to_array());
            // The common vertex and shadow hooks both receive UV0. A
            // negative second coordinate carries distance along the
            // lock in millimetres. The fraction retains the
            // root's neck weight or curve parameter (always in 0..=1).
            let v = if t == 0. {
                uv.y
            } else {
                -(2. * (t * length * 1000.).round().max(1.) + uv.y)
            };
            self.uv.extend([uv.x, v]);
            self.chart.extend([side, phase]);
            self.fibre.extend([p.y, t]);
        };
        point(base - wing, -1., 0.);
        point(base + wing, 1., 0.);
        point(tip, 0., 1.);
        // The long outer coat first lifts away from the guard hairs below
        // and then curls down. Short fur stays on a single triangle.
        let curl = match self.breed.0 {
            CAT => 0.0302,
            GOAT => 0.035,
            _ => 0.0458,
        };
        if length > curl {
            let roll = (p.x * 41. + p.z * 67. + p.y * 29.).sin();
            let loft = n * (0.166 + twist * 0.079);
            let arc = cross * (0.086 * roll + 0.042 * twist);
            let mid = base.lerp(tip, 0.5) + length * (loft + arc);
            let fan = (0.53 + 0.167 * twist) * wing;
            point(mid - fan, -0.5, 0.5);
            point(mid + fan, 0.5, 0.5);
            self.indices
                .extend([0, 1, 4, 0, 4, 3, 3, 4, 2].map(|i| start + i));
        } else {
            self.indices.extend([start, start + 1, start + 2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distant_coat_keeps_the_skin_weights_and_clears_the_leg_folds() {
        for kind in [DOG, CAT, GOAT] {
            let mut mesh = Animal::empty(Breed(kind), false);
            mesh.skin();
            mesh.tail();
            mesh.head();
            let weights = mesh.uv.clone();
            mesh.groom();

            let mut depth = vec![0.; mesh.positions.len() / 3];
            let mut peaks = [0.0_f32; 8];
            for (i, d) in depth.iter_mut().enumerate() {
                let uv = mesh.coords(i);
                let part = uv.x.round() as u8;
                if !matches!(part, BODY | HEAD | TAIL) {
                    assert!(uv.x >= 7.5 || uv.y < 2.);
                    continue;
                }
                let t = weights[2 * i + 1];
                assert_eq!(weights[2 * i].to_bits(), uv.x.to_bits());
                assert!((uv.y % 2. - t).abs() < 0.00002);
                assert!((-2. - mesh.fibre[2 * i + 1] - t).abs() < 1e-6);
                *d = ((uv.y * 0.5).floor() - 1.) * 0.0001;
                assert!((0.0..0.021).contains(d));
                peaks[part as usize] = peaks[part as usize].max(*d);
            }
            for part in [BODY, HEAD, TAIL] {
                assert!(peaks[part as usize] > 0.003);
            }
            // An unbounded offset inverted part of the inner thigh,
            // even on a standing cat with a dry coat.
            for t in mesh.indices.as_chunks::<3>().0 {
                let ids = t.map(|j| j as usize);
                if depth[ids[0]] + depth[ids[1]] + depth[ids[2]] == 0. {
                    continue;
                }
                let area = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a);
                let skin = area(ids.map(|i| mesh.position(i)));
                let coat = area(ids.map(|i| {
                    mesh.position(i) + Vec3::from_slice(&mesh.normals[3 * i..]) * depth[i]
                }));
                assert!(skin.dot(coat) > 0., "fold in pet {kind} at {ids:?}");
            }
        }
    }
}
