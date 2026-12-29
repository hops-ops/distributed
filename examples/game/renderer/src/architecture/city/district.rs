//! A block shares roof materials, paint and joinery with its neighbours.
//! Keep variation between lots. A fitting is emitted only with the part
//! it is fastened to, so it vanishes when that part gives way.
use super::*;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum District {
    Market,
    North,
    West,
    East,
    South,
}

impl District {
    pub(super) fn at(ctx: &PitRoomContext) -> Self {
        let (x, y) = city::block(ctx.seed, (ctx.x, ctx.y)).unwrap_or_default();
        match (x, y) {
            (0, 0) => Self::Market,
            (_, y) if y > x.abs() => Self::North,
            (_, y) if y < -x.abs() => Self::South,
            (x, _) if x < 0 => Self::West,
            _ => Self::East,
        }
    }

    pub(super) fn paint(self, key: u32) -> u8 {
        let tones = match self {
            Self::Market => [11, 3, 12, 13, 2, 14],
            Self::North => [12, 12, 3, 11, 12, 3],
            Self::West => [11, 3, 3, 2, 2, 11],
            Self::East => [13, 14, 11, 14, 13, 11],
            Self::South => [3, 2, 14, 3, 13, 2],
        };
        tones[(key >> 8) as usize % 6]
    }

    pub(super) fn limewash(self, key: u32) -> u8 {
        let shades = match self {
            Self::Market => [0, 1, 2, 3, 4, 5],
            Self::North => [0, 3, 0, 3, 0, 5],
            Self::West => [1, 1, 2, 0, 2, 1],
            Self::East => [4, 5, 5, 0, 4, 0],
            Self::South => [1, 2, 4, 1, 3, 2],
        };
        shades[(key >> 5) as usize % 6]
    }

    pub(super) fn slate(self, key: u32) -> bool {
        match self {
            Self::North | Self::East => key & 0x300 != 0,
            Self::South | Self::West => key & 0x300 == 0,
            Self::Market => key & 16 != 0,
        }
    }

    pub(super) fn gable(self, key: u32) -> bool {
        match self {
            Self::West => key & 0x300 != 0,
            Self::East | Self::North => key & 0x300 == 0,
            _ => key % 3 == 2,
        }
    }
}

