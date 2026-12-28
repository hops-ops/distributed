//! The body of a car is one sheet around an outline, open over its wheels, and its
//! windows and roof stand on that. The axles are those of the driving model.
use super::*;

/// Half the width of a car's body, and half its length without the bow of its ends.
const WIDE: f32 = 0.885;
const LONG: f32 = 2.03;
/// The arches over its wheels.
const ARCH: [f32; 2] = [0.33, 0.384];
/// Where the sheet of a side begins.
const SILL: f32 = 0.2;
/// Where its windows begin, and how high they are.
const BELT: f32 = 0.879;
const PANE: f32 = 0.511;
/// How round the edge between its sides and its top is.
const EDGE: f32 = 0.05;
/// The row where that edge begins, and the one where it ends.
const RIM: usize = 7;
const LAST: usize = RIM + 3;
/// The sheet from below to that edge: its share of the height of a side, and at an
/// end how high it is and how far out. The first four make the bumper.
const SHEET: [[f32; 3]; RIM + 1] = [
    [0., 0.185, -0.055],
    [0.05, 0.215, -0.005],
    [0.16, 0.29, 0.036],
    [0.5, 0.49, 0.036],
    [0.6, 0.515, 0.012],
    [0.66, 0.525, -0.002],
    [0.82, 0.62, 0.],
    [1., 0.7, -0.008],
];
/// Where the ribs of an end stand, from its middle to the corner.
const ENDS: [f32; 9] = [0., 0.2, 0.4, 0.55, 0.68, 0.78, 0.86, 0.92, 0.96];

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How high the bonnet, the sides and the lid of the boot reach.
fn top(x: f32, z: f32) -> f32 {
    0.862 - 0.0147 * x - 0.018 * x * x + 0.05 * (1. - (z / WIDE).powi(2))
}

/// An upright line over the sheet of a body: where it stands in the outline that one
/// sees from above, which way is out there, and where the sheet begins.
#[derive(Clone, Copy)]
struct Rib {
    at: [f32; 2],
    out: [f32; 2],
    foot: f32,
}

impl Rib {
    // The outline is between an oval and a box.
    fn new(at: [f32; 2], foot: f32) -> Self {
        let [a, b] = [0, 1].map(|i| (at[i] / [LONG, WIDE][i]).powi(7) / [LONG, WIDE][i]);
        let long = a.hypot(b);
        Self {
            at,
            out: [a / long, b / long],
            foot,
        }
    }

    fn side(x: f32, side: f32, foot: f32) -> Self {
        let z = WIDE * (1. - (x / LONG).powi(8)).powf(0.125);
        Self::new([x, side * z], foot)
    }

    fn end(end: f32, share: f32) -> Self {
        let x = LONG * (1. - share.powi(8)).powf(0.125) + 0.09 * (1. - share * share);
        Self::new([end * x, WIDE * share], SHEET[0][1])
    }

    fn point(&self, y: f32, out: f32) -> P {
        [
            self.at[0] + out * self.out[0],
            y,
            self.at[1] + out * self.out[1],
        ]
    }

    fn row(&self, row: usize) -> P {
        let [x, z] = self.at;
        let rim = top(x, z) - EDGE;
        let [share, mut y, mut out] = SHEET[row.min(RIM)];
        // Behind the arches begin the ends.
        if x.abs() < 1.68 {
            y = mix(self.foot, rim, share);
            let round = if y > 0.5 { 0.28 } else { 0.2 } * (y - 0.5).powi(2);
            // The edge of an arch is rolled.
            let lip = if self.foot >= ARCH[0] { 0.012 } else { 0. };
            out = lip * (1. - 12. * share).max(0.) - round;
        }
        if row >= RIM {
            y = rim;
        }
        let (s, c) = (PI / 6. * row.saturating_sub(RIM) as f32).sin_cos();
        self.point(y + EDGE * s, out - EDGE * (1. - c))
    }

    /// The place on the sheet that is as high as `y`, and `lift` over it.
    fn place(&self, y: f32, lift: f32) -> P {
        let i = (1..LAST).find(|&i| self.row(i)[1] >= y).unwrap_or(LAST);
        let (a, b) = (self.row(i - 1), self.row(i));
        let t = (y - a[1]) / (b[1] - a[1]);
        let [x, z] = [0, 2].map(|i| mix(a[i], b[i], t));
        [x + lift * self.out[0], y, z + lift * self.out[1]]
    }
}

/// A line up a pillar or a pane: where it begins and ends as seen from above, which
/// way is out, and what follows behind it.
struct Post {
    low: [f32; 2],
    high: [f32; 2],
    out: [f32; 2],
    skin: Enamel,
    part: u8,
}

