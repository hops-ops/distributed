//! What people brought into the castle: fire baskets on its walls, a kitchen in
//! the lean-to, a cart, casks and crates, and banners.
use super::{
    tower::{Gap, Tower},
    *,
};
use crate::masonry::{
    about,
    furniture::{CASK, JUG, LINEN, MUG, RED, SACKING, STRAW},
    house::{
        carpentry::parts,
        chimney::{BOWL, PIPE, SHADE},
    },
    material::AGED,
    pillow, BARK, BURNING, DRUM,
};
use std::f32::consts::FRAC_PI_4;
use Material::{Ceramic, Glasswool, Iron, Oak, Pine};

/// Level of the floors that are laid on the ground of the yard, for only what
/// reaches down to z = 0 stands on it.
pub(super) const FLOOR: i16 = GRASS + 80;

impl Works {
    /// What hangs on the walls and stands along them.
    pub(super) fn goods(&mut self) {
        // Beside the ways through the walls, in the yard and in front of the gate.
        for sign in [-1, 1] {
            for (side, off, z) in [(0, 1900, 4350), (2, 2350, 3500), (3, 2350, 3500)] {
                let from = if side == 0 { 4200 } else { WALL[1] };
                let on = self.at_wall(side, [LONG / 2 + sign * off, from, z], 1);
                self.plan.cresset(on);
            }
            let on = self.at_wall(0, [LONG / 2 + sign * 1750, 2000, 4050], 3);
            self.plan.cresset(on);
        }
        // Between two loops of the walls at the back and at the left.
        for (side, along) in [(2, 9_900), (3, 10_150)] {
            let on = self.at_wall(side, [along, WALL[1], 4850], 1);
            self.banner(on);
        }
        self.carts([17_400, 24_100], [5_600, 2_040]);
        self.stores([3_860, 17_400], [1_900, 4_600]);
    }

    /// A lattice at a place of a wall, with x straight out of it on the side of
    /// the yard (1) or outside (3).
    fn at_wall(&mut self, side: usize, at: V3I, turns: usize) -> u16 {
        let at = at.map(|v| f32::from(v) * 1e-3);
        let out = Frame {
            at,
            ..quarter(turns)
        };
        self.frame(out.on(&side_of(side)))
    }

    /// What the guards keep along the wall of a tower: a fire on it, and in the
    /// larger ones casks and a chest, or a bed and arms.
    pub(super) fn quarters(&mut self, tower: &Tower, door: &Gap) {
        let within = tower.radius - tower.thick;
        let [x, y] = tower.at;
        let plan = &mut self.plan;
        // So far around from the door, and so far before the wall. There y points
        // at the wall.
        let spot = |plan: &mut Plan, around: f32, off: i16, z: i16| {
            let way = door.toward + around;
            let [dx, dy] = [way.cos(), way.sin()].map(|v| (v * f32::from(within - off)) as i16);
            plan.spot(0, [x + dx, y + dy, z], way - FRAC_PI_2)
        };
        // The same on a slab that reaches down to the footing.
        let slab = |plan: &mut Plan, around, off, [long, deep]: [i16; 2]| {
            let on = spot(plan, around, off, FLOOR);
            let foot = courses([0, GRASS], 500)[0][1] - FLOOR;
            let seat = Seat::new([-long / 2, -deep / 2, foot], [long, deep, -foot], STONE);
            plan.seats.push(seat.on(on));
            on
        };
        if within < 1500 {
            let cask = slab(plan, PI, 340, [560, 560]);
            plan.cask(cask, [520, 700], &CASK);
        } else if (x > LONG / 2) == (y > LONG / 2) {
            for (around, wide, tall) in [(1.45, 640, 900), (1.95, 600, 780)] {
                let cask = slab(plan, around, 420, [680, 680]);
                plan.cask(cask, [wide, tall], &CASK);
            }
            let chest = slab(plan, -1.6, 460, [960, 640]);
            plan.chest(chest, [840, 520, 540]);
        } else {
            let bed = slab(plan, FRAC_PI_2 + 0.1, 560, [1800, 760]);
            plan.pallet(bed);
            let arms = slab(plan, -1.75, 460, [1100, 720]);
            plan.spears(arms);
            let shield = spot(plan, -1.75, 0, FLOOR + 2050);
            plan.shield(shield);
        }
        // Between the loops.
        let clear = |around: &f32| {
            let near = |g: &Gap| (g.toward - door.toward - around).cos() > (g.half + 0.2).cos();
            !tower.gaps.iter().any(near)
        };
        let around = [PI, PI - 0.5, PI + 0.5].into_iter().find(clear);
        let fire = spot(plan, around.unwrap_or(PI), 0, GRASS + 2250);
        let out = plan.spot(fire, [0; 3], -FRAC_PI_2);
        plan.cresset(out);
    }

