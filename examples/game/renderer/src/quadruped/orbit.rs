//! Fit each pair of eyes to an oblique section through the face. The
//! corneal dome, fur boundary and the bony orbit use one frame. The two
//! lids cover the cornea in the material, leaving the globe round in a blink.
use super::{mesh::*, Breed, CAT, DOG};
use glam::{vec3, Vec3};

#[derive(Clone, Copy)]
pub(super) struct Orbit {
    center: Vec3,
    forward: Vec3,
    across: Vec3,
    up: Vec3,
    tilt: f32,
}

impl Breed {
    pub(super) fn orbit(self) -> Orbit {
        // Position, yaw and pitch of the optical axis, horizontal and
        // vertical radii of the opening, slant from inner to outer canthus.
        let (center, yaw, pitch, width, height, tilt): (_, f32, f32, _, _, _) = match self.0 {
            CAT => (vec3(0.511, 0.634, 0.057), 0.32, 0.13, 0.0292, 0.0209, 0.194),
            DOG => (vec3(0.507, 0.757, 0.062), 0.51, 0.22, 0.0267, 0.0173, 0.195),
            _ => (vec3(0.497, 0.84, 0.098), 1.04, 0.16, 0.025, 0.0153, 0.11),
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
        let socket = -0.006 + 0.005 * r2.min(1.37) + 0.005 * brow;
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
        let liner = ease(1.32, 0.91, r).max(tear);
        let lower = ease(2., 1.27, r) * ease(-0.29, -0.87, q.y);
        let color = if cat {
            mix(ink, rgb(0xffe4bf), 0.91 * near * lower)
        } else {
            ink
        };
        mix(color, rgb(0x271819), near * liner.max(0.61 * crease))
    }

    fn point(self, a: f32, v: f32) -> Vec3 {
        let arch = (1. - a * a).max(0.).powf(0.7);
        let b = v * arch;
        let bulge = 0.002 + 0.0074 * (1. - a * a - b * b);
        self.center + a * self.across + (b + self.tilt * a) * self.up + bulge * self.forward
    }
}

impl Animal {
    pub(super) fn eye(&mut self, side: f32) {
        let orbit = self.breed.orbit();
        let breed = self.breed;
        self.patch(EYE, [17, 28], |t, u| {
            let mut p = orbit.point(u * 2. - 1., t * 2. - 1.);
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
    #[test]
    fn sockets_fit_both_corneas_from_canthus_to_canthus() {
        for breed in [Breed(CAT), Breed(DOG), Breed(GOAT)] {
            let orbit = breed.orbit();
            for side in [-1., 1.] {
                for i in -20..=20 {
                    let a = i as f32 / 20.;
                    for y in -10..=10 {
                        let mut p = orbit.point(a, y as f32 / 10.);
                        assert!(p.z > 0.);
                        p.z *= side;
                        let q = orbit.local(p);
                        assert!((q.x - a).abs() < 1e-5);
                        assert!(q.z > orbit.local(orbit.sculpt(p)).z + 0.001);
                    }
                }
            }
        }
    }
}
