//! Bent sheet metal, sill returns and glazing. Side panels follow both
//! tyre arches. Axles use the same centres as the driving model.
use super::*;

impl Model {
    fn wheels(&mut self, kind: Kind, width: f32) {
        let axle = kind.chassis().axles * 0.5;
        let track = tyres::half_track(kind);
        let r = radius(kind);
        for end in [-1., 1.] {
            self.part = if end > 0. { 1 } else { 2 };
            for side in [-1., 1.] {
                self.wheel(
                    [end * axle, r, side * track],
                    r,
                    width,
                    if kind == Kind::Car { 6 } else { 8 },
                    false,
                );
            }
        }
        self.part = 0;
    }

    fn plate(&mut self, x: f32, y: f32) {
        if !self.near {
            return;
        }
        let f = x.signum();
        self.block([x, y, 0.], [0.023, 0.134, 0.471], BLACK);
        // A single enamel face. Pass the reading coordinates as colours to
        // keep the markings attached through body pitch and roll. Both ends
        // read left to right when viewed from outside.
        let uv = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
        let start = self.colors.len();
        self.face(
            &uv.map(|[u, v]| [x + f * 0.014, y + (0.5 - v) * 0.11, f * (0.5 - u) * 0.447]),
            Enamel(0, 9),
        );
        for (rgb, [u, v]) in self.colors[start..]
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(uv)
        {
            rgb[0] = u;
            rgb[1] = v;
        }
    }

    fn car_side(&mut self, side: f32, paint: Enamel, wagon: bool) {
        let axle = Kind::Car.chassis().axles * 0.5;
        let mut stations = vec![[-2.097, 0.235, 0.704], [-1.909, 0.183, 0.835]];
        for x in [-axle, axle] {
            stations.push([x - 0.395, 0.181, 0.871]);
            for j in 0..=10 {
                let (s, c) = (PI * j as f32 / 10.).sin_cos();
                stations.push([x - 0.384 * c, 0.33 + 0.384 * s, 0.882]);
            }
            stations.push([x + 0.395, 0.181, 0.871]);
        }
        stations.extend([[1.88, 0.185, 0.834], [2.098, 0.262, 0.69]]);
        let mut prev: Option<[P; 6]> = None;
        for [x, y, width] in stations {
            let top = 0.827 + 0.035 * (1. - x * 0.42) - 0.027 * x.powi(2);
            let row = [
                [x, y, side * (width - 0.107)],
                [x, y, side * width],
                [x, 0.69 * y + 0.31 * top, side * (width + 0.007)],
                [x, top - 0.027, side * (width - 0.009)],
                [x, top + 0.018, side * (width - 0.051)],
                [x, top + 0.057, 0.],
            ];
            if let Some(last) = prev {
                for i in 0..5 {
                    self.face(
                        &[last[i], row[i], row[i + 1], last[i + 1]],
                        if i == 0 { TYRE } else { paint },
                    );
                }
                if self.near && (y > 0.32 || last[1][1] > 0.32) {
                    self.beam(last[1], row[1], 0.014, BLACK);
                }
            }
            prev = Some(row);
        }
        // A black gasket behind the complete side light. The two pieces
        // of glass are slightly inset inside the body-coloured pillars.
        let z = |width| side * width;
        let rear = if wagon { -1.744 } else { -1.52 };
        let high = if wagon { -1.505 } else { -0.912 };
        let glass_row = [
            [rear, 0.879, z(0.813)],
            [high, 1.371, z(0.672)],
            [0.30, 1.397, z(0.667)],
            [0.993, 0.878, z(0.809)],
        ];
        self.face(&glass_row, GLASS);
        let [a, b, c, d] = glass_row;
        for (from, to, r) in [(a, b, 0.052), (b, c, 0.046), (c, d, 0.047), (d, a, 0.03)] {
            self.beam(from, to, r, paint);
        }
        self.beam(
            [-0.226, 0.887, z(0.819)],
            [-0.27, 1.381, z(0.685)],
            0.043,
            BLACK,
        );
        self.beam(
            [rear, 0.859, z(0.839)],
            [1.038, 0.859, z(0.833)],
            0.013,
            CHROME,
        );
        self.block([0., 0.225, z(0.864)], [1.78, 0.107, 0.048], TRIM);
        // Exterior mirror, door cuts, pull handles and a side repeater.
        self.beam(
            [0.802, 0.919, z(0.802)],
            [0.786, 0.959, z(0.957)],
            0.025,
            BLACK,
        );
        self.block([0.76, 0.962, z(0.947)], [0.133, 0.107, 0.192], paint);
        self.block([0.688, 0.962, z(0.947)], [0.016, 0.084, 0.168], SILVER);
        self.block([1.01, 0.73, z(0.877)], [0.142, 0.041, 0.028], AMBER);
        if wagon {
            self.beam(
                [-1.034, 0.882, z(0.825)],
                [-1.084, 1.383, z(0.688)],
                0.026,
                BLACK,
            );
            self.beam(
                [-1.39, 1.471, z(0.542)],
                [0.082, 1.493, z(0.542)],
                0.022,
                SILVER,
            );
        }
        if self.near {
            for k in [-0.23, 0.853] {
                self.beam([k, 0.285, z(0.883)], [k, 0.827, z(0.88)], 0.007, TRIM);
            }
            for x in [-1.033, -0.05] {
                self.block([x, 0.765, z(0.884)], [0.156, 0.037, 0.025], BLACK);
                self.block([x, 0.774, z(0.901)], [0.139, 0.021, 0.016], CHROME);
            }
            for x in [0.148, 0.256] {
                self.beam(
                    [x, 0.91, z(0.82)],
                    [x - 0.41, 1.343, z(0.688)],
                    0.008,
                    Enamel(0x475865, 3),
                );
            }
        }
    }

