//! Open frame vehicles, decks and inline skates. The fork rotates about
//! the steering head. Crank pins and foot targets share one phase.
use super::*;

impl Model {
    fn mudguard(&mut self, x: f32, y: f32, w: f32, paint: Enamel) {
        let mut previous: Option<[P; 2]> = None;
        for i in 0..13 {
            let (s, c) = (0.417 + i as f32 * 0.19).sin_cos();
            let p = [-1., 1.].map(|sign| [x + (y + 0.038) * c, y + (y + 0.038) * s, w * sign]);
            if let Some([a, b]) = previous {
                self.face(&[a, b, p[1], p[0]], paint);
                if self.near {
                    self.beam(a, p[0], 0.009, SILVER);
                }
            }
            previous = Some(p);
        }
    }

    pub(super) fn cycle(&mut self, kind: Kind, paint: Enamel) {
        let bike = kind == Kind::Bicycle;
        let moto = kind == Kind::Motorcycle;
        let r = radius(kind);
        let x = kind.chassis().axles * 0.5;
        let w = if bike {
            0.044
        } else if moto {
            0.155
        } else {
            0.116
        };
        let tube = if bike { 0.018 } else { 0.032 };
        let [bar_x, bar_y, grip] = handles(kind);
        for side in [-1., 1.] {
            self.part = if side > 0. { 1 } else { 2 };
            self.wheel([side * x, r, 0.], r, w, if bike { 22 } else { 8 }, bike);
        }
        self.part = 3;
        self.mudguard(x, r, w * 0.59, paint);
        for s in [-1., 1.] {
            let z = s * (w * 0.5 + 0.023);
            self.beam([x, r, z], [bar_x + 0.062, bar_y - 0.113, z], tube, SILVER);
            self.beam(
                [x, r, z],
                [x - 0.089, r + 0.24, z],
                tube * 1.3,
                if moto { TRIM } else { paint },
            );
            self.beam(
                [bar_x + 0.062, bar_y - 0.113, z],
                [bar_x, bar_y, s * (grip - 0.068)],
                tube,
                TRIM,
            );
            self.beam(
                [bar_x, bar_y, s * (grip - 0.068)],
                [bar_x - 0.042, bar_y, s * (grip + 0.069)],
                0.022,
                BLACK,
            );
            if self.near {
                self.beam(
                    [bar_x + 0.01, bar_y - 0.02, s * (grip - 0.07)],
                    [bar_x + 0.024, bar_y - 0.036, s * (grip + 0.059)],
                    0.008,
                    SILVER,
                );
                self.beam(
                    [bar_x + 0.08, bar_y - 0.1, z],
                    [x + 0.034, r + 0.128, z],
                    0.005,
                    TYRE,
                );
                if !bike {
                    self.beam(
                        [bar_x, bar_y, s * 0.205],
                        [bar_x + 0.093, bar_y + 0.205, s * 0.326],
                        0.009,
                        TRIM,
                    );
                    self.tube(
                        [bar_x + 0.113, bar_y + 0.205, s * 0.326],
                        [bar_x + 0.074, bar_y + 0.205, s * 0.326],
                        0.065,
                        10,
                        SILVER,
                    );
                }
            }
        }
        let lamp = if bike { 0.048 } else { 0.112 };
        self.tube(
            [bar_x + 0.047, bar_y - 0.108, 0.],
            [x - 0.064, bar_y - 0.108, 0.],
            lamp,
            14,
            TRIM,
        );
        self.tube(
            [x - 0.063, bar_y - 0.108, 0.],
            [x - 0.025, bar_y - 0.108, 0.],
            lamp * 0.88,
            14,
            HEAD,
        );
        self.part = 0;
        self.mudguard(-x, r, w * 0.565, paint);
        let seat = seat(kind);
        let post = [seat[0], seat[1] - 0.026, 0.];
        let head = [bar_x + 0.13, bar_y - 0.224, 0.];
        let crank = [-0.014, 0.296, 0.];
        for side in [-1., 1.] {
            let axle = [-x, r, side * (w * 0.5 + 0.02)];
            self.beam(post, axle, tube, if bike { paint } else { SILVER });
            self.beam(crank, axle, tube * 1.17, TRIM);
            if !bike {
                self.beam(
                    [-x + 0.086, r, side * 0.108],
                    [-x + 0.242, r + 0.326, side * 0.119],
                    0.029,
                    SILVER,
                );
                self.beam(
                    [0.052, 0.265, side * 0.078],
                    [0.052, 0.265, side * 0.244],
                    0.023,
                    BLACK,
                );
            }
        }
        if bike {
            self.beam(crank, post, 0.022, paint);
            self.beam(post, head, 0.024, paint);
            self.beam(crank, head, 0.026, paint);
            self.tube(
                [-0.014, 0.296, -0.102],
                [-0.014, 0.296, -0.081],
                0.093,
                14,
                SILVER,
            );
            for s in [-1., 1.] {
                self.beam(
                    [-0.014, 0.296 + s * 0.087, -0.094],
                    [-x, r + s * 0.041, -0.094],
                    0.007,
                    TRIM,
                );
                self.part = if s > 0. { 6 } else { 7 };
                self.beam(
                    [-0.014, 0.296, s * 0.116],
                    [-0.014, 0.296 + s * 0.149, s * 0.116],
                    0.013,
                    TRIM,
                );
                self.block(
                    [-0.014, 0.296 + s * 0.149, s * 0.16],
                    [0.083, 0.026, 0.106],
                    BLACK,
                );
                self.part = 0;
            }
            self.loft(
                &[
                    [-0.159, 0.83, 0.112, 0.068, 0.046],
                    [-0.14, 0.871, 0.154, 0.084, 0.057],
                ],
                HIDE,
            );
            self.block([-x - 0.075, 0.709, 0.], [0.048, 0.047, 0.079], TAIL);
            if self.near {
                self.beam([-0.647, 0.747, 0.], [-0.29, 0.747, 0.], 0.014, TRIM);
                for side in [-0.046, 0.046] {
                    self.beam([-x, r, side], [-0.594, 0.747, side], 0.011, TRIM);
                }
            }
        } else {
            self.block([-0.801, 0.711, 0.], [0.095, 0.09, 0.192], TAIL);
            self.block([-x - 0.113, 0.55, 0.], [0.052, 0.154, 0.181], IVORY);
            self.loft(
                &[
                    [-0.363, 0.695, 0.412, 0.141, 0.096],
                    [-0.363, 0.743, 0.429, 0.165, 0.096],
                    [-0.363, 0.79, 0.373, 0.137, 0.084],
                ],
                if moto { HIDE } else { BLACK },
            );
            self.beam(
                [-0.343, 0.296, 0.174],
                [-x - 0.159, 0.39, 0.204],
                0.068,
                SILVER,
            );
            self.beam([-0.29, 0.269, 0.163], [-0.51, 0.337, 0.189], 0.074, TRIM);
            if moto {
                self.beam(crank, head, 0.068, paint);
                self.beam(crank, post, 0.05, BLACK);
                self.loft(
                    &[
                        [0.229, 0.665, 0.25, 0.165, 0.12],
                        [0.215, 0.803, 0.282, 0.223, 0.167],
                        [0.224, 0.893, 0.188, 0.142, 0.102],
                        [0.213, 0.918, 0.159, 0.084, 0.069],
                    ],
                    paint,
                );
                self.block([0.04, 0.449, 0.], [0.439, 0.344, 0.347], BLACK);
                self.tube(
                    [0.053, 0.395, -0.196],
                    [0.053, 0.395, 0.196],
                    0.139,
                    14,
                    TRIM,
                );
                for j in 0..6 {
                    self.block(
                        [0.126, 0.502 + j as f32 * 0.027, 0.],
                        [0.194, 0.012, 0.37],
                        SILVER,
                    );
                }
                self.beam([0.268, 0.49, 0.129], [0.278, 0.225, 0.139], 0.026, CHROME);
                self.beam([0.28, 0.225, 0.139], [-0.314, 0.29, 0.167], 0.027, CHROME);
            } else {
                self.loft(
                    &[
                        [-0.391, 0.29, 0.189, 0.139, 0.106],
                        [-0.418, 0.486, 0.369, 0.236, 0.153],
                        [-0.407, 0.659, 0.381, 0.224, 0.128],
                        [-0.375, 0.704, 0.338, 0.154, 0.12],
                    ],
                    paint,
                );
                self.block([0.064, 0.244, 0.], [0.538, 0.093, 0.423], BLACK);
                self.loft(
                    &[
                        [0.264, 0.24, 0.093, 0.17, 0.053],
                        [0.405, 0.556, 0.072, 0.246, 0.051],
                        [0.486, 0.818, 0.069, 0.219, 0.038],
                        [0.461, 0.93, 0.077, 0.112, 0.03],
                    ],
                    paint,
                );
                self.beam([0.51, 0.477, 0.], [0.549, 0.886, 0.], 0.014, CHROME);
                for s in [-1., 1.] {
                    self.block([0.539, 0.774, s * 0.162], [0.058, 0.093, 0.062], AMBER);
                }
            }
        }
        self.part = 8; // Side stand folds back against the frame.
        self.beam([-0.208, 0.316, 0.], [-0.391, 0.026, 0.203], 0.014, TRIM);
    }

