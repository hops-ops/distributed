//! The permanent buildings use the same boxes as prediction. Only the upper
//! facade and the paving need a special shader chart. Trim, roofs, awnings
//! and fittings share the rest of the room's masonry draw.
use super::{tint, Architecture, Color, Point, Surface, GOLD};
use game_sim::mobpit::city::{self, Building, Part, Trade, DOOR, STOREY};

pub(super) const BAYS: u8 = 128;
const STREET: u8 = BAYS | super::PAVEMENT;
const STONE: Color = [0.78, 0.63, 0.44];
const INK: Color = [0.052, 0.074, 0.09];
const WOOD: Color = [0.30, 0.118, 0.048];
const COPPER: Color = [0.065, 0.32, 0.304];
const LAMP: Color = [1., 0.53, 0.16];
const DYES: [Color; 6] = [
    [0.68, 0.086, 0.04],
    [0.06, 0.25, 0.38],
    [0.98, 0.43, 0.055],
    COPPER,
    [0.37, 0.065, 0.13],
    [0.28, 0.36, 0.12],
];

fn ring([x, y, z]: Point, w: f32, d: f32) -> [Point; 4] {
    [
        [x - w, y, z - d],
        [x + w, y, z - d],
        [x + w, y, z + d],
        [x - w, y, z + d],
    ]
}

fn slab(m: &mut Architecture, p: Point, [w, h, d]: Point, c: Color, s: Surface) {
    let bottom = ring(p, w * 0.5, d * 0.5);
    let top = bottom.map(|[x, y, z]| [x, y + h, z]);
    m.join_as(&bottom, &top, c, s);
    m.top_as(&top, c, s);
    if p[1] > 0.1 {
        m.face_as(&bottom, tint(c, 0.73), s);
    }
}

struct Shop<'a> {
    m: &'a mut Architecture,
    b: Building,
    dye: Color,
}

