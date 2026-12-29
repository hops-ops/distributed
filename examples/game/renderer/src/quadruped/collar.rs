//! Fitted leather and brass. The ring sewn to the leather moves with the
//! neck. The badge and bell pivot as rigid pieces from the same point.
use super::mesh::*;
use super::{Breed, CAT, DOG, GOAT};
use std::f32::consts::TAU;

const GOLD: u32 = 0xd8a653;
const SHADOW: u32 = 0x75431d;

struct Band {
    neck: &'static [[f32; 4]],
    at: f32,
    half: f32,
    leather: Color,
    clasp: f32,
    buckle: f32,
}

fn badge_radius(dog: bool, u: f32) -> f32 {
    if dog {
        1. - 0.092 * (3. * u * TAU).cos()
    } else {
        1.
    }
}

impl Breed {
    fn band(self) -> Band {
        let (at, half, leather) = match self.0 {
            DOG => (0.552, 0.025, 0x23566a),
            CAT => (0.613, 0.019, 0xa73422),
            _ => (0.56, 0.026, 0x485c31),
        };
        // Set both fittings behind the cat's jaw so they clear the ruff.
        let clasp = if self.0 == CAT { 1.134 } else { 0.979 };
        Band {
            neck: self.neck(),
            at,
            half,
            leather: rgb(leather),
            clasp,
            buckle: clasp + 0.581,
        }
    }
    pub(super) fn clasp_height(self) -> f32 {
        let band = self.band();
        band.fit(0., band.clasp, 0.014)[1]
    }
    pub(super) fn hinge(self) -> [f32; 2] {
        let band = self.band();
        let [x, y, _] = band.fit(-band.half, 0., 0.016);
        [x, y - 0.003]
    }
}

impl Band {
    /// Keep a little extra room across the back of the ruff.
    fn fit(&self, height: f32, angle: f32, extra: f32) -> Point {
        let (s, c) = angle.sin_cos();
        let [y, x, r, w] = spline(self.neck, self.at - 0.082 * c + height * 2.1);
        let offset = 0.011 + 0.012 * ease(0.8, -0.35, c) + extra;
        [x + c * (r + offset), y, (w + offset) * s]
    }
}

