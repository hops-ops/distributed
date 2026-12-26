//! A two-edge scarf with pinned shoulders, distance and shear constraints.
//! The render mesh interpolates this cage and retains its fine fluting.
use super::{Drivers, Q, V};

#[derive(Clone, Copy)]
pub(crate) struct Seam {
    pub origin: V,
    pub rotation: Q,
}

impl Seam {
    fn point(self, i: usize) -> V {
        let u = (i % 2) as f64;
        let t = (i / 2) as f64 / 3.;
        // Center and two edges of the pattern in vesper/textiles.mjs.
        let p = V::new(
            (u - 0.5) * (0.083 + 0.064 * t) - 0.049 * t + 0.018 * (5. * t).sin(),
            -0.471 * t + 0.012 * u * t.powi(9),
            -0.057 * (t * 3.5).min(1.) - 0.038 * t,
        );
        self.origin + self.rotation * p
    }

    fn outside(self, p: V, i: usize) -> V {
        let mut d = self.rotation.inverse() * (p - self.origin);
        // The cowl sits outside the harness. Preserve clearance for the
        // pauldrons above, then the belt and pouches further down.
        let reach = (i / 2) as f64 / 3.;
        d.z = d.z.min(-0.037 - 0.031 * reach);
        d.x = d.x.clamp(-0.227, 0.233);
        self.origin + self.rotation * d
    }
}

#[derive(Default)]
pub(crate) struct Drape {
    previous: Option<Seam>,
    p: [V; 8],
    speed: [V; 8],
    shape: [V; 6],
}

impl Drape {
    pub fn sample(&mut self, seam: Seam, input: &Drivers, dt: f64, time: f64) -> [V; 6] {
        if !input.enabled || !dt.is_finite() {
            *self = Self::default();
            return self.shape;
        }
        if input.held || dt <= 0. {
            return self.shape;
        }
        let Some(old) = self.previous.replace(seam).filter(|old| {
            old.origin.distance(seam.origin) < 0.7
                && old.rotation.dot(seam.rotation).abs() > 0.76
                && dt <= 0.101
        }) else {
            self.p = std::array::from_fn(|i| seam.point(i));
            self.speed = [input.velocity; 8];
            self.shape = [V::ZERO; 6];
            return self.shape;
        };
        let count = (dt * 100.).ceil().clamp(1., 11.) as usize;
        let h = dt / count as f64;
        let wet = input.wet.clamp(0., 1.);
        for n in 1..=count {
            let f = n as f64 / count as f64;
            let now = Seam {
                origin: old.origin.lerp(seam.origin, f),
                rotation: old.rotation.slerp(seam.rotation, f),
            };
            let before = self.p;
            let rest = std::array::from_fn::<_, 8, _>(|i| now.point(i));
            self.p[0] = rest[0];
            self.p[1] = rest[1];
            for i in 2..8 {
                let air = (input.wind - self.speed[i]).clamp_length_max(13.);
                let ripple = (time * 8.4 - (i / 2) as f64 * 1.67 + (i % 2) as f64).sin();
                let pressure = air * (1.16 + 0.15 * air.length())
                    + now.rotation * V::NEG_Z * air.length() * ripple * 0.65;
                let restore = (rest[i] - self.p[i]) * (29. - 2.9 * i as f64);
                self.speed[i] += (V::NEG_Y * 9.81 + pressure * (1. - 0.61 * wet) + restore) * h;
                self.speed[i] = input.velocity
                    + (self.speed[i] - input.velocity) * (-(3.1 + wet * 3.) * h).exp();
                self.p[i] += self.speed[i] * h;
            }
            for _ in 0..6 {
                for i in (2..8).step_by(2) {
                    self.constrain(&rest, i - 2, i, 1.);
                    self.constrain(&rest, i - 1, i + 1, 1.);
                    self.constrain(&rest, i - 2, i + 1, 0.67);
                    self.constrain(&rest, i - 1, i, 0.67);
                    self.constrain(&rest, i, i + 1, 1.);
                    if i >= 4 {
                        self.constrain(&rest, i - 4, i, 0.16);
                        self.constrain(&rest, i - 3, i + 1, 0.16);
                    }
                    self.p[i] = now.outside(self.p[i], i);
                    self.p[i + 1] = now.outside(self.p[i + 1], i + 1);
                }
            }
            for (i, last) in before.iter().enumerate().skip(2) {
                self.speed[i] = ((self.p[i] - *last) / h).clamp_length_max(14.);
            }
        }
        self.shape = std::array::from_fn(|i| {
            input.frame.body.inverse() * (self.p[i + 2] - seam.point(i + 2))
        });
        self.shape
    }

    fn constrain(&mut self, rest: &[V; 8], a: usize, b: usize, stiffness: f64) {
        let d = self.p[b] - self.p[a];
        let error = (d - d.normalize_or_zero() * rest[b].distance(rest[a])) * stiffness;
        let weight = if a < 2 { 0. } else { 0.5 };
        self.p[a] += error * weight;
        self.p[b] -= error * (1. - weight);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scarf_stays_attached_and_water_reduces_its_response() {
        let seam = Seam {
            origin: V::Y * 1.5,
            rotation: Q::IDENTITY,
        };
        let mut input = Drivers {
            wind: V::new(6., 0., -3.),
            enabled: true,
            ..Default::default()
        };
        let mut dry = Drape::default();
        let mut wet = Drape::default();
        for n in 0..240 {
            input.wet = 0.;
            dry.sample(seam, &input, 1. / 60., n as f64 / 60.);
            input.wet = 1.;
            wet.sample(seam, &input, 1. / 60., n as f64 / 60.);
        }
        assert_eq!(dry.p[..2], [seam.point(0), seam.point(1)]);
        assert!(dry.p[6].x > wet.p[6].x + 0.03);
        for i in 2..8 {
            let expected = seam.point(i).distance(seam.point(i - 2));
            assert!((dry.p[i].distance(dry.p[i - 2]) - expected).abs() < 0.007);
            assert!(dry.p[i].z < seam.origin.z - 0.034);
        }
        input.enabled = false;
        assert_eq!(dry.sample(seam, &input, 0.016, 4.), [V::ZERO; 6]);
    }
}