    /// Two layers of slabs, for the ground may be lower.
    pub(super) fn pave(&mut self, [x, y]: [i16; 2], [long, deep]: [i16; 2]) {
        let rows = (deep / 940).max(1);
        for up in [[0, FLOOR / 2], [FLOOR / 2, FLOOR]] {
            let mut below = Vec::new();
            for j in 0..rows {
                let wide = deep / rows;
                let ends = self.bond([x, x + long], [700, 1300], &below);
                for &[from, to] in &ends {
                    let at = [from, y + j * wide, up[0]];
                    let size = [to - from, wide, up[1] - up[0]];
                    self.put(Seat::new(at, size, STONE));
                }
                below = ends.iter().map(|e| e[1]).collect();
            }
        }
    }

    /// A kitchen under the roof of the lean-to: x and y are where its floor
    /// begins, and the wall is at the other end of y.
    pub(super) fn kitchen(&mut self, [x, y]: [i16; 2], [long, deep]: [i16; 2]) {
        let plan = &mut self.plan;
        let back = y + deep;
        let table = plan.spot(0, [x + 1700, y + 1700, FLOOR], 0.05);
        plan.table(table, [1900, 760, 740], [80, 3], (Oak, 0));
        for (at, wide, form) in [
            ([-620, 90], [190, 250], JUG),
            ([-380, -140], [95, 105], MUG),
            ([90, 120], [300, 130], BOWL),
            ([560, -160], [95, 105], MUG),
            ([640, 130], [220, 90], BOWL),
        ] {
            plan.turned(table, [at[0], at[1], 740], wide, Ceramic, form);
        }
        for (off, turn) in [(-620, 0.02), (640, 0.09)] {
            let bench = plan.spot(0, [x + 1700, y + 1700 + off, FLOOR], turn);
            plan.bench(bench, [1700, 280, 440]);
        }
        let shelves = plan.spot(0, [x + 950, back - 180, FLOOR], 0.);
        plan.shelves(shelves, [1500, 320, 1650]);
        let wood = plan.spot(0, [x + 2550, back - 420, FLOOR], 0.);
        plan.logs(wood, [820, 130], &[5, 4, 3, 2], BARK);
        for (at, turn) in [([4350, 420], 0.2), ([4420, 3300], 1.1), ([3700, 3420], 0.7)] {
            let cask = plan.spot(0, [x + at[0], y + at[1], FLOOR], turn);
            plan.cask(cask, [640, 880], &CASK);
        }

        // Stones around a fire, with a kettle over it on a bar.
        let hearth = plan.spot(0, [x + long - 1100, y + 1950, FLOOR], 0.);
        for (at, size) in [
            ([-500, -500], [1000, 220]),
            ([-500, 280], [1000, 220]),
            ([-500, -280], [220, 560]),
            ([280, -280], [220, 560]),
        ] {
            let seat = Seat::new([at[0], at[1], 0], [size[0], size[1], 260], STONE);
            plan.seats.push(seat.on(hearth));
        }
        plan.logs(hearth, [500, 110], &[4, 3], BURNING);
        for side in [-390, 390] {
            let post = Seat::new([side - 20, -20, 260], [40, 40, 1040], Iron);
            plan.seats.push(post.on(hearth));
        }
        let bar = Seat::new([-440, -18, 1300], [880, 36, 36], Iron);
        plan.seats.push(bar.on(hearth));
        let hook = plan.part(hearth, [0, 0, 1300], [0., 0., 0., 1.]);
        plan.cauldron(hook, 330, [260, 190]);
    }

