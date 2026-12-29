//! A cambered leading edge carries the large flight feathers. The smaller
//! coverts follow its changing section out to the wrist, on both surfaces.
use super::{ease, linear, scatter, Plumage, Point, PI, TAIL, TAU, WING};
use glam::Vec3;

const COVERT: u8 = 14;
const ARM: u8 = 15;
// The joint identifies a specific finger in the folded wing.
const FIRST_PRIMARY: u8 = 16;
const PRIMARY: [(f32, f32); 10] = [
    (0.184, 0.799),
    (0.112, 0.912),
    (0.025, 0.959),
    (-0.059, 0.957),
    (-0.139, 0.925),
    (-0.207, 0.872),
    (-0.259, 0.808),
    (-0.299, 0.742),
    (-0.324, 0.674),
    (-0.342, 0.606),
];

struct Fan {
    owl: bool,
    base: Vec3,
    pale: Vec3,
    dark: Vec3,
    outer: Vec3,
}
impl Fan {
    fn new(owl: bool) -> Self {
        let [base, pale, dark, outer] = if owl {
            [0xf2f0eb, 0xfdfbf5, 0x64554c, 0xe2e0da]
        } else {
            [0x79513d, 0xf7dfbc, 0x302221, 0x765849]
        }
        .map(|c| Vec3::from(linear(c)));
        Self {
            owl,
            base,
            pale,
            dark,
            outer,
        }
    }

    fn tail(&self, m: &mut Plumage) {
        let pigment = if self.owl {
            self.pale
        } else {
            Vec3::from(linear(0xb45e31))
        };
        for i in 0..12 {
            let f = (i as f32 - 5.5) / 5.5;
            let s = f.abs();
            let x = if self.owl { -0.48 } else { -0.57 };
            let a = Vec3::new(-0.192, 0.054, 0.041 * f);
            let b = Vec3::new(
                x + 0.066 * s * s + 0.003 * (i % 3) as f32,
                0.012 - 0.036 * s,
                0.197 * f,
            );
            let width = if self.owl { 0.046 } else { 0.039 };
            let ink = pigment.lerp(self.dark, 0.13 * s);
            m.grid(TAIL, [12, 4], [7, 2], |t, u| {
                let v = 2. * u - 1.;
                let spread = width * v * blade(t);
                let mut p = a.lerp(b, t - 0.054 * v * v * ease(0.83, 1., t));
                p.x -= spread * 0.38 * f;
                p.y += 0.007 * (1. - v * v) - 0.018 * t * (1. - t);
                p.z -= spread;
                let edge = ease(0.82, 1., t);
                let tone = ink.lerp(self.pale, 0.095 * edge) * (0.49 + 0.58 * t - 0.27 * v * v);
                (p.into(), tone.into())
            });
        }
    }

    fn flight(&self, m: &mut Plumage, side: f32) {
        // Ten fingers from the wrist. The leading ones are notched and
        // swept apart on the hawk. The owl has a rounder, quieter outline.
        let mut random = scatter(21869);
        for (i, &(x, z)) in PRIMARY.iter().enumerate() {
            let f = i as f32 / 9.;
            let end = if self.owl { z * 0.895 + 0.049 * f } else { z };
            let b = Vec3::new(x, 0.052 - 0.052 * f + 0.016 * random(), end);
            let a = Vec3::new(0.121 - 0.201 * f, 0.074 - 0.01 * f, 0.462 - 0.059 * f);
            self.vane(m, side, a, b, Some(i as u8), random());
        }
        // Secondaries root along the forearm and overlap the rump.
        for i in 0..14 {
            let f = i as f32 / 13.;
            let z = 0.08 + 0.353 * f;
            let a = Vec3::new(0.049, 0.079 - 0.009 * f, z);
            let b = Vec3::new(
                -0.264 - 0.088 * f - 0.044 * (f * PI).sin(),
                0.018 - 0.017 * f + 0.006 * random(),
                0.081 + 0.483 * f,
            );
            self.vane(m, side, a, b, None, random());
        }
    }

    fn vane(&self, m: &mut Plumage, side: f32, a: Vec3, b: Vec3, finger: Option<u8>, seed: f32) {
        let joint = finger.map_or(WING, |i| FIRST_PRIMARY + i);
        let leading = finger.map_or(0., |i| ease(0.75, 0.31, f32::from(i) / 9.));
        let width = if self.owl { 0.062 } else { 0.052 };
        let cross = (b - a).cross(Vec3::Y).normalize();
        let ink = self.outer.lerp(self.dark, 0.23 * seed);
        let tip = if self.owl { self.outer } else { self.dark };
        m.grid(joint, [14, 4], [8, 2], |t, u| {
            let v = (2. * u - 1.) * side;
            let bias = if self.owl { 0.05 } else { 0.21 };
            let cut = ease(0.43 + 0.11 * seed, 0.67 + 0.12 * seed, t) * leading;
            let notch = if self.owl { 0.14 } else { 0.51 };
            let w = width * v * (1. + bias * v) * blade(t) * (1. - notch * cut);
            let curl = 0.021 * leading * t * (1. - t) + 0.007 * (1. - v * v);
            let sweep = 0.042 * leading * t * (1. - t);
            let reach = t - (0.049 - 0.017 * leading) * v * v * ease(0.83, 1., t);
            let mut p = a.lerp(b, reach) + cross * (w - sweep);
            p.y += curl + 0.004 * v;
            p.z *= side;
            let stain = ease(0.69 - 0.2 * leading, 0.98, t) * (0.68 + 0.27 * leading);
            let pigment = ink.lerp(tip, stain) * (0.55 + 0.54 * t - 0.2 * v * v);
            (p.into(), pigment.into())
        });
    }

