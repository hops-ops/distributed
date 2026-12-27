//! Each head is built outward from a series of skull and muzzle sections.
//! Lids, eyes and highlights use the same blink centre, including the
//! goat's horizontal pupils. The muzzle and jaw articulate independently.
use super::mesh::*;
use super::*;
use std::f32::consts::{PI, TAU};

impl Breed {
    fn mask(self, [x, y, z]: Point) -> Color {
        let z = z.abs();
        let fur = 0.004 * (x * 137. - z * 108.).cos() + 0.004 * (y * 127. + z * 67.).sin();
        let y = y + fur;
        match self.0 {
            DOG => {
                let base = mix(rgb(0xb76a35), rgb(0xe6ac68), ease(0.745, 0.665, y));
                let cap = ease(0.725, 0.801, y - 0.91 * z + 0.28 * (0.483 - x));
                let mask = ease(0.423, 0.508, x + 0.04 * ease(0.745, 0.70, y));
                let cream = ease(0.711, 0.638, y) * ease(0.517, 0.43, x);
                let face = mix(base, rgb(0xefd5ac), cream);
                let bark = mix(rgb(0x15151a), rgb(0x423431), ease(0.65, 0.78, y));
                let brow = ease(1.05, 0.51, ((x - 0.477) / 0.021).hypot((y - 0.785) / 0.014))
                    * ease(0.05, 0.076, z);
                mix(mix(face, bark, mask.max(cap)), rgb(0xc08347), brow)
            }
            CAT => {
                let ginger = mix(rgb(0xe67a23), rgb(0xf3ae58), ease(0.73, 0.61, y));
                // The tabby M narrows towards the eyes and forks at the brow.
                let arc = 0.672 + z * 0.55 - 1.53 * (z - 0.042).abs();
                let bar = ease(0.024, 0.004, (y - arc).abs()) * ease(0.444, 0.488, x);
                let stripe =
                    ease(0.19, 0.8, (z * 161. + x * 17. - y * 15.).sin()) * ease(0.65, 0.716, y);
                let cheek = ease(0.017, 0.003, (y - 0.586 - (x - 0.43) * 0.64).abs())
                    * ease(0.064, 0.102, z);
                let base = mix(ginger, rgb(0x8d371b), bar.max(stripe).max(cheek));
                let blaze = ease(0.069, 0.005, z) * ease(0.67, 0.58, y);
                mix(base, rgb(0xffe6bd), blaze.max(ease(0.572, 0.524, y)))
            }
            _ => {
                let base = mix(rgb(0x553427), rgb(0x9b643e), ease(0.706, 0.936, y));
                let blaze = ease(0.047, 0.023, z + 0.006 * (67. * x).sin()) * ease(0.383, 0.47, x);
                let ribbon =
                    ease(0.029, 0.012, (x + 0.69 * y - 1.036).abs()) * ease(0.069, 0.09, z);
                let muzzle = ease(0.589, 0.621, x);
                mix(
                    mix(base, rgb(0x2a2120), muzzle),
                    rgb(0xf1dfb9),
                    blaze.max(ribbon).max(ease(0.67, 0.627, y)),
                )
            }
        }
    }
}

impl Animal {
    pub(super) fn head(&mut self) {
        let breed = self.breed;
        let skull: &[[f32; 4]] = match breed.0 {
            DOG => &[
                [0.267, 0.733, 0.029, 0.04],
                [0.302, 0.739, 0.088, 0.092],
                [0.357, 0.74, 0.124, 0.124],
                [0.409, 0.736, 0.134, 0.127],
                [0.456, 0.732, 0.121, 0.114],
                [0.492, 0.714, 0.096, 0.096],
                [0.527, 0.692, 0.066, 0.077],
                [0.562, 0.694, 0.055, 0.067],
                [0.611, 0.694, 0.049, 0.056],
                [0.642, 0.694, 0.028, 0.041],
            ],
            CAT => &[
                [0.228, 0.61, 0.025, 0.024],
                [0.266, 0.616, 0.084, 0.084],
                [0.328, 0.617, 0.126, 0.126],
                [0.394, 0.611, 0.138, 0.142],
                [0.439, 0.604, 0.13, 0.134],
                [0.481, 0.595, 0.109, 0.108],
                [0.511, 0.588, 0.078, 0.081],
                [0.54, 0.579, 0.042, 0.054],
                [0.558, 0.578, 0.022, 0.039],
            ],
            _ => &[
                [0.311, 0.814, 0.028, 0.038],
                [0.353, 0.83, 0.076, 0.085],
                [0.403, 0.837, 0.114, 0.114],
                [0.467, 0.816, 0.124, 0.117],
                [0.505, 0.798, 0.108, 0.105],
                [0.556, 0.746, 0.088, 0.081],
                [0.595, 0.713, 0.071, 0.073],
                [0.632, 0.696, 0.058, 0.065],
                [0.654, 0.702, 0.029, 0.043],
            ],
        };
        self.loft(HEAD, [44, 40], false, skull, |p, _, _| breed.mask(p));
        if self.detail {
            self.ruff(skull);
        }
        self.muzzle();
        for d in [-1., 1.] {
            self.eye(d, skull);
            if breed.0 == GOAT {
                self.horn(d);
                self.goat_ear(d);
            } else {
                self.ear(d);
            }
        }
    }