    /// Strips of cloth that hang from a pole on two irons. The wall is where x
    /// begins.
    fn banner(&mut self, on: u16) {
        const OUT: i16 = 170;
        const WIDE: i16 = 340;
        let mut add = |at: V3I, size: V3I, of, paint| {
            self.plan
                .seats
                .push(Seat::new(at, size, of).on(on).paint(paint));
        };
        for y in [-620, 590] {
            add([0, y, -38], [OUT + 50, 38, 38], Iron, 0);
        }
        for (i, (paint, long)) in [(RED, 2250), (LINEN, 2050), (RED, 2250)]
            .into_iter()
            .enumerate()
        {
            let y = (2 * i as i16 - 3) * WIDE / 2;
            add([OUT - 8, y, -long], [14, WIDE, long], Glasswool, paint);
        }
        add([OUT - 25, -750, 0], [50, 1500, 50], Oak, 0);
    }

    /// Where carts unload: one with sheaves on it, and crates.
    fn carts(&mut self, [x, y]: [i16; 2], size: [i16; 2]) {
        self.pave([x, y], size);
        let plan = &mut self.plan;
        let cart = plan.spot(0, [x + 3500, y + 1000, FLOOR], PI + 0.06);
        plan.cart(cart);
        for (at, turn, size) in [
            ([560, 1500], 0.08, [900, 640, 620]),
            ([640, 640], -0.25, [720, 560, 520]),
        ] {
            let crate_ = plan.spot(0, [x + at[0], y + at[1], FLOOR], turn);
            plan.chest(crate_, size);
        }
        let on = plan.spot(0, [x + 520, y + 1480, FLOOR + 620], -0.12);
        plan.chest(on, [640, 480, 400]);
    }

    /// Casks, sheaves and firewood along the wall at the left.
    fn stores(&mut self, [x, y]: [i16; 2], size: [i16; 2]) {
        self.pave([x, y], size);
        let plan = &mut self.plan;
        for (i, off) in [0, 60, 20].into_iter().enumerate() {
            let at = [x + 400 + off, y + 420 + 700 * i as i16, FLOOR];
            let cask = plan.spot(0, at, 0.9 * i as f32);
            plan.cask(cask, [660, 920], &CASK);
        }
        let cask = plan.spot(0, [x + 1130, y + 760, FLOOR], 0.4);
        plan.cask(cask, [560, 700], &CASK);
        let wood = plan.spot(0, [x + 560, y + 3650, FLOOR], 0.);
        plan.logs(wood, [900, 150], &[8, 7, 6, 5, 4], BARK);
    }
}

impl Plan {
    /// A basket of iron with burning wood on an arm out of a wall, which is where
    /// x begins.
    pub(super) fn cresset(&mut self, on: u16) {
        const OUT: i16 = 460;
        const BARS: i16 = 8;
        let mut iron = |on: u16, at: V3I, size: V3I| {
            self.seats.push(Seat::new(at, size, Iron).on(on));
        };
        iron(on, [0, -55, -360], [16, 110, 420]);
        iron(on, [16, -16, -16], [OUT - 16, 32, 32]);
        let strut = self.part(on, [16, 0, -320], about(1, -FRAC_PI_4));
        self.seats
            .push(Seat::new([0, -12, -12], [436, 24, 24], Iron).on(strut));
        self.turned(on, [OUT, 0, 16], [250, 40], Iron, BOWL);
        let hub = self.part(on, [OUT, 0, 0], [0., 0., 0., 1.]);
        for i in 0..BARS {
            let bar = self.spot(hub, [0; 3], TAU * f32::from(i) / f32::from(BARS));
            let seat = Seat::new([112, -7, 56], [12, 14, 250], Iron);
            self.seats.push(seat.on(bar));
        }
        self.ring(hub, 4, [134., 8.], [270, 296], &DRUM, Iron);
        for (z, turn) in [(56, 0.3), (118, 1.9), (180, 1.0)] {
            let log = self.spot(hub, [0, 0, z], turn);
            self.logs(log, [190, 62], &[2], BURNING);
        }
    }

