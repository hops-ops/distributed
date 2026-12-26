//! Trunk, legs and tail. The coat pattern is continuous in bind space so
//! the same saddle or tabby stripe stays on the skin through a stride.
use super::mesh::*;
use super::*;
use std::f32::consts::{PI, TAU};

impl Breed {
    fn coat(self, [x, y, z]: Point) -> Color {
        let grain =
            0.008 * (83. * x + 14. * y + 32. * z).sin() + 0.004 * (147. * z + 88. * y).cos();
        let flank = z.abs();
        let y = y + grain;
        let (back, underside) = match self.0 {
            DOG => {
                let tan = mix(rgb(0xa45529), rgb(0xd8914a), ease(0.6, 0.37, y));
                let edge = y - 0.45 - 0.055 * (x * 13. + 1.35).sin() - 0.10 * ease(0.07, 0.24, x);
                let saddle = mix(rgb(0x241e21), rgb(0x524540), ease(0.51, 0.67, y));
                let back = mix(tan, saddle, ease(-0.036, 0.028, edge));
                let cream = ease(0.4, 0.35, y).max(ease(0.329, 0.398, x - flank * 0.36));
                (mix(back, rgb(0xf1d3a0), cream), 0.32)
            }
            CAT => {
                let wave = 56. * x + 3.8 * (y * 11. + 1.).cos() + 13. * flank;
                let stripe = ease(0.3, 0.85, wave.sin()) * ease(0.27, 0.395, y);
                let ginger = mix(rgb(0xee9c49), rgb(0xd76e28), ease(0.29, 0.57, y));
                let mackerel = mix(ginger, rgb(0x863011), stripe * 0.86);
                let bib = ease(0.319, 0.254, y).max(ease(0.265, 0.354, x - 0.52 * flank));
                (mix(mackerel, rgb(0xffefd1), bib), 0.27)
            }
            _ => {
                let edge = x + 0.103 * (y * 13. - 0.65).sin() + 0.036 * (x * 14. + 9. * y).sin();
                let mantle = mix(rgb(0xf1dfba), rgb(0xa96f41), ease(-0.15, -0.09, edge));
                let cape = mix(mantle, rgb(0x493029), ease(0.051, 0.132, edge));
                let throat = ease(0.352, 0.425, x - flank * 0.32);
                let ridge = ease(0.58, 0.68, y) * ease(0.047, 0.004, flank);
                (
                    mix(mix(cape, rgb(0xede0bb), throat), rgb(0x302421), ridge),
                    0.33,
                )
            }
        };
        tint(back, 0.58 + 0.45 * ease(underside, underside + 0.23, y))
    }
}

