//! What a joiner makes: the front of the shop, windows, doors, the stairs, and
//! what a shop needs within.
use super::roof::tie;
use super::works::{leans, Face, Sash, Span, Works};
use super::{
    cuts, joist_at, Concrete, Form, Glass, Glasswool, Iron, Limestone, Oak, Pine, Plasterboard,
    Tile, ARCH, BACK, BASE, BEAM, BLUE, COURSE, FLOOR, FRONT, GOING, HALF, HEAD, JOIST, JOISTS,
    LATHED, LINEN, LINTEL, LONG, OILED, OPENING, OUT, PLASTER, QUARTER, RED, RISE, SHEETS, SILL,
    STEPS, THICK, UPPER, WELL, WHITE,
};
use crate::masonry::{material::LIT, Frame, DRUM};

/// Clear height of the doors.
const DOOR: i16 = 2100;
/// Width of the one at the back.
const WIDE: i16 = 20 * QUARTER;
/// Posts of the front are as wide as this.
const POST: i16 = 112;

impl Works {
    /// The front of the shop, from one pier to the other: a door between two
    /// wide windows, below a beam that carries the wall.
    pub fn front(&mut self) {
        let on = FRONT;
        let ends = [10 * QUARTER, LONG - 10 * QUARTER];
        self.keep(on.space(ends, [0, THICK + PLASTER], [FLOOR, BEAM]));
        let middle = LONG / 2;
        // Twice as wide as a player, who then gets in without aiming.
        let door = [middle - 750, middle + 750];
        // One timber carries the wall from pier to pier, or it would sag and rack
        // the joiner's work, which ends just below. Iron behind the glass helps.
        let iron = [door[0] - POST, door[1] + POST];
        for x in iron {
            self.column([x, 184], 64, [BASE, BEAM]);
        }
        let rests = [HALF, LONG - HALF];
        self.put(on.space(rests, [0, THICK], [BEAM, JOISTS]), Oak);
        let top = BEAM - 6;
        // All of it stands on two timbers, and touches no brick. The stones below
        // end where the piers do, which weigh more.
        let below = [0, BASE];
        self.blocks(on, ends, [-OUT, THICK], below, [728, 0], Limestone);
        for ends in [[ends[0] + 4, door[0]], [door[1], ends[1] - 4]] {
            let sole = on.space(ends, [20, 118], [BASE, BASE + 60]);
            self.put(sole, Pine).paint = BLUE;
            for x in [ends[0], ends[1] - POST] {
                // Beside the piers they line all of the opening.
                let door = x + POST == door[0] || x == door[1];
                let deep = [30, if door { 118 } else { THICK + PLASTER }];
                let post = on.space([x, x + POST], deep, [BASE + 60, top]);
                self.put(post, Pine).paint = BLUE;
            }
        }
        self.put(on.space(door, [-60, THICK], [BASE, FLOOR]), Limestone);
        self.put(on.space(door, [-300, -60], [0, BASE - 15]), Limestone);
        let head = on.space(door, [30, 118], [FLOOR + DOOR, top]);
        self.put(head, Pine).paint = BLUE;
        // It folds to one side, away from the stairs.
        for i in 0..2 {
            self.leaf_of_door(on, [door[0] + 44 * i, 118], 740);
        }

        for bay in [
            [ends[0] + 4 + POST, door[0] - POST],
            [door[1] + POST, ends[1] - 4 - POST],
        ] {
            // A low wall of panels, then the glass on a sill.
            let (cill, transom) = (BASE + 585, BASE + 1715);
            let riser = Sash {
                stile: 90,
                rails: [90, 80],
                bar: 90,
                panes: [3, 1],
                fill: Pine,
                thin: 16,
                paint: BLUE,
            };
            self.sash(on, bay, [50, 110], [BASE + 60, cill], &riser);
            self.put(on.space(bay, [-20, 118], [cill, cill + 50]), Pine)
                .paint = BLUE;
            let light = |rails, bar, panes| Sash {
                stile: 44,
                rails,
                bar,
                panes,
                fill: Glass,
                thin: 8,
                paint: BLUE,
            };
            self.sash(
                on,
                bay,
                [66, 116],
                [cill + 50, transom],
                &light([44, 30], 40, [3, 1]),
            );
            self.sash(
                on,
                bay,
                [66, 116],
                [transom, top],
                &light([30, 38], 26, [6, 1]),
            );
            // Behind the glass, clear of the iron, the best of what it sells.
            // On the side of the stairs it stands higher than who goes there, on
            // one leg and nailed to the last post. That leg stands on the stones
            // of the wall, where there is no floor yet.
            let left = bay[1] < middle;
            let (along, deep, leg, up) = if left {
                let along = [bay[0], iron[0] - 68];
                (along, 540, [490, 535], [FLOOR, cill + 50])
            } else {
                let along = [iron[1] + 68, bay[1]];
                (along, 280, [178, 223], [BASE, FLOOR + 1780])
            };
            let (under, top) = (up[1] - 30, up[1]);
            self.put(on.space(along, [118, deep], [under, top]), Pine)
                .paint = OILED;
            let legs = [along[0] + 20, along[1] - 70];
            for x in &legs[..if left { 2 } else { 1 }] {
                self.put(on.space([*x, x + 45], leg, [up[0], under]), Pine);
            }
            self.goods(along, [200, top], true);
            if left {
                self.goods(along, [400, top], false);
                self.goods([along[0] + 120, along[1] - 120], [400, top + 260], false);
            }
        }

        // The board with the name, between two brackets and below a cornice.
        let wide = [ends[0] - 56, ends[1] + 56];
        for (out, up) in [
            (60, [BEAM - 5, BEAM + 30]),
            (35, [BEAM + 30, BEAM + 270]),
            (110, [BEAM + 270, BEAM + 310]),
            (150, [BEAM + 310, BEAM + 335]),
        ] {
            let more = if out > 100 { 150 } else { 0 };
            let wide = [wide[0] - more, wide[1] + more];
            for x in cuts(wide, 2100, 0).windows(2) {
                let board = on.space([x[0], x[1]], [-out, 0], up);
                self.put(board, Pine).paint = BLUE;
            }
        }
        self.sign("FINE TEA", BEAM + 70);
        for x in [wide[0] - 110, wide[1]] {
            // The tall one only stands on its foot, or it would carry the wall.
            for (deep, up) in [
                ([-32, -2], [BASE + 150, BEAM - 182]),
                ([-45, 0], [BASE, BASE + 150]),
                ([-70, 0], [BEAM - 180, BEAM - 100]),
                ([-100, 0], [BEAM - 100, BEAM + 270]),
            ] {
                self.put(on.space([x, x + 110], deep, up), Pine).paint = BLUE;
            }
        }
    }