impl Shop<'_> {
    fn point(&self, [x, h, z]: Point) -> Point {
        let [x, z] = self.b.point(x, z);
        [x, h, z]
    }

    fn block(&mut self, p: Point, mut size: Point, c: Color, s: Surface) {
        if self.b.turn % 2 == 1 {
            size.swap(0, 2);
        }
        slab(self.m, self.point(p), size, c, s);
    }

    fn panel(&mut self, points: [Point; 4], c: Color, s: Surface) {
        let face = points.map(|p| self.point(p));
        self.m.face_as(&face, c, s);
    }

    fn stock(&mut self) {
        let b = self.b;
        let (w, d) = (b.width, b.depth);
        // Open shelves are recessed against the wall. Their fronts are the
        // outer collision plane. Keep the entire central aisle free.
        let end = d - 1.1;
        let mut rng = super::Random::new(b.key);
        self.block(
            [w - 0.35, 0., 0.],
            [0.14, 2.45, end * 2.],
            INK,
            Surface::Timber,
        );
        for i in 0..=4 {
            let h = 0.08 + i as f32 * 0.58;
            self.block(
                [w - 0.59, h, 0.],
                [0.62, 0.05, end * 2.],
                WOOD,
                Surface::Timber,
            );
            if i == 4 {
                break;
            }
            let n = if b.trade == Trade::Books { 14 } else { 8 };
            let pitch = end * 2. / n as f32;
            for j in 0..n {
                let z = -end + (j as f32 + 0.5) * pitch;
                let dye = DYES[(j + 3 * i) % 6];
                if b.trade == Trade::Inn {
                    let p = self.point([w - 0.62, h + 0.05, z]);
                    self.m.lathe_as(
                        p,
                        &[
                            (0., 0.13, dye),
                            (0.23, 0.15, dye),
                            (0.3, 0.055, dye),
                            (0.4, 0.06, GOLD),
                        ],
                        6,
                        0.,
                        0.,
                        Surface::Roof,
                    );
                } else {
                    let height = if b.trade == Trade::Cloth {
                        0.19
                    } else {
                        rng.range(0.31, 0.49)
                    };
                    self.block(
                        [w - 0.63, h + 0.05, z],
                        [0.43, height, pitch * 0.89],
                        dye,
                        Surface::Fabric,
                    );
                }
            }
        }
        for z in [-end, 0., end] {
            self.block([w - 0.59, 0., z], [0.64, 2.45, 0.07], WOOD, Surface::Timber);
        }
        if b.trade != Trade::Hall {
            self.block(
                [-w + 0.95, 0.98, 0.],
                [0.88, 0.09, 3.23],
                STONE,
                Surface::Masonry,
            );
            for z in [-1., -0.58, 0.72] {
                self.block(
                    [-w + 0.95, 1.07, z],
                    [0.39, 0.12, 0.32],
                    self.dye,
                    Surface::Fabric,
                );
            }
            self.block(
                [-w + 0.95, 1.07, 1.26],
                [0.21, 0.36, 0.21],
                LAMP,
                Surface::Crystal,
            );
        }
    }

    fn interior(&mut self) {
        let b = self.b;
        let (w, d, h) = (b.width, b.depth, b.ceiling());
        self.block(
            [0., 0.018, 0.],
            [2. * w, 0.023, 2. * d],
            WOOD,
            Surface::Timber,
        );
        self.block(
            [0., 0.044, 0.],
            [2.15, 0.01, 2. * d - 1.],
            self.dye,
            Surface::Fabric,
        );
        for side in [-1., 1.] {
            self.block(
                [side * 0.96, 0.055, 0.],
                [0.052, 0.006, 2. * d - 1.2],
                GOLD,
                Surface::Fabric,
            );
            for z in [-d * 0.64, 0., d * 0.64] {
                self.block(
                    [side * (w - 0.34), 0., z],
                    [0.16, h, 0.18],
                    WOOD,
                    Surface::Timber,
                );
            }
        }
        for z in [-d * 0.64, 0., d * 0.64] {
            self.block(
                [0., h - 0.22, z],
                [2. * w - 0.5, 0.22, 0.24],
                WOOD,
                Surface::Timber,
            );
        }
        // Frame the rear exit so that the route under the gallery reads
        // clearly from the street, even in the dark.
        for side in [-1., 1.] {
            let x = side * (DOOR + 0.11);
            self.block([x, 0., d - 0.29], [0.22, 2.85, 0.14], WOOD, Surface::Timber);
            self.block([x, 0., d - 0.31], [0.26, 0.34, 0.16], INK, Surface::Masonry);
            self.block(
                [x, 1.45, d - 0.42],
                [0.15, 0.44, 0.16],
                LAMP,
                Surface::Crystal,
            );
            for h in [1.4, 1.89] {
                self.block([x, h, d - 0.42], [0.2, 0.05, 0.23], GOLD, Surface::Metal);
            }
            let span = w - DOOR - 0.56;
            let mid = side * (w - 0.3 - span * 0.5);
            self.block(
                [mid, 0., d - 0.31],
                [span, 0.82, 0.09],
                WOOD,
                Surface::Timber,
            );
            self.block(
                [mid, 0.82, d - 0.31],
                [span, 0.055, 0.13],
                GOLD,
                Surface::Metal,
            );
        }
        let chain = if b.trade == Trade::Hall { 2.1 } else { 0.5 };
        self.block(
            [0., h - chain, 0.],
            [0.04, chain, 0.04],
            INK,
            Surface::Metal,
        );
        self.m.lathe_as(
            self.point([0., h - chain - 0.56, 0.]),
            &[
                (0., 0.12, GOLD),
                (0.1, 0.29, LAMP),
                (0.44, 0.29, LAMP),
                (0.56, 0.12, GOLD),
            ],
            8,
            0.,
            0.,
            Surface::Crystal,
        );
        if b.trade == Trade::Hall {
            // Repeat the market compass in the runner's gold weave.
            let at = |r: f32, t: f32| [r * t.cos(), 0.059, r * t.sin()];
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                let radius = if i % 2 == 0 { 0.84 } else { 0.56 };
                self.panel(
                    [
                        at(0., angle),
                        at(0.28, angle + 0.39),
                        at(radius, angle),
                        at(0.28, angle - 0.39),
                    ],
                    GOLD,
                    Surface::Fabric,
                );
            }
            let z = d - 2.5;
            let up = city::RISE * city::STEPS as f32;
            self.block(
                [1., up + 0.82, z],
                [2. * w - 2.55, 0.09, 0.12],
                GOLD,
                Surface::Metal,
            );
            for i in 0..14 {
                let x = -w + 2.3 + (2. * w - 2.6) * i as f32 / 13.;
                self.block([x, up, z], [0.07, 0.84, 0.07], INK, Surface::Metal);
            }
            for side in [-1., 1.] {
                self.block(
                    [side * 2.8, 1.1, -d + 0.32],
                    [1.5, 4.9, 0.04],
                    self.dye,
                    Surface::Fabric,
                );
                self.block(
                    [side * 2.8, 1.5, -d + 0.35],
                    [0.8, 0.08, 0.02],
                    GOLD,
                    Surface::Metal,
                );
            }
        }
        self.stock();
    }

    fn frontage(&mut self) {
        let (w, d) = (self.b.width, self.b.depth);
        for side in [-1., 1.] {
            let x = side * (DOOR + w) * 0.5;
            let span = w - DOOR - 0.65;
            for u in [side * (DOOR + 0.11), side * (w - 0.16)] {
                self.block([u, 0., -d], [0.26, 3.45, 0.38], STONE, Surface::Masonry);
                self.block([u, 0., -d], [0.37, 0.44, 0.48], INK, Surface::Masonry);
                self.block([u, 2.92, -d], [0.38, 0.21, 0.44], GOLD, Surface::Metal);
            }
            self.block(
                [x, 0.56, -d - 0.04],
                [span + 0.13, 2.1, 0.1],
                INK,
                Surface::Timber,
            );
            let (l, r, y) = (x - span * 0.5, x + span * 0.5, -d - 0.102);
            let start = self.m.materials.len();
            self.panel(
                [[r, 0.66, y], [l, 0.66, y], [l, 2.55, y], [r, 2.55, y]],
                [0.81, 0.57, 0.31],
                Surface::Crystal,
            );
            self.m.windows.push(start..start + 4);
            for u in [-0.24, 0., 0.24] {
                self.block(
                    [x + span * u, 0.63, y],
                    [0.048, 1.96, 0.06],
                    INK,
                    Surface::Metal,
                );
            }
            self.block([x, 2.1, y], [span, 0.06, 0.06], INK, Surface::Metal);
            self.block(
                [x, 0.51, y],
                [span + 0.14, 0.12, 0.27],
                STONE,
                Surface::Masonry,
            );
            self.block(
                [side * 1.26, 2.25, -d - 0.27],
                [0.2, 0.42, 0.21],
                LAMP,
                Surface::Crystal,
            );
        }
        self.block([0., 2.85, -d], [2.6, 0.16, 0.39], GOLD, Surface::Metal);
        if self.b.trade == Trade::Hall {
            for sign in [-1., 1.] {
                self.block(
                    [sign * 3., 3.5, -d - 0.06],
                    [1.8, 2.65, 0.12],
                    COPPER,
                    Surface::Metal,
                );
                for x in [-0.55, 0., 0.55] {
                    self.block(
                        [sign * 3. + x, 3.67, -d - 0.15],
                        [0.18, 2.3, 0.12],
                        GOLD,
                        Surface::Metal,
                    );
                }
            }
            return;
        }
        let n = (w * 4.).round() as i32;
        for i in 0..n {
            let edge = |j: i32| (2. * j as f32 / n as f32 - 1.) * (w - 0.12);
            let (l, r) = (edge(i), edge(i + 1));
            let c = if i % 2 == 0 {
                self.dye
            } else {
                [0.96, 0.80, 0.54]
            };
            let front = -d - 1.16;
            self.panel(
                [
                    [l, 3.44, -d],
                    [r, 3.44, -d],
                    [r, 2.91, front],
                    [l, 2.91, front],
                ],
                c,
                Surface::Fabric,
            );
            self.panel(
                [
                    [l, 2.91, front],
                    [r, 2.91, front],
                    [r, 2.7, front],
                    [l, 2.7, front],
                ],
                c,
                Surface::Fabric,
            );
        }
    }

    fn flanks(&mut self) {
        let b = self.b;
        let (w, d) = (b.width, b.depth);
        let hall = b.trade == Trade::Hall;
        for sign in [-1., 1.] {
            self.block(
                [sign * w, 0., 0.],
                [0.25, 0.52, 2. * d],
                INK,
                Surface::Masonry,
            );
            let n = (d * 0.75).round() as i32;
            let pitch = 2. * d / n as f32;
            for i in 0..=n {
                let z = -d + pitch * i as f32;
                self.block(
                    [sign * w, 0., z],
                    [0.32, b.ceiling(), 0.27],
                    STONE,
                    Surface::Masonry,
                );
                if i == n {
                    break;
                }
                let mid = z + 0.5 * pitch;
                let x = sign * (w + 0.03);
                let span = pitch * 0.32;
                let top = if hall { 5.72 } else { 2.72 };
                self.block(
                    [x, 0.86, mid],
                    [0.065, top - 0.86, 2. * span + 0.18],
                    INK,
                    Surface::Timber,
                );
                let x = x + sign * 0.047;
                let start = self.m.materials.len();
                self.panel(
                    [
                        [x, 1., mid - span],
                        [x, 1., mid + span],
                        [x, top - 0.1, mid + span],
                        [x, top - 0.1, mid - span],
                    ],
                    [0.39, 0.38, 0.29],
                    Surface::Crystal,
                );
                self.m.windows.push(start..start + 4);
                for v in [-0.5, 0., 0.5] {
                    self.block(
                        [x, 1., mid + span * v],
                        [0.07, top - 1., 0.05],
                        INK,
                        Surface::Metal,
                    );
                }
                self.block(
                    [x, top - 0.58, mid],
                    [0.085, 0.07, 2. * span],
                    INK,
                    Surface::Metal,
                );
                self.block(
                    [x, 0.8, mid],
                    [0.29, 0.16, 2. * span + 0.35],
                    STONE,
                    Surface::Masonry,
                );
            }
            if !hall && b.key & 2 == 0 {
                for y in [b.ceiling() + 0.12, b.ceiling() + 0.91] {
                    self.block(
                        [0., y, d * sign],
                        [
                            2. * w - 0.19,
                            0.1,
                            if y < b.ceiling() + 0.5 { 1.32 } else { 0.15 },
                        ],
                        INK,
                        Surface::Metal,
                    );
                }
                for i in 0..=12 {
                    let x = (w - 0.19) * (i as f32 / 6. - 1.);
                    self.block(
                        [x, b.ceiling() + 0.2, sign * (d + 0.59)],
                        [0.044, 0.75, 0.044],
                        GOLD,
                        Surface::Metal,
                    );
                }
                self.block(
                    [0., b.ceiling() + 0.88, sign * (d + 0.59)],
                    [2. * w - 0.19, 0.09, 0.09],
                    INK,
                    Surface::Metal,
                );
            }
        }
        if hall {
            // A gilded compass over the market entrance.
            let at = |r: f32, t: f32, z: f32| [r * t.cos(), 4.85 + r * t.sin(), -d - z];
            for i in 0..24 {
                let a = i as f32 * std::f32::consts::TAU / 24.;
                let next = a + std::f32::consts::TAU / 24.;
                self.panel(
                    [
                        at(1.23, a, 0.08),
                        at(1.42, a, 0.08),
                        at(1.42, next, 0.08),
                        at(1.23, next, 0.08),
                    ],
                    GOLD,
                    Surface::Metal,
                );
                if i % 3 == 0 {
                    let len = if i % 6 == 0 { 1.23 } else { 0.85 };
                    self.panel(
                        [
                            at(0., a, 0.1),
                            at(0.44, a - 0.39, 0.1),
                            at(len, a, 0.1),
                            at(0.44, a + 0.39, 0.1),
                        ],
                        LAMP,
                        Surface::Crystal,
                    );
                }
            }
        }
    }

    fn crown(&mut self) {
        let b = self.b;
        let (w, d, h) = (b.width, b.depth, b.roof());
        for (y, r, height, c) in [
            (b.ceiling() - 0.36, 0.16, 0.24, INK),
            (b.ceiling() - 0.12, 0.25, 0.15, STONE),
            (h - 0.29, 0.14, 0.27, STONE),
            (h - 0.04, 0.24, 0.2, INK),
        ] {
            self.block(
                [0., y, 0.],
                [2. * (w + r), height, 2. * (d + r)],
                c,
                Surface::Masonry,
            );
        }
        if b.trade == Trade::Hall {
            for (r, y, c) in [(4., 0.1, COPPER), (3.15, 1., GOLD), (2.85, 1.3, INK)] {
                self.block([0., h + y, 0.], [r * 2., 1., r * 2.], c, Surface::Metal);
            }
            self.m.lathe_as(
                self.point([0., h + 2.3, 0.]),
                &[
                    (0., 2.8, COPPER),
                    (1.7, 2.5, COPPER),
                    (2.7, 1.8, COPPER),
                    (3.6, 0.65, GOLD),
                    (4.3, 0.46, GOLD),
                    (6.8, 0.05, GOLD),
                ],
                12,
                0.,
                0.,
                Surface::Metal,
            );
        } else {
            let pitch = if b.key & 8 == 0 { 0.63 } else { 1. };
            let foot = ring([0., h + 0.16, 0.], w + 0.18, d + 0.18);
            let cap = ring(
                [0., h + 2.5 * pitch, 0.],
                w * 0.64,
                if b.key & 1 == 0 { 0.055 } else { d * 0.38 },
            );
            let orient = |p| self.point(p);
            let (foot, cap) = (foot.map(orient), cap.map(orient));
            self.m.join_as(
                &foot,
                &cap,
                if b.key & 4 == 0 {
                    COPPER
                } else {
                    [0.39, 0.092, 0.038]
                },
                Surface::Roof,
            );
            self.m.top_as(&cap, INK, Surface::Roof);
            self.block(
                [w * 0.52, h + 0.2, d * 0.48],
                [0.71, 3., 0.71],
                STONE,
                Surface::Masonry,
            );
            self.block(
                [w * 0.52, h + 3.2, d * 0.48],
                [0.82, 0.18, 0.82],
                INK,
                Surface::Metal,
            );
        }
    }
}

