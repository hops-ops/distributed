//! Original raptors in metres, +X forward and +Z to the right. Each feather
//! is a cambered vane. UV.x carries a joint number plus distance across the
//! shaft, UV.y is distance down it. Both passes use the same joint pivots.
use std::f32::consts::{PI, TAU};

type Point = [f32; 3];
const BODY: u8 = 0;
const WING: u8 = 1;
const TAIL: u8 = 2;
const HEAD: u8 = 3;
const EYE: u8 = 4;
const FOOT: u8 = 5;
const HORN: u8 = 6;

#[derive(Default)]
pub struct Plumage {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
}

fn linear(hex: u32) -> Point {
    [16, 8, 0].map(|shift| (((hex >> shift) & 255) as f32 / 255.).powf(2.2))
}

impl Plumage {
    fn patch(
        &mut self,
        joint: u8,
        rows: u32,
        cols: u32,
        mut sample: impl FnMut(f32, f32) -> (Point, Point),
    ) {
        for i in 0..=rows {
            let t = i as f32 / rows as f32;
            for j in 0..=cols {
                let u = j as f32 / cols as f32;
                let (p, color) = sample(t, u);
                let k = (self.positions.len() / 3) as u32;
                self.positions.extend(p);
                self.uv.extend([joint as f32 + (u - 0.5) * 0.8, t]);
                self.colors.extend(color);
                if i > 0 && j > 0 {
                    let a = k - cols - 2;
                    self.indices.extend([a, a + 1, k, k, k - 1, a]);
                }
            }
        }
    }

    fn oval(&mut self, joint: u8, center: Point, radius: Point, color: u32) {
        let c = linear(color);
        let rings = if radius[0] > 0.06 { 16 } else { 8 };
        self.patch(joint, rings, rings * 2, |t, u| {
            let (x, r) = ((t - 0.5) * PI).sin_cos();
            let (z, y) = (TAU * u).sin_cos();
            let p = [x, r * y, r * z];
            (std::array::from_fn(|i| center[i] + radius[i] * p[i]), c)
        });
    }

    // Hooked beaks and digits follow a curved axis with a tapered cross section.
    fn hook(&mut self, joint: u8, [a, b, c]: [Point; 3], width: f32, color: u32) {
        let pigment = linear(color);
        self.patch(joint, 10, 10, |t, u| {
            let (s, v) = (TAU * u).sin_cos();
            let h = 1. - t;
            let mut p: Point =
                std::array::from_fn(|i| h * h * a[i] + 2. * t * h * b[i] + t * t * c[i]);
            let dx = h * (b[0] - a[0]) + t * (c[0] - b[0]);
            let dy = h * (b[1] - a[1]) + t * (c[1] - b[1]);
            let r = width * (1. - t * t).max(0.02);
            let f = v * r / dx.hypot(dy).max(0.0001);
            p[0] -= dy * f;
            p[1] += dx * f;
            p[2] += s * r * 0.78;
            (p, pigment.map(|x| x * (1. - t * 0.76)))
        });
    }

    fn vane(&mut self, joint: u8, a: Point, b: Point, width: f32, color: u32, bars: bool) {
        let ink = linear(color);
        let dx = b[0] - a[0];
        let dz = b[2] - a[2];
        let norm = dx.hypot(dz).max(0.001);
        self.patch(joint, if bars { 16 } else { 8 }, 6, |t, u| {
            let q = 2. * u - 1.;
            let w = width * q * (0.018 + (PI * t).sin().max(0.).powf(0.54));
            let curl = (0.58 - q * q) * width * 0.22 * (t * PI).sin();
            let p = [
                a[0] + dx * t + w * dz / norm,
                a[1] + (b[1] - a[1]) * t + curl,
                a[2] + dz * t - w * dx / norm,
            ];
            let band = if bars && ((t * 16.).round() as i32 % 4 == 2) {
                0.31
            } else {
                1.
            };
            let tone = (0.43 + 0.62 * t) * (1. - 0.48 * q.abs()) * band;
            let edge = if t > 0.92 { 0.042 } else { 0. };
            (p, ink.map(|x| x * tone + edge))
        });
    }