impl Shop<'_> {
    /// Two brass-rimmed faces on the first floor look over the crossing.
    pub(super) fn guild_clock(&mut self, [x, y, z]: Point) {
        let base = [x, y - 0.94, z - 0.09];
        self.mount(base, [1.88, 1.88, 0.18], of::COPPER);
        self.mount([x, y - 0.91, z - 0.203], [1.82, 1.82, 0.055], of::DIAL);
        if self.state.skyline() {
            return;
        }
        for dy in [-0.96, 0.92] {
            self.mount([x, y + dy, z - 0.119], [2.05, 0.08, 0.31], of::STONE);
        }
        let lamp = self.lamp([x, y, z - 0.26], [0.78; 2], 3.6);
        self.works.lamps.push(lamp);
        let point = |angle: f32| [x + 0.854 * angle.sin(), y + 0.854 * angle.cos()];
        let n = if self.state.near() { 32 } else { 20 };
        for i in 0..n {
            let ends = [i, i + 1].map(|k| point(TAU * k as f32 / n as f32));
            self.strip(ends, 0.063, [z - 0.28, z - 0.219], of::BRASS);
        }
        for sx in [-1., 1.] {
            for sy in [-1., 1.] {
                let mark = [x + sx * 0.749, y + sy * 0.75];
                for dir in [1., -1.] {
                    self.strip(
                        [-0.115, 0.115].map(|u| [mark[0] + u, mark[1] + dir * u]),
                        0.034,
                        [z - 0.255, z - 0.229],
                        of::BRASS,
                    );
                }
            }
        }
    }

    /// Shallow window guards and flower boxes. Their noses stay clear
    /// of the lorries below and of the narrow lane between paired shops.
    pub(super) fn balcony(&mut self, p: CitySolid, [x, sill, z]: Point, width: f32) {
        let level = city::level(p.member);
        let key = self.b.key ^ u32::from(p.member % 32);
        let display = match self.district {
            District::Market if self.b.trade == Trade::Hall => {
                (level == 1 && x.abs() < 3.) || (level == 4 && x.abs() < 1.)
            }
            District::Market => level == 1 && key.is_multiple_of(2),
            District::East => level % 2 == 1 && key.is_multiple_of(2),
            District::South => level == 1 && key.is_multiple_of(2),
            District::West => level == 1 && key.is_multiple_of(3),
            District::North => false,
        };
        if !display || width < 1.72 {
            return;
        }
        let half = (0.415 * width).min(1.16);
        let rise = if self.district == District::West {
            0.41
        } else {
            0.56
        };
        let reach = if self.b.trade == Trade::Hall {
            0.625
        } else {
            0.474
        };
        let base = sill - 0.28;
        let lip = z - reach;
        let rail = if self.district == District::West {
            of::OAK
        } else {
            of::IRON
        };
        self.mount(
            [x, base - 0.115, z - reach * 0.5],
            [2. * half + 0.16, 0.115, reach + 0.141],
            of::STONE,
        );
        self.block(
            [x, base + rise, lip],
            [2. * half + 0.062, 0.053, 0.069],
            rail,
        );
        for u in [x - half, x + half] {
            self.mount(
                [u, base + rise, z - reach * 0.5],
                [0.049, 0.052, reach],
                rail,
            );
            if self.state.near() {
                self.beam(
                    [u, base - 0.44, z],
                    [u, base - 0.116, lip + 0.03],
                    0.066,
                    of::IRON,
                );
            }
        }
        let n = if self.state.near() { 10 } else { 6 };
        for i in 0..=n {
            let u = x + half * (2. * i as f32 / n as f32 - 1.);
            self.strip(
                [[u, base], [u, base + rise]],
                if i == 0 || i == n { 0.048 } else { 0.025 },
                [lip - 0.016, lip + 0.016],
                rail,
            );
        }
        if self.state.near() && self.b.trade == Trade::Hall {
            for i in 0..5 {
                let u = x + half * (0.4 * i as f32 - 0.8);
                let diamond = [
                    [u, base + 0.035],
                    [u + 0.18 * half, base + 0.27],
                    [u, base + rise - 0.035],
                    [u - 0.18 * half, base + 0.27],
                ];
                for k in 0..4 {
                    self.strip(
                        [diamond[k], diamond[(k + 1) % 4]],
                        0.018,
                        [lip - 0.022, lip - 0.003],
                        of::BRASS,
                    );
                }
            }
        }
        if self.district == District::East || self.district == District::South {
            self.block(
                [x, base, lip + 0.155],
                [1.62 * half, 0.145, 0.242],
                of::painted(self.paint),
            );
            self.window_box([x, base + 0.144, lip + 0.155], half * 1.62, key);
        }
    }

    /// Small tufts spilling between the uprights. Keep the same centres
    /// across street and interior detail, losing only the finer leaves.
    fn window_box(&mut self, [x, y, z]: Point, length: f32, key: u32) {
        let plants = (length / 0.24).ceil() as u32;
        let ivy = self.state.winter;
        let petal = [[0.72, 0.059, 0.14], [0.89, 0.45, 0.065], [0.71, 0.6, 0.52]][key as usize % 3];
        let leaves = if self.state.near() { 6 } else { 3 };
        for n in 0..plants {
            let u = x + length * ((n as f32 + 0.5) / plants as f32 - 0.5);
            let r = grid::unit(grid::hash32(key.wrapping_add(n)));
            let h = y + 0.12 + 0.11 * r;
            let leaf = if ivy {
                [0.026, 0.072, 0.025]
            } else {
                [0.064, 0.16, 0.029]
            };
            for k in 0..leaves {
                let (s, c) = (TAU * (r + k as f32 / leaves as f32)).sin_cos();
                let tip = [u + 0.14 * s, h - 0.114 * c.abs(), z + 0.164 * c];
                let side = |d| {
                    [
                        u + 0.077 * s + d * c,
                        h * 0.74 + y * 0.26,
                        z + 0.094 * c - d * s,
                    ]
                };
                self.panel(
                    [[u, y, z], side(-0.065), tip, side(0.065)],
                    tint(leaf, 0.85 + 0.37 * s),
                    Surface::Foliage,
                );
            }
            if !ivy {
                self.panel(
                    [[u - 0.009, y, z], [u, h + 0.04, z], [u + 0.009, y, z]],
                    leaf,
                    Surface::Foliage,
                );
                self.panel(
                    [
                        [u - 0.057, h + 0.045, z],
                        [u, h + 0.10, z + 0.018],
                        [u + 0.057, h + 0.055, z],
                        [u, h, z - 0.027],
                    ],
                    petal,
                    Surface::Foliage,
                );
            }
        }
    }

    /// Tank and steel stand above selected high slate roofs on the north
    /// side. The four legs run down into the structure below the ridge.
    pub(super) fn roof_detail(&mut self, h: f32, rise: f32, gable: bool) {
        if self.district != District::North || self.b.floors < 2 || self.b.key & 0x40 == 0 {
            return;
        }
        let x = if gable { 0. } else { -0.33 * self.b.width };
        let z = if gable { -0.29 * self.b.depth } else { 0. };
        let floor = h + rise + 0.74;
        for u in [x - 0.59, x + 0.59] {
            for v in [z - 0.59, z + 0.59] {
                self.block([u, h + 0.17, v], [0.097, floor - h - 0.16, 0.097], of::IRON);
            }
            if !self.state.skyline() {
                self.beam(
                    [u, floor - 1.22, z - 0.59],
                    [u, floor, z + 0.59],
                    0.046,
                    of::IRON,
                );
            }
        }
        self.block([x, floor, z], [1.81, 0.09, 1.81], of::IRON);
        let n = if self.state.skyline() { 6 } else { 12 };
        self.turn([x, floor, z], &[[0.09, 0.86], [1.86, 0.86]], n, of::BOARD);
        self.turn([x, floor, z], &[[1.86, 0.97], [2.23, 0.043]], n, of::COPPER);
        if !self.state.skyline() {
            for y in [0.23, 1.08, 1.75] {
                self.turn(
                    [x, floor + y, z],
                    &[[0., 0.876], [0.065, 0.876]],
                    n,
                    of::IRON,
                );
            }
            self.beam(
                [x + 0.26, h + 0.4, z - 1.],
                [x + 0.26, floor + 0.52, z - 1.],
                0.092,
                of::IRON,
            );
            self.beam(
                [x + 0.26, floor + 0.52, z - 1.],
                [x + 0.26, floor + 0.52, z - 0.75],
                0.092,
                of::IRON,
            );
        }
    }
}
