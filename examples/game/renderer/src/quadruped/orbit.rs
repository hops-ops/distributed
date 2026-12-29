//! Fit each pair of eyes to an oblique section through the face. The
//! corneal dome, fur boundary and the bony orbit use one frame. The two
//! lids cover the cornea in the material, leaving the globe round in a blink.
use super::{mesh::*, Breed, CAT, DOG};
use glam::{vec3, Vec3};

pub(super) const LID_TRAVEL: f32 = 0.0039;

#[derive(Clone, Copy)]
pub(super) struct Orbit {
    center: Vec3,
    pub(super) forward: Vec3,
    across: Vec3,
    up: Vec3,
    tilt: f32,
}

impl Breed {
    pub(super) fn orbit(self) -> Orbit {
        // Position, yaw and pitch of the optical axis, horizontal and
        // vertical radii of the opening, slant from inner to outer canthus.
        let (center, yaw, pitch, width, height, tilt): (_, f32, f32, _, _, _) = match self.0 {
            CAT => (
                vec3(0.513, 0.633, 0.053),
                0.294,
                0.13,
                0.0269,
                0.0212,
                0.194,
            ),
            DOG => (vec3(0.51, 0.758, 0.06), 0.482, 0.22, 0.0247, 0.0174, 0.195),
            _ => (vec3(0.5, 0.84, 0.096), 0.935, 0.16, 0.0272, 0.0166, 0.11),
        };
        let (s, c) = yaw.sin_cos();
        let (rise, flat) = pitch.sin_cos();
        Orbit {
            center,
            forward: vec3(c * flat, rise, s * flat),
            across: vec3(-s, 0., c) * width,
            up: vec3(-c * rise, flat, -s * rise) * height,
            tilt,
        }
    }
}

impl Orbit {
    /// In the eye plane one unit is a lid radius. The depth is in metres.
    fn local(self, mut p: Vec3) -> Vec3 {
        p.z = p.z.abs();
        let v = p - self.center;
        let a = v.dot(self.across) / self.across.length_squared();
        let b = v.dot(self.up) / self.up.length_squared();
        vec3(a, b - self.tilt * a, v.dot(self.forward))
    }

    pub(super) fn clearance(self, p: Vec3) -> f32 {
        let q = self.local(p);
        q.truncate().length().max(q.z.abs() / 0.029)
    }

    pub(super) fn sculpt(self, p: Vec3) -> Vec3 {
        let q = self.local(p);
        let r2 = q.truncate().length_squared();
        let fade = ease(2.04, 1.12, r2.sqrt()) * ease(0.063, 0.034, q.z.abs());
        let brow = ease(1., 1.38, q.y) * ease(2.3, 1.52, q.y);
        let rim = ease(0.72, 1.34, r2) * ease(2.74, 1.6, r2);
        let socket = -0.006 + 0.005 * r2.min(1.37) + 0.007 * brow + 0.002 * rim;
        let mut depth = self.forward;
        depth.z *= p.z.signum();
        p + depth * ((socket - q.z) * fade)
    }

    pub(super) fn surround(self, p: Vec3, ink: Color, cat: bool) -> Color {
        let q = self.local(p);
        let r = q.truncate().length();
        let near = ease(0.063, 0.032, q.z.abs());
        let tear = ease(0.55, 0.09, (q.x + 0.98).hypot(q.y + 0.11));
        let crease = ease(1.46, 0.98, r) * ease(-0.8, 0.36, q.y);
        let liner = ease(1.27, 0.93, r).max(tear);
        let lower = ease(2.31, 1.36, r) * ease(-0.08, -0.91, q.y);
        let color = if cat {
            let light = mix(ink, rgb(0xffe4bf), 0.94 * near * lower);
            let stripe = ease(0.35, 0.05, (q.y - 0.14 * q.x + 0.2).abs())
                * ease(0.89, 1.16, q.x)
                * ease(2.7, 1.9, q.x);
            mix(light, rgb(0x5a321e), near * stripe * 0.86)
        } else {
            ink
        };
        mix(color, rgb(0x271819), near * liner.max(0.61 * crease))
    }