impl Animal {
    pub(super) fn collar(&mut self) {
        let band = self.breed.band();
        self.patch(COLLAR, [8, 44], |t, u| {
            let top = ease(0.5, 0.32, (t - 0.5).abs());
            let p = band.fit((t * 2. - 1.) * band.half, u * TAU, 0.008 * top);
            (p, tint(band.leather, 0.25 + 0.85 * top))
        });
        for side in [-1., 1.] {
            self.patch(BRASS, [5, 40], |t, u| {
                let (a, b) = (t * TAU).sin_cos();
                let p = band.fit(side * band.half + 0.0028 * b, u * TAU, 0.005 + 0.0027 * a);
                (p, tint(rgb(GOLD), 0.72 + 0.21 * a))
            });
        }
        if self.detail {
            for i in 0..14 {
                let a = i as f32 * TAU / 14.;
                if (a - band.buckle).abs() > 0.3 {
                    self.oval(BRASS, band.fit(0., a, 0.009), [0.0052; 3], 0xf2c675);
                }
            }
            self.buckle(&band);
        }
        self.clasps(&band);
        let [x, y] = self.breed.hinge();
        // Two interlocking rings. The first is fixed to the strap.
        self.patch(BRASS, [6, 20], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let (a, b) = (t * TAU).sin_cos();
            let radius = 0.012 + 0.003 * b;
            (
                [x + 0.003 * a + 0.006 * c, y - c * radius, 1.34 * s * radius],
                rgb(GOLD),
            )
        });
        self.patch(PENDANT, [5, 16], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let (a, b) = (t * TAU).sin_cos();
            let radius = 0.010 + 0.003 * b;
            (
                [x + 0.006 + s * radius, y - 0.017 + c * radius, 0.003 * a],
                rgb(0xe5b364),
            )
        });
        if self.breed.0 == GOAT {
            self.bell(x + 0.008, y - 0.022);
        } else {
            self.badge(x + 0.007, y - 0.023);
        }
    }

    fn clasps(&mut self, band: &Band) {
        let radius = match self.breed.0 {
            CAT => 0.031,
            DOG => 0.039,
            _ => 0.041,
        };
        let mut settings = crate::charm::Setting {
            positions: &mut self.positions,
            colors: &mut self.colors,
            uv: &mut self.uv,
            indices: &mut self.indices,
        };
        for angle in [-band.clasp, band.clasp] {
            let fit = |dy, da| glam::Vec3::from(band.fit(dy, angle + da, 0.014));
            let up = fit(0.001, 0.) - fit(-0.001, 0.);
            let side = fit(0., 0.01) - fit(0., -0.01);
            settings.place(fit(0., 0.), up.cross(side), radius);
        }
    }

    fn buckle(&mut self, band: &Band) {
        let mid = band.buckle;
        // Square the circle to follow both the collar and the rolled
        // corners of the buckle, including the inside of the frame.
        self.patch(BRASS, [6, 32], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let (a, b) = (t * TAU).sin_cos();
            let corner = |v: f32| v.signum() * v.abs().powf(0.46);
            let edge = corner(c) * (band.half + 0.004 + 0.004 * b);
            let angle = mid + corner(s) * (0.172 + 0.029 * b);
            (
                band.fit(edge, angle, 0.014 + 0.004 * a),
                tint(rgb(GOLD), 0.86 + 0.22 * a),
            )
        });
        let pin = |a: f32, h: f32, r: f32| {
            let [x, y, z] = band.fit(0., a, h);
            [x, y, z, r]
        };
        self.line(
            BRASS,
            &[
                pin(mid - 0.185, 0.014, 0.004),
                pin(mid, 0.017, 0.003),
                pin(mid + 0.155, 0.019, 0.0035),
                pin(mid + 0.211, 0.013, 0.001),
            ],
            0xeec879,
        );
    }

    fn badge(&mut self, x: f32, y: f32) {
        let cat = self.breed.0 == CAT;
        let radius = if cat { 0.025 } else { 0.033 };
        let y = y - radius;
        // From the back across the rolled rim to the recessed enamel.
        let profile = [
            (-0.004, 0.),
            (-0.004, 0.86),
            (-0.002, 0.98),
            (0., 1.),
            (0.004, 1.),
            (0.0065, 0.94),
            (0.007, 0.857),
            (0.005, 0.804),
            (0.003, 0.),
        ];
        self.patch(PENDANT, [8, 32], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let (depth, r) = profile[(t * 8.).round() as usize];
            let h = radius * badge_radius(!cat, u) * r;
            let ink = mix(rgb(SHADOW), rgb(GOLD), ease(0., 0.68, t));
            ([x + depth, y + 1.07 * h * c, h * s], ink)
        });
        let ink = if cat { 0x92221e } else { 0x123f55 };
        self.enamel(y, radius * 0.801, ink, |_, _| x + 0.005);
    }

    fn enamel(&mut self, y: f32, radius: f32, ink: u32, seat: impl Fn(f32, f32) -> f32) {
        let dog = self.breed.0 == DOG;
        self.patch(TAG, [4, 32], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let r = radius * t * badge_radius(dog, u);
            let h = 0.0035 * (1. - t * t);
            let dy = 1.07 * r * c;
            let z = r * s;
            ([seat(dy, z) + h, y + dy, z], rgb(ink))
        });
    }

    fn bell(&mut self, x: f32, y: f32) {
        // Turn a brass shell and return up the inside. The clapper
        // remains visible beyond the rolled lower edge.
        let profile = [
            (0., 0.),
            (0.003, 0.019),
            (0.01, 0.027),
            (0.017, 0.029),
            (0.035, 0.031),
            (0.055, 0.036),
            (0.065, 0.042),
            (0.069, 0.046),
            (0.072, 0.046),
            (0.074, 0.043),
            (0.072, 0.038),
            (0.026, 0.023),
            (0.012, 0.),
        ];
        self.patch(PENDANT, [12, 28], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let (drop, r): (f32, f32) = profile[(12. * t).round() as usize];
            let rim = ease(0.006, 0.001, (drop - 0.069).abs());
            let ink = mix(rgb(0xb6742a), rgb(0xe4b563), rim);
            let shade = 1. - 0.86 * ease(0.735, 0.849, t);
            ([x + c * r, y - drop, s * r], tint(ink, shade))
        });
        self.oval(PENDANT, [x, y - 0.072, 0.], [0.013; 3], 0x663920);
        // Wrap the enamel around the flared shell. A flat disc would
        // float off the sides and cut into the lower edge.
        let step = if self.detail { 1 } else { 2 };
        self.enamel(y - 0.036, 0.019, 0x294327, |dy, z| {
            let drop = 0.036 - dy;
            let i = if drop < profile[4].0 { 4 - step } else { 4 };
            let (from, inner) = profile[i];
            let (to, outer) = profile[i + step];
            let r = inner + (outer - inner) * (drop - from) / (to - from);
            x + (r * r - z * z).sqrt() + 0.00035
        });
    }
}