/// Where the rear window of a car begins and ends.
fn tail(wagon: bool) -> [f32; 2] {
    if wagon {
        [-1.88, -1.62]
    } else {
        [-1.52, -0.912]
    }
}

/// The part of the front door on this side. The rear one is two further.
fn leaf(side: f32) -> u8 {
    16 + u8::from(side > 0.)
}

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

    /// The sheet of one side, from the middle of the nose to the middle of the tail.
    fn sheet(&mut self, side: f32, paint: Enamel, wagon: bool) {
        let axle = Kind::Car.chassis().axles * 0.5;
        let ends: &[f32] = if self.near {
            &ENDS
        } else {
            &[0., 0.55, 0.78, 0.92]
        };
        let steps = if self.near { 10 } else { 5 };
        let mut ribs: Vec<_> = ends.iter().map(|s| Rib::end(1., side * s)).collect();
        for x in [axle, -axle] {
            if x < 0. {
                ribs.extend([0.853, 0.3, -0.23, -0.56].map(|x| Rib::side(x, side, SILL)));
            }
            ribs.push(Rib::side(x + 0.395, side, SILL));
            for j in 0..=steps {
                let (s, c) = (PI * j as f32 / steps as f32).sin_cos();
                let [y, r] = ARCH;
                ribs.push(Rib::side(x + r * c, side, y + r * s));
            }
            ribs.push(Rib::side(x - 0.395, side, SILL));
        }
        ribs.extend(ends.iter().rev().map(|s| Rib::end(-1., side * s)));
        let rows: &[usize] = if self.near {
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, LAST]
        } else {
            &[0, 2, 3, 5, RIM, LAST]
        };
        let bumper = if wagon { BLACK } else { paint };
        let [rear, _] = tail(wagon);
        for (a, b) in ribs.iter().zip(&ribs[1..]) {
            let [front, back] = [a.at[0], b.at[0]];
            if front < 0.854 && back > -0.896 {
                self.part = leaf(side) + 2 * u8::from(front < -0.229);
            }
            let ahead = front.abs().min(back.abs()) > 1.68;
            let inner = [a, b].map(|r| r.point(r.foot, -0.107));
            self.face(&[inner[0], inner[1], b.row(0), a.row(0)], TYRE);
            for w in rows.windows(2) {
                let skin = match w[0] {
                    0..=3 if ahead => bumper,
                    4 if ahead => TYRE,
                    _ => paint,
                };
                self.face(&[a.row(w[0]), b.row(w[0]), b.row(w[1]), a.row(w[1])], skin);
            }
            let edge = [a.row(LAST), b.row(LAST)];
            if front < 0.854 && back > rear + 0.2 {
                let sill = edge.map(|[x, _, _]| [x, BELT, side * 0.812]);
                let skin = if self.part > 0 { TYRE } else { paint };
                self.face(&[edge[0], edge[1], sill[1], sill[0]], skin);
            } else {
                let across = |k: f32| edge.map(|[x, _, z]| [x, top(x, z * k), z * k]);
                let mut last = edge;
                for &k in if self.near {
                    &[0.8, 0.5, 0.][..]
                } else {
                    &[0.]
                } {
                    let next = across(k);
                    self.face(&[last[0], last[1], next[1], next[0]], paint);
                    last = next;
                }
            }
            self.part = 0;
        }
    }

    /// One half of the windows, the pillars between them and the roof.
    fn glasshouse(&mut self, side: f32, paint: Enamel, wagon: bool) {
        let [rear, back] = tail(wagon);
        let door = leaf(side);
        let steps = if self.near { 5 } else { 2 };
        let mut posts = Vec::new();
        let post = |low, high, out, skin, part| Post {
            low,
            high,
            out,
            skin,
            part,
        };
        // Half a screen and the corner beside it, whose radius is given.
        let screen = |end: f32, x: [f32; 2], r: [f32; 2]| {
            let wide = [0.812 - r[0], 0.655 - r[1]];
            let mut row: Vec<_> = [(0., GLASS), (0.5, GLASS), (0.965, BLACK)]
                .map(|(k, skin)| {
                    let at = |i: usize| [x[i] + end * 0.03 * (1. - k * k), side * k * wide[i]];
                    post(at(0), at(1), [end, 0.], skin, 0)
                })
                .into();
            row.extend((0..=steps).map(|j| {
                let (s, c) = (FRAC_PI_2 * j as f32 / steps as f32).sin_cos();
                let at = |i: usize| [x[i] - end * r[i] * (1. - c), side * (wide[i] + r[i] * s)];
                post(at(0), at(1), [end * c, side * s], paint, 0)
            }));
            row
        };
        posts.extend(screen(1., [0.993, 0.30], [0.1, 0.09]));
        // The rubber around a pane belongs to its door.
        let last = posts.last_mut().unwrap();
        (last.skin, last.part) = (BLACK, door);
        let panes: &[(f32, f32, Enamel, u8)] = &[
            (0.868, 0.185, GLASS, door),
            (-0.205, -0.25, BLACK, door),
            (-0.23, -0.275, BLACK, door + 2),
            (-0.255, -0.3, GLASS, door + 2),
        ];
        let behind: &[(f32, f32, Enamel, u8)] = if wagon {
            &[
                (-1.108, -1.02, BLACK, door + 2),
                (-1.133, -1.044, paint, 0),
                (-1.18, -1.09, BLACK, 0),
                (-1.205, -1.115, GLASS, 0),
                (-1.62, -1.42, BLACK, 0),
            ]
        } else {
            &[(-1.108, -0.77, BLACK, door + 2), (-1.133, -0.795, paint, 0)]
        };
        posts.extend(panes.iter().chain(behind).map(|&(low, high, skin, part)| {
            let [low, high] = [[low, side * 0.812], [high, side * 0.655]];
            post(low, high, [0., side], skin, part)
        }));
        let round = if wagon { [0.2, 0.14] } else { [0.16, 0.1] };
        let mut end = screen(-1., [rear, back], round);
        end.reverse();
        // Turned around, what followed a line now comes before it.
        for i in 0..end.len() - 1 {
            end[i].skin = end[i + 1].skin;
        }
        posts.extend(end);

        // They begin a little below the edge of the sheet that they stand in.
        const FOOT: f32 = -0.12;
        let rows: &[f32] = if self.near {
            &[FOOT, 0.045, 0.35, 0.65, 0.955, 1.]
        } else {
            &[FOOT, 1.]
        };
        let place = |p: &Post, h: f32| {
            let [x, z] =
                [0, 1].map(|i| mix(p.low[i], p.high[i], h) + p.out[i] * 0.088 * h * (1. - h));
            [x, BELT + h * PANE, z]
        };
        // The roof bends in over the rain channel and rises toward its middle.
        let middle = (back + 0.3) * 0.5;
        let roof = |p: &Post, [inset, k, rise]: [f32; 3]| {
            let [x, z] = [0, 1].map(|i| p.high[i] - inset * p.out[i]);
            [middle + (x - middle) * k, BELT + PANE + rise, z * k]
        };
        let bends: &[[f32; 3]] = if self.near {
            &[
                [0., 1., 0.],
                [0.004, 1., 0.022],
                [0.03, 1., 0.046],
                [0.075, 1., 0.06],
                [0.075, 0.6, 0.078],
                [0.075, 0.2, 0.084],
            ]
        } else {
            &[[0., 1., 0.], [0.03, 1., 0.046], [0.075, 0.5, 0.08]]
        };
        for (a, b) in posts.iter().zip(&posts[1..]) {
            self.part = a.part;
            for w in rows.windows(2) {
                let seal = self.near && (w[0] == FOOT || w[1] == 1.);
                let skin = if a.skin.1 == GLASS.1 && seal {
                    BLACK
                } else {
                    a.skin
                };
                self.face(
                    &[
                        place(a, w[0]),
                        place(b, w[0]),
                        place(b, w[1]),
                        place(a, w[1]),
                    ],
                    skin,
                );
            }
            self.part = 0;
            for w in bends.windows(2) {
                self.face(
                    &[roof(a, w[0]), roof(b, w[0]), roof(b, w[1]), roof(a, w[1])],
                    paint,
                );
            }
        }
        let last = bends[bends.len() - 1];
        let lid: Vec<_> = posts.iter().map(|p| roof(p, last)).collect();
        self.face(&lid, paint);
    }

    /// What is fastened to a side: sills, mouldings, handles, the mirror and the rails.
    fn fittings(&mut self, side: f32, paint: Enamel, wagon: bool) {
        let z = |width| side * width;
        let tag = leaf(side);
        // Behind the arch the rear door reaches as far as its window.
        self.part = tag + 2;
        let cut = |i: usize| -0.895 - 0.238 * i as f32 / 3.;
        for i in 0..3 {
            let up = |i: usize, k: usize| {
                let foot = 0.475 + 0.325 * i as f32 / 3.;
                Rib::side(cut(i), side, SILL).place(mix(foot, 0.8, k as f32 / 4.), 0.003)
            };
            for k in 0..4 {
                self.face(
                    &[up(i, k), up(i + 1, k), up(i + 1, k + 1), up(i, k + 1)],
                    paint,
                );
            }
        }
        self.part = 0;
        self.block([0., 0.215, z(0.845)], [1.78, 0.07, 0.048], TRIM);
        self.block([1.01, 0.72, z(0.866)], [0.082, 0.032, 0.02], AMBER);
        if self.near {
            self.block([-0.226, 0.553, z(0.778)], [0.072, 0.639, 0.102], BLACK);
            for (piece, l, r) in [(tag, -0.228, 0.851), (tag + 2, -0.893, -0.232)] {
                self.part = piece;
                self.door_card(l, r, 0.252, 0.828, z(0.8));
            }
            for (piece, x, len) in [(tag, 0.311, 1.076), (tag + 2, -0.561, 0.659)] {
                self.part = piece;
                self.block([x, 0.43, z(0.889)], [len, 0.05, 0.02], BLACK);
            }
            for x in [-1.033, -0.05] {
                self.part = if x < -0.5 { tag + 2 } else { tag };
                self.block([x, 0.765, z(0.868)], [0.156, 0.037, 0.018], TYRE);
                self.block([x, 0.774, z(0.884)], [0.139, 0.021, 0.016], BLACK);
            }
        }
        self.part = tag;
        self.beam([0.802, 0.9, z(0.80)], [0.786, 0.95, z(0.9)], 0.025, BLACK);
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
        if wagon {
            let rail = |x, y| [x, y, z(0.545)];
            self.beam(rail(-1.5, 1.49), rail(0.08, 1.49), 0.014, BLACK);
            for x in [-1.48, -0.7, 0.06] {
                self.beam(rail(x, 1.42), rail(x, 1.49), 0.014, BLACK);
            }
        }
    }

    pub(super) fn car(&mut self, paint: Enamel, variant: usize) {
        self.wheels(Kind::Car, 0.218);
        self.block([0., 0.232, 0.], [3.9, 0.12, 1.255], TYRE);
        for x in [-1.45, 1.45] {
            self.block([x, 0.501, 0.], [1.036, 0.328, 1.284], BLACK);
        }
        self.block([0., 0.267, 0.], [1.78, 0.085, 1.7], TYRE);
        let wagon = matches!(variant, 0 | 4 | 5 | 9);
        for side in [-1., 1.] {
            self.sheet(side, paint, wagon);
            self.glasshouse(side, paint, wagon);
            self.fittings(side, paint, wagon);
        }
        self.car_ends(paint, wagon);
        let [rear, back] = tail(wagon);
        if self.near {
            if wagon {
                let on = |h: f32, z| [mix(rear, back, h) - 0.055, BELT + h * PANE, z];
                self.beam(on(0.074, -0.032), on(0.15, 0.4), 0.012, TYRE);
                self.block(on(0.93, 0.), [0.023, 0.03, 0.338], Enamel(0x70151a, 11));
            }
            self.beam(
                [back + 0.237, 1.45, 0.],
                [back + 0.06, 1.721, 0.],
                0.006,
                BLACK,
            );
        }
        if variant == 2 {
            self.block([-0.22, 1.526, 0.], [0.271, 0.154, 0.532], HEAD);
            for side in [-1., 1.] {
                for i in 0..14 {
                    self.part = leaf(side) + 2 * u8::from(i < 5);
                    let x = -0.878 + i as f32 * 0.124;
                    let y = 0.518 + 0.054 * (i % 2) as f32;
                    let at = |x, y| Rib::side(x, side, SILL).place(y, 0.003);
                    let up = y + 0.058;
                    self.face(
                        &[at(x, y), at(x + 0.121, y), at(x + 0.121, up), at(x, up)],
                        BLACK,
                    );
                }
            }
        }
        self.part = 0;
    }

    /// Something that lies on the sheet of an end and follows it around the corner,
    /// between two shares of its width and two heights.
    pub(super) fn patch(
        &mut self,
        end: f32,
        wide: [f32; 2],
        high: [f32; 2],
        lift: f32,
        skin: Enamel,
    ) {
        // Its corners are cut, and where the sheet bends it bends too.
        let cut = (0.3 * (high[1] - high[0])).min(0.02);
        let inner = [wide[0] + cut / WIDE, wide[1] - cut / WIDE];
        let mut at: Vec<f32> = ENDS.iter().flat_map(|&s| [-s, s]).collect();
        at.retain(|s| (inner[0]..inner[1]).contains(s));
        at.extend(wide.into_iter().chain(inner));
        at.sort_by(f32::total_cmp);
        at.dedup();
        let lift = if self.near { lift } else { lift + 0.012 };
        let row = |s: f32| {
            let cut = if wide.contains(&s) { cut } else { 0. };
            [high[0] + cut, high[1] - cut].map(|y| Rib::end(end, s).place(y, lift))
        };
        for w in at.windows(2) {
            let (a, b) = (row(w[0]), row(w[1]));
            self.face(&[a[0], b[0], b[1], a[1]], skin);
        }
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