    pub(super) fn board(&mut self, paint: Enamel) {
        self.part = 13; // Flexible deck. Both trucks keep contact with the road.
        for (h, skin) in [(0.089, paint), (0.109, BLACK)] {
            let mut prev: Option<[P; 2]> = None;
            for [x, y, w] in [
                [-0.411, 0.058, 0.052],
                [-0.381, 0.046, 0.098],
                [-0.257, 0., 0.108],
                [0.247, 0., 0.108],
                [0.38, 0.053, 0.096],
                [0.41, 0.061, 0.055],
            ] {
                let p = [-1., 1.].map(|s| [x, h + y, s * w]);
                if let Some([a, b]) = prev {
                    self.face(&[a, b, p[1], p[0]], skin);
                }
                prev = Some(p);
            }
        }
        for s in [-1., 1.] {
            let x = s * 0.245;
            self.block([x, 0.066, 0.], [0.052, 0.058, 0.117], TRIM);
            self.beam([x, 0.035, -0.102], [x, 0.035, 0.102], 0.012, SILVER);
            self.part = if s > 0. { 11 } else { 12 };
            for t in [-1., 1.] {
                self.tube(
                    [x, 0.034, t * 0.064],
                    [x, 0.034, t * 0.102],
                    0.034,
                    12,
                    IVORY,
                );
                self.tube([x, 0.034, t * 0.099], [x, 0.034, t * 0.108], 0.014, 9, TRIM);
            }
            self.part = 13;
            self.block([s * 0.197, 0.111, 0.], [0.035, 0.005, 0.208], paint);
        }
    }