pub(super) fn build(
    m: &mut Architecture,
    ctx: &super::PitRoomContext,
    mut finish: impl FnMut(std::ops::Range<usize>, u8),
) {
    let first = m.materials.len();
    m.top(&ring([0., 0.012, 0.], 20., 20.), [0.49, 0.43, 0.36]);
    finish(first..m.materials.len(), STREET);
    let buildings = city::buildings(ctx.seed, (ctx.x, ctx.y));
    garlands(m, &buildings);
    for b in buildings {
        let dye = match b.trade {
            Trade::Hall => [0.53, 0.043, 0.02],
            Trade::Books => COPPER,
            Trade::Inn => DYES[0],
            Trade::Cloth => DYES[2],
        };
        let wall = if b.trade == Trade::Hall {
            STONE
        } else {
            [
                [0.58, 0.22, 0.106],
                [0.71, 0.49, 0.29],
                [0.54, 0.58, 0.56],
                [0.26, 0.39, 0.42],
                [0.87, 0.66, 0.4],
            ][b.key as usize % 5]
        };
        b.parts(|part, p| {
            if part == Part::Shelves {
                return;
            }
            let (color, role) = match part {
                Part::Upper => (wall, Surface::Masonry),
                Part::Wall => (tint(wall, 0.76), Surface::Masonry),
                _ => (WOOD, Surface::Timber),
            };
            let start = m.materials.len();
            slab(
                m,
                [(p.x0 + p.x1) * 0.5, p.base, (p.y0 + p.y1) * 0.5],
                [p.x1 - p.x0, p.top - p.base, p.y1 - p.y0],
                color,
                role,
            );
            if part == Part::Upper {
                finish(start..start + 16, BAYS);
            }
        });
        let mut shop = Shop { m, b, dye };
        shop.interior();
        shop.frontage();
        shop.flanks();
        shop.crown();
    }
}

