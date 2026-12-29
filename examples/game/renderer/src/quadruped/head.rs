//! The skull, ear cups and articulated muzzle. Shape the brow and
//! socket in the same local frame as the eyes. Each station specifies
//! x, center height, vertical radius and half breadth in model space.
use super::mesh::*;
use super::*;
use std::f32::consts::{PI, TAU};

impl Breed {
    pub(super) fn mask(self, [x, y, z]: Point) -> Color {
        let z = z.abs();
        let fur = 0.0032 * (x * 137. - z * 108.).cos() + 0.003 * (y * 127. + z * 67.).sin();
        let y = y + fur;
        match self.0 {
            DOG => {
                let tan = mix(rgb(0x99552f), rgb(0xe2a567), ease(0.813, 0.70, y));
                let chin = ease(0.715, 0.646, y) * ease(0.537, 0.433, x);
                let sideburn = ease(0.097, 0.139, z) * ease(0.742, 0.691, y);
                let cheek = mix(tan, rgb(0xf6d7a2), chin.max(sideburn * 0.65));
                // Draw the blaze down the bridge. Let the rust of the
                // cheeks continue over the brow, below the dark cap.
                let cap = ease(0.734, 0.809, y - 0.47 * z + 0.22 * (0.481 - x));
                let bridge = ease(0.048, 0.012, z) * ease(0.39, 0.507, x);
                let muzzle = ease(0.476, 0.557, x - 0.14 * z + 0.071 * ease(0.749, 0.672, y));
                let eye = ease(1.62, 0.71, ((z - 0.067) / 0.035).hypot((y - 0.756) / 0.025))
                    * ease(0.415, 0.49, x);
                let ash = mix(rgb(0x211b20), rgb(0x473638), ease(0.679, 0.798, y));
                let mask = cap.max(bridge).max(muzzle).max(eye);
                let brow = ease(
                    1.3,
                    0.46,
                    ((z - 0.064) / 0.024).hypot((y - 0.813 + 0.28 * z) / 0.013),
                ) * ease(0.414, 0.47, x);
                let base = mix(cheek, ash, mask);
                let jowls = ease(0.688, 0.635, y) * ease(0.474, 0.542, x);
                let charcoal = mix(base, rgb(0x1c171b), jowls);
                mix(charcoal, rgb(0xe7ad68), brow * 0.96)
            }
            CAT => {
                let base = mix(rgb(0xca6929), rgb(0xf7b563), ease(0.73, 0.569, y));
                let crown = ease(0.644, 0.68, y) * ease(0.39, 0.47, x);
                let m = 0.658 + 0.81 * z - 1.47 * (z - 0.04).abs();
                let fork = ease(0.015, 0.003, (y - m).abs()) * ease(0.443, 0.491, x);
                let stripe = ease(0.02, 0.87, (z * 173. + y * 9. - x * 7.).cos()) * crown;
                let temple = 0.612 + 0.49 * (x - 0.437);
                let cheek = ease(0.014, 0.004, (y - temple).abs())
                    .max(ease(0.014, 0.004, (y - temple + 0.032).abs()) * 0.84)
                    * ease(0.081, 0.118, z);
                let tabby = mix(base, rgb(0x8a3618), fork.max(stripe).max(cheek) * 0.92);
                let white = ease(0.619, 0.554, y + z * 0.27);
                let peach = ease(0.047, 0.013, z) * ease(0.693, 0.606, y);
                let bib = ease(0.582, 0.503, y) * ease(0.103, 0.055, z);
                let cheek = mix(tabby, rgb(0xffd6a0), peach * 0.67);
                mix(cheek, rgb(0xffebce), white.max(bib))
            }
            _ => {
                let base = mix(rgb(0x4c3023), rgb(0x9e6741), ease(0.698, 0.928, y));
                let blaze = ease(0.039, 0.016, z + 0.006 * (67. * x).sin()) * ease(0.383, 0.47, x);
                let ribbon =
                    ease(0.026, 0.009, (x + 0.69 * y - 1.036).abs()) * ease(0.069, 0.09, z);
                let chin = ease(0.71, 0.662, y) * ease(0.538, 0.612, x);
                let muzzle = ease(0.563, 0.621, x);
                let dark = mix(base, rgb(0x302526), muzzle);
                let coat = mix(dark, rgb(0xf0deb9), blaze.max(ribbon).max(chin));
                // The blaze ends in dark, short hair around the nose.
                let bridge = ease(0.615, 0.65, x) * ease(0.042, 0.011, (y - 0.706).abs());
                mix(coat, rgb(0x352927), 0.93 * bridge)
            }
        }
    }
}

