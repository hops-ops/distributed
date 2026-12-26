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

    pub(super) fn plate(&mut self, x: f32, y: f32) {
        if !self.near {
            return;
        }
        let f = x.signum();
        self.block([x, y, 0.], [0.023, 0.134, 0.471], BLACK);
        // A single enamel face. Pass the reading coordinates as colours to
        // keep the markings attached through body pitch and roll. Both ends
        // read left to right when viewed from outside.
        let uv = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
        let start = self.body.colors.len();
        self.face(
            &uv.map(|[u, v]| [x + f * 0.014, y + (0.5 - v) * 0.11, f * (0.5 - u) * 0.447]),
            Enamel(0, 9),
        );
        for (rgb, [u, v]) in self.body.colors[start..]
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
        // Split the belt and skin at the B-pillar and front hinge.
        stations.splice(15..15, [[-0.23, 0.181, 0.871], [0.853, 0.181, 0.871]]);
        let tag = 16 + u8::from(side > 0.);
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
                let leaf = last[0][0] >= -0.896 && x <= 0.854;
                if leaf {
                    self.part = if x <= -0.23 { tag + 2 } else { tag };
                }
                for i in 0..if leaf { 4 } else { 5 } {
                    self.face(
                        &[last[i], row[i], row[i + 1], last[i + 1]],
                        if i == 0 { TYRE } else { paint },
                    );
                }
                self.part = 0;
                if self.near && (y > 0.32 || last[1][1] > 0.32) {
                    // Two connected strips wrap the arch. A narrow
                    // rolled lip throws a highlight above the rubber seal.
                    let lip = |p: P, scale: f32, offset: f32| {
                        let centre = p[0].signum() * axle;
                        [
                            centre + (p[0] - centre) * scale,
                            0.33 + (p[1] - 0.33) * scale,
                            side * (0.886 + offset),
                        ]
                    };
                    for (a, b, c, d, skin) in [
                        (0.994, 1.059, 0., 0.011, BLACK),
                        (1.059, 1.089, 0.011, 0.005, paint),
                    ] {
                        self.face(
                            &[
                                lip(last[1], a, c),
                                lip(row[1], a, c),
                                lip(row[1], b, d),
                                lip(last[1], b, d),
                            ],
                            skin,
                        );
                    }
                }
            }
            prev = Some(row);
        }
        // A black gasket behind the complete side light. The two pieces
        // of glass are slightly inset inside the body-coloured pillars.
        let z = |width| side * width;
        let rear = if wagon { -1.744 } else { -1.52 };
        let high = if wagon { -1.505 } else { -0.912 };
        let a = [rear, 0.879, z(0.813)];
        let b = [high, 1.371, z(0.672)];
        let c = [0.30, 1.397, z(0.667)];
        let d = [0.993, 0.878, z(0.809)];
        let lower = [-0.226, 0.879, z(0.812)];
        let upper = [-0.27, 1.389, z(0.67)];
        let quarter = [-1.133, 0.879, z(0.813)];
        let quarter_top = if wagon { [-1.044, 1.379, z(0.678)] } else { b };
        if wagon {
            self.face(&[a, b, quarter_top, quarter], GLASS);
        } else {
            self.face(&[a, b, quarter], GLASS);
        }
        for (from, to, r) in [
            (a, b, 0.052),
            (b, c, 0.046),
            (c, d, 0.047),
            (a, quarter, 0.03),
        ] {
            self.beam(from, to, r, paint);
        }
        self.beam(lower, upper, 0.043, BLACK);
        self.beam(
            [rear, 0.859, z(0.839)],
            [-1.133, 0.859, z(0.839)],
            0.013,
            CHROME,
        );
        // Window, weather seals, outer lip, inner card and handle all
        // belong to the same leaf. The jamb and sill stay on the car.
        self.part = tag + 2;
        self.face(&[quarter, quarter_top, upper, lower], GLASS);
        self.beam(quarter, lower, 0.031, paint);
        self.beam(quarter, quarter_top, 0.022, BLACK);
        self.beam(quarter_top, upper, 0.022, BLACK);
        self.beam(upper, lower, 0.024, BLACK);
        self.beam(
            [-1.133, 0.859, z(0.839)],
            [-0.23, 0.859, z(0.836)],
            0.013,
            CHROME,
        );
        self.face(
            &[
                [-0.895, 0.475, z(0.877)],
                [-1.133, 0.869, z(0.835)],
                [-0.895, 0.858, z(0.834)],
            ],
            paint,
        );
        self.part = tag;
        self.face(&[lower, upper, c, d], GLASS);
        self.beam(lower, d, 0.03, paint);
        self.beam(lower, upper, 0.024, BLACK);
        self.beam(upper, c, 0.022, BLACK);
        self.beam(c, d, 0.024, BLACK);
        self.beam(
            [-0.23, 0.859, z(0.836)],
            [1.021, 0.859, z(0.833)],
            0.013,
            CHROME,
        );
        self.part = 0;
        if self.near {
            self.block([-0.226, 0.553, z(0.778)], [0.072, 0.639, 0.102], BLACK);
            for (piece, l, r) in [(tag, -0.228, 0.851), (tag + 2, -0.893, -0.232)] {
                self.part = piece;
                self.door_card(l, r, 0.252, 0.828, z(0.812));
            }
            self.part = 0;
        }
        self.block([0., 0.225, z(0.864)], [1.78, 0.107, 0.048], TRIM);
        self.part = tag;
        // Exterior mirror, door cuts, pull handles and a side repeater.
        self.beam(
            [0.802, 0.919, z(0.802)],
            [0.786, 0.959, z(0.957)],
            0.025,
            BLACK,
        );
        self.loft_at(
            z(0.938),
            &[
                [0.745, 0.907, 0.046, 0.083, 0.036],
                [0.765, 0.941, 0.077, 0.106, 0.039],
                [0.761, 0.992, 0.075, 0.111, 0.037],
                [0.744, 1.028, 0.056, 0.083, 0.043],
            ],
            paint,
        );
        self.block([0.685, 0.966, z(0.938)], [0.016, 0.088, 0.170], BLACK);
        self.block([0.676, 0.966, z(0.938)], [0.006, 0.075, 0.150], SILVER);
        self.part = 0;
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
            for (piece, x, len) in [(tag, 0.311, 1.076), (tag + 2, -0.561, 0.659)] {
                self.part = piece;
                self.block([x, 0.384, z(0.891)], [len, 0.046, 0.017], TRIM);
                self.block([x, 0.401, z(0.902)], [len, 0.009, 0.008], SILVER);
            }
            self.part = tag + 2;
            self.beam(
                [-1.186, 0.792, z(0.883)],
                [-0.892, 0.484, z(0.896)],
                0.006,
                TRIM,
            );
            self.beam(
                [-0.892, 0.484, z(0.896)],
                [-0.881, 0.249, z(0.883)],
                0.006,
                TRIM,
            );
            self.part = tag;
            for k in [-0.23, 0.853] {
                self.beam([k, 0.285, z(0.883)], [k, 0.827, z(0.88)], 0.007, TRIM);
            }
            for x in [-1.033, -0.05] {
                self.part = if x < -0.5 { tag + 2 } else { tag };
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
        self.part = 0;
    }

    pub(super) fn car(&mut self, paint: Enamel, variant: usize) {
        self.wheels(Kind::Car, 0.218);
        self.block([0., 0.232, 0.], [4.072, 0.177, 1.255], TYRE);
        for x in [-1.5, 1.5] {
            self.block([x, 0.501, 0.], [1.036, 0.328, 1.284], BLACK);
        }
        self.block([0., 0.287, 0.], [2.026, 0.085, 1.731], TYRE);
        let wagon = matches!(variant, 0 | 4 | 5 | 9);
        let rear = if wagon { -1.744 } else { -1.52 };
        let high = if wagon { -1.505 } else { -0.912 };
        self.screen([0.993, 0.877, 0.811], [0.30, 1.397, 0.667]);
        self.screen([rear, 0.879, 0.813], [high, 1.371, 0.672]);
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
        }
        self.car_ends(paint, wagon);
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
                    self.part = 16 + u8::from(side > 0.) + 2 * u8::from(i < 5);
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
        self.part = 0;
    }

    // At junction distance the cab and box are still clearly visible.
    // One quad per strip keeps the door seals, locking gear and safety
    // markings at that distance without carrying the close-up hardware.
    fn freight_doors(&mut self, side: f32) {
        let near = self.near;
        let mut strip = |x: f32, y: f32, z: f32, h: f32, w: f32, color| {
            let z = z * side;
            self.face(
                &[
                    [x, y - h, z - w],
                    [x, y - h, z + w],
                    [x, y + h, z + w],
                    [x, y + h, z - w],
                ],
                color,
            );
        };
        strip(-2.897, 1.77, 0.017, 0.893, 0.017, RUBBER);
        strip(-2.897, 1.77, 0.824, 0.893, 0.018, TRIM);
        strip(-2.898, 1.003, 0.433, 0.026, 0.386, Enamel(0xd2d6cd, 2));
        for z in [0.111, 0.375, 0.639] {
            strip(-2.901, 1.003, z, 0.026, 0.064, Enamel(0xe33921, 14));
        }
        strip(-2.897, 2.611, 0.42, 0.014, 0.392, TRIM);
        if !near {
            strip(-2.908, 1.772, 0.165, 0.821, 0.028, TRIM);
            strip(-2.913, 1.503, 0.245, 0.039, 0.125, BLACK);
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
        self.block([1.858, 0.858, 0.], [1.922, 0.114, 1.797], BLACK);
        self.block([1.127, 1.437, 0.], [0.447, 1.229, 1.669], paint);
        self.block([2.699, 1.041, 0.], [0.309, 0.508, 1.824], paint);
        self.screen([2.808, 1.284, 0.905], [2.554, 2.072, 0.834]);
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
            self.freight_doors(s);
            self.block([-2.877, 2.657, s * 0.73], [0.042, 0.057, 0.162], TAIL);
            self.block(
                [-2.931, 0.629, s * 0.551],
                [0.027, 0.093, 0.078],
                Enamel(0xc0c6d2, 8),
            );
            let tag = 16 + u8::from(s > 0.);
            self.part = tag;
            self.block([1.961, 1.084, s * 0.894], [1.217, 0.431, 0.085], paint);
            self.face(
                &[
                    [1.35, 1.294, s * 0.912],
                    [1.35, 2.077, s * 0.834],
                    [2.554, 2.072, s * 0.834],
                    [2.731, 1.294, s * 0.906],
                ],
                GLASS,
            );
            self.beam(
                [1.35, 1.29, s * 0.93],
                [1.35, 2.063, s * 0.841],
                0.025,
                BLACK,
            );
            self.beam(
                [1.35, 2.063, s * 0.841],
                [2.554, 2.072, s * 0.834],
                0.025,
                BLACK,
            );
            if self.near {
                self.door_card(1.37, 2.55, 0.901, 1.283, s * 0.856);
            }
            self.beam(
                [2.539, 1.571, s * 0.87],
                [2.577, 1.571, s * 1.074],
                0.029,
                BLACK,
            );
            self.block([2.577, 1.626, s * 1.041], [0.12, 0.338, 0.126], BLACK);
            self.block([2.509, 1.626, s * 1.041], [0.022, 0.3, 0.12], SILVER);
            self.part = 0;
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
                self.part = tag;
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
                self.part = 0;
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
                self.part = tag;
                self.block([1.456, 1.131, s * 0.951], [0.197, 0.058, 0.052], BLACK);
                self.part = 0;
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