    fn point(self, a: f32, v: f32, detail: bool) -> Vec3 {
        let arch = (1. - a * a).max(0.).powf(0.7);
        let b = v * arch;
        // Turn the edge back under the fur. It would otherwise stand
        // clear of the socket in profile. The coarser skull needs a
        // longer return to reach between its more widely spaced rings.
        let rim = ease(0.881, 1., a.abs().max(v.abs()));
        let edge = if detail {
            0.0019 - 0.0059 * rim
        } else {
            0.0029 - 0.0108 * rim
        };
        let bulge = edge + 0.0051 * (1. - a * a - b * b);
        self.center + a * self.across + (b + self.tilt * a) * self.up + bulge * self.forward
    }
}

impl Animal {
    pub(super) fn eye(&mut self, side: f32) {
        let orbit = self.breed.orbit();
        let breed = self.breed;
        let detail = self.detail;
        self.patch(EYE, [17, 28], |t, u| {
            let mut p = orbit.point(u * 2. - 1., t * 2. - 1., detail);
            p.z *= side;
            let ink = breed.mask(p.to_array());
            (p.to_array(), ink)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quadruped::GOAT;
    // Intersect a line down the optical axis with one triangle of skin.
    // The analytic socket is smoother than the low resolution skull.
    fn depth([a, b, c]: &[Vec3; 3], q: Vec3) -> Option<f32> {
        let u = *b - *a;
        let v = *c - *a;
        let p = (q - *a).truncate();
        let area = u.truncate().perp_dot(v.truncate());
        if area.abs() < 1.0e-7 {
            return None;
        }
        let s = p.perp_dot(v.truncate()) / area;
        let t = u.truncate().perp_dot(p) / area;
        (s >= -1.0e-4 && t >= -1.0e-4 && s + t <= 1.0001).then_some(a.z + s * u.z + t * v.z)
    }

    #[test]
    fn both_lids_join_the_skull_without_burying_the_centre_during_a_blink() {
        for breed in [Breed(CAT), Breed(DOG), Breed(GOAT)] {
            let orbit = breed.orbit();
            for detail in [false, true] {
                let mut mesh = Animal::empty(breed, detail);
                mesh.head();
                let local = |i: usize| orbit.local(Vec3::from_slice(&mesh.positions[3 * i..]));
                let parts = mesh.uv.as_chunks::<2>().0;
                let skin: Vec<_> = mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|f| parts[f[0] as usize][0].round() as u8 == HEAD)
                    .map(|f| f.map(|i| local(i as usize)))
                    .filter(|face| {
                        face.iter()
                            .any(|p| p.truncate().length() < 1.8 && p.z.abs() < 0.04)
                    })
                    .collect();
                let mut sample = [0; 2];
                for (i, &[u, v]) in parts.iter().enumerate() {
                    if u.round() as u8 != EYE {
                        continue;
                    }
                    let q = local(i);
                    let x = (u - f32::from(EYE)) * 2.5;
                    let y = 2. * v - 1.;
                    assert!((q.x - x).abs() < 1.0e-5);
                    let skull = skin
                        .iter()
                        .filter_map(|face| depth(face, q))
                        .reduce(f32::max)
                        .unwrap();
                    let edge = x.abs().max(y.abs());
                    if edge < 0.81 {
                        let shut = q.z - LID_TRAVEL * (1. - x * x) * (1. - y * y);
                        assert!(shut > skull);
                        sample[0] += 1;
                    } else if edge > 0.999 {
                        assert!(q.z < skull);
                        sample[1] += 1;
                    }
                }
                assert!(sample.into_iter().all(|n| n > 0));
            }
        }
    }
}