/// Suspend lamps and festival bunting between opposite street fronts.
/// Find the actual walls, since some lots face a perpendicular street.
fn garlands(m: &mut Architecture, buildings: &[Building]) {
    for cross in [false, true] {
        for lane in [-8., 8.] {
            let axes = |[x, z]: [f32; 2]| if cross { [z, x] } else { [x, z] };
            let mut ends = [-20_f32, 20.];
            for b in buildings {
                let [x, z] = axes(b.center);
                let (w, d) = if (b.turn % 2 == 1) ^ cross {
                    (b.depth, b.width)
                } else {
                    (b.width, b.depth)
                };
                if (z - lane).abs() < d {
                    if x < 0. {
                        ends[0] = ends[0].max(x + w);
                    } else {
                        ends[1] = ends[1].min(x - w);
                    }
                }
            }
            if ends[0] < -18. || ends[1] > 18. {
                continue;
            }
            let point = |t: f32| {
                let [x, z] = axes([ends[0] + (ends[1] - ends[0]) * t, lane]);
                [x, 5.9 - 5.6 * t * (1. - t), z]
            };
            for i in 0..16 {
                let t = i as f32 / 16.;
                let p = point(t);
                let q = point(t + 0.0625);
                m.limb_as(p, q, [0.024; 2], INK, 4, Surface::Timber);
                if i % 4 == 2 {
                    m.lathe_as(
                        p,
                        &[
                            (-0.52, 0.08, GOLD),
                            (-0.4, 0.17, LAMP),
                            (-0.16, 0.17, LAMP),
                            (0., 0.048, GOLD),
                        ],
                        6,
                        0.,
                        0.,
                        Surface::Crystal,
                    );
                } else {
                    let mut low = point(t + 0.028);
                    low[1] -= 0.42;
                    m.face_as(&[p, low, point(t + 0.048)], DYES[i % 6], Surface::Fabric);
                }
            }
        }
    }
}