    fn mantle(&self, m: &mut Plumage, side: f32) {
        m.grid(ARM, [22, 16], [12, 10], |t, u| {
            let z = 0.035 + 0.448 * t;
            let (up, along) = (TAU * u).sin_cos();
            let section = Section::at(z);
            let d = 0.5 - 0.5 * along;
            let p = section.surface(d, up.signum(), 0., side);
            let color = self.pale.lerp(self.base, ease(-0.47, 0.37, up));
            (p, (color * (0.58 + 0.31 * along)).into())
        });
        let mut random = scatter(4123);
        // Each row only begins where the longer feathers below it are
        // tucked into the wing. The wrist feathers lead into the hand.
        for (index, &(from, to, loft)) in [
            (0.64, 1.95, 0.005),
            (0.35, 1.43, 0.009),
            (0.16, 1.06, 0.012),
            (0.061, 0.699, 0.014),
            (0.002, 0.36, 0.013),
            (0.49, 1.61, -0.006),
            (0.12, 1.04, -0.009),
            (0.003, 0.53, -0.007),
        ]
        .iter()
        .enumerate()
        {
            let top = loft > 0.;
            let n = if index == 4 { 24 } else { 19 };
            for i in 0..n {
                let fraction = (i as f32 + 0.31 * (index % 2) as f32 + 0.23 * random()) / n as f32;
                let z = 0.038 + 0.436 * fraction;
                let seed = random();
                let length = (to - from) * (0.89 + 0.19 * random());
                let width = (0.021 + 0.009 * random()) * (1. + 0.41 * fraction * fraction);
                let flick = 0.149 * fraction * fraction + 0.017 * random();
                // Advance the same pattern even for rows that won't
                // be drawn. Both detail levels share the other feathers.
                if m.distant && matches!(index, 1 | 3 | 6) {
                    continue;
                }
                let base = if top { self.base } else { self.pale };
                let rust = if self.owl {
                    0.12
                } else if top {
                    0.46
                } else {
                    0.16
                };
                let ink = base.lerp(self.dark, seed * rust);
                let bar = if self.owl {
                    ease(0.2, 0.86, seed) * 0.94
                } else {
                    0.06 + 0.167 * seed
                };
                m.grid(COVERT, [6, 4], [3, 2], |t, u| {
                    let v = (2. * u - 1.) * side;
                    let w = v * width * (0.48 + 0.52 * blade(t)) * (1. - 0.88 * t.powi(8));
                    let s = Section::at(z + flick * length * t + w);
                    let d = from + length * t;
                    let lift = loft * (0.44 + 0.65 * t - 0.27 * v * v);
                    let p = s.surface(d, if top { 1. } else { -1. }, lift, side);
                    let spot = ease(0.29, 0.047, (t - 0.7 + 0.171 * v * v).abs());
                    let tip = ease(0.89, 1., t) * (0.047 + 0.103 * seed);
                    let shade = 0.67 + 0.36 * t - 0.13 * v * v;
                    let color = ink.lerp(self.dark, spot * bar).lerp(self.pale, tip);
                    (p, (color * shade).into())
                });
            }
        }
    }
}

fn blade(t: f32) -> f32 {
    (0.26 + 0.79 * ease(0., 0.48, t)) * (1. - 0.366 * ease(0.819, 1., t).powi(2))
}

struct Section {
    z: f32,
    lead: f32,
    chord: f32,
    centre: f32,
    depth: f32,
}

impl Section {
    fn at(z: f32) -> Self {
        let f = ((z - 0.035) / 0.448).clamp(0., 1.);
        let curve = (f * PI).sin();
        Self {
            z,
            lead: 0.148 - 0.047 * curve - 0.004 * f,
            chord: 0.213 - 0.055 * f,
            centre: 0.071 + 0.012 * curve - 0.002 * f,
            depth: 0.043 - 0.025 * f,
        }
    }
    fn surface(&self, d: f32, up: f32, lift: f32, side: f32) -> Point {
        let h = if d < 1. {
            (5.84 * d).sqrt() * (1. - d)
        } else {
            0.
        };
        let slope = 0.034 * d * d / (0.52 + d);
        [
            self.lead - self.chord * d,
            self.centre - slope + up * self.depth * h + lift,
            self.z * side,
        ]
    }
}

pub(super) fn build(m: &mut Plumage, owl: bool) {
    let fan = Fan::new(owl);
    fan.tail(m);
    for side in [-1., 1.] {
        fan.flight(m, side);
        fan.mantle(m, side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_and_open_wings_keep_the_same_markings_between_detail_levels() {
        // Each distant covert keeps every second row and column of
        // an existing feather. Changing detail must not redraw a spot.
        for owl in [false, true] {
            let coverts = |distant| {
                let mut mesh = Plumage {
                    distant,
                    ..Default::default()
                };
                build(&mut mesh, owl);
                let mut points = std::collections::HashSet::new();
                for (i, &[u, v]) in mesh.uv.as_chunks::<2>().0.iter().enumerate() {
                    if u.round() as u8 == COVERT {
                        let p = mesh.positions.as_chunks::<3>().0[i];
                        let c = mesh.colors.as_chunks::<3>().0[i];
                        points.insert((
                            p.map(f32::to_bits),
                            c.map(f32::to_bits),
                            [u, v].map(f32::to_bits),
                        ));
                    }
                }
                points
            };
            let close = coverts(false);
            let far = coverts(true);
            assert!(!far.is_empty() && far.len() < close.len());
            assert!(
                far.is_subset(&close),
                "{} displaced vertices",
                far.difference(&close).count()
            );
        }
    }
}
