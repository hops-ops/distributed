//! The dashboard lives inside the same body as the exterior. The camera
//! sees it through the driver's eyes when the glass is transparent.
use super::*;

pub(super) fn wheel_centre(kind: Kind) -> P {
    if kind == Kind::Truck {
        [2.22, 1.461, -0.39]
    } else {
        [0.558, 0.874, -0.361]
    }
}

pub(super) fn speedometer(kind: Kind) -> P {
    let [x, y, z] = wheel_centre(kind);
    [x + 0.167, y + 0.079, z]
}

const DIAL: Enamel = Enamel(0xa4e4d9, 7);
const NEEDLE: Enamel = Enamel(0xff6b39, 7);
const DASH: Enamel = Enamel(0x22252a, 0);

impl Model {
    pub(super) fn screen(&mut self, bottom: P, top: P) {
        let [x, y, w] = bottom;
        let [a, b, c] = top;
        // A gently bowed sheet, with no opaque box beneath the windows.
        let slice = |side: f32| {
            let bulge = (1. - side * side) * x.signum();
            [
                [x + 0.027 * bulge, y, side * w],
                [a + 0.017 * bulge, b, side * c],
            ]
        };
        let mut prev = slice(-1.);
        for side in [-0.78, -0.43, 0., 0.43, 0.78, 1.] {
            let points = slice(side);
            self.face(&[prev[0], prev[1], points[1], points[0]], GLASS);
            prev = points;
        }
    }

    pub(super) fn door_card(&mut self, l: f32, r: f32, bottom: f32, top: f32, side: f32) {
        let sign = side.signum();
        let x = (l + r) * 0.5;
        self.block(
            [x, (bottom + top) * 0.5, side],
            [r - l, top - bottom, 0.077],
            BLACK,
        );
        self.block(
            [x, top - 0.139, side - sign * 0.055],
            [(r - l) * 0.77, 0.069, 0.086],
            RUBBER,
        );
        self.block(
            [x, top - 0.07, side - sign * 0.049],
            [(r - l) * 0.64, 0.014, 0.032],
            SILVER,
        );
    }

