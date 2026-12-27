//! Load-bearing digits and pads move as one foot, independently of the
//! bending carpus above it. Coordinates are in the rest pose, in metres.
use super::mesh::*;
use super::*;
use std::f32::consts::{PI, TAU};

impl Animal {
    pub(super) fn paw(&mut self, leg: u8, x: f32, z: f32) {
        let foot = PAW + leg;
        let cat = self.breed.0 == CAT;
        let half = if leg < 2 { 1. } else { 0.91 };
        let shade = rgb(if cat { 0xffe5c1 } else { 0xe6af73 });
        let pad = if cat { 0x874f49 } else { 0x372822 };
        // Taper into the metacarpus, with more volume over the central pad.
        self.patch(foot, [12, 18], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let (v, r) = (PI * (t - 0.5)).sin_cos();
            let up = r * c;
            let p = [
                x + 0.05 * v - 0.008 * up,
                0.043 + 0.041 * up - 0.008 * v,
                z + 0.046 * s * r * half,
            ];
            (p, tint(shade, 0.29 + 0.5 * ease(0.007, 0.093, p[1])))
        });
        if self.detail {
            self.oval(
                foot,
                [x - 0.009, 0.011, z],
                [0.034, 0.011, 0.038 * half],
                pad,
            );
        }
        // Digits III and IV extend past the outer two. Their small
        // divergence opens a groove only at the front of the paw.
        for d in [-1.5f32, -0.5, 0.5, 1.5] {
            let outer = d.abs() - 0.5;
            let reach = x + 0.047 - 0.015 * outer;
            let lateral = z + 0.024 * d * half;
            let length = if cat { 0.036 } else { 0.039 };
            let h = 0.027 - 0.004 * outer;
            self.patch(foot, [10, 12], |t, u| {
                let (v, r) = (PI * (t - 0.5)).sin_cos();
                let (s, c) = (TAU * u).sin_cos();
                let toe = v * length;
                let p = [
                    reach + toe - 0.002 * r * c,
                    0.004 + h * (1. + c * r) - 0.003 * v,
                    lateral + half * (0.017 * r * s + toe * d * 0.103),
                ];
                let part = 0.36 + 0.51 * ease(0.006, 0.055, p[1]);
                let seam = 1. - 0.29 * ease(0.48, 1., s.abs());
                (p, tint(shade, part * seam))
            });
            if self.detail {
                self.oval(
                    foot,
                    [reach + 0.007, 0.009, lateral],
                    [0.019, 0.009, 0.012 * half],
                    pad,
                );
                if !cat {
                    // Only the dog's claws are exposed at rest.
                    self.line(
                        foot,
                        &[
                            [reach + 0.028, 0.021, lateral + d * 0.003, 0.006],
                            [reach + 0.04, 0.017, lateral + d * 0.004, 0.0046],
                            [reach + 0.049, 0.009, lateral + d * 0.005, 0.0006],
                        ],
                        0x46342b,
                    );
                }
            }
        }
    }

    pub(super) fn hoof(&mut self, leg: u8, x: f32, z: f32) {
        // Paired walls taper to the coronet. The sole is flat and the
        // tips split outward. A smaller pair of dewclaws sits on the fetlock.
        for side in [-1., 1.] {
            self.patch(PAW + leg, [14, 16], |t, u| {
                let (s, c) = (u * TAU).sin_cos();
                let edge = ease(0., 0.087, t) * ease(1., 0.84, t);
                let front = c.signum() * c.abs().powf(0.78);
                let toe = (0.012 - 0.025 * t) + 0.056 * front * edge * (1. - 0.32 * t);
                let breadth = 0.020 * s * edge * (1. - 0.18 * t);
                let p = [
                    x + toe,
                    0.082 * t + 0.009 * ease(0.0, -0.041, toe) * edge,
                    z + breadth + side * (0.020 + toe * 0.103),
                ];
                let growth =
                    0.87 + 0.09 * (t * 21. + c * 0.73).sin() + 0.04 * (u * TAU * 7. + t).cos();
                let wall = mix(rgb(0x332722), rgb(0x695344), ease(0.21, 0.93, t));
                let horn = mix(rgb(0x1a171a), wall, ease(0.03, 0.22, t));
                (
                    p,
                    tint(
                        horn,
                        growth * (0.61 + 0.39 * ease(-0.013, 0.016, breadth * side)),
                    ),
                )
            });
            if self.detail {
                self.oval(
                    LEG + leg,
                    [x - 0.041, 0.111, z + side * 0.018],
                    [0.011, 0.016, 0.01],
                    0x41372e,
                );
            }
        }
    }
}