    pub(super) fn car(&mut self, paint: Enamel, variant: usize) {
        self.wheels(Kind::Car, 0.218);
        self.block([0., 0.232, 0.], [4.072, 0.177, 1.255], TYRE);
        self.block([0., 0.537, 0.], [4.135, 0.41, 1.313], BLACK);
        let wagon = matches!(variant, 0 | 4 | 5 | 9);
        let rear = if wagon { -1.744 } else { -1.52 };
        let high = if wagon { -1.505 } else { -0.912 };
        self.loft(
            &[
                [
                    (rear + 0.985) * 0.5,
                    0.812,
                    (0.985 - rear) * 0.5,
                    0.802,
                    0.165,
                ],
                [
                    (rear + 0.985) * 0.5,
                    0.889,
                    (0.985 - rear) * 0.5,
                    0.798,
                    0.136,
                ],
                [
                    (high + 0.274) * 0.5,
                    1.39,
                    (0.274 - high) * 0.5,
                    0.657,
                    0.104,
                ],
            ],
            GLASS,
        );
        self.loft(
            &[
                [
                    (high + 0.30) * 0.5,
                    1.37,
                    (0.30 - high) * 0.5 + 0.037,
                    0.692,
                    0.128,
                ],
                [
                    (high + 0.30) * 0.5,
                    1.425,
                    (0.30 - high) * 0.5 + 0.021,
                    0.659,
                    0.179,
                ],
                [
                    (high + 0.30) * 0.5,
                    1.469,
                    (0.30 - high) * 0.5 - 0.137,
                    0.549,
                    0.215,
                ],
            ],
            paint,
        );
        for side in [-1., 1.] {
            self.car_side(side, paint, wagon);
            let rear = [-2.071, 0.493, side * 0.61];
            self.block(rear, [0.097, 0.504, 0.279], paint);
            self.block([2.056, 0.51, side * 0.611], [0.122, 0.423, 0.249], paint);
            self.block([2.105, 0.612, side * 0.552], [0.058, 0.191, 0.369], TRIM);
            self.block([2.13, 0.623, side * 0.54], [0.038, 0.112, 0.303], HEAD);
            self.block([2.133, 0.621, side * 0.716], [0.023, 0.102, 0.049], AMBER);
            self.block([-2.126, 0.651, side * 0.563], [0.04, 0.171, 0.341], TAIL);
            self.block([-2.15, 0.662, side * 0.448], [0.022, 0.072, 0.102], AMBER);
            self.block(
                [-2.149, 0.613, side * 0.693],
                [0.024, 0.041, 0.074],
                Enamel(0xacafb8, 8),
            );
            if self.near {
                self.beam(
                    [1., 0.873, side * 0.11],
                    [0.968, 0.915, side * 0.604],
                    0.012,
                    BLACK,
                );
                self.beam(
                    [1.069, 0.888, side * 0.59],
                    [2., 0.775, side * 0.525],
                    0.009,
                    TRIM,
                );
                self.tube(
                    [2.124, 0.616, side * 0.499],
                    [2.157, 0.616, side * 0.499],
                    0.05,
                    12,
                    HEAD,
                );
            }
        }
        for end in [-1., 1.] {
            self.block([2.061 * end, 0.326, 0.], [0.164, 0.245, 1.408], paint);
            self.block([2.093 * end, 0.249, 0.], [0.111, 0.091, 1.499], BLACK);
            self.block([2.078 * end, 0.608, 0.], [0.096, 0.326, 1.248], paint);
            self.block([2.142 * end, 0.422, 0.], [0.043, 0.056, 1.496], CHROME);
        }
        self.block([2.135, 0.583, 0.], [0.037, 0.245, 0.782], TYRE);
        for i in 0..4 {
            self.block(
                [2.157, 0.49 + 0.064 * i as f32, 0.],
                [0.018, 0.011, 0.767],
                SILVER,
            );
        }
        self.plate(2.16, 0.343);
        self.plate(-2.136, 0.616);
        self.tube(
            [-2.04, 0.157, 0.52],
            [-2.16, 0.157, 0.52],
            0.057,
            10,
            SILVER,
        );
        if self.near {
            // The blade rests against the glazed tailgate, clear of the
            // shelf and below the high stop light.
            if wagon {
                let back = |h: f32, z| [rear + (high - rear) * h - 0.019, 0.889 + h * 0.501, z];
                self.beam(back(0.074, -0.032), back(0.22, 0.25), 0.021, BLACK);
                self.beam(back(0.18, 0.048), back(0.259, 0.52), 0.013, TYRE);
                self.block(back(0.888, 0.), [0.023, 0.037, 0.338], Enamel(0x70151a, 11));
            }
            self.beam(
                [high + 0.237, 1.419, 0.],
                [high + 0.06, 1.721, 0.],
                0.009,
                BLACK,
            );
        }
        if variant == 2 {
            self.block([-0.22, 1.526, 0.], [0.271, 0.154, 0.532], HEAD);
            for side in [-0.897, 0.897] {
                for i in 0..14 {
                    self.block(
                        [
                            -0.817 + i as f32 * 0.124,
                            0.497 + 0.054 * (i % 2) as f32,
                            side,
                        ],
                        [0.121, 0.058, 0.012],
                        BLACK,
                    );
                }
            }
        }
    }