impl Animal {
    pub(super) fn head(&mut self) {
        let breed = self.breed;
        let skull: &[[f32; 4]] = match breed.0 {
            DOG => &[
                [0.255, 0.733, 0., 0.],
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
                [0.649, 0.694, 0., 0.],
            ],
            CAT => &[
                [0.22, 0.61, 0., 0.],
                [0.228, 0.61, 0.025, 0.024],
                [0.266, 0.616, 0.084, 0.084],
                [0.328, 0.617, 0.126, 0.126],
                [0.394, 0.613, 0.141, 0.143],
                [0.437, 0.606, 0.13, 0.139],
                [0.47, 0.603, 0.116, 0.122],
                [0.495, 0.597, 0.095, 0.095],
                [0.516, 0.586, 0.076, 0.081],
                [0.534, 0.573, 0.056, 0.073],
                [0.55, 0.565, 0.042, 0.063],
                [0.562, 0.565, 0.029, 0.042],
                [0.567, 0.565, 0., 0.],
            ],
            _ => &[
                [0.304, 0.814, 0., 0.],
                [0.311, 0.814, 0.028, 0.038],
                [0.353, 0.83, 0.076, 0.085],
                [0.403, 0.837, 0.114, 0.114],
                [0.467, 0.816, 0.124, 0.117],
                [0.505, 0.798, 0.108, 0.105],
                [0.556, 0.746, 0.088, 0.081],
                [0.595, 0.713, 0.071, 0.073],
                [0.632, 0.696, 0.058, 0.065],
                [0.648, 0.697, 0.032, 0.052],
                [0.657, 0.697, 0., 0.],
            ],
        };
        let orbit = breed.orbit();
        let first = self.positions.len() / 3;
        self.rows(
            HEAD,
            [58, 64],
            |t| spline(skull, t),
            |_, u, &[x, y, h, w]| {
                let (s, c) = (TAU * u).sin_cos();
                let p = orbit.sculpt(breed.snout(glam::vec3(x, y - h * c, -w * s)));
                let [cx, cy] = breed.head_bind()[1];
                let cheek = ease(cx + 0.103, cx + 0.007, x) * ease(cy + 0.026, cy - 0.078, p.y);
                let mut ink = breed.mask(p.to_array());
                if cheek > 0. {
                    ink = mix(ink, breed.coat(p.to_array()), cheek);
                }
                let ink = orbit.surround(p, ink, breed.0 == CAT);
                (p.to_array(), ink)
            },
        );
        self.muzzle(skull, first);
        for d in [-1., 1.] {
            self.eye(d);
            if breed.0 == GOAT {
                self.horn(d);
                self.goat_ear(d);
            } else {
                self.ear(d);
            }
        }
    }

