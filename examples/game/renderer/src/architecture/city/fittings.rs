//! Fittings follow their host member. Small details use the room's combined
//! mesh, with repeated books, inlays and boards shaded at pixel scale.
use super::*;
use city::Flight;

impl Shop<'_> {
    pub(super) fn rail(&mut self, p: CitySolid) {
        let length = (p.x1 - p.x0).max(p.y1 - p.y0);
        let along_x = p.x1 - p.x0 > 1.;
        let (x, z) = ((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5);
        for (y, h, w) in [(p.top - 0.065, 0.075, 0.118), (p.base + 0.09, 0.05, 0.069)] {
            let size = if along_x {
                [length, h, w]
            } else {
                [w, h, length]
            };
            self.block([x, y, z], size, of::WOOD);
        }
        let count = (length / 0.29).round() as i32;
        for i in 0..=count {
            let t = (i as f32 / count as f32 - 0.5) * length;
            let [u, v] = if along_x { [x + t, z] } else { [x, z + t] };
            let w = if i == 0 || i == count { 0.105 } else { 0.041 };
            self.piece(
                [u, p.base, v],
                [w, p.top - p.base, w],
                of::WOOD,
                |axis, _| axis != 1,
            );
            if i == 0 || i == count {
                self.block([u, p.top, v], [0.15, 0.052, 0.15], of::BOARD);
                self.block([u, p.top + 0.052, v], [0.09, 0.057, 0.09], of::BRASS);
            }
        }
        if !along_x {
            self.landing_number(p);
        } else if self.b.trade == Trade::Hall {
            self.guild_colours(p);
        }
    }

    /// Gold thread over the blue cloth on the gallery rail. The two
    /// standards repeat the compass rose over the entrance below.
    fn guild_colours(&mut self, p: CitySolid) {
        let z = p.y0 - 0.114;
        let y = p.top - 0.52;
        for x in [-2.16, 2.16] {
            self.block([x, p.top - 1.15, z], [0.78, 1.16, 0.03], of::cloth(3));
            self.block([x, p.top - 0.04, z - 0.02], [0.91, 0.042, 0.048], of::BRASS);
            for s in [-1., 1.] {
                self.strip(
                    [[x + 0.34 * s, p.top - 1.12], [x + 0.34 * s, p.top - 0.06]],
                    0.017,
                    [z - 0.024, z - 0.015],
                    of::BRASS,
                );
                self.strip(
                    [[x + 0.33 * s, p.top - 1.06], [x, p.top - 1.06]],
                    0.032,
                    [z - 0.025, z - 0.017],
                    of::BRASS,
                );
            }
            for k in 0..8 {
                let a = std::f32::consts::FRAC_PI_4 * k as f32;
                let r = if k % 2 == 0 { 0.285 } else { 0.188 };
                self.strip(
                    [[x, y], [x + a.sin() * r, y + a.cos() * r]],
                    if k % 2 == 0 { 0.044 } else { 0.022 },
                    [z - 0.038, z - 0.022],
                    of::BRASS,
                );
            }
            self.mount([x, y - 0.06, z - 0.046], [0.12, 0.12, 0.026], of::BRASS);
        }
    }

    // Brass numerals on enamel. The sign belongs to the landing rail so
    // destroying a flight takes its wayfinding with it.
    fn landing_number(&mut self, p: CitySolid) {
        let level = city::level(p.member) + 1;
        let letters = ["I", "II", "III", "IV", "V", "VI", "VII"][level as usize - 1];
        let turn = self.b.turn;
        let (x, z) = if self.b.trade == Trade::Hall {
            self.b.turn = (turn + 1) % 4;
            (p.y0 + 0.67, -0.5 * (p.x0 + p.x1))
        } else {
            self.b.turn = (turn + 3) % 4;
            (-p.y1 + 0.67, 0.5 * (p.x0 + p.x1))
        };
        let h = p.base + 0.57;
        self.block([x, h - 0.232, z], [0.81, 0.464, 0.127], of::BRASS);
        self.block([x, h - 0.207, z], [0.763, 0.414, 0.138], of::IRON);
        for sign in [-1., 1.] {
            let z = z + sign * 0.074;
            for (i, glyph) in letters.bytes().enumerate() {
                let u = x - sign * (i as f32 - 0.5 * (letters.len() - 1) as f32) * 0.187;
                if glyph == b'V' {
                    for arm in [-1., 1.] {
                        self.beam(
                            [u, h - 0.128, z],
                            [u + arm * 0.068, h + 0.128, z],
                            0.016,
                            of::BRASS,
                        );
                    }
                } else {
                    for (offset, w, t) in [
                        (-0.128, 0.102, 0.02),
                        (0., 0.032, 0.256),
                        (0.128, 0.102, 0.02),
                    ] {
                        self.block([u, h + offset - t * 0.5, z], [w, t, 0.018], of::BRASS);
                    }
                }
            }
        }
        self.b.turn = turn;
    }

    pub(super) fn balustrade(&mut self, f: Flight) {
        let x = if f.x0 < 0. {
            f.x1 - 0.039
        } else {
            f.x0 + 0.039
        };
        let sign = (f.end - f.start).signum();
        for (h, r) in [(-0.13, 0.103), (0.89, 0.067)] {
            self.beam(
                [x, f.base + h + 0.13, f.start],
                [x, f.top + h + 0.13, f.end],
                r,
                of::WOOD,
            );
        }
        for i in 0..=f.steps {
            let [z, y] = f.tread(i);
            let w = if i == 0 || i == f.steps { 0.099 } else { 0.046 };
            self.piece([x, y, z + sign * 0.039], [w, 1., w], of::WOOD, |axis, _| {
                axis != 1
            });
        }
    }

    pub(super) fn floor(&mut self, level: u8) {
        let b = self.b;
        let (w, d, y, top) = (b.width, b.depth, b.floor(level), b.floor(level + 1));
        let hall = b.trade == Trade::Hall;
        let rug = if hall && level == 0 {
            1.05
        } else if level > 0 {
            0.68
        } else {
            0.81
        };
        let length = if level > 0 { d * 0.61 } else { d - 0.53 };
        let first = self.m.materials.len();
        let color = if level > 0 {
            DYES[(b.key as usize + level as usize) % 6]
        } else {
            self.dye
        };
        self.m.top_as(
            &ring(
                [0., y + if level == 0 { 0.035 } else { 0.007 }, 0.],
                rug,
                length,
            )
            .map(|p| self.point(p)),
            color,
            Surface::Fabric,
        );
        self.tag(first, RUNNER, 0);
        if !b.covered(&self.state.damage, level) {
            return;
        }
        // Shorten the exposed joists to the well. The walls of the shop
        // continue uninterrupted up the outside of the flights.
        let mut left = -w + WALL;
        let mut right = w - WALL;
        if level < b.floors {
            if hall {
                right = b.stair(level).x0;
            } else {
                left = b.stair(level).x1;
            }
        }
        let mid = (left + right) * 0.5;
        let h = top - city::JOIST;
        for z in [-d * 0.61, 0., d * 0.61] {
            self.block([mid, h - 0.138, z], [right - left, 0.14, 0.158], of::WOOD);
        }
        // Keep the bottom of the lantern safely above a walking player.
        let drop = h - lamp_height(b, level) - 0.18;
        self.beam([0., h, 0.], [0., h - drop, 0.], 0.022, of::IRON);
        let k = if hall && level == 0 { 1.68 } else { 0.94 };
        self.room_lamp([0., h - drop - 0.375, 0.], k);
    }

    pub(super) fn partition(&mut self, p: CitySolid) {
        let w = p.x1 - p.x0;
        let x = (p.x0 + p.x1) * 0.5;
        let d = p.y1 - p.y0;
        self.solid(p, of::PLASTER);
        for u in [p.x0 + 0.067, p.x1 - 0.067] {
            self.block(
                [u, p.base, p.y0 + d * 0.5],
                [0.138, p.top - p.base, d + 0.044],
                of::WOOD,
            );
        }
        for h in [p.base + 0.06, p.base + 0.95, p.top - 0.12] {
            self.block([x, h, p.y0 + d * 0.5], [w, 0.086, d + 0.06], of::WOOD);
        }
        // A framed woven panel on the sleeping side.
        self.block([x, p.base + 1.29, p.y0], [0.98, 1.06, 0.051], of::WOOD);
        let z = p.y0 - 0.027;
        let h = p.base + 1.34;
        let first = self.m.materials.len();
        self.panel(
            [
                [x - 0.44, h, z],
                [x - 0.44, h + 0.96, z],
                [x + 0.44, h + 0.96, z],
                [x + 0.44, h, z],
            ],
            self.dye,
            Surface::Fabric,
        );
        self.tag(first, RUNNER, 0);
    }

    /// An upholstered settle against the partition, facing the shelves.
    /// Keep it out of the central aisle.
    pub(super) fn settle(&mut self, p: CitySolid) {
        let (x, y, z) = ((p.x0 + p.x1) * 0.5, p.base, (p.y0 + p.y1) * 0.5);
        let (w, d) = (p.x1 - p.x0, p.y1 - p.y0);
        let level = city::level(p.member);
        let dye = if self.b.trade == Trade::Inn {
            self.dye
        } else {
            DYES[(self.b.key as usize + level as usize) % DYES.len()]
        };
        self.block([x, y + 0.29, z], [w, 0.118, d], of::WOOD);
        self.block([x, y + 0.38, p.y0 + 0.048], [w, 0.57, 0.108], of::WOOD);
        self.block(
            [x, y + 0.931, p.y0 + 0.055],
            [w + 0.054, 0.055, 0.15],
            of::BOARD,
        );
        for sign in [-1., 1.] {
            let u = x + sign * (w * 0.5 - 0.062);
            for v in [p.y0 + 0.06, p.y1 - 0.08] {
                self.block([u, y, v], [0.104, 0.686, 0.112], of::WOOD);
            }
            self.block([u, y + 0.665, z], [0.126, 0.069, d + 0.05], of::BOARD);
            self.block(
                [u, y + 0.604, p.y1 - 0.079],
                [0.11, 0.044, 0.123],
                of::BRASS,
            );
        }
        let width = (w - 0.25) / 3.;
        for i in -1..=1 {
            let u = x + i as f32 * width;
            self.cloth(
                [u, y + 0.41, z + 0.05],
                [width - 0.016, 0.103, d - 0.066],
                dye,
            );
            self.cloth(
                [u, y + 0.51, p.y0 + 0.13],
                [width - 0.023, 0.376, 0.084],
                tint(dye, 0.77),
            );
            self.block(
                [u, y + 0.69, p.y0 + 0.178],
                [0.042, 0.044, 0.015],
                of::BRASS,
            );
        }
    }

    pub(super) fn counter(&mut self, p: CitySolid) {
        let l = city::level(p.member);
        let x = (p.x0 + p.x1) * 0.5;
        let z = (p.y0 + p.y1) * 0.5;
        let (w, d) = (p.x1 - p.x0, p.y1 - p.y0);
        let bed =
            l > 0 && (self.b.trade == Trade::Inn || (l % 2 == 1 && self.b.trade != Trade::Hall));
        for a in [p.x0 + 0.067, p.x1 - 0.067] {
            for b in [p.y0 + 0.073, p.y1 - 0.073] {
                self.block(
                    [a, p.base, b],
                    [0.096, p.top - p.base - 0.088, 0.096],
                    of::WOOD,
                );
            }
        }
        if bed {
            self.block([x, p.base + 0.28, z], [w, 0.124, d], of::WOOD);
            self.cloth([x, p.base + 0.4, z], [w, 0.164, d - 0.13], STONE);
            self.block([x, p.base + 0.35, p.y0 + 0.05], [w, 0.58, 0.08], of::WOOD);
            self.cloth(
                [x, p.base + 0.55, p.y0 + 0.37],
                [w - 0.12, 0.133, 0.44],
                [0.92, 0.83, 0.68],
            );
            self.cloth(
                [x, p.base + 0.54, z + 0.25],
                [w + 0.016, 0.121, d - 0.59],
                self.dye,
            );
            for v in [p.y0 + 0.67, p.y1 - 0.23] {
                self.cloth([x, p.base + 0.657, v], [w + 0.016, 0.011, 0.034], GOLD);
            }
            return;
        }
        self.block([x, p.top - 0.11, z], [w + 0.054, 0.11, d + 0.06], of::BOARD);
        if l == 0 {
            self.block(
                [x, p.base + 0.054, z],
                [w - 0.12, 0.87, d - 0.135],
                of::WOOD,
            );
            for u in [p.y0 + 0.11, z, p.y1 - 0.11] {
                self.block(
                    [p.x0 + 0.04, p.base + 0.09, u],
                    [0.08, 0.79, 0.078],
                    of::BOARD,
                );
            }
        }
        if self.b.trade == Trade::Hall || (self.b.trade == Trade::Books && l == 0) {
            self.reading_lamp([x, p.top, p.y1 - 0.284]);
        }
        if self.b.trade == Trade::Inn {
            for i in [-1., 0., 1.] {
                let jug = [[0., 0.091], [0.19, 0.1], [0.26, 0.042], [0.34, 0.037]];
                self.turn([x, p.top, z + 0.56 * i], &jug, 12, of::COPPER);
            }
        } else {
            for (i, &dye) in DYES.iter().enumerate().take(3) {
                let a = x + i as f32 * 0.026;
                let y = p.top + i as f32 * 0.067;
                self.cloth([a, y, z - 0.37], [0.402, 0.068, 0.312], dye);
                self.cloth(
                    [a - 0.012, y + 0.014, z - 0.37],
                    [0.39, 0.039, 0.306],
                    STONE,
                );
            }
            self.cloth([x, p.top, z + 0.33], [0.31, 0.011, 0.47], STONE);
        }
    }

    /// Brass reading lamp on the counter. The stem, shade and pool of
    /// light all go with the same destructible piece of furniture.
    fn reading_lamp(&mut self, [x, y, z]: Point) {
        self.turn(
            [x, y, z],
            &[[0., 0.115], [0.032, 0.093], [0.044, 0.014], [0.37, 0.014]],
            8,
            of::BRASS,
        );
        self.beam([x, y + 0.36, z], [x - 0.133, y + 0.36, z], 0.022, of::BRASS);
        let at = [x - 0.136, y + 0.304, z];
        self.block(at, [0.152, 0.055, 0.332], of::LAMP);
        for (dy, w, d) in [
            (0.35, 0.208, 0.381),
            (0.399, 0.154, 0.375),
            (0.434, 0.079, 0.351),
        ] {
            self.block([at[0], y + dy, z], [w, 0.051, d], of::COPPER);
        }
        for end in [-0.19, 0.19] {
            self.block([at[0], y + 0.335, z + end], [0.195, 0.079, 0.02], of::BRASS);
        }
        if self.works.is_lit(y) {
            self.works.rooms.push(Lamp {
                at: self.point(at),
                out: [0.; 2],
                half: [0.144, 0.042],
                power: 0.94,
            });
        }
    }

    pub(super) fn shelves(&mut self, p: CitySolid, grade: u8) {
        let positive = p.x0 > 0.;
        let front = if positive { p.x0 } else { p.x1 };
        let sign = if positive { 1. } else { -1. };
        let w = p.x1 - p.x0;
        let cx = (p.x0 + p.x1) * 0.5;
        let count = ((p.y1 - p.y0) / 1.5).ceil() as i32;
        let dz = (p.y1 - p.y0) / count as f32;
        for i in 0..=count {
            let z = p.y0 + i as f32 * dz;
            self.block([cx, p.base, z], [w, 2.24, 0.082], of::WOOD);
            if i == count {
                break;
            }
            // A recessed chart per cabinet. Its four tiers contain books,
            // fabric bolts or bottles, with different stock in every bay.
            let (a, b) = if positive { (z + dz, z) } else { (z, z + dz) };
            let x = front + sign * 0.077;
            let first = self.m.materials.len();
            let color = match self.b.trade {
                Trade::Books | Trade::Hall => [0.72, 0.22, 0.13],
                Trade::Cloth => [0.11, 0.71, 0.28],
                Trade::Inn => [0.13, 0.28, 0.7],
            };
            self.panel(
                [[x, p.base, a], [x, p.top, a], [x, p.top, b], [x, p.base, b]],
                color,
                Surface::Timber,
            );
            self.tag(first, STOCK, grade);
        }
        for i in 0..=4 {
            let h = if i == 4 { 0.106 } else { 0.058 };
            self.block(
                [cx, p.base + 0.53 * i as f32, (p.y0 + p.y1) * 0.5],
                [w + 0.045, h, p.y1 - p.y0],
                if i == 4 { of::BOARD } else { of::WOOD },
            );
        }
        self.block(
            [front + sign * (w - 0.054), p.base, (p.y0 + p.y1) * 0.5],
            [0.081, 2.24, p.y1 - p.y0],
            of::WOOD,
        );
    }
}
