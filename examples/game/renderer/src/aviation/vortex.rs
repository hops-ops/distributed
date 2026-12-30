//! Compact pose history for both wingtip vortices. Sample in seconds,
//! independent of render cadence. Each station stores the midpoint of
//! the tips, pressure, and the vector from there to the starboard tip.
//! The GPU joins the two paths, advects them and dissipates the cores.
use super::V;

pub const STATIONS: usize = 16;
const STEP: f64 = 1. / 25.;
pub const WORDS: usize = STATIONS * 8;

#[derive(Default)]
pub struct Trail {
    knots: [[f32; 8]; STATIONS],
    elapsed: f64,
    valid: bool,
}

impl Trail {
    pub fn clear(&mut self) {
        self.valid = false;
    }

    pub fn update(&mut self, dt: f64, at: V, span: V, pressure: f64) {
        let current = [
            at.x as f32,
            at.y as f32,
            at.z as f32,
            pressure as f32,
            span.x as f32,
            span.y as f32,
            span.z as f32,
            0.,
        ];
        let previous = self.knots[0];
        let gap =
            (at - V::new(previous[0].into(), previous[1].into(), previous[2].into())).length();
        if !self.valid || gap > 14. || dt > 0.16 {
            // Joining an in-progress flight or a resynchronization must
            // never draw a line back to a stand or a previous pilot.
            self.knots.fill(current);
            self.elapsed = 0.;
            self.valid = true;
        } else {
            self.elapsed += dt;
            while self.elapsed >= STEP {
                self.elapsed -= STEP;
                let t = (self.elapsed / dt) as f32;
                self.knots.copy_within(1..STATIONS - 1, 2);
                self.knots[1] =
                    std::array::from_fn(|i| current[i] + t * (previous[i] - current[i]));
            }
            self.knots[0] = current;
        }
    }

    pub fn write(&self, out: &mut [f32]) -> bool {
        if !self.valid || !self.knots.iter().any(|p| p[3] > 0.002) {
            return false;
        }
        out.copy_from_slice(self.knots.as_flattened());
        // Age of the first fixed sample. Other ages follow from STEP.
        out[7] = (self.elapsed / STEP) as f32;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tips_stay_joined_at_any_frame_rate_then_dissipate() {
        for hz in [15, 30, 60, 120, 144] {
            let mut trail = Trail::default();
            let mut out = [0.; WORDS];
            let dt = 1. / f64::from(hz);
            let advance = |trail: &mut Trail, n, load| {
                let t = f64::from(n) * dt;
                trail.update(dt, V::X * (59. * t), V::Z * 5.43, load);
            };
            for i in 0..=hz + 1 {
                advance(&mut trail, i, 1.);
            }
            assert!(trail.write(&mut out));
            for i in 1..STATIONS {
                let age = (i as f64 - 1. + f64::from(out[7])) * STEP;
                let expected = 59. * (1. + dt - age);
                assert!((f64::from(out[8 * i]) - expected).abs() < 1e-4);
            }
            for i in hz + 2..=2 * hz {
                advance(&mut trail, i, 0.);
            }
            assert!(!trail.write(&mut out));
            trail.update(dt, V::X, V::Y, 0.5);
            assert!(trail.write(&mut out));
            assert!(out.chunks(8).all(|p| p[0] == 1. && p[5] == 1.));
            trail.clear();
            assert!(!trail.write(&mut out));
        }
    }
}
