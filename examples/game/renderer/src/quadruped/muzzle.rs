//! Nasal cartilage, whisker follicles and the moving lower jaw.
use super::mesh::*;
use super::*;
use std::f32::consts::{PI, TAU};

// The paired whisker pads are part of the skull. Push the maxilla
// forward either side of the philtrum and soften the jowls behind it.
// Whiskers also sample this function, so their roots stay on the skin.
impl Breed {
    pub(super) fn snout(self, mut p: glam::Vec3) -> glam::Vec3 {
        let flank = p.z.abs();
        let side = p.z.signum();
        match self.0 {
            CAT => {
                let pad = ease(0.48, 0.554, p.x) * ease(0.039, 0.004, (p.y - 0.553).abs());
                let cheek = ease(0.037, 0.004, (flank - 0.031).abs());
                let cleft = ease(0.015, 0., flank);
                p.x += pad * (0.014 * cheek - 0.004 * cleft);
                p.z += side * pad * 0.006 * ease(0., 0.033, flank);
                p.y -= 0.0055 * pad * cheek;
                let chin = ease(0.452, 0.513, p.x)
                    * ease(0.566, 0.525, p.x)
                    * ease(0.057, 0.014, flank)
                    * ease(0.537, 0.504, p.y);
                p.y -= 0.014 * chin;
                p.x += 0.004 * chin;
            }
            DOG => {
                let pad = ease(0.48, 0.563, p.x) * ease(0.046, 0.007, (p.y - 0.669).abs());
                let lip = ease(0.036, 0.005, (flank - 0.033).abs());
                p.z += side * 0.007 * pad * ease(0., 0.034, flank);
                p.y -= 0.007 * pad * lip;
                p.x += 0.003 * pad * lip;
                // An arch between the jowls gives the tongue room to
                // slide forward without piercing the upper lip.
                let arch =
                    ease(0.54, 0.596, p.x) * ease(0.044, 0.023, flank) * ease(0.683, 0.652, p.y);
                p.y += 0.009 * arch;
            }
            _ => {
                let nose = ease(0.578, 0.637, p.x) * ease(0.747, 0.684, p.y);
                p.z += side * 0.009 * nose * ease(0., 0.038, flank);
                p.y -= 0.007 * nose;
                let chin = ease(0.514, 0.586, p.x)
                    * ease(0.65, 0.604, p.x)
                    * ease(0.065, 0.013, flank)
                    * ease(0.672, 0.636, p.y);
                p.y -= 0.012 * chin;
                p.x += 0.003 * chin;
            }
        }
        p
    }
}

impl Animal {
    // The nose leather widens at the top, with an inset pair of nares.
    // Model the slit and the rim in the surface so both the shadow and
    // the sky reflection follow the recess from a grazing angle.
    fn nose(&mut self) {
        let (center, radius, pigment) = match self.breed.0 {
            DOG => ([0.641, 0.704, 0.], [0.028, 0.0297, 0.041], 0x2c2729),
            CAT => ([0.565, 0.579, 0.], [0.013, 0.0128, 0.0196], 0xc6786f),
            _ => ([0.647, 0.707, 0.], [0.024, 0.022, 0.056], 0x563c35),
        };
        let cat = self.breed.0 == CAT;
        let goat = self.breed.0 == GOAT;
        let ink = rgb(pigment);
        let inside = rgb(if cat { 0x411c1f } else { 0x080609 });
        let steps = if self.detail { [30, 52] } else { [19, 40] };
        self.patch(NOSE, steps, |t, u| {
            // Concentrate the samples around the nostril rim. The back
            // half of the nose sits almost entirely inside the muzzle.
            let angle = (u - 0.5) * TAU;
            let (s, c) = (angle - 0.39 * angle.sin()).sin_cos();
            let (height, breadth) = (PI * (t - 0.5)).sin_cos();
            let cheek = breadth.max(0.).powf(if cat { 0.65 } else { 0.86 });
            let z = s * cheek * (0.89 + if cat { 0.43 * height } else { 0.2 * height });
            let outer = z.abs();
            let y = height + 0.125 * s * s * cheek;
            let nostril = if goat { 0.687 } else { 0.566 };
            let h = y - 0.079 - 0.42 * (outer - nostril);
            let q = (outer - nostril) / if goat { 0.17 } else { 0.244 };
            let d = q.hypot((h + 0.094 * q * q) / if goat { 0.52 } else { 0.307 });
            let slit = ease(0.48, 0.712, outer)
                * ease(0.13, 0.029, (h + 0.19 + (outer - 0.67) * 0.85).abs());
            let rim = ease(0.39, 0.05, (d - 1.18).abs());
            let cleft = ease(0.077, 0.013, outer) * ease(0.49, -0.55, y);
            let dark = ease(1.17, 0.72, d).max(slit).max(cleft * 0.56) * ease(0., 0.46, c);
            // Carry the raised edge around the nostril, then taper its
            // relief toward the sides so the outer contour stays smooth.
            let front = ease(0.24, 0.77, c);
            let x = c * cheek + 0.103 * y + front * (0.096 * rim - 0.342 * dark);
            let lift = 0.64 + 0.46 * ease(-0.7, 0.8, y) + 0.15 * rim;
            let p = [
                center[0] + radius[0] * x,
                center[1] + radius[1] * y,
                radius[2] * z,
            ];
            (p, mix(tint(ink, lift), inside, dark))
        });
    }

