//! Load-bearing digits and pads move as one foot, independently of the
//! bending carpus above it. Coordinates are in the rest pose, in metres.
use super::mesh::*;
use super::*;
use std::f32::consts::TAU;

impl Animal {
    pub(super) fn paw(&mut self, leg: u8, x: f32, z: f32) {
        let foot = PAW + leg;
        let cat = self.breed.0 == CAT;
        let width = if leg < 2 { 0.052 } else { 0.047 };
        let length = if cat { 0.925 } else { 1. };
        let breed = self.breed;
        // One folded surface from heel to toe and back along the sole.
        // Longitudinal position, height, width and separation of the digits.
        let profile = [
            [-0.016, 0.006, 0.74, 0.],
            [-0.037, 0.017, 0.72, 0.],
            [-0.043, 0.048, 0.66, 0.],
            [-0.032, 0.073, 0.51, 0.],
            [-0.012, 0.081, 0.49, 0.],
            [0.013, 0.074, 0.61, 0.],
            [0.034, 0.062, 0.90, 0.32],
            [0.060, 0.054, 0.99, 0.76],
            [0.078, 0.044, 1., 0.96],
            [0.086, 0.026, 1., 1.],
            [0.075, 0.009, 1., 0.83],
            [0.052, 0.005, 1., 0.45],
            [0.021, 0.006, 0.9, 0.],
            [-0.016, 0.006, 0.74, 0.],
        ];
        // Sample the centres and grooves of all four digits at both distances.
        let grid = if self.detail { [22, 32] } else { [22, 16] };
        self.patch(foot, grid, |t, u| {
            let [along, up, breadth, split] = spline(&profile, t);
            let side = 2. * u - 1.;
            let taper = (1. - side.powi(4)).sqrt();
            let slit = ease(0.84, 0., (TAU * side).sin().abs()) * split.clamp(0., 1.);
            let lobe = 0.011 * slit + 0.007 * side.powi(2) * split;
            let forward = 0.018 + (along - 0.018 - lobe) * taper;
            let raised = up - 0.009 * slit * ease(0.02, 0.048, up);
            let round = if raised < 0.032 {
                (1. - side.powi(8)).sqrt()
            } else {
                taper
            };
            let y = 0.032 + (raised - 0.032) * round;
            let across = side * (1. + (breadth - 1.) * taper);
            let p = glam::vec3(x + length * forward, y, z + width * across);
            let tinting = (0.45 + 0.55 * ease(0., 0.052, y)) * (1. - 0.32 * slit);
            (p.to_array(), tint(breed.skin_color(p, 1.), tinting))
        });
        if !self.detail {
            return;
        }
        let pad = if cat { 0x874f49 } else { 0x372822 };
        self.oval(
            foot,
            [x - 0.006, 0.009, z],
            [0.029, 0.009, width * 0.65],
            pad,
        );
        for side in [-0.75f32, -0.25, 0.25, 0.75] {
            let outer = side.abs() > 0.5;
            let knuckle = x + length * if outer { 0.043 } else { 0.052 };
            let lateral = z + width * side * 0.888;
            self.oval(
                foot,
                [knuckle, 0.009, lateral],
                [0.017, 0.009, width * 0.187],
                pad,
            );
            if !cat {
                // Only the dog's claws are exposed at rest.
                self.line(
                    foot,
                    &[
                        [knuckle + 0.021, 0.024, lateral, 0.0041],
                        [knuckle + 0.032, 0.017, lateral + side * 0.002, 0.0034],
                        [knuckle + 0.036, 0.009, lateral + side * 0.003, 0.0005],
                    ],
                    0x493932,
                );
            }
        }
    }

    pub(super) fn hoof(&mut self, leg: u8, x: f32, z: f32) {
        // The sole, outer wall and hairline have different profiles. The
        // cleft opens at the toe and closes under the weight of the heel.
        let coronet = rgb(0x392922);
        for side in [-1., 1.] {
            self.patch(PAW + leg, [15, 16], |t, u| {
                let (s, c) = (u * TAU).sin_cos();
                let edge = ease(0., 0.074, t) * ease(1., 0.79, t);
                let crown = ease(0.64, 0.95, t);
                let heel = ease(-0.06, -1., c);
                let toe = 0.012 - 0.023 * t + c * edge * (0.055 - 0.021 * t);
                let extent = (0.0225 - 0.005 * t) * (1. - 0.17 * c.abs());
                let split = edge * (0.020 + 0.097 * toe) * (1. - 0.23 * crown);
                let wall = s * extent * edge;
                let p = [
                    x + toe,
                    0.078 * t + 0.009 * heel * edge - 0.006 * crown * heel,
                    z + wall + side * split,
                ];
                let base = mix(rgb(0x241b19), rgb(0x796049), ease(0., 0.93, t));
                let horn = mix(base, coronet, crown);
                let shadow = 0.47 + 0.53 * ease(-0.014, 0.01, wall * side);
                (p, tint(horn, shadow * (0.7 + 0.3 * ease(0.1, 0.36, t))))
            });
            if self.detail {
                let [_, _, hock, pad] = self.breed.leg(leg >= 2);
                let root = x + (hock[0] - pad[0]) * 0.45;
                // Grow the dewclaw from the back of each pastern.
                self.sweep(
                    LEG + leg,
                    [7, 7],
                    &[
                        [root - 0.016, 0.12, z + side * 0.014, 0.008],
                        [root - 0.026, 0.111, z + side * 0.014, 0.0112],
                        [root - 0.031, 0.102, z + side * 0.015, 0.008],
                        [root - 0.036, 0.093, z + side * 0.016, 0.0005],
                    ],
                    0.86,
                    |t, _| (tint(coronet, 1.46 - 0.85 * t), 1.),
                );
            }
        }
    }
}