    // Follow a continuous keel from the tail socket to the throat. Each
    // section describes X, the centre height, depth and half-width.
    fn coat(&mut self, back: u32, chest: u32, dark: u32, owl: bool) {
        const KEEL: [[f32; 4]; 10] = [
            [-0.319, 0.026, 0.015, 0.033],
            [-0.252, 0.028, 0.054, 0.073],
            [-0.194, 0.021, 0.084, 0.096],
            [-0.119, 0.014, 0.111, 0.114],
            [-0.046, 0.009, 0.129, 0.123],
            [0.041, 0.007, 0.139, 0.13],
            [0.119, 0.016, 0.14, 0.124],
            [0.172, 0.037, 0.128, 0.107],
            [0.228, 0.051, 0.095, 0.082],
            [0.27, 0.08, 0.035, 0.024],
        ];
        let surface = |t: f32, angle: f32, loft: f32| {
            let r = t * 9.;
            let i = (r as usize).min(8);
            let a = KEEL[i];
            let b = KEEL[i + 1];
            let [x, y, h, w]: [f32; 4] =
                std::array::from_fn(|j| a[j] + (b[j] - a[j]) * (r - i as f32));
            [x, y + (h + loft) * angle.cos(), (w + loft) * angle.sin()]
        };
        self.patch(BODY, 27, 32, |t, u| {
            let angle = TAU * u;
            let base = if angle.cos() > 0.25 { back } else { chest };
            (surface(t, angle, 0.), linear(base).map(|c| c * 0.52))
        });
        // Staggered rows of contour feathers. The dark shaft expands into
        // a tear-shaped marking on a hawk and a transverse bar on an owl.
        for row in 0..11 {
            let start = 0.15 + 0.084 * row as f32;
            for col in 0..19 {
                let azimuth = TAU * (col as f32 + 0.5 * (row % 2) as f32) / 19.;
                let back_soft = azimuth.cos() > 0.2;
                let pigment = linear(if back_soft { back } else { chest });
                let ink = linear(dark);
                let seed = (row * 17 + col * 31) % 11;
                self.patch(BODY, 6, 4, |t, u| {
                    let v = 2. * u - 1.;
                    let span = 0.166 + 0.029 * seed as f32 / 10.;
                    let angle = azimuth + 0.213 * v;
                    let edge = 0.25 * v * v;
                    let pos = (start - span * t * (1. - edge)).clamp(0., 1.);
                    let raise = 0.001 + 0.012 * t - 0.004 * v * v;
                    let p = surface(pos, angle, raise);
                    let mark = if owl {
                        t > 0.57 && t < 0.81 && seed < 6
                    } else {
                        v.abs() < 0.38 && t > 0.36 && t < 0.91 && seed < 9
                    };
                    let contrast = if mark {
                        0.86
                    } else if back_soft {
                        0.38
                    } else {
                        0.04
                    };
                    let gloss = (0.37 + t * 0.66 - 0.16 * v * v) * (0.75 + 0.034 * seed as f32);
                    let color = std::array::from_fn(|k| {
                        let rim = if t > 0.94 && back_soft { 0.054 } else { 0. };
                        ((1. - contrast) * pigment[k] + contrast * ink[k]) * gloss + rim
                    });
                    (p, color)
                });
            }
        }
    }