    fn whiskers(&mut self, skull: &[[f32; 4]], side: f32) {
        let cat = self.breed.0 == CAT;
        let (ink, spot) = if cat {
            (0xffecd8, 0xb17a52)
        } else {
            (0x6e5947, 0x120e12)
        };
        for i in 0..12 {
            let row = (i / 4) as f32;
            let col = (i % 4) as f32;
            let t = i as f32;
            let x = if cat {
                0.553 - 0.008 * col - 0.002 * row
            } else {
                0.616 - 0.012 * col - 0.004 * row
            };
            let arc = if cat {
                0.87 + 0.219 * row + 0.017 * col
            } else {
                1.01 + 0.132 * row - 0.027 * col
            };
            let [x, y, r, w] = section(skull, x);
            let point = glam::vec3(x, y - r * arc.cos(), w * side * arc.sin());
            let root = self.breed.snout(point);
            let [x, y, z] = root.to_array();
            // Pores are small enough to be occluded by the hairs at a
            // normal play distance. Stagger each row as it turns outwards.
            let radius = (if cat { 0.00175 } else { 0.0014 }) + 0.00028 * (t * 3.3).sin();
            let pore = rgb(spot);
            self.patch(FACE, [3, 5], |t, u| {
                let (s, c) = (u * TAU).sin_cos();
                let (a, b) = (PI * (t - 0.5)).sin_cos();
                (
                    [
                        x + radius * a,
                        y + radius * b * c,
                        z + radius * s * b * 0.79,
                    ],
                    pore,
                )
            });
            let fan = 0.44 * (row - 1.) + 0.12 * (col - 1.5) + 0.076 * (2.7 * t).cos();
            let length = if cat {
                0.116 + 0.018 * (2.304 * t).cos()
            } else {
                0.048 + 0.009 * (1.57 * t).cos()
            };
            let rise = fan * length;
            let drift = (1.2 - col) * length * 0.125;
            let sag = length * (0.182 + 0.14 * (t * 1.71).sin());
            let size = if cat { 0.00074 } else { 0.00061 };
            self.sweep(
                HAIR,
                [8, 4],
                &[
                    [x, y, z - side * 0.002, size],
                    [
                        x + 0.009,
                        y + rise * 0.29,
                        z + side * length * 0.24,
                        size * 0.93,
                    ],
                    [
                        x + 0.007 + drift * 0.59,
                        y + rise * 0.68 - sag * 0.23,
                        z + side * length * 0.62,
                        size * 0.68,
                    ],
                    [
                        x - 0.019 + drift,
                        y + rise - sag,
                        z + side * length,
                        0.00009,
                    ],
                ],
                1.,
                |t, _| (tint(rgb(ink), 0.58 + 0.49 * t), 1.),
            );
        }
    }

