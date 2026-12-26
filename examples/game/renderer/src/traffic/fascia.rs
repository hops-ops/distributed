//! Pressed ends share their plan curvature with the lenses, air intakes
//! and trim. The registration recess stays flat so the plate reads well.
use super::*;

const GRILLE: Enamel = Enamel(0x181d23, 13);
const REFLECTOR: Enamel = Enamel(0xcf2418, 14);

fn point(end: f32, x: f32, y: f32, z: f32) -> P {
    let turn = (z.abs() - 0.50).max(0.);
    [end * (x - 0.043 * z * z - 0.90 * turn * turn), y, z]
}

impl Model {
    /// Roll the bumper corners back into the wheel arch. Each band is a
    /// horizontal station (height, outer reach, half-width, finish below).
    fn apron(&mut self, end: f32, paint: Enamel) {
        let front = end > 0.;
        let top = if front { 0.746 } else { 0.799 };
        let sections = [
            [0.163, 2.064, 0.715],
            [0.194, 2.169, 0.789],
            [0.227, 2.173, 0.813],
            [0.246, 2.151, 0.822],
            [0.313, 2.187, 0.831],
            [0.412, 2.195, 0.837],
            [0.448, 2.179, 0.835],
            [0.464, 2.154, 0.832],
            [0.479, 2.154, 0.83],
            [0.516, 2.125, 0.818],
            [top - 0.067, 2.135, 0.807],
            [top - 0.032, 2.119, 0.780],
            [top, 2.066, 0.731],
        ];
        let finishes = [
            TYRE, BLACK, TRIM, paint, paint, paint, BLACK, BLACK, paint, paint, paint, paint,
        ];
        let bands = if self.near {
            &[
                -1., -0.94, -0.84, -0.65, -0.39, 0., 0.39, 0.65, 0.84, 0.94, 1.,
            ][..]
        } else {
            &[-1., -0.82, 0., 0.82, 1.][..]
        };
        let edge = |[y, x, width]: P| {
            let mut row = Vec::with_capacity(bands.len() + 2);
            let return_x = if front { 1.835 } else { 1.85 };
            row.push([end * return_x, y, -width * 1.012]);
            for &j in bands {
                row.push(point(end, x, y, j * width));
            }
            row.push([end * return_x, y, width * 1.012]);
            row
        };
        let mut lower = edge(sections[0]);
        for (section, skin) in sections[1..].iter().zip(finishes) {
            let upper = edge(*section);
            for (a, b) in lower.windows(2).zip(upper.windows(2)) {
                self.face(&[a[0], b[0], b[1], a[1]], skin);
            }
            lower = upper;
        }
        // Horizontal shoulder over the wraparound lamps.
        self.face(&lower, paint);
    }

    /// A clipped-corner panel, bordered by a thin bevel. The face follows
    /// the same curve as the sheet metal below it.
    fn insert_panel(
        &mut self,
        end: f32,
        [x, y, z]: P,
        [w, h]: [f32; 2],
        rim: Enamel,
        lens: Enamel,
    ) {
        let corners = |inset: f32| {
            let r = (0.034_f32).min(h * 0.37).min(w * 0.24);
            let (a, b) = (w * 0.5 - inset, h * 0.5 - inset);
            let d = (r - inset * 0.56).max(0.);
            [
                [-a + d, -b],
                [a - d, -b],
                [a, -b + d],
                [a, b - d],
                [a - d, b],
                [-a + d, b],
                [-a, b - d],
                [-a, -b + d],
            ]
            .map(|[u, v]| point(end, x + inset * 0.67, y + v, z + u))
        };
        let outer = corners(0.);
        let inner = corners((h.min(w) * 0.129).min(0.015));
        if self.near {
            self.join(&outer, &inner, rim);
        }
        self.face(if self.near { &inner } else { &outer }, lens);
    }