    pub(super) fn truck(&mut self, paint: Enamel) {
        self.wheels(Kind::Truck, 0.273);
        self.block([0., 0.42, 0.], [5.534, 0.258, 1.302], TYRE);
        self.block([-1.043, 0.82, 0.], [3.604, 0.116, 1.864], TRIM);
        self.loft(
            &[
                [-1.042, 0.873, 1.823, 0.95, 0.051],
                [-1.042, 2.72, 1.823, 0.95, 0.051],
                [-1.042, 2.777, 1.779, 0.902, 0.092],
            ],
            IVORY,
        );
        self.loft(
            &[
                [1.878, 0.83, 0.99, 0.93, 0.106],
                [1.86, 1.296, 0.998, 0.931, 0.118],
            ],
            paint,
        );
        self.loft(
            &[
                [1.84, 1.284, 0.968, 0.905, 0.089],
                [1.735, 2.072, 0.819, 0.834, 0.121],
            ],
            GLASS,
        );
        self.loft(
            &[
                [1.73, 2.043, 0.852, 0.891, 0.138],
                [1.73, 2.156, 0.846, 0.886, 0.159],
                [1.716, 2.235, 0.737, 0.787, 0.167],
            ],
            paint,
        );
        self.block([2.606, 0.621, 0.], [0.48, 0.536, 1.802], paint);
        self.block([2.78, 0.399, 0.], [0.215, 0.198, 1.893], BLACK);
        self.block([2.865, 0.852, 0.], [0.062, 0.582, 1.05], TYRE);
        for i in 0..5 {
            self.block(
                [2.905, 0.652 + 0.1 * i as f32, 0.],
                [0.033, 0.019, 1.021],
                SILVER,
            );
        }
        self.block([-2.83, 0.596, 0.], [0.154, 0.388, 1.87], TRIM);
        for s in [-1., 1.] {
            self.beam(
                [2.723, 1.266, s * 0.869],
                [2.509, 2.096, s * 0.813],
                0.069,
                paint,
            );
            self.block([1.147, 1.592, s * 0.866], [0.432, 1.105, 0.092], paint);
            self.block([1.034, 0.616, s * 0.806], [0.466, 0.515, 0.214], paint);
            self.block([-0.619, 0.581, s * 0.731], [0.961, 0.332, 0.308], SILVER);
            self.block([2.847, 0.721, s * 0.711], [0.081, 0.156, 0.328], HEAD);
            self.block([2.862, 0.868, s * 0.779], [0.069, 0.068, 0.169], AMBER);
            self.block([-2.917, 0.629, s * 0.67], [0.04, 0.159, 0.334], TAIL);
            self.block(
                [-2.931, 0.629, s * 0.551],
                [0.027, 0.093, 0.078],
                Enamel(0xc0c6d2, 8),
            );
            self.beam(
                [2.539, 1.571, s * 0.87],
                [2.577, 1.571, s * 1.074],
                0.029,
                BLACK,
            );
            self.block([2.577, 1.626, s * 1.041], [0.12, 0.338, 0.126], BLACK);
            self.block([2.509, 1.626, s * 1.041], [0.022, 0.3, 0.12], SILVER);
            for h in [0.895, 2.68] {
                self.block([-1.04, h, s * 0.953], [3.562, 0.066, 0.021], SILVER);
            }
            self.block([-1.04, 1.258, s * 0.962], [3.588, 0.17, 0.019], paint);
            self.block(
                [-1.04, 1.105, s * 0.961],
                [3.583, 0.059, 0.02],
                Enamel(0xad741d, 1),
            );
            let z = s * 0.972;
            for t in [-0.17, 0., 0.17] {
                for d in [-1., 1.] {
                    self.beam(
                        [-0.87 + t, 1.976, z],
                        [-1.113 + t, 1.976 + d * 0.262, z],
                        0.041,
                        paint,
                    );
                }
            }
            if self.near {
                // Recessed quarter light, rain channel, window seals and
                // the runner below the cab step, visible from pavement level.
                let skirt = |x, y| [x, y, s * 0.953];
                self.beam(skirt(1.363, 0.884), skirt(1.363, 1.303), 0.009, TYRE);
                self.beam(skirt(1.363, 1.303), skirt(2.717, 1.303), 0.021, RUBBER);
                self.beam(skirt(2.57, 0.883), skirt(2.646, 1.291), 0.009, TYRE);
                self.beam(skirt(1.373, 0.929), skirt(2.573, 0.929), 0.012, TRIM);
                self.beam(
                    [1.309, 2.081, s * 0.891],
                    [2.476, 2.081, s * 0.891],
                    0.016,
                    TRIM,
                );
                self.beam(
                    [2.26, 1.32, s * 0.908],
                    [2.203, 2.047, s * 0.84],
                    0.022,
                    BLACK,
                );
                self.block([1.053, 0.358, s * 0.925], [0.546, 0.074, 0.153], BLACK);
                self.block([1.055, 0.408, s * 0.949], [0.464, 0.03, 0.098], SILVER);
                for i in 0..9 {
                    self.block(
                        [0.874 + 0.045 * i as f32, 0.421, s * 0.974],
                        [0.018, 0.012, 0.041],
                        TYRE,
                    );
                }
                self.block(skirt(2.403, 1.116), [0.149, 0.056, 0.03], AMBER);
                self.block([2.062, 2.223, s * 0.697], [0.223, 0.052, 0.119], MARKER);
                self.block([0.941, 1.509, s * 0.924], [0.179, 0.326, 0.041], BLACK);
                for h in 0..5 {
                    self.block(
                        [0.942, 1.394 + 0.054 * h as f32, s * 0.952],
                        [0.171, 0.022, 0.024],
                        TRIM,
                    );
                }
                for x in [-2.755, -1.795, 0.653] {
                    self.block([x, 0.885, s * 0.978], [0.118, 0.058, 0.039], MARKER);
                }
                self.block([-2.877, 2.657, s * 0.73], [0.042, 0.057, 0.162], TAIL);
                self.block([-2.909, 1.786, s * 0.822], [0.071, 1.744, 0.04], SILVER);
                self.block([-2.926, 1.503, s * 0.245], [0.062, 0.042, 0.224], TRIM);
                self.block([-2.937, 0.796, s * 0.659], [0.047, 0.044, 0.466], AMBER);
                for i in 0..20 {
                    self.block(
                        [-2.73 + i as f32 * 0.177, 1.804, s * 0.952],
                        [0.018, 1.689, 0.012],
                        Enamel(0xcec6bb, 0),
                    );
                }
                self.block([-2.879, 1.814, s * 0.417], [0.029, 1.822, 0.789], IVORY);
                self.beam(
                    [-2.919, 1., s * 0.165],
                    [-2.919, 2.58, s * 0.165],
                    0.024,
                    SILVER,
                );
                for y in [1.174, 1.87, 2.469] {
                    self.block([-2.915, y, s * 0.738], [0.067, 0.077, 0.26], TRIM);
                }
                self.block([1.456, 1.131, s * 0.951], [0.197, 0.058, 0.052], BLACK);
                self.beam(
                    [2.806, 1.326, s * 0.109],
                    [2.724, 1.483, s * 0.636],
                    0.016,
                    TYRE,
                );
            }
        }
        self.plate(-2.921, 0.622);
        self.plate(2.896, 0.406);
    }
}