    /// A wheel with its axle along z, around the origin.
    fn wheel(&mut self, on: u16, radius: i16) {
        const SPOKES: i16 = 10;
        let out = f32::from(radius);
        self.ring(on, 4, [out, 9.], [-34, 34], &DRUM, Iron);
        self.ring(on, 6, [out - 9., 80.], [-38, 38], &DRUM, Oak);
        self.turned(on, [0, 0, -120], [210, 240], Oak, PIPE);
        let long = radius - 9 - 80 - 104;
        for i in 0..SPOKES {
            let spoke = self.spot(on, [0; 3], TAU * f32::from(i) / f32::from(SPOKES));
            let seat = Seat::new([104, -30, -28], [long, 60, 56], Oak);
            self.seats.push(seat.on(spoke));
        }
    }

    /// A cart with sheaves on it. Its shafts, where x ends, rest on a prop.
    fn cart(&mut self, on: u16) {
        const R: i16 = 610;
        let bed = R + 50;
        for side in [-1, 1] {
            let wheel = self.part(on, [0, side * 780, R], about(0, FRAC_PI_2));
            self.wheel(wheel, R);
        }
        let mut oak = |at: V3I, size: V3I| self.seats.push(Seat::new(at, size, Oak).on(on));
        // The axle goes through both hubs.
        oak([-50, -920, R - 50], [100, 1840, 100]);
        for y in [-610, 530] {
            oak([-1250, y, bed], [3250, 80, 110]);
            oak([1860, y + 5, 0], [70, 70, bed]);
        }
        for [x, wide] in parts([-1250, 1150], 9) {
            oak([x, -620, bed + 110], [wide, 1240, 26]);
        }
        let floor = bed + 136;
        for y in [-615, 570] {
            for x in [-1180, -400, 380, 1050] {
                oak([x, y, floor], [50, 45, 560]);
            }
            let rail = if y < 0 { y + 45 } else { y - 22 };
            for z in [60, 260, 460] {
                oak([-1230, rail, floor + z], [2360, 22, 110]);
            }
        }
        // Sheaves lie across the bed in three layers.
        for (row, count) in [6, 5, 4].into_iter().enumerate() {
            for i in 0..count {
                let x = (2 * i - count) * 160 + 110;
                let up = floor + row as i16 * 262;
                let sheaf = self.part(on, [x, 0, up + 165], about(0, FRAC_PI_2));
                self.sheaf(sheaf, -480 - 40 * ((i + row as i16) % 3));
            }
        }
    }

    /// Straw tied around its middle, along z from a place on.
    fn sheaf(&mut self, on: u16, from: i16) {
        static BOUND: [[f32; 2]; 6] = [
            [0., 0.98],
            [0.3, 0.92],
            [0.47, 0.8],
            [0.53, 0.8],
            [0.7, 0.94],
            [1., 1.],
        ];
        let form = Form::Round {
            profile: &BOUND,
            flutes: 0,
        };
        let seat = Seat::new([-165, -165, from], [330, 330, 1000], Glasswool);
        self.seats.push(seat.on(on).form(form).paint(STRAW));
    }