    pub(super) fn car_ends(&mut self, paint: Enamel, wagon: bool) {
        for end in [-1., 1.] {
            self.apron(end, paint);
        }
        // Upper intake, lower valance and twin projector units. Narrow
        // facets around the lenses catch a moving glint when turning.
        self.insert_panel(1., [2.151, 0.605, 0.], [0.757, 0.207], SILVER, GRILLE);
        self.insert_panel(1., [2.204, 0.335, 0.], [1.03, 0.148], BLACK, GRILLE);
        self.insert_panel(-1., [2.143, 0.613, 0.], [0.614, 0.203], TRIM, BLACK);
        self.insert_panel(-1., [2.202, 0.272, 0.], [1.248, 0.099], TRIM, TYRE);
        for side in [-1., 1.] {
            let z = |v: f32| v * side;
            self.insert_panel(1., [2.148, 0.619, z(0.537)], [0.344, 0.155], TRIM, HEAD);
            self.insert_panel(1., [2.151, 0.625, z(0.742)], [0.073, 0.129], BLACK, AMBER);
            self.insert_panel(1., [2.202, 0.341, z(0.645)], [0.171, 0.124], BLACK, GRILLE);
            self.insert_panel(-1., [2.153, 0.644, z(0.569)], [0.436, 0.211], TRIM, TAIL);
            self.insert_panel(-1., [2.174, 0.678, z(0.709)], [0.126, 0.079], TAIL, AMBER);
            self.insert_panel(
                -1.,
                [2.211, 0.367, z(0.641)],
                [0.168, 0.044],
                BLACK,
                REFLECTOR,
            );
            if self.near {
                self.insert_panel(
                    -1.,
                    [2.172, 0.597, z(0.421)],
                    [0.101, 0.067],
                    TAIL,
                    Enamel(0xc4c5cc, 8),
                );
                self.insert_panel(
                    1.,
                    [2.219, 0.349, z(0.653)],
                    [0.110, 0.054],
                    TRIM,
                    Enamel(0xdbd5af, 7),
                );
                self.beam(
                    [1.001, 0.873, z(0.11)],
                    [0.968, 0.915, z(0.604)],
                    0.01,
                    BLACK,
                );
                // Pressed hood ridges follow the crown, tapering to the
                // inner corner of each headlamp.
                let crown = |x: f32, z: f32| 0.919 - 0.0147 * x - 0.027 * x * x - 0.051 * z;
                for [a, b] in [[1.025, 1.58], [1.58, 2.076]] {
                    let section = |x: f32| {
                        let w = 0.756 - 0.128 * x;
                        let y = crown(x, w);
                        [
                            [x, y + 0.001, z(w - 0.046)],
                            [x, y + 0.013, z(w + 0.003)],
                            [x, y - 0.004, z(w + 0.028)],
                        ]
                    };
                    let lo = section(a);
                    let hi = section(b);
                    for i in [0, 1] {
                        self.face(&[lo[i], hi[i], hi[i + 1], lo[i + 1]], paint);
                    }
                }
                for end in [-1., 1.] {
                    self.beam(
                        point(end, 2.165, 0.468, z(0.062)),
                        point(end, 2.165, 0.468, z(0.655)),
                        0.006,
                        CHROME,
                    );
                }
                self.beam(
                    [-2.129, 0.76, z(0.334)],
                    [-2.108, 0.493, z(0.338)],
                    0.006,
                    TRIM,
                );
                if wagon {
                    self.block([-1.504, 1.419, z(0.49)], [0.17, 0.026, 0.034], BLACK);
                }
            }
        }
        self.plate(2.217, 0.335);
        self.plate(-2.161, 0.608);
        if self.near {
            // Winged enamel badge and latch below the tailgate lip.
            for i in 0..3 {
                self.block(
                    [2.168, 0.554 + 0.051 * i as f32, 0.],
                    [0.009, 0.009, 0.682],
                    TRIM,
                );
            }
            self.insert_panel(1., [2.181, 0.616, 0.], [0.128, 0.082], CHROME, paint);
            self.block([2.195, 0.616, 0.], [0.006, 0.015, 0.087], CHROME);
            self.block([-2.148, 0.728, 0.], [0.053, 0.034, 0.289], TRIM);
            self.block([-2.178, 0.737, 0.], [0.009, 0.019, 0.269], SILVER);
            self.block(
                [-2.17, 0.708, 0.],
                [0.017, 0.013, 0.097],
                Enamel(0xffebbf, 7),
            );
            self.tube(
                [-2.012, 0.162, 0.521],
                [-2.174, 0.162, 0.521],
                0.053,
                12,
                SILVER,
            );
            self.tube(
                [-2.173, 0.162, 0.521],
                [-2.177, 0.162, 0.521],
                0.041,
                12,
                TYRE,
            );
        }
    }
}