    fn pant(&mut self) {
        // The lips turn in over the floor of the mouth. Shade the
        // underside as fur and the inner surface as wet gums.
        let jaw = [
            [0.439, 0.64, 0., 0.],
            [0.478, 0.628, 0.029, 0.052],
            [0.528, 0.625, 0.032, 0.061],
            [0.58, 0.625, 0.029, 0.051],
            [0.609, 0.622, 0.026, 0.046],
            [0.627, 0.624, 0.018, 0.035],
            [0.633, 0.621, 0., 0.],
        ];
        self.rows(
            JAW,
            [22, 24],
            |t| spline(&jaw, t),
            |t, u, &[x, y, h, w]| {
                let (s, c) = (TAU * u).sin_cos();
                let chin = mix(rgb(0x987657), rgb(0x403234), ease(0.5, 0.92, t));
                let outer = mix(chin, rgb(0x21191b), ease(0.74, 0.14, c));
                let lining = mix(rgb(0x160d11), rgb(0x572529), ease(-0.42, -1., c));
                let ink = mix(outer, lining, ease(0.03, -0.47, c));
                let hollow = ease(-0.46, -0.91, c) * ease(0.625, 0.596, x) * ease(0.50, 0.56, x);
                (
                    [x, y - h * c - 0.009 * hollow, w * s],
                    tint(ink, 0.57 + 0.46 * t),
                )
            },
        );
        // Build the tongue flat. X measures travel along the floor of
        // the mouth and over the lip. The vertex pose curls the free end,
        // so a half-retracted tongue still follows the moving jaw.
        let tongue = [
            [0.512, 0.647, 0., 0.],
            [0.54, 0.652, 0.006, 0.023],
            [0.57, 0.656, 0.0065, 0.025],
            [0.594, 0.657, 0.0069, 0.024],
            [0.616, 0.657, 0.0075, 0.024],
            [0.632, 0.656, 0.0075, 0.026],
            [0.648, 0.655, 0.007, 0.027],
            [0.664, 0.655, 0.0065, 0.0274],
            [0.677, 0.655, 0.0058, 0.0258],
            [0.686, 0.655, 0.0046, 0.019],
            [0.692, 0.655, 0.0024, 0.0101],
            [0.694, 0.655, 0., 0.],
        ];
        self.rows(
            TONGUE,
            [29, 24],
            |t| spline(&tongue, t),
            |t, u, &[x, y, h, w]| {
                let (s, c) = (TAU * u).sin_cos();
                let rim = ease(0.55, 0.96, s.abs());
                let groove = ease(0.43, 0., s.abs()) * ease(0., 0.78, c);
                let trough = ease(0.96, 0.57, t);
                let fold = 0.0027 * s * s * trough - 0.0029 * groove;
                let curl = h * c + fold * ease(0.001, 0.005, h);
                let reach = 0.003 * ease(0.35, 0.93, t) * s * w / 0.027;
                let red = mix(rgb(0x622032), rgb(0xd87780), ease(0.2, 0.71, t));
                let bright = 0.56 + 0.44 * ease(-0.69, 0.77, c);
                let ink = tint(red, bright * (1. - groove * 0.32 - rim * 0.13));
                ([x + reach, y + curl, w * s], ink)
            },
        );
        if !self.detail {
            return;
        }
        for side in [-1., 1.] {
            // The upper canines belong to the skull even when the
            // lower jaw drops away during a bark.
            for (x, width, tip, r) in [
                (0.602, 0.036, 0.629, 0.0067),
                (0.58, 0.039, 0.637, 0.0044),
                (0.558, 0.043, 0.638, 0.0057),
            ] {
                self.sweep(
                    TOOTH,
                    [7, 7],
                    &[
                        [x, 0.68, width * side, r * 0.98],
                        [x, 0.65, width * side, r],
                        [x - 0.002, tip + 0.006, width * side, r * 0.63],
                        [x - 0.006, tip, (width - 0.003) * side, 0.00038],
                    ],
                    0.86,
                    |t, _| (mix(rgb(0x6d5040), rgb(0xdfcba7), t), 1.),
                );
            }
        }
    }