    /// Letters of wood on the board over the front: thick strokes down, thin
    /// ones across, and a serif where one ends.
    fn sign(&mut self, text: &str, foot: i16) {
        const THICK: f32 = 34.;
        const THIN: f32 = 12.;
        /// Painters of signs draw letters wide, to be read from across the street.
        const WIDE: f32 = 1.3;
        // Between two letters, and between two words.
        const APART: f32 = 42.;
        const SPACE: f32 = 60.;
        // How wide each is, and its strokes: from where to where, along and up
        // twice, and how wide.
        type Letter = (f32, &'static [[f32; 5]]);
        let letter = |of| -> Letter {
            match of {
                'A' => (
                    140.,
                    &[
                        [24., 12., 65., 160., THIN],
                        [112., 12., 72., 160., THICK],
                        [40., 56., 86., 56., THIN],
                        [0., 6., 48., 6., THIN],
                        [82., 6., 140., 6., THIN],
                    ],
                ),
                'E' => (
                    108.,
                    &[
                        [34., 12., 34., 148., THICK],
                        [0., 6., 108., 6., THIN],
                        [0., 154., 104., 154., THIN],
                        [98., 106., 98., 148., THIN],
                        [102., 12., 102., 58., THIN],
                        [54., 82., 76., 82., THIN],
                        [82., 62., 82., 102., THIN],
                    ],
                ),
                'F' => (
                    104.,
                    &[
                        [34., 12., 34., 148., THICK],
                        [0., 6., 68., 6., THIN],
                        [0., 154., 104., 154., THIN],
                        [98., 106., 98., 148., THIN],
                        [54., 82., 76., 82., THIN],
                        [82., 62., 82., 102., THIN],
                    ],
                ),
                'I' => (
                    68.,
                    &[
                        [34., 12., 34., 148., THICK],
                        [0., 6., 68., 6., THIN],
                        [0., 154., 68., 154., THIN],
                    ],
                ),
                'N' => (
                    136.,
                    &[
                        [24., 12., 24., 148., THIN],
                        [112., 0., 112., 148., THIN],
                        [32., 154., 104., 6., THICK],
                        [0., 6., 48., 6., THIN],
                        [0., 154., 18., 154., THIN],
                        [88., 154., 136., 154., THIN],
                    ],
                ),
                'T' => (
                    120.,
                    &[
                        [60., 12., 60., 148., THICK],
                        [26., 6., 94., 6., THIN],
                        [0., 154., 120., 154., THIN],
                        [6., 104., 6., 148., THIN],
                        [114., 104., 114., 148., THIN],
                    ],
                ),
                _ => (SPACE, &[]),
            }
        };
        let long: f32 = text.chars().map(|c| WIDE * letter(c).0 + APART).sum();
        let mut left = 0.5 * (f32::from(LONG) - long + APART);
        for of in text.chars() {
            let (wide, strokes) = letter(of);
            for &[x, z, to_x, to_z, thick] in strokes {
                let [x, to_x] = [x, to_x].map(|v| WIDE * v);
                let half = 0.5 * (to_x - x).atan2(to_z - z);
                let frame = Frame {
                    at: [left + x, -35., f32::from(foot) + z].map(|v| v * 1e-3),
                    turn: [0., half.sin(), 0., half.cos()],
                };
                let on = self.lattice(frame);
                let long = (to_x - x).hypot(to_z - z) as i16;
                let side = thick as i16 / 2;
                // Thin ones lie a little deeper.
                let out = if thick == THICK { 18 } else { 14 };
                let stroke = self.lay([[-side, -out, 0], [side, 0, long]], Pine);
                (stroke.frame, stroke.paint) = (on, WHITE);
            }
            left += WIDE * wide + APART;
        }
    }

    /// A door that stands open: its lower half has panels and its upper one
    /// panes. It hangs at a place along a wall, so far in from its front.
    fn leaf_of_door(&mut self, on: Face, [hinge, deep]: [i16; 2], long: i16) {
        let at = on.space([hinge; 2], [deep; 2], [0; 2])[0];
        let leaf = Face {
            at: [at[0], at[1]],
            turn: (on.turn + 1) % 4,
            long,
        };
        let (thick, up) = ([0, 44], [FLOOR + 10, FLOOR + DOOR - 10]);
        let half = up[0] + 850;
        let mut part = |up, rails, panes, fill, thin| {
            let how = Sash {
                stile: 110,
                rails,
                bar: 60,
                panes,
                fill,
                thin,
                paint: BLUE,
            };
            self.sash(leaf, [0, leaf.long], thick, up, &how);
        };
        part([up[0], half], [220, 100], [2, 1], Pine, 14);
        part([half, up[1]], [80, 110], [2, 2], Glass, 6);
        // A wedge holds it open, and its weight off the frame.
        let wedge = leaf.space([leaf.long - 90, leaf.long - 20], thick, [FLOOR, up[0]]);
        self.put(wedge, Pine);
    }

    /// A window of two sashes, one above the other. Its box hides behind the
    /// outer half of the wall, which rests on an arch of brick. The inner half
    /// rests on a timber.
    /// Behind it hangs a blind, drawn so far, or a curtain at either side.
    pub fn window(&mut self, on: Face, from: i16, key: bool, blind: i16) {
        let [a, b] = [from, from + OPENING];
        // So high that the bricks below it end where it does. None may lie half
        // under a pier and tip.
        let foot = SILL - (2 - i16::from(on.turn % 2)) * COURSE;
        self.keep(on.space([a, b], [0, HALF], [foot, HEAD]));
        let within = [HALF, THICK + PLASTER];
        self.keep(on.space([a - QUARTER, b + QUARTER], within, [SILL, HEAD]));
        let wet = [foot - 9 * COURSE, foot];
        self.drips.push(on.space([a - 60, b + 60], [0, HALF], wet));
        let up = [foot, SILL];
        // It lies free between the piers and before the core, which settle more.
        let deep = [-45, HALF - 2];
        // Three stones, with their joints over those of the bricks.
        let step = [OPENING / 2, OPENING / 4];
        self.blocks(on, [a, b], deep, up, step, Limestone);
        // Rubble behind it ties the piers together, which would tear off here.
        let up = [SILL - 2 * COURSE, SILL];
        let reach = [a - 3 * QUARTER, b + 3 * QUARTER];
        let ties = on.space(reach, [HALF, THICK - 4], up);
        self.put(ties, Concrete).paint = 1;
        // One of them is beside the stairs, where nobody shall catch on it.
        let flush = THICK + SHEETS[1];
        let board = on.space([a - QUARTER, b + QUARTER], [HALF, flush], [SILL, SILL + 25]);
        self.put(board, Pine).paint = WHITE;
        self.head(on, [a, b], HEAD, key);

        // The box stands on that board and touches no brick.
        let [low, high] = [SILL + 25, HEAD - 44];
        let [c, d] = [a + 24, b - 24];
        let deep = [HALF + 4, flush];
        let ends = [a - QUARTER + 4, b + QUARTER - 4];
        for (along, up) in [
            ([ends[0], c], [low, HEAD - 4]),
            ([d, ends[1]], [low, HEAD - 4]),
            ([c, d], [high, HEAD - 4]),
        ] {
            self.put(on.space(along, deep, up), Pine).paint = WHITE;
        }
        let middle = (low + high) / 2;
        for (deep, up, rails) in [
            (HALF + 8, [middle - 18, high], [36, 44]),
            (HALF + 48, [low, middle + 18], [70, 36]),
        ] {
            let how = Sash {
                stile: 44,
                rails,
                bar: 18,
                panes: if key { [3, 2] } else { [2, 1] },
                fill: Glass,
                thin: 5,
                paint: WHITE,
            };
            self.sash(on, [c, d], [deep, deep + 40], up, &how);
        }
        if blind > 0 {
            let sheet = on.space([c + 8, d - 8], [226, 238], [high - blind, high]);
            self.put(sheet, Glasswool).paint = LINEN;
            let lath = [high - blind - 22, high - blind];
            self.put(on.space([c + 8, d - 8], [224, 240], lath), Pine);
        } else {
            for along in [[c + 4, c + 234], [d - 234, d - 4]] {
                let cloth = on.space(along, [214, 246], [low + 30, high]);
                let seat = self.put(cloth, Glasswool);
                seat.paint = LINEN;
                seat.form = Form::Round {
                    profile: &[[0., 0.94], [0.45, 0.8], [0.9, 0.96], [1., 1.]],
                    flutes: 14,
                };
            }
        }
    }

    /// What carries the wall over an opening.
    fn head(&mut self, on: Face, [a, b]: Span, level: i16, key: bool) {
        self.arch(on, [a, b], [0, HALF], [level, level + ARCH], key);
        let rests = [a - THICK, b + THICK];
        let up = [level, level + LINTEL];
        self.put(on.space(rests, [HALF, THICK], up), Oak);
    }

    pub fn back_door(&mut self) {
        let on = BACK;
        let [a, b] = [16 * QUARTER, 16 * QUARTER + WIDE];
        self.keep(on.space([a, b], [0, THICK + PLASTER], [FLOOR, BEAM]));
        self.head(on, [a, b], BEAM, false);
        // The frame stands on stones of its own, between the piers.
        self.put(on.space([a, b], [-OUT, THICK], [BASE / 2, BASE]), Limestone);
        self.put(
            on.space([a + 4, b - 4], [-60, THICK], [BASE, FLOOR]),
            Limestone,
        );
        self.put(on.space([a, b], [-300, -60], [0, BASE - 15]), Limestone);
        let [c, d] = [a + 50, b - 50];
        for (along, up) in [
            ([a + 4, c], [FLOOR, BEAM - 4]),
            ([d, b - 4], [FLOOR, BEAM - 4]),
            ([c, d], [FLOOR + DOOR, BEAM - 4]),
        ] {
            self.put(on.space(along, [90, 200], up), Pine).paint = BLUE;
        }
        self.leaf_of_door(on, [c, 200], 1080);
    }

    /// Treads and risers between two strings, and a rail on the open side.
    pub fn stairs(&mut self) {
        // Away from the floor and the plaster beside it, which would hold on to
        // it and settle on their own.
        const FREE: i16 = 38;
        let [from, to] = [WELL[0][0] + FREE, WELL[1][0] - PLASTER - FREE];
        let [near, far] = [WELL[0][1], WELL[1][1]];
        // The floor above is the last step.
        const TREADS: i16 = STEPS - 1;
        const BOARD: i16 = 45;
        const TREAD: i16 = 30;
        const NOSE: i16 = 20;
        // Each stands on the back of the tread below it. Thin ones would tip.
        const RISER: i16 = 100;
        let foot = far - TREADS * GOING;
        // Nothing sticks out beside the way up, or a player's shoulders catch on
        // it. So the steps reach the wall, where no string is to be seen.
        let x = [from + BOARD, to];
        self.keep([[from, foot - 40, FLOOR], [to, near, JOISTS]]);
        self.keep([[from, near, FLOOR], [to, far, UPPER]]);
        for i in 0..TREADS {
            let y = foot + GOING * i;
            let z = FLOOR + RISE * i;
            let up = [z, z + RISE - TREAD];
            // The first one ends at the newel, which is in line with the rail.
            let x = [if i > 0 { x[0] } else { from + 88 }, x[1]];
            // The first step is one block, which holds the strings as well.
            let thick = if i > 0 { RISER } else { RISER + GOING };
            let riser = [y + NOSE, y + NOSE + thick];
            self.put([[x[0], riser[0], up[0]], [x[1], riser[1], up[1]]], Pine)
                .paint = WHITE;
            let behind = (riser[0] + RISER + GOING).min(far + 78);
            self.put([[x[0], y, up[1]], [x[1], behind, z + RISE]], Pine)
                .paint = OILED;
        }
        // The last riser hangs on the floor above. That sinks with the walls, and
        // so posts of their own carry the stairs, at half their height and below
        // the last tread.
        let up = [FLOOR + RISE * TREADS + 2, UPPER - 31];
        let riser = [far + NOSE, far + 80];
        self.put([[x[0], riser[0], up[0]], [x[1], riser[1], up[1]]], Pine)
            .paint = WHITE;
        for i in [TREADS / 2, TREADS - 1] {
            let y = foot + GOING * i + NOSE + RISER + 10;
            let up = [FLOOR, FLOOR + RISE * (i + 1) - TREAD];
            for x in [x[0] + 10, x[1] - 90] {
                self.put([[x, y, up[0]], [x + 80, y + 80, up[1]]], Pine)
                    .paint = WHITE;
            }
        }
        // One board goes along the edge of the well and carries the rail.
        let edge = WELL[0][0];
        let board = [[edge - JOIST / 2, near, UPPER - 29], [from, far, UPPER]];
        self.put(board, Pine).paint = OILED;
        // Beside the well the plaster goes on, where elsewhere the floor and its
        // skirting are.
        let wall = LONG - THICK;
        self.keep([[wall - PLASTER, near, JOISTS], [wall, far, UPPER + 150]]);
        for y in cuts([near, far], 800, 0).windows(2) {
            let bare = (y[1] - y[0]) / 4;
            let up = [JOISTS + COURSE, JOISTS + 2 * COURSE];
            let batten = [[wall - 20, y[0] + bare, up[0]], [wall, y[1] - bare, up[1]]];
            self.put(batten, Pine);
            let sheet = [
                [wall - 32, y[0] + 2, JOISTS + 2],
                [wall - 20, y[1], UPPER + 150],
            ];
            self.put(sheet, Plasterboard).paint = LATHED;
        }
        // Strings and rail lie along the line through the noses. A leaning piece is
        // felt every few centimetres only: where the rail begins, most of its
        // balusters are found.
        let line = Frame {
            at: [0, foot, FLOOR + RISE].map(|v| f32::from(v) * 1e-3),
            turn: leans(f32::from(RISE) / f32::from(GOING)),
        };
        let on = self.lattice(line);
        let steep = f32::from(GOING).hypot(f32::from(RISE)) / f32::from(GOING);
        let long = (steep * f32::from(TREADS * GOING)) as i16;
        for (x, up, out, paint) in [
            ([from, from + BOARD], [190, long - 210], [-200, 45], WHITE),
            ([from + 40, from + 85], [764, long + 455], [660, 705], 0),
        ] {
            let space = [[x[0], up[0], out[0]], [x[1], up[1], out[1]]];
            let seat = self.lay(space, Pine);
            (seat.frame, seat.paint) = (on, paint);
        }
        let mut post = |[x, y]: [i16; 2], wide: i16, up: Span| {
            let space = [[x, y, up[0]], [x + wide, y + wide, up[1]]];
            self.put(space, Pine).paint = WHITE;
        };
        // Two on each tread, up to the rail, and more from the floor around the
        // well.
        for i in 0..TREADS - 1 {
            let tread = FLOOR + RISE * (i + 1);
            // The newel is where the very first would be.
            for y in [40, 40 + GOING / 2].into_iter().skip(usize::from(i == 0)) {
                let rail = tread + y * RISE / GOING + (660. * steep) as i16;
                // Let into it a little, as it leans and their tops are level.
                post([from + 54, foot + GOING * i + y], 28, [tread, rail + 8]);
            }
        }
        let rail = [UPPER + 880, UPPER + 925];
        for y in (near + 130..far - 140).step_by(140) {
            post([edge - 39, y], 28, [UPPER, rail[0]]);
        }
        for x in (edge + 120..to - 60).step_by(140) {
            post([x, near - 39], 28, [UPPER, rail[0]]);
        }
        // The first one stands beside a step, or it would be in the way to them.
        post([from + 5, foot + 26], 80, [FLOOR, FLOOR + 1200]);
        post([edge - 60, near - 60], 80, [UPPER, UPPER + 1000]);
        // The last two stand back from the landing, which is hardly wider than a player.
        post([edge - 80, far - 84], 80, [UPPER, UPPER + 1050]);
        post([from + 5, far - 84], 80, [UPPER - RISE, UPPER + 1050]);
        let along = [
            [edge - 47, near + 24, rail[0]],
            [edge - 2, far - 88, rail[1]],
        ];
        self.put(along, Pine);
        self.put(
            [[edge + 24, near - 47, rail[0]], [to, near - 2, rail[1]]],
            Pine,
        );
    }

    /// What stands on a shelf: jars, or boxes of tea.
    fn goods(&mut self, along: Span, [y, z]: [i16; 2], jars: bool) {
        static JAR: Form = Form::Round {
            profile: &[
                [0., 0.7],
                [0.08, 0.9],
                [0.5, 1.],
                [0.72, 0.9],
                [0.8, 0.62],
                [0.81, 0.76],
                [0.9, 0.7],
                [1., 0.2],
            ],
            flutes: 0,
        };
        let [wide, high] = if jars { [130, 230] } else { [210, 260] };
        let n = (along[1] - along[0]) / (wide + 20);
        for i in 0..n {
            let x = along[0] + ((along[1] - along[0]) / n * (2 * i + 1) - wide) / 2;
            let lo = [x, y - wide / 2, z];
            let space = [lo, [lo[0] + wide, lo[1] + wide, z + high]];
            if jars {
                self.put(space, Tile).form = JAR;
            } else {
                self.put(space, Pine).paint = [RED, WHITE, OILED][i as usize % 3];
            }
        }
    }

    /// A chest of thin boards, in which tea comes.
    fn chest(&mut self, [x, y, z]: [i16; 3]) {
        const THIN: i16 = 18;
        let [w, d, h] = [x + 480, y + 420, z + 500];
        for y in [y, d - THIN] {
            self.put([[x, y, z], [w, y + THIN, h]], Pine);
        }
        let (near, far) = (y + THIN, d - THIN);
        for x in [x, w - THIN] {
            self.put([[x, near, z], [x + THIN, far, h]], Pine);
        }
        for z in [z, h - THIN] {
            self.put([[x + THIN, near, z], [w - THIN, far, z + THIN]], Pine);
        }
    }

    /// Globes of milk glass on rods: over the counter, behind the window so that
    /// the street sees it, and upstairs. Too close to a wall they burn it white.
    pub fn lamps(&mut self) {
        static GLOBE: [[f32; 2]; 9] = [
            [0., 0.4],
            [0.05, 0.62],
            [0.15, 0.85],
            [0.3, 0.97],
            [0.5, 1.],
            [0.7, 0.96],
            [0.85, 0.81],
            [0.95, 0.6],
            [1., 0.5],
        ];
        let joist = |i| [joist_at(i) + JOIST / 2, JOISTS];
        for ([x, top], y, foot) in [
            (joist(2), 3500, FLOOR + 1750),
            (joist(1), 1100, FLOOR + 1900),
            (tie(3), 1800, UPPER + 1900),
        ] {
            let neck = foot + 180;
            self.round([x, y], 90, [foot, neck], Glass, &GLOBE).paint = LIT;
            self.round([x, y], 45, [neck, neck + 25], Iron, &DRUM);
            self.round([x, y], 10, [neck + 25, top], Iron, &DRUM);
        }
    }

    /// A counter, and shelves on the wall behind it.
    pub fn fittings(&mut self) {
        let (x, y) = ([760, 3000], [3360, 3880]);
        let top = FLOOR + 920;
        // Upright boards between a plinth and the top.
        for x in [x[0], (x[0] + x[1]) / 2 - 20, x[1] - 40] {
            self.put([[x, y[0] + 30, FLOOR], [x + 40, y[1], top]], Pine)
                .paint = BLUE;
        }
        let n = (x[1] - x[0]) / 140;
        for i in 0..n {
            let at = x[0] + 140 * i;
            let space = [[at, y[0] + 10, FLOOR + 100], [at + 140, y[0] + 30, top]];
            self.put(space, Pine).paint = BLUE;
        }
        self.put([[x[0], y[0], FLOOR], [x[1], y[0] + 30, FLOOR + 100]], Pine)
            .paint = BLUE;
        for y in [[y[0] - 40, y[0] + 290], [y[0] + 290, y[1] + 30]] {
            self.put([[x[0] - 40, y[0], top], [x[1] + 40, y[1], top + 45]], Oak);
        }

        let behind = BACK.at[1] - THICK - PLASTER;
        let (x, y) = ([620, 3000], [behind - 282, behind - 2]);
        let ends: Vec<i16> = (0..4).map(|i| x[0] + (x[1] - x[0] - 30) / 3 * i).collect();
        for &x in &ends {
            self.put([[x, y[0], FLOOR], [x + 30, y[1], FLOOR + 2150]], Pine)
                .paint = WHITE;
        }
        for (k, bay) in ends.windows(2).enumerate() {
            for i in 0..6 {
                let z = FLOOR + 80 + 400 * i;
                let along = [bay[0] + 30, bay[1]];
                self.put([[along[0], y[0], z], [along[1], y[1], z + 25]], Pine)
                    .paint = WHITE;
                if i < 5 {
                    let jars = (k + i as usize).is_multiple_of(2);
                    self.goods(along, [behind - 150, z + 25], jars);
                }
            }
        }
        // The stock is upstairs.
        for at in [[330, 3260, 0], [350, 3720, 0], [345, 3480, 500]] {
            self.chest([at[0], at[1], UPPER + at[2]]);
        }
        // A grate in the fireplace.
        let [lo, hi] = super::BREAST;
        let (a, b) = (lo[1] + 6 * QUARTER, hi[1] - 6 * QUARTER);
        for i in 0..5 {
            let x = hi[0] - 60 - 40 * i;
            self.put([[x, a, FLOOR + 160], [x + 20, b, FLOOR + 180]], Iron);
        }
        for y in [a, b - 25] {
            self.put(
                [
                    [hi[0] - 220, y, FLOOR + 135],
                    [hi[0] - 40, y + 25, FLOOR + 160],
                ],
                Iron,
            );
            self.put(
                [[hi[0] - 70, y, FLOOR], [hi[0] - 45, y + 25, FLOOR + 135]],
                Iron,
            );
            self.put(
                [[hi[0] - 220, y, FLOOR], [hi[0] - 195, y + 25, FLOOR + 135]],
                Iron,
            );
        }
        // A shelf over it.
        let shelf = FLOOR + 1200;
        self.put(
            [
                [hi[0], lo[1] - 60, shelf],
                [hi[0] + 190, hi[1] + 60, shelf + 45],
            ],
            Pine,
        )
        .paint = WHITE;
        for y in [lo[1] + 20, hi[1] - 140] {
            self.put(
                [[hi[0] + 2, y, FLOOR], [hi[0] + 40, y + 120, shelf - 2]],
                Pine,
            )
            .paint = WHITE;
        }
    }
}