    // Cheek and nape hairs sweep backwards from the temple. End the
    // groom before the eye so the cornea stays clear at every head angle.
    fn ruff(&mut self, skull: &[[f32; 4]]) {
        let breed = self.breed;
        let span = match breed.0 {
            DOG => 0.505,
            CAT => 0.58,
            _ => 0.477,
        };
        let mut seed = 0x581fa821_u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.
        };
        for _ in 0..1280 {
            let t = 0.081 + rand() * (span - 0.081);
            let angle = TAU * rand();
            let length = (0.66 + 0.68 * rand()) * if breed.0 == DOG { 0.025 } else { 0.017 };
            let width = 0.013 + 0.026 * rand();
            let lean = 0.09 * (rand() - 0.5);
            let point = |u: f32, off: f32| {
                let (s, c) = (angle + off + u * lean).sin_cos();
                let [x, y, r, w] = spline(skull, (t - length * 2.2 * u).max(0.));
                let lift = -0.001 + length * (0.43 * u + 0.17 * (u * PI).sin());
                [x - 0.006 * u, y + (r + lift) * c, (w + lift) * s]
            };
            let ink = tint(breed.mask(point(0., 0.)), 0.62 + 0.62 * rand());
            self.patch(HEAD, [2, 1], |u, v| {
                let pos = point(u, (v - 0.5) * width * (1. - u * u));
                (pos, tint(ink, 0.78 + u * 0.55))
            });
        }
    }

    fn eye(&mut self, side: f32, skull: &[[f32; 4]]) {
        let breed = self.breed;
        let (x, y, half_width, height, iris) = match breed.0 {
            DOG => (0.495, 0.754, 0.0205, 0.0159, 0x81411b),
            CAT => (0.508, 0.621, 0.021, 0.019, 0x9abd61),
            _ => (0.502, 0.842, 0.023, 0.0128, 0xc89843),
        };
        // Measure the skin at the two canthi and across every ring of the
        // eye. A thin convex cornea sits flush at the corners of the socket.
        let cat = breed.0 == CAT;
        let arch = |u: f32| (1. - u * u).max(0.).powf(if cat { 0.91 } else { 0.78 });
        let surface = |u: f32, v: f32| {
            let arc = arch(u);
            let px = x - half_width * (u + if cat { 0.21 * v * arc } else { 0. });

            let py = y + height * (v * arc + 0.127 * u);
            let [_, center, depth, breadth] = section(skull, px);
            let extent = (1. - ((py - center) / depth).powi(2)).max(0.).sqrt();
            let bulge = (1. - v * v).max(0.) * arc;
            let raise = 0.0017 + 0.0055 * bulge;
            [
                px + raise * 0.68,
                py,
                (extent * breadth + raise * 0.84) * side,
            ]
        };
        let dark = rgb(0x0e0c0d);
        let color = rgb(iris);
        self.patch(EYE, [24, 32], |t, u| {
            let (a, b) = (u * 2. - 1., t * 2. - 1.);
            let p = surface(a, b);
            // Both eyes favour the front, including on a head turn.
            let ahead = if breed.0 == GOAT { 0.08 } else { 0.223 };
            let x = (a + ahead) * if breed.0 == GOAT { 1.59 } else { 1.22 };
            let y = b * arch(a);
            let radius = x.hypot(y);
            let (pw, ph) = match breed.0 {
                CAT => (0.34, 0.92),
                GOAT => (1.07, 0.205),
                _ => (0.68, 0.77),
            };
            let pupil = ease(1., 0.84, (x / pw).hypot(y / ph));
            let ring = ease(1.08, 0.89, radius) * ease(1., 0.78, b.abs());
            let rays = (y.atan2(x) * 19.).sin() * 0.11;
            let ink = tint(color, (0.91 - 0.62 * y + rays) * (0.76 + 0.44 * radius));
            (p, mix(dark, ink, ring * (1. - pupil)))
        });
        // The lids are part of the skull. The cornea and both catchlights
        // fold to the dark seam when the animal blinks.
        for d in [-1., 1.] {
            let pigment = if d > 0. { 0x241813 } else { 0x492f24 };
            let points: [[f32; 4]; 9] = std::array::from_fn(|i| {
                let a = i as f32 * 0.25 - 1.;
                let [x, y, z] = surface(a, d);
                [x, y, z, 0.0008 + 0.0013 * (1. - a * a)]
            });
            self.sweep(HEAD, [21, 6], &points, 0.84, |_, _| (rgb(pigment), 1.));
        }
        let [a, b, c] = surface(-0.27, 0.39);
        self.oval(
            GLINT,
            [a + 0.001, b, c + side * 0.001],
            [height * 0.139; 3],
            0xe5f3fc,
        );
        if self.detail {
            let [a, b, c] = surface(0.28, -0.39);
            self.oval(
                GLINT,
                [a + 0.001, b, c + side * 0.001],
                [height * 0.056; 3],
                0xffd4a5,
            );
        }
    }

    fn ear(&mut self, side: f32) {
        let dog = self.breed.0 == DOG;
        let (base, height, width) = if dog {
            ([0.376, 0.802, 0.074], 0.173, 0.068)
        } else {
            ([0.349, 0.679, 0.085], 0.156, 0.081)
        };
        let (outer, inner, rim) = if dog {
            (0x3d2c28, 0x84534e, 0xd5a364)
        } else {
            (0xc46825, 0xcf7965, 0xffdfa5)
        };
        let pinna = |t: f32, u: f32| {
            let (s, c) = (u * TAU).sin_cos();
            let w = width * (1. - t).powf(0.68) * (0.96 + 0.15 * (t * PI).sin());
            let recess = ease(0.18, 0.53, c) * ease(0.02, 0.26, t) * ease(0.97, 0.80, t);
            let x = base[0] + (1. - t) * 0.016 - t * 0.023 - side * s * w * 0.36
                + w * (0.57 * c - 0.39 * recess);
            let z = side * (base[2] + 0.061 * t + 0.018 * t * t) + s * w;
            let lip = ease(0.15, 0.6, c) * (1. - recess);
            let ink = mix(mix(rgb(outer), rgb(rim), lip), rgb(inner), recess);
            let depth = 1. - 0.37 * recess * ease(0.8, 0.14, t);
            (
                [x, base[1] + height * t, z],
                tint(ink, (0.63 + 0.5 * t) * depth),
            )
        };
        self.patch(EAR, [24, 32], pinna);
        if self.detail {
            for i in 0..110 {
                let k = i as f32;
                let t = 0.12 + 0.72 * (k * 0.61803).fract();
                let edge = if i % 2 == 0 { 1. } else { -1. };
                let u = edge * (0.138 + 0.046 * (2.139 * k).sin());
                let (p, _) = pinna(t, u);
                let ink = mix(rgb(rim), rgb(outer), 0.33 + 0.28 * (k * 2.14).sin());
                self.patch(EAR, [1, 1], |along, d| {
                    let rise = along * (0.016 + 0.01 * (2.57 * k).sin());
                    (
                        [
                            p[0] + 0.009 * along,
                            p[1] + rise + (d - 0.5) * 0.003 * (1. - along),
                            p[2] - edge * (0.017 + 0.008 * (1.19 * k).sin()) * along,
                        ],
                        ink,
                    )
                });
            }
        }
    }

    fn horn(&mut self, side: f32) {
        let path = [
            [0.421, 0.899, 0.064 * side, 0.046],
            [0.399, 0.978, 0.082 * side, 0.047],
            [0.367, 1.047, 0.1 * side, 0.042],
            [0.308, 1.097, 0.126 * side, 0.035],
            [0.232, 1.121, 0.154 * side, 0.027],
            [0.148, 1.115, 0.177 * side, 0.019],
            [0.077, 1.093, 0.187 * side, 0.009],
            [0.03, 1.072, 0.184 * side, 0.0004],
        ];
        self.sweep(HORN, [72, 16], &path, 0.86, |t, u| {
            let band = (t * TAU * 14. + 0.6 * (u * TAU).sin()).cos();
            let crest = ease(-0.15, 0.93, band) * ease(0.87, 0.34, t);
            let bone = mix(rgb(0x49352a), rgb(0xdab988), ease(0., 0.75, t));
            (tint(bone, 0.81 + 0.51 * crest), 1. + 0.124 * crest)
        });
    }

    fn goat_ear(&mut self, side: f32) {
        self.patch(EAR, [15, 24], |t, u| {
            let (s, c) = (TAU * u).sin_cos();
            let r = 0.051 * (t * PI).sin().max(0.).powf(0.65);
            let inside = ease(0.24, 0.62, c) * ease(0.05, 0.29, t) * ease(0.96, 0.74, t);
            let pos = [
                0.393 - 0.078 * t + r * (0.42 * c - 0.37 * inside),
                0.838 + 0.025 * t + 0.031 * (PI * t).sin() + r * s,
                side * (0.074 + 0.205 * t),
            ];
            let ink = mix(rgb(0x6a402e), rgb(0xe9c797), ease(0.0, 0.33, c));
            (pos, mix(ink, rgb(0xa95f50), inside))
        });
    }

    // The nose leather widens at the top, with an inset pair of nares.
    // Model the slit and the rim in the surface so both the shadow and
    // the sky reflection follow the recess from a grazing angle.
    fn nose(&mut self) {
        let (center, radius, pigment) = match self.breed.0 {
            DOG => ([0.64, 0.703, 0.], [0.032, 0.031, 0.044], 0x292427),
            CAT => ([0.559, 0.587, 0.], [0.015, 0.0135, 0.023], 0xc27a70),
            _ => ([0.645, 0.707, 0.], [0.019, 0.024, 0.051], 0x4b3832),
        };
        let cat = self.breed.0 == CAT;
        let goat = self.breed.0 == GOAT;
        let ink = rgb(pigment);
        let inside = rgb(if cat { 0x411c1f } else { 0x080609 });
        let steps = if self.detail { [32, 64] } else { [19, 40] };
        self.patch(NOSE, steps, |t, u| {
            let (s, c) = ((u - 0.5) * TAU).sin_cos();
            let (height, breadth) = (PI * (t - 0.5)).sin_cos();
            let cheek = breadth.max(0.).powf(if cat { 0.65 } else { 0.86 });
            let z = s * cheek * (0.89 + if cat { 0.43 * height } else { 0.2 * height });
            let outer = z.abs();
            let y = height + 0.125 * s * s * cheek;
            let h = y - 0.075 - 0.37 * (outer - 0.52);
            let q = (outer - 0.53) / if goat { 0.154 } else { 0.205 };
            let d = q.hypot((h + 0.10 * q * q) / if goat { 0.35 } else { 0.263 });
            let slit = ease(0.49, 0.76, outer)
                * ease(0.13, 0.029, (h + 0.19 + (outer - 0.67) * 0.85).abs());
            let rim = ease(0.39, 0.05, (d - 1.18).abs());
            let cleft = ease(0.077, 0.013, outer) * ease(0.49, -0.55, y);
            let dark = ease(1.17, 0.72, d).max(slit).max(cleft * 0.56) * ease(0., 0.46, c);
            let x = c * cheek + 0.104 * y + 0.091 * rim - 0.235 * dark;
            let lift = 0.64 + 0.46 * ease(-0.7, 0.8, y) + 0.15 * rim;
            let p = [
                center[0] + radius[0] * x,
                center[1] + radius[1] * y,
                radius[2] * z,
            ];
            (p, mix(tint(ink, lift), inside, dark))
        });
    }

    fn muzzle(&mut self) {
        let breed = self.breed;
        let dog = breed.0 == DOG;
        let cat = breed.0 == CAT;
        self.nose();
        for side in [-1., 1.] {
            if dog {
                self.angled(
                    HEAD,
                    [0.573, 0.671, 0.033 * side],
                    [0.066, 0.033, 0.031],
                    [0., 0.018],
                    0x292224,
                );
                self.line(
                    HEAD,
                    &[
                        [0.505, 0.657, 0.071 * side, 0.002],
                        [0.548, 0.644, 0.063 * side, 0.006],
                        [0.611, 0.64, 0.045 * side, 0.006],
                        [0.639, 0.65, 0.009 * side, 0.003],
                    ],
                    0x120f12,
                );
            } else if cat {
                self.oval(
                    HEAD,
                    [0.523, 0.558, 0.038 * side],
                    [0.041, 0.031, 0.036],
                    0xffe5c5,
                );
                self.line(
                    HEAD,
                    &[
                        [0.563, 0.578, 0., 0.002],
                        [0.562, 0.556, 0., 0.002],
                        [0.551, 0.538, 0.031 * side, 0.002],
                        [0.54, 0.54, 0.047 * side, 0.001],
                    ],
                    0x582821,
                );
            } else {
                self.line(
                    HEAD,
                    &[
                        [0.546, 0.666, 0.061 * side, 0.002],
                        [0.604, 0.662, 0.054 * side, 0.004],
                        [0.64, 0.669, 0.034 * side, 0.004],
                        [0.655, 0.67, 0., 0.002],
                    ],
                    0x251a18,
                );
            }
            if self.detail && (dog || cat) {
                let ink = if cat { 0xffecd8 } else { 0x44372d };
                for i in 0..6 {
                    let k = i as f32 / 5.;
                    let (x, y, w, l) = if cat {
                        (0.544, 0.551, 0.062, 0.133)
                    } else {
                        (0.587, 0.665, 0.061, 0.048)
                    };
                    let sy = y + 0.016 * k;
                    let sx = x - 0.013 * (i % 2) as f32;
                    let reach = (if cat { 0.072 } else { 0.027 }) * (k - 0.58);
                    self.oval(HEAD, [sx, sy, w * side], [0.003; 3], 0x694a36);
                    self.line(
                        HAIR,
                        &[
                            [sx, sy, w * side, 0.0011],
                            [sx + 0.006, sy + reach * 0.7, (w + l * 0.55) * side, 0.0009],
                            [
                                sx - (if cat { 0.037 } else { 0.016 }),
                                sy + reach - 0.013,
                                (w + l) * side,
                                0.00016,
                            ],
                        ],
                        ink,
                    );
                }
            }
        }
        if dog {
            self.angled(
                JAW,
                [0.558, 0.634, 0.],
                [0.079, 0.024, 0.056],
                [0., -0.08],
                0x1e181a,
            );
            self.angled(
                JAW,
                [0.549, 0.617, 0.],
                [0.082, 0.023, 0.048],
                [0., -0.095],
                0x9c765e,
            );
            self.angled(
                JAW,
                [0.604, 0.641, 0.],
                [0.05, 0.01, 0.027],
                [0., -0.056],
                0xd87374,
            );
        } else if cat {
            self.oval(JAW, [0.508, 0.53, 0.], [0.047, 0.03, 0.045], 0xf7e2c6);
        } else {
            self.oval(JAW, [0.593, 0.652, 0.], [0.057, 0.027, 0.051], 0xb39373);
            for i in 0..11 {
                let a = i as f32 * 2.4;
                let x = 0.569 + 0.019 * a.cos();
                let z = 0.026 * a.sin();
                let len = 0.159 + 0.024 * (a * 1.7).sin();
                self.sweep(
                    JAW,
                    [10, 6],
                    &[
                        [x, 0.66, z, 0.017],
                        [x - 0.015, 0.61, z * 0.89, 0.019],
                        [x - 0.031, 0.56, z * 0.75, 0.014],
                        [x - 0.04, 0.65 - len, z * 1.14, 0.0005],
                    ],
                    0.87,
                    |t, _| (mix(rgb(0x3c2824), rgb(0x97643b), t * 0.76), 1.),
                );
            }
        }
    }
}