    /// A sack of straw to sleep on, with a blanket.
    fn pallet(&mut self, on: u16) {
        for (at, size, paint, form) in [
            ([-850, -330, 0], [1700, 660, 170], SACKING, pillow::sack()),
            ([-820, -260, 170], [340, 520, 90], LINEN, pillow::lying()),
            ([-420, -335, 170], [1180, 670, 26], RED, pillow::sack()),
        ] {
            let seat = Seat::new(at, size, Glasswool).form(form);
            self.seats.push(seat.on(on).paint(paint));
        }
    }

    /// Spears that lean on a rail. Struts behind it take their push.
    fn spears(&mut self, on: u16) {
        const RAIL: i16 = 1200;
        static HEAD: [[f32; 2]; 4] = [[0., 0.4], [0.2, 0.45], [0.4, 1.], [1., 0.04]];
        let head = Form::Round {
            profile: &HEAD,
            flutes: 0,
        };
        let oak = |at: V3I, size: V3I| Seat::new(at, size, Oak);
        for x in [-490, 430] {
            let foot = oak([x, -150, 0], [60, 500, 60]);
            let post = oak([x, 30, 60], [60, 60, RAIL - 60]);
            self.seats.extend([foot, post].map(|seat| seat.on(on)));
            let strut = self.part(on, [x, 310, 54], about(0, 0.27));
            self.seats.push(oak([0, -50, 0], [60, 50, 690]).on(strut));
        }
        self.seats
            .push(oak([-540, 25, RAIL], [1080, 70, 60]).on(on));
        for (x, lean) in [(-330, 0.195), (-140, 0.2), (80, 0.19), (270, 0.2)] {
            let out = f32::from(RAIL + 30) * f32::tan(lean) - 7.;
            let spear = self.part(on, [x, -out as i16, -4], about(0, -lean));
            self.turned(spear, [0; 3], [36, 2000], Oak, PIPE);
            self.turned(spear, [0, 0, 1985], [62, 260], Iron, head);
        }
    }

    /// A round shield on an iron peg. The wall is where y ends.
    fn shield(&mut self, on: u16) {
        const WIDE: i16 = 620;
        let on = self.part(on, [0; 3], about(0, FRAC_PI_2));
        let at = [-WIDE / 2, -WIDE / 2, 70];
        let boards = Seat::new(at, [WIDE, WIDE, 24], Pine).form(PIPE);
        self.seats.push(boards.on(on).paint(2));
        // A thin thing feels a wide one, but not the other way around.
        let peg = Seat::new([-30, -30, 0], [60, 60, 70], Iron);
        self.seats.push(peg.on(on));
        let rim = f32::from(WIDE / 2) + 4.;
        self.ring(on, 8, [rim, 8.], [66, 98], &DRUM, Iron);
        self.turned(on, [0, 0, 94], [150, 60], Iron, SHADE);
    }

    /// A box of boards with a lid, and battens on its long sides.
    fn chest(&mut self, on: u16, [long, deep, tall]: V3I) {
        const THICK: i16 = 22;
        let (x, y) = (long / 2, deep / 2 - THICK);
        let mut pine = |at: V3I, size: V3I| {
            self.seats
                .push(Seat::new(at, size, Pine).on(on).paint(AGED));
        };
        for z in [0, tall - THICK] {
            for [b, wide] in parts([-y, y], 4) {
                pine([-x, b, z], [long, wide - 3, THICK]);
            }
        }
        for [z, wide] in parts([THICK, tall - THICK], 3) {
            for b in [-y, y - THICK] {
                pine([-x, b, z], [long, THICK, wide - 3 * i16::from(z > THICK)]);
            }
            for a in [-x, x - THICK] {
                pine([a, THICK - y, z], [THICK, 2 * (y - THICK), wide]);
            }
        }
        for a in [-x, x - 80] {
            for b in [-y - THICK, y] {
                pine([a, b, 0], [80, THICK, tall]);
            }
        }
    }
}