    fn ear(&mut self, side: f32) {
        let dog = self.breed.0 == DOG;
        let (base, height, width) = if dog {
            ([0.375, 0.786, 0.079], 0.173, 0.068)
        } else {
            ([0.353, 0.663, 0.078], 0.16, 0.078)
        };
        let (outer, rim, pink, deep) = if dog {
            (0x372523, 0x765239, 0xa26357, 0x28171a)
        } else {
            (0xb75f23, 0xeda868, 0xd98e77, 0x64332a)
        };
        // An outer helix folds over a recessed concha, with a second
        // cartilage fold emerging above the opening to the canal.
        self.patch(EAR, [25, 35], |t, u| {
            let (s, c) = (TAU * u).sin_cos();
            let e = side * s;
            let shape = 0.87 + 0.19 * (PI * (t + 0.075)).sin();
            let w = width
                * (1. - t).powf(if dog { 0.55 } else { 0.64 })
                * shape
                * ease(0., 0.302, t).sqrt();
            let cup = ease(0.263, 0.76, c) * ease(0.047, 0.265, t) * ease(0.991, 0.856, t);
            let edge = ease(0.28, 0.034, (c - 0.445).abs()) * ease(0.01, 0.21, t);
            let ridge =
                ease(0.25, 0.043, (e + 0.56 - 1.36 * (t - 0.18)).abs()) * cup * ease(0.61, 0.38, t);
            let root = ease(0.24, 0.04, (t - 0.228).hypot((e + 0.11) * 0.33));
            let x = base[0] + (1. - t) * 0.016 - 0.026 * t * t - e * w * 0.32
                + w * (0.54 * c - 0.75 * cup + 0.19 * ridge + 0.087 * edge);
            // The cutaneous pouch folds back along the outer margin.
            let pocket = ease(0.74, 0.966, e) * ease(0.13, 0.026, (t - 0.296).abs());
            let x = x - 0.008 * pocket;
            let flare = if dog { 0.043 } else { 0.056 };
            let z = side * (base[2] + flare * t + 0.012 * (t * PI).sin() + e * w);
            let skin = mix(
                rgb(pink),
                rgb(deep),
                (0.59 * root + 0.48 * ease(0.78, 0.28, t)).clamp(0., 1.),
            );
            let lining = mix(skin, rgb(rim), ridge * 0.72);
            let coat = mix(rgb(outer), rgb(rim), ease(-0.36, 0.48, c));
            let ink = mix(coat, lining, cup);
            (
                [x, base[1] + height * t + 0.013 * e * w / width, z],
                tint(ink, 0.72 + 0.36 * t + 0.25 * edge - 0.41 * pocket),
            )
        });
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
            let arc = u * TAU;
            let band = (TAU * (14.7 * t + 0.117 * (19. * t).cos())
                + 0.54 * arc.sin()
                + 0.28 * (3. * arc).cos())
            .cos();
            let crest = ease(-0.28, 0.93, band) * ease(0.88, 0.24, t);
            let bone = mix(rgb(0x372c28), rgb(0xb49772), ease(0., 0.82, t));
            let wear = mix(bone, rgb(0x786251), ease(0.75, 1., t));
            (
                tint(wear, 0.86 + 0.27 * crest),
                1. + 0.067 * crest + 0.023 * (3. * arc).sin(),
            )
        });
    }

    fn goat_ear(&mut self, side: f32) {
        // A broad curved ear with a rolled, pale edge and an inset canal.
        self.patch(EAR, [22, 32], |t, u| {
            let (s, c) = (u * TAU).sin_cos();
            let r = 0.056 * (t * PI).sin().max(0.).powf(0.68) * (1.14 - 0.26 * t);
            let cup = ease(0.30, 0.795, c) * ease(0.09, 0.42, t) * ease(0.985, 0.754, t);
            let rim = ease(0.245, 0.016, (c - 0.52).abs());
            let fold = ease(0.27, 0.048, (s + 0.46 - (t - 0.383) * 0.86).abs())
                * cup
                * ease(0.71, 0.38, t);
            let pos = [
                0.399 - 0.077 * t + r * (0.42 * c - 0.57 * cup + 0.06 * rim + 0.16 * fold),
                0.83 + 0.021 * t + 0.031 * (PI * t).sin() + r * (s + 0.162 * c),
                side * (0.066 + 0.219 * t),
            ];
            let mantle = mix(rgb(0x633625), rgb(0xe7c99b), ease(-0.02, 0.54, c));
            let blush = mix(
                rgb(0x522220),
                rgb(0xc28b72),
                ease(0.223, 0.786, t + 0.11 * s),
            );
            let ink = mix(mantle, blush, cup * (1. - 0.64 * fold));
            (pos, tint(ink, 0.88 + 0.19 * rim + 0.089 * s))
        });
    }
}