    pub(super) fn cabin(&mut self, kind: Kind) {
        let [x, y, z] = wheel_centre(kind);
        let truck = kind == Kind::Truck;
        let radius = if truck { 0.184 } else { 0.166 };
        let [a, b, c] = speedometer(kind);
        // Matte dashboard, a raised instrument binnacle and paired vents.
        self.block(
            [a + 0.063, b - 0.137, 0.],
            [0.29, 0.183, if truck { 1.73 } else { 1.517 }],
            DASH,
        );
        // Rake the instrument hood back below the sloping car windscreen.
        let (lip, cap) = if truck { (0.074, 0.077) } else { (0.04, 0.011) };
        self.loft_at(
            z,
            &[
                [a + 0.074, b - 0.093, 0.071, 0.24, 0.084],
                [a + lip, b + 0.043, 0.052, 0.206, 0.048],
                [a + cap, b + 0.08, 0.025, 0.166, 0.024],
            ],
            DASH,
        );
        self.block([a - 0.045, b - 0.176, 0.], [0.158, 0.119, 1.481], RUBBER);
        self.block([a - 0.11, b - 0.125, 0.], [0.014, 0.017, 1.401], TRIM);
        // Sculpted squabs, back rests and adjustable headrests. Leave a
        // low footwell for the legs and keep the sill open at both doors.
        for side in [-1., 1.] {
            for rear in [false, true] {
                if rear && truck {
                    continue;
                }
                let [x, y, z] = if truck {
                    [1.675, 0.982, 0.39 * side]
                } else if rear {
                    [-0.949, 0.37, 0.354 * side]
                } else {
                    [0.064, 0.38, 0.361 * side]
                };
                self.block([x, y, z], [0.473, 0.115, 0.497], BLACK);
                self.block([x - 0.235, y + 0.223, z], [0.106, 0.551, 0.476], RUBBER);
                self.block([x - 0.236, y + 0.563, z], [0.108, 0.157, 0.299], BLACK);
                self.block([x - 0.258, y + 0.711, z], [0.149, 0.194, 0.243], RUBBER);
            }
        }
        if !truck {
            self.block([-1.459, 0.709, 0.], [0.312, 0.252, 1.509], BLACK);
            self.block([0.1, 0.437, 0.], [0.862, 0.195, 0.167], TRIM);
        }
        for offset in [-0.112, 0., 0.112] {
            let size = if offset == 0. { 0.061 } else { 0.035 };
            let z = c + offset;
            self.tube([a - 0.004, b, z], [a + 0.021, b, z], size, 24, TRIM);
            self.tube([a - 0.007, b, z], [a - 0.004, b, z], size * 0.939, 24, TYRE);
            for i in 0..=12 {
                let angle = (i as f32 - 6.) * 0.363;
                let (d, h) = angle.sin_cos();
                let p = |r: f32| [a - 0.009, b + h * size * r, z + d * size * r];
                let principal = i % 3 == 0;
                let edge = |mut at: P, side: f32| {
                    let width = if principal { 0.0023 } else { 0.0013 };
                    at[1] -= d * width * side;
                    at[2] += h * width * side;
                    at
                };
                let (lo, hi) = (p(if principal { 0.643 } else { 0.75 }), p(0.865));
                self.face(
                    &[edge(lo, -1.), edge(lo, 1.), edge(hi, 1.), edge(hi, -1.)],
                    DIAL,
                );
            }
            if offset == 0. {
                self.part = 10;
            }
            let angle: f32 = if offset == 0. { 0. } else { offset * 5.1 };
            self.beam(
                [a - 0.012, b, z],
                [
                    a - 0.012,
                    b + size * angle.cos() * 0.81,
                    z + size * angle.sin() * 0.81,
                ],
                0.0023,
                NEEDLE,
            );
            self.part = 0;
            self.tube([a - 0.017, b, z], [a - 0.012, b, z], 0.006, 9, BLACK);
        }
        for pos in [0.02, 0.211, -0.666] {
            self.block([a - 0.088, b - 0.103, pos], [0.021, 0.077, 0.152], TYRE);
            for i in 0..4 {
                self.block(
                    [a - 0.103, b - 0.131 + i as f32 * 0.018, pos],
                    [0.013, 0.006, 0.143],
                    RUBBER,
                );
            }
        }
        self.tube([x, y, z], [a, b - 0.054, z], 0.044, 12, BLACK);
        // One moving assembly for the hub, horn, spokes and stitched rim.
        self.part = 9;
        let point = |angle: f32, r: f32| {
            let (s, c) = angle.sin_cos();
            [x + 0.17 * r * c, y + r * c, z + r * s]
        };
        // A continuous stitched rim shares each cross section. Capping
        // separate tubes at every rim segment left hundreds of hidden faces.
        let rim = |a: f32| {
            (0..6)
                .map(|j| {
                    let (s, c) = (TAU * j as f32 / 6.).sin_cos();
                    let mut p = point(a, radius + 0.016 * c);
                    p[0] += 0.016 * s;
                    p
                })
                .collect::<Vec<_>>()
        };
        let mut last = rim(0.);
        for i in 1..=28 {
            let next = rim(TAU * i as f32 / 28.);
            self.join(&last, &next, if i == 1 { HIDE } else { TYRE });
            last = next;
        }
        for theta in [PI, 1.319, -1.319] {
            self.beam([x, y, z], point(theta, radius), 0.018, DASH);
        }
        self.tube([x - 0.03, y, z], [x + 0.026, y, z], 0.058, 14, BLACK);
        self.tube([x - 0.033, y, z], [x - 0.031, y, z], 0.018, 10, TRIM);
        self.part = 0;
    }
}
