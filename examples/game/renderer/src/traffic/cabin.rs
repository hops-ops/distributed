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
        for side in [-1., 1.] {
            let level = if truck { 1.188 } else { 0.803 };
            let offset = if truck { 0.843 } else { 0.79 };
            self.block(
                [x - 0.428, level, side * offset],
                [1.396, 0.165, 0.051],
                BLACK,
            );
            self.block(
                [x - 0.253, level + 0.062, side * (offset - 0.033)],
                [0.846, 0.014, 0.014],
                TRIM,
            );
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
                self.tube(
                    p(if principal { 0.643 } else { 0.75 }),
                    p(0.865),
                    if principal { 0.0023 } else { 0.0013 },
                    4,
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
        for i in 0..36 {
            let angle = i as f32 * TAU / 36.;
            self.tube(
                point(angle, radius),
                point(angle + TAU / 36., radius),
                0.016,
                8,
                if i == 0 { HIDE } else { TYRE },
            );
        }
        for theta in [PI, 1.319, -1.319] {
            self.beam([x, y, z], point(theta, radius), 0.018, DASH);
        }
        self.tube([x - 0.03, y, z], [x + 0.026, y, z], 0.058, 14, BLACK);
        self.tube([x - 0.033, y, z], [x - 0.031, y, z], 0.018, 10, TRIM);
        self.part = 0;
    }
}