/// Give each side an integral number of bays. The shader resolves the
/// arches, mullions, brick courses and occupied windows at pixel scale.
pub(crate) fn charts(m: &Architecture, tags: &[u8], uv: &mut [f32]) {
    let points = m.positions.as_chunks::<3>().0;
    let mut i = 0;
    while i < tags.len() {
        if tags[i] != BAYS {
            i += 1;
            continue;
        }
        let [a, b, c, _] = points[i..i + 4] else {
            unreachable!()
        };
        let count = ((b[0] - c[0]).hypot(b[2] - c[2]) / 2.25).round();
        let height = (b[1] - a[1]) / STOREY;
        uv[i * 2..i * 2 + 8].copy_from_slice(&[0., 0., 0., height, count, height, count, 0.]);
        i += 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, PitRoomContext, DEFAULT_SEED};

    #[test]
    fn each_upper_floor_has_four_complete_window_charts() {
        for (x, y) in [(20, -60), (21, -60), (22, -62)] {
            let ctx = PitRoomContext {
                x,
                y,
                seed: DEFAULT_SEED,
            };
            let layout = pit_room(&ctx);
            let (m, tags) = super::super::build_finished(&ctx, &layout, &terrain(&ctx));
            let buildings = city::buildings(ctx.seed, (x, y));
            let mut uv = super::super::facade_uv(&m);
            charts(&m, &tags, &mut uv);
            assert_eq!(tags.len(), m.materials.len());
            assert_eq!(
                tags.iter().filter(|&&t| t == BAYS).count(),
                16 * buildings.len()
            );
            assert_eq!(tags.iter().filter(|&&t| t == STREET).count(), 4);
            assert!(m.indices.len() / 3 < 34_000);
            assert!(m.positions.iter().chain(&uv).all(|v| v.is_finite()));
            for (i, &tag) in tags.iter().enumerate() {
                if tag == BAYS {
                    let [u, v] = [uv[2 * i], uv[2 * i + 1]];
                    assert!(u.fract() == 0. && (v - v.round()).abs() < 0.0001);
                }
            }
        }
    }
}