    // Small jaw movements travel through the same skin as the cheeks.
    // Reuse the longitudinal UV for the jaw weight before growing the
    // short whisker-pad hairs. Each tuft then moves with its root.
    fn bind_chin(&mut self, first: usize) {
        let cat = self.breed.0 == CAT;
        let points = self.positions[first * 3..].as_chunks::<3>().0;
        let coords = self.uv[first * 2..].as_chunks_mut::<2>().0;
        for (&[x, y, z], uv) in points.iter().zip(coords) {
            uv[1] = if cat {
                // Let the central lip travel farther than the whisker pads.
                let edge = 0.543 - 0.010 * ease(0.018, 0.045, z.abs());
                ease(0.426, 0.501, x) * ease(edge, 0.492, y)
            } else {
                let drop = ((0.681 - y) / 0.060).clamp(0., 1.);
                ease(0.496, 0.566, x) * (0.65 * drop + 0.35 * ease(0., 1., drop))
            };
        }
    }

    pub(super) fn muzzle(&mut self, skull: &[[f32; 4]], first: usize) {
        let breed = self.breed;
        let dog = breed.0 == DOG;
        let cat = breed.0 == CAT;
        if !dog {
            self.bind_chin(first);
        }
        self.nose();
        if self.detail && (dog || cat) {
            for side in [-1., 1.] {
                self.whiskers(skull, side);
            }
        }
        if dog {
            self.pant();
        } else if !cat {
            // A tapered core behind the loose, longer chin hairs.
            self.sweep(
                BEARD,
                [21, 20],
                &[
                    [0.577, 0.676, 0., 0.017],
                    [0.568, 0.637, 0., 0.033],
                    [0.555, 0.608, 0., 0.035],
                    [0.542, 0.567, 0., 0.028],
                    [0.531, 0.526, 0., 0.019],
                    [0.519, 0.497, 0., 0.004],
                    [0.515, 0.492, 0., 0.0001],
                ],
                1.12,
                |t, u| {
                    let tuft = (TAU * u * 7. + t * 3.8).cos();
                    let fade = ease(0.04, 0.82, t);
                    let root = mix(rgb(0xceb08a), rgb(0x493026), ease(0., 0.23, t));
                    let ink = mix(root, rgb(0x9a6c43), fade);
                    (tint(ink, 0.91 + tuft * 0.18), 1. + 0.13 * tuft)
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{vec2, Vec2, Vec3};

    #[test]
    fn the_chin_opens_without_tearing_the_cheeks() {
        for breed in [Breed(CAT), Breed(GOAT)] {
            // Same hinge and impact angle as pose_point and the attack pose.
            let hinge = Vec2::from(breed.head_bind()[1]) + vec2(0.071, -0.061);
            for detail in [false, true] {
                let mut mesh = Animal::empty(breed, detail);
                mesh.head();
                let uv = mesh.uv.as_chunks::<2>().0;
                let points = mesh.positions.as_chunks::<3>().0;
                let mut travel = 0.0_f32;
                for &face in mesh.indices.as_chunks::<3>().0 {
                    let ids = face.map(|i| i as usize);
                    if uv[ids[0]][0].round() != f32::from(HEAD) {
                        continue;
                    }
                    let rest = ids.map(|i| Vec3::from(points[i]));
                    let open = ids.map(|i| {
                        let p = Vec3::from(points[i]);
                        let angle = Vec2::from_angle(-0.14 * uv[i][1]);
                        let q = (hinge + angle.rotate(p.truncate() - hinge)).extend(p.z);
                        travel = travel.max(q.distance(p));
                        q
                    });
                    for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                        assert!(
                            open[a].distance(open[b]) <= 1.55 * rest[a].distance(rest[b]) + 1e-6
                        );
                    }
                    let normal = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a);
                    assert!(normal(open).dot(normal(rest)) >= 0.);
                }
                assert!(travel > 0.012);
            }
        }
    }
}