impl Animal {
    pub(super) fn trunk(&mut self) {
        let breed = self.breed;
        let rings: &[[f32; 4]] = match breed.0 {
            DOG => &[
                [-0.403, 0.487, 0.021, 0.024],
                [-0.377, 0.477, 0.085, 0.084],
                [-0.313, 0.475, 0.135, 0.124],
                [-0.234, 0.481, 0.155, 0.141],
                [-0.142, 0.502, 0.14, 0.12],
                [-0.067, 0.495, 0.15, 0.125],
                [0.038, 0.474, 0.184, 0.152],
                [0.131, 0.46, 0.211, 0.163],
                [0.218, 0.464, 0.208, 0.159],
                [0.31, 0.456, 0.173, 0.136],
                [0.369, 0.452, 0.113, 0.106],
                [0.397, 0.464, 0.025, 0.032],
            ],
            CAT => &[
                [-0.385, 0.386, 0.022, 0.028],
                [-0.354, 0.396, 0.101, 0.094],
                [-0.272, 0.395, 0.151, 0.145],
                [-0.174, 0.404, 0.149, 0.133],
                [-0.088, 0.399, 0.136, 0.121],
                [0.051, 0.39, 0.149, 0.137],
                [0.141, 0.388, 0.169, 0.144],
                [0.238, 0.396, 0.149, 0.127],
                [0.312, 0.401, 0.119, 0.104],
                [0.361, 0.424, 0.032, 0.028],
            ],
            _ => &[
                [-0.4, 0.549, 0.038, 0.052],
                [-0.362, 0.529, 0.132, 0.112],
                [-0.263, 0.508, 0.185, 0.16],
                [-0.169, 0.472, 0.218, 0.178],
                [-0.048, 0.464, 0.222, 0.186],
                [0.08, 0.478, 0.209, 0.173],
                [0.185, 0.494, 0.209, 0.155],
                [0.268, 0.506, 0.207, 0.144],
                [0.328, 0.51, 0.165, 0.126],
                [0.382, 0.516, 0.055, 0.05],
            ],
        };
        self.loft(BODY, [60, 44], false, rings, |p, _, _| breed.coat(p));
        let neck: &[[f32; 4]] = match breed.0 {
            DOG => &[
                [0.37, 0.235, 0.116, 0.118],
                [0.454, 0.233, 0.17, 0.156],
                [0.53, 0.256, 0.169, 0.152],
                [0.601, 0.292, 0.156, 0.136],
                [0.68, 0.341, 0.129, 0.111],
                [0.733, 0.376, 0.112, 0.108],
                [0.771, 0.397, 0.079, 0.077],
            ],
            CAT => &[
                [0.31, 0.209, 0.094, 0.094],
                [0.398, 0.226, 0.15, 0.122],
                [0.452, 0.246, 0.14, 0.124],
                [0.514, 0.275, 0.124, 0.113],
                [0.573, 0.312, 0.116, 0.107],
                [0.64, 0.365, 0.09, 0.086],
            ],
            _ => &[
                [0.39, 0.224, 0.106, 0.091],
                [0.49, 0.254, 0.148, 0.13],
                [0.589, 0.277, 0.159, 0.136],
                [0.656, 0.309, 0.142, 0.124],
                [0.744, 0.356, 0.12, 0.104],
                [0.829, 0.406, 0.096, 0.088],
                [0.868, 0.439, 0.066, 0.064],
            ],
        };
        self.loft(NECK, [26, 36], true, neck, |p, _, _| breed.coat(p));
        self.collar(neck);
        if !self.detail {
            return;
        }
        // Grow short, tapered guard hairs out of the underlying surface.
        // Their roots follow the same pattern as the skin. Uneven lengths
        // along the shoulders break up the silhouette in raking light.
        let mut seed = 0x8a3d70c1u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.
        };
        for (part, keys, count) in [(BODY, rings, 2600), (NECK, neck, 1300)] {
            let vertical = part == NECK;
            for _ in 0..count {
                let t = 0.085 + rand() * 0.82;
                let angle = rand() * TAU;
                let length = (0.48 + 0.85 * rand())
                    * match breed.0 {
                        CAT => 0.018,
                        DOG => 0.029,
                        _ => 0.033,
                    };
                let width = 0.0011 + 0.0029 * rand();
                let shade = 0.72 + rand() * 0.51;
                let lean = (rand() - 0.5) * 0.029;
                let at = |along: f32, side: f32| {
                    let (s, c) = (angle + side + along * lean).sin_cos();
                    let [axis, center, r, w] =
                        spline(keys, t - along * length * if vertical { 2.4 } else { 1.3 });
                    let lift = -0.0014 + length * (0.39 * along + 0.061 * (along * PI).sin());
                    let x = center + c * (r + lift);
                    let z = s * (w + lift);
                    if vertical {
                        [x, axis, z]
                    } else {
                        [axis, x, z]
                    }
                };
                let color = tint(breed.coat(at(0., 0.)), shade);
                self.patch(part, [2, 1], |u, v| {
                    let p = at(u, (v - 0.5) * (1. - u * u) * width * 7.);
                    (p, tint(color, 0.83 + u * 0.42))
                });
            }
        }
    }

    pub(super) fn legs(&mut self) {
        let breed = self.breed;
        for i in 0..4 {
            let hind = i >= 2;
            let side = if i % 2 == 0 { 1. } else { -1. };
            let joint = LEG + i;
            let foot = PAW + i;
            let [hip, knee, hock, pad] = breed.leg(hind);
            let hoof = breed.0 == GOAT;
            let z = side
                * match breed.0 {
                    CAT => 0.086,
                    GOAT => 0.109,
                    _ => 0.102,
                };
            let f = match breed.0 {
                CAT => 0.91,
                GOAT => 0.86,
                _ => 1.,
            };
            // Calf and gaskin fill out the *inside* of the bend. Keep
            // the bony carpus and hock distinctive, with a much straighter
            // line from them to the ground than from the shoulder.
            let thigh = if hind { 0.129 } else { 0.101 };
            let muscle = if hind { 1.2 } else { 1. };
            let shin = |u: f32, r: f32, w: f32| {
                [
                    hock[1] + (knee[1] - hock[1]) * u,
                    hock[0] + (knee[0] - hock[0]) * u,
                    r * f,
                    w * f,
                ]
            };
            let rings = [
                [pad[1] - 0.012, pad[0], 0.033 * f, 0.031 * f],
                [
                    pad[1] + 0.025,
                    0.46 * pad[0] + 0.54 * hock[0],
                    0.034 * f,
                    0.032 * f,
                ],
                [
                    hock[1] - 0.019,
                    0.1 * pad[0] + 0.9 * hock[0],
                    0.032 * f,
                    0.03 * f,
                ],
                shin(0.045, 0.037, 0.036),
                shin(0.21, 0.037, 0.033),
                shin(0.48, 0.04 * muscle, 0.035),
                shin(0.78, 0.048 * muscle, 0.04),
                shin(0.95, 0.061 * muscle, 0.05),
                [
                    knee[1] + 0.033,
                    knee[0] * 0.78 + hip[0] * 0.22,
                    thigh * 0.79,
                    0.058,
                ],
                [
                    knee[1] + 0.079,
                    knee[0] * 0.45 + hip[0] * 0.55,
                    thigh * 0.96,
                    thigh * 0.63,
                ],
                [hip[1] - 0.025, hip[0], thigh, thigh * 0.71],
                [hip[1] + 0.038, hip[0] - 0.009, thigh * 0.83, thigh * 0.62],
                [hip[1] + 0.079, hip[0] - 0.011, thigh * 0.48, thigh * 0.40],
                [hip[1] + 0.103, hip[0] - 0.016, thigh * 0.15, thigh * 0.14],
            ];
            self.patch(joint, [29, 18], |t, u| {
                let [y, x, r, w] = spline(&rings, t);
                let (s, c) = (u * TAU).sin_cos();
                let p = [x - r * c, y, z + s * w - side * 0.023 * ease(0.79, 1., t)];
                let y = y + 0.009 * s;
                let fur = match breed.0 {
                    DOG => mix(rgb(0xe9bc80), rgb(0xb66d38), ease(0.123, 0.34, y)),
                    CAT => {
                        let sock = ease(0.14, 0.096, y);
                        let bars = ease(0.023, 0.005, (y - 0.245).abs()).max(ease(
                            0.02,
                            0.006,
                            (y - 0.176).abs(),
                        ));
                        mix(mix(rgb(0xee9549), rgb(0xa34917), bars), rgb(0xffedd1), sock)
                    }
                    _ => {
                        let boot =
                            ease(0.19, 0.125, y).max(ease(0.061, 0.024, (y - knee[1]).abs()));
                        mix(rgb(0xf8ecd4), rgb(0x372824), boot)
                    }
                };
                let color = mix(fur, breed.coat(p), ease(0.52, 0.79, t));
                (
                    p,
                    tint(
                        color,
                        (0.68 + 0.31 * s * side) * (0.64 + 0.36 * ease(0.05, 0.217, y)),
                    ),
                )
            });
            let x = pad[0];
            if hoof {
                // Cloven hoof, two outward-splayed toes with a dark cleft.
                for d in [-1., 1.] {
                    self.angled(
                        foot,
                        [x + 0.011, 0.04, z + d * 0.022],
                        [0.057, 0.04, 0.0215],
                        [d * 0.087, -0.095],
                        0x312b27,
                    );
                    if self.detail {
                        self.angled(
                            foot,
                            [x + 0.043, 0.033, z + d * 0.024],
                            [0.027, 0.025, 0.021],
                            [d * 0.11, -0.17],
                            0x4e4236,
                        );
                        self.oval(
                            joint,
                            [x - 0.044, 0.108, z + d * 0.018],
                            [0.012, 0.017, 0.01],
                            0x40352b,
                        );
                    }
                }
            } else {
                let color = if breed.0 == CAT { 0xd8bfa0 } else { 0xb38556 };
                self.oval(foot, [x, 0.042, z], [0.058, 0.042, 0.05], color);
                for toe in -1..=1 {
                    let d = toe as f32;
                    let front = x + 0.041 - d.abs() * 0.009;
                    self.angled(
                        foot,
                        [front, 0.028, z + d * 0.029],
                        [0.037, 0.028, 0.023],
                        [d * 0.14, 0.],
                        color,
                    );
                    if self.detail && breed.0 == DOG {
                        self.angled(
                            foot,
                            [front + 0.035, 0.014, z + d * 0.031],
                            [0.013, 0.008, 0.006],
                            [d * 0.14, -0.18],
                            0x3d2e25,
                        );
                    }
                }
            }
        }
    }

    pub(super) fn tail(&mut self) {
        let breed = self.breed;
        let keys: &[[f32; 4]] = match breed.0 {
            DOG => &[
                [-0.323, 0.541, 0., 0.041],
                [-0.433, 0.502, 0., 0.062],
                [-0.519, 0.386, 0.013, 0.071],
                [-0.596, 0.28, 0.029, 0.063],
                [-0.686, 0.218, 0.051, 0.052],
                [-0.779, 0.198, 0.065, 0.033],
                [-0.863, 0.237, 0.07, 0.002],
            ],
            CAT => &[
                [-0.307, 0.443, 0., 0.032],
                [-0.433, 0.494, 0.005, 0.041],
                [-0.51, 0.623, 0.018, 0.038],
                [-0.55, 0.777, 0.047, 0.033],
                [-0.61, 0.903, 0.078, 0.032],
                [-0.704, 0.966, 0.123, 0.031],
                [-0.785, 0.944, 0.147, 0.024],
                [-0.822, 0.892, 0.144, 0.008],
                [-0.825, 0.881, 0.142, 0.001],
            ],
            _ => &[
                [-0.345, 0.577, 0., 0.039],
                [-0.415, 0.603, 0.003, 0.049],
                [-0.481, 0.674, 0.007, 0.044],
                [-0.532, 0.706, 0.01, 0.005],
            ],
        };
        self.sweep(TAIL, [52, 20], keys, 0.86, |t, u| {
            let edge = (u * TAU).cos();
            let color = match breed.0 {
                DOG => mix(rgb(0x372b29), rgb(0xe7b479), ease(-0.22, 0.38, edge)),
                CAT => {
                    let ring = ease(0.08, 0.55, (51. * t).sin()).max(ease(0.76, 0.8, t));
                    mix(rgb(0xf09844), rgb(0x8f3716), ring)
                }
                _ => mix(rgb(0x493027), rgb(0xffedce), ease(-0.55, 0.2, edge)),
            };
            (
                tint(color, 0.87 + 0.13 * t),
                1. + 0.034 * (u * 15. * TAU + 1.8 * t).sin(),
            )
        });
    }

    fn collar(&mut self, neck: &[[f32; 4]]) {
        let (t, leather) = match self.breed.0 {
            DOG => (0.552, 0x236277),
            CAT => (0.652, 0xac3023),
            _ => (0.56, 0x486037),
        };
        let fit = |height: f32, angle: f32, extra: f32| {
            let (s, c) = angle.sin_cos();
            let [y, x, r, w] = spline(neck, t - 0.082 * c + height * 2.1);
            let lift = 0.006 + extra;
            [x + c * (r + lift), y, (w + lift) * s]
        };
        let width = if self.breed.0 == CAT { 0.019 } else { 0.024 };
        let ink = rgb(leather);
        self.patch(COLLAR, [8, 44], |t, u| {
            let ledge = ease(0.5, 0.28, (t - 0.5).abs());
            (
                fit((t * 2. - 1.) * width, u * TAU, 0.008 * ledge),
                tint(ink, 0.36 + 0.84 * ledge),
            )
        });
        for d in [-1., 1.] {
            self.patch(BRASS, [5, 40], |t, u| {
                let (a, b) = (t * TAU).sin_cos();
                (
                    fit(d * width + 0.0032 * b, u * TAU, 0.005 + 0.003 * a),
                    rgb(0xd3a252),
                )
            });
        }
        if self.detail {
            for i in 0..16 {
                let a = i as f32 * TAU / 16.;
                self.oval(BRASS, fit(0., a, 0.009), [0.0053; 3], 0xf1c36a);
            }
        }
        let [cx, cy, _] = fit(-width, 0., 0.01);
        let reach = if self.breed.0 == CAT { 0.018 } else { 0.028 };
        self.oval(BRASS, [cx, cy - 0.014, 0.], [0.009, 0.019, 0.01], 0xdeb76d);
        if self.breed.0 == GOAT {
            self.angled(
                BRASS,
                [cx + 0.005, cy - 0.047, 0.],
                [0.036, 0.042, 0.043],
                [0., 0.17],
                0xd89d42,
            );
            self.oval(BRASS, [cx, cy - 0.084, 0.], [0.043, 0.008, 0.047], 0x91612e);
        }
        self.oval(
            BRASS,
            [cx + 0.008, cy - 0.047, 0.],
            [0.012, reach * 1.21, reach],
            0xe7b758,
        );
        self.oval(
            TAG,
            [cx + 0.017, cy - 0.047, 0.],
            [0.009, reach * 0.79, reach * 0.72],
            0x61d7de,
        );
    }
}