    pub fn build(owl: bool) -> Self {
        let mut m = Self::default();
        let (mantle, hood, pale, flight, tip) = if owl {
            (0xb6ada4, 0xc7c5bf, 0xfff7e7, 0xeae3d6, 0x625854)
        } else {
            (0x774631, 0x46302b, 0xffe5b3, 0xb76232, 0x342732)
        };
        // Breast, back, throat and a swept, barred fan.
        m.coat(mantle, pale, tip, owl);
        for i in -6..=6 {
            let f = i as f32 / 6.;
            m.vane(
                TAIL,
                [-0.171, 0.036, 0.058 * f],
                [
                    if owl { -0.463 } else { -0.587 } + 0.082 * f * f,
                    0.003 - 0.045 * f * f,
                    0.232 * f,
                ],
                0.056,
                if owl { flight } else { 0xce6732 },
                true,
            );
        }
        let r = if owl { 0.137 } else { 0.103 };
        // A brow ridge and a long nape, with stippled crown feathers.
        m.patch(HEAD, 32, 48, |t, u| {
            let (x, w) = ((t - 0.5) * PI).sin_cos();
            let (z, y) = (u * TAU).sin_cos();
            let p = [
                0.214 + r * x * (1.13 - 0.13 * x),
                0.112 + r * w * y * (0.89 + 0.12 * x),
                r * w * z,
            ];
            let spots = (u * TAU * 21. + t * 4.).sin() * (t * PI * 28.).cos();
            let shade = 0.82 + 0.19 * spots - 0.49 * spots.max(0.).powi(3) + 0.13 * y;
            (p, linear(hood).map(|c| c * shade))
        });
        for sign in [-1., 1.] {
            // Facial discs on the owl, eye stripes on the hawk.
            let (x, z, iris) = if owl {
                (0.335, 0.053, 0xf5ad29)
            } else {
                (0.282, 0.079, 0xffba36)
            };
            let eye = if owl { 0.029 } else { 0.019 };
            if owl {
                // Radiating facial ruff. Fine, alternating arcs around each
                // eye lead from the charcoal mask to the pale outer edge.
                m.patch(HEAD, 10, 72, |t, u| {
                    let angle = TAU * u;
                    let (y, z) = angle.sin_cos();
                    let fringe = (angle * 33. + 2.8 * t).cos();
                    let radius = t * (1. + 0.036 * fringe);
                    let p = [
                        0.346 - 0.044 * radius.powi(3) + 0.0025 * fringe,
                        0.12 + 0.101 * y * radius,
                        (0.052 + 0.082 * z * radius).max(0.) * sign,
                    ];
                    let rim = 0.45 * t.powi(9);
                    let value = (0.25 + t).min(1.) + 0.13 * fringe - rim;
                    (p, linear(pale).map(|c| c * value))
                });
                m.oval(
                    HEAD,
                    [0.325, 0.127, z * sign],
                    [0.022, 0.051, 0.045],
                    0x54463f,
                );
            } else {
                m.oval(
                    HEAD,
                    [0.236, 0.085, 0.074 * sign],
                    [0.06, 0.05, 0.028],
                    pale,
                );
                m.oval(
                    HEAD,
                    [0.245, 0.116, 0.081 * sign],
                    [0.063, 0.023, 0.023],
                    0x241920,
                );
                m.oval(
                    HEAD,
                    [0.26, 0.082, 0.085 * sign],
                    [0.022, 0.044, 0.016],
                    hood,
                );
            }
            m.oval(EYE, [x, 0.13, z * sign], [eye; 3], iris);
            m.oval(
                EYE,
                [x + eye * 0.48, 0.131, (z + eye * 0.31) * sign],
                [eye * 0.74; 3],
                0x0e0a0a,
            );
            m.oval(
                EYE,
                [x + eye * 1.08, 0.132 + eye * 0.29, (z + eye * 0.4) * sign],
                [eye * 0.14; 3],
                0xfffbef,
            );
            m.hook(
                HEAD,
                [
                    [x + 0.018, 0.144, (z - 0.028) * sign],
                    [x, 0.18, (z + 0.022) * sign],
                    [0.161, if owl { 0.245 } else { 0.159 }, (r + 0.015) * sign],
                ],
                0.019,
                hood,
            );
            // The arm has a rounded leading edge under the rows of coverts.
            m.patch(WING, 18, 12, |t, u| {
                let (y, x) = (u * TAU).sin_cos();
                let chord = 0.138 * (1. - 0.31 * t);
                let width = 0.048 * (1. - 0.71 * t);
                let p = [
                    0.017 - 0.036 * (t * PI).sin() + chord * x,
                    0.077 + 0.013 * (PI * t).sin() + width * y,
                    sign * (0.035 + 0.462 * t),
                ];
                (
                    p,
                    linear(if y < 0. { pale } else { mantle }).map(|v| v * 0.55),
                )
            });
            // Eleven primaries splay from the wrist, secondaries root along
            // the ulna. The greater and lesser coverts bridge their sockets.
            let span = if owl { 0.841 } else { 0.94 };
            for i in 0..=10 {
                let f = i as f32 / 10.;
                let x = 0.142 - 0.274 * f;
                m.vane(
                    WING,
                    [x * 0.46, 0.068, sign * (0.38 + 0.073 * (1. - f))],
                    [
                        0.134 - 0.54 * f,
                        0.083 - 0.091 * f + 0.019 * (i % 2) as f32,
                        sign * (span - 0.33 * f * f - 0.092 * (1. - 4. * f).max(0.)),
                    ],
                    if owl { 0.083 } else { 0.062 },
                    if i < 6 { tip } else { flight },
                    true,
                );
            }
            for i in 0..=12 {
                let f = i as f32 / 12.;
                let z = 0.065 + 0.395 * f;
                m.vane(
                    WING,
                    [0.068, 0.073, z * sign],
                    [
                        -0.241 - 0.179 * f,
                        0.021 - 0.033 * f,
                        (z + 0.176 * f) * sign,
                    ],
                    0.051,
                    flight,
                    true,
                );
            }
            for row in 0..3 {
                for i in 0..=16 {
                    let f = i as f32 / 16.;
                    let z = 0.043 + 0.483 * f;
                    let h = 0.093 + 0.029 * (PI * f).sin() + 0.009 * row as f32;
                    let x = 0.164 - 0.044 * (PI * f).sin() - 0.036 * f;
                    let end = x - (0.405 - 0.116 * row as f32) * (1. - 0.46 * f.powi(4));
                    m.vane(
                        WING,
                        [x, h, z * sign],
                        [end, h - 0.046, (z + 0.129 * f) * sign],
                        0.045,
                        if row == 0 {
                            if i % 5 == 0 {
                                pale
                            } else {
                                flight
                            }
                        } else if i % 4 == 0 {
                            hood
                        } else {
                            mantle
                        },
                        false,
                    );
                }
            }
            let ankle = sign * 0.058;
            m.oval(FOOT, [-0.034, -0.098, ankle], [0.077, 0.07, 0.05], pale);
            m.oval(
                FOOT,
                [-0.071, -0.156, ankle],
                [0.018, 0.044, 0.018],
                0xc78c42,
            );
            m.oval(
                FOOT,
                [-0.07, -0.164, ankle],
                [0.023, 0.014, 0.023],
                0x513126,
            );
            for j in -1..=1 {
                let end = ankle + 0.028 * j as f32;
                m.hook(
                    FOOT,
                    [
                        [-0.07, -0.191, ankle],
                        [-0.023, -0.182, end],
                        [0.004, -0.207, end],
                    ],
                    0.011,
                    0xe3ac4c,
                );
                m.hook(
                    FOOT,
                    [
                        [-0.015, -0.197, end],
                        [0.021, -0.197, end],
                        [-0.003, -0.232, end],
                    ],
                    0.008,
                    0x39241b,
                );
            }
        }
        let x = if owl { 0.334 } else { 0.3 };
        m.oval(HEAD, [x, 0.106, 0.], [0.04, 0.029, 0.036], 0xe6a232);
        m.hook(
            HORN,
            [
                [x, 0.108, 0.],
                [x + 0.075, 0.115, 0.],
                [x + 0.047, 0.046, 0.],
            ],
            0.033,
            if owl { 0x372c29 } else { 0x6a4730 },
        );
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_finite_bilateral_meshes_in_budget() {
        for owl in [false, true] {
            let m = Plumage::build(owl);
            let n = m.positions.len() / 3;
            assert_eq!(m.uv.len(), 2 * n);
            assert_eq!(m.colors.len(), 3 * n);
            assert!(m.positions.iter().chain(&m.colors).all(|v| v.is_finite()));
            assert!(m.indices.iter().all(|&i| (i as usize) < n));
            assert!(m.indices.len() / 3 < 65000);
            for sign in [-1., 1.] {
                assert!(m
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .any(|p| p[2] * sign > 0.8));
            }
        }
    }
}