    pub(super) fn skates(&mut self, paint: Enamel, riding: bool) {
        for s in [-1., 1.] {
            let z = s * 0.119;
            self.part = if s > 0. { 4 } else { 5 };
            self.block([0., 0.077, z], [0.314, 0.052, 0.056], SILVER);
            self.part += 10; // Rolling wheel sets on the two moving boots.
            for i in 0..4 {
                let x = 0.085 * (i as f32 - 1.5);
                self.tube(
                    [x, 0.039, z - 0.021],
                    [x, 0.039, z + 0.021],
                    0.039,
                    10,
                    paint,
                );
                self.tube([x, 0.039, z - 0.026], [x, 0.039, z + 0.026], 0.023, 8, TYRE);
            }
            self.part -= 10;
            self.block([0., 0.103, z], [0.299, 0.026, 0.106], BLACK);
            if !riding {
                self.block([0., 0.166, z], [0.277, 0.128, 0.12], TRIM);
                self.block([-0.067, 0.268, z], [0.156, 0.19, 0.139], BLACK);
                for i in 0..3 {
                    self.block(
                        [0.043 - 0.047 * i as f32, 0.219 + 0.043 * i as f32, z],
                        [0.043, 0.024, 0.15],
                        paint,
                    );
                }
            }
        }
    }
}
