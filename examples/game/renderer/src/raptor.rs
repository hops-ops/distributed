//! Original raptors in metres, +X forward and +Z to the right. Each feather
//! is a cambered vane. UV.x carries a joint number plus distance across the
//! shaft, UV.y is distance down it. Both passes use the same joint pivots.
use std::f32::consts::{PI, TAU};

mod breast;
mod head;

type Point = [f32; 3];
const BODY: u8 = 0;
const WING: u8 = 1;
const TAIL: u8 = 2;
const HEAD: u8 = 3;
const EYE: u8 = 4;
const FOOT: u8 = 5;
const HORN: u8 = 6;
const DOWN: u8 = 7;
const HACKLE: u8 = 8;
const CONTOUR: u8 = 9;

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

fn ease(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn scatter(mut state: u32) -> impl FnMut() -> f32 {
    move || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 16777216.
    }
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
                // Keep barbs parallel down the narrowing blade. A full
                // width UV at its point pinches all the detail into one pixel.
                let width = if matches!(joint, DOWN | HACKLE) {
                    1. - 0.936 * t * t
                } else {
                    1.
                };
                self.uv.extend([joint as f32 + (u - 0.5) * 0.8 * width, t]);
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

    // The digits follow a curved axis with a tapered cross section.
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

    pub fn build(owl: bool) -> Self {
        let mut m = Self::default();
        let (mantle, hood, pale, flight, tip) = if owl {
            (0xb6ada4, 0xc7c5bf, 0xfff7e7, 0xeae3d6, 0x625854)
        } else {
            (0x774631, 0x46302b, 0xffe5b3, 0xb76232, 0x342732)
        };
        // Breast, back, throat and a swept, barred fan.
        breast::build(&mut m, owl);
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
        head::Head::new(owl).build(&mut m);
        for sign in [-1., 1.] {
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
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eye_and_bill_are_in_front_of_the_head_pivot() {
        for owl in [false, true] {
            let mut m = Plumage::default();
            head::Head::new(owl).build(&mut m);
            let mut sockets = [0; 2];
            let mut orbit = 0_f32;
            let mut hook = 0_f32;
            for (&[x, _, z], &[joint, _]) in m
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(m.uv.as_chunks::<2>().0)
            {
                match joint.round() as u8 {
                    EYE => {
                        assert!(x > 0.214);
                        sockets[usize::from(z > 0.)] += 1;
                        orbit = orbit.max(x);
                    }
                    HORN => hook = hook.max(x),
                    _ => (),
                }
            }
            assert_eq!(sockets[0], sockets[1]);
            assert!(sockets[0] > 0 && hook > orbit);
        }
    }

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
