//! What the shop sells, what stands on its counter, and how one lives above it.
use super::*;
use crate::masonry::{
    goods::*,
    material::{LACQUER, STEEL},
};

/// Of wood, like cherry.
const STAINED: u8 = 5;
/// Top of the counter, and where the goods on the shelves behind it stand.
const COUNTER: i16 = FLOOR + 965;
const STOCK: i16 = BACK.at[1] - THICK - PLASTER - 125;

impl Works {
    /// In the window: rows of tins and cartons, and pots for tea.
    pub fn window_goods(&mut self, along: Span, top: i16, deep: bool) {
        let plan = &mut self.plan;
        let middle = (along[0] + along[1]) / 2;
        for (i, x) in (along[0] + 80..along[1] - 60).step_by(150).enumerate() {
            let turn = 180 + [4, -7, 2, -3, 8][i % 5];
            if deep || i % 2 == 0 {
                caddy(
                    plan,
                    ([x, 205, top], turn),
                    [135, 205],
                    LACQUER + (i % 4) as u8,
                );
            } else {
                teapot(plan, ([x, 205, top], turn), [GREEN, COBALT][i / 2 % 2]);
            }
        }
        if deep {
            teapot(plan, ([middle, 420, top], 215), COBALT);
            for (x, turn) in [(-210, 150), (190, 200)] {
                cup(plan, ([middle + x, 400, top], turn), CREAM, false);
            }
        }
    }

    /// What stands in one of the bays of the shelves: rows of like tins, blocks of
    /// like cartons, and glass jars. Little of it is where the counter hides it.
    pub fn stock(&mut self, [bay, level]: [i16; 2], [x, z]: [i16; 2]) {
        let plan = &mut self.plan;
        let at = |off: i16| ([x + off, STOCK, z], 180);
        match (level, (bay + level) % 3) {
            (0 | 1, _) => bag(plan, at(-150), [190, 120, 260]),
            (5, _) => {
                for i in 0..3 {
                    caddy(plan, at(240 * i - 240), [200, 270], LACQUER);
                }
            }
            (_, 0) => {
                for i in 0..5 {
                    let paint = LACQUER + [0, 1, 2][(level % 3) as usize];
                    caddy(plan, at(145 * i - 290), [132, 225], paint);
                }
            }
            (_, 1) => {
                for i in 0..6 {
                    let paint = [1, 3, 2][(i / 2) as usize];
                    let ([x, y, z], turn) = at(118 * i - 295);
                    carton(plan, ([x, y, z], turn), [112, 82, 150], paint);
                    if i % 3 > 0 {
                        carton(plan, ([x, y, z + 150], turn), [112, 82, 150], paint);
                    }
                }
            }
            _ => {
                for i in 0..4 {
                    jar(
                        plan,
                        at(180 * i - 270),
                        [150, 225],
                        0.95 - 0.2 * f32::from(i % 3),
                        LEAVES,
                    );
                }
            }
        }
    }

    /// Scales, a till, jars, bags, and a tray with cups on the counter, sacks
    /// before it, and a place to sit at the fire.
    pub fn trade(&mut self) {
        let plan = &mut self.plan;
        // Whoever serves stands behind it, and the scales look at the street.
        let on = |x: i16, y: i16, turn: i16| ([x, y, COUNTER], turn);
        till(plan, on(2660, 3650, 0));
        scales(plan, on(1900, 3560, 180));
        for (x, y) in [(890, 3480), (1085, 3500), (980, 3680)] {
            jar(plan, on(x, y, 0), [170, 260], 0.9, LEAVES);
        }
        bag(plan, on(2240, 3470, 170), [150, 95, 230]);
        bag(plan, on(2370, 3560, 195), [130, 85, 190]);
        let mut tray = Thing::new(plan, on(1430, 3580, 6));
        let rim: &[[f32; 2]] = &[[0., 0.94], [0.3, 0.97], [1., 1.]];
        tray.round(rim, 400, [0, 20], Pine, CARVED);
        let on = |x: i16, y: i16, turn: i16| ([x, y, COUNTER + 20], turn);
        teapot(plan, on(1430, 3650, 160), GREEN);
        for (x, y, turn) in [(1330, 3560, 200), (1470, 3500, 120), (1550, 3610, 240)] {
            cup(plan, on(x, y, turn), CREAM, false);
        }

        let floor = |x: i16, y: i16, turn: i16| ([x, y, FLOOR], turn);
        sack(plan, floor(930, 3120, 0), [330, 520]);
        sack(plan, floor(1260, 3150, 0), [290, 400]);
        round_table(plan, floor(1180, 2330, 0), [620, 720]);
        for (x, y) in [(1240, 1760), (1560, 2680)] {
            let at = stand(plan, floor(x, y, 30));
            plan.stool(at, 430, (Pine, STAINED));
        }
        let table = |x: i16, y: i16, turn: i16| ([1180 + x, 2330 + y, FLOOR + 720], turn);
        teapot(plan, table(20, 60, 60), COBALT);
        cup(plan, table(150, -120, 200), CREAM, true);
        cup(plan, table(-140, -90, 30), CREAM, true);
        let mat = [
            [LONG / 2 - 450, 330, FLOOR],
            [LONG / 2 + 450, 850, FLOOR + 12],
        ];
        self.lay(mat, Glasswool).paint = JUTE;

        // On the mantel shelf and over it.
        let plan = &mut self.plan;
        let [lo, hi] = BREAST;
        let shelf = |y: i16, turn: i16| ([hi[0] + 95, y, FLOOR + 1245], turn - 90);
        for (y, paint) in [(lo[1] + 60, 0), (lo[1] + 215, 1), (hi[1] - 60, 2)] {
            caddy(plan, shelf(y, 0), [125, 190], LACQUER + paint);
        }
        teapot(plan, shelf(hi[1] - 260, 20), CREAM);
        let board = ([hi[0], (lo[1] + hi[1]) / 2, FLOOR + 1700], -90);
        picture(plan, board, [880, 640], OILED, CHALK);
        for (y, size) in [(840, [430, 560]), (1420, [430, 560])] {
            let at = ([THICK + SHEETS[1], y, FLOOR + 1500], -90);
            picture(plan, at, size, OILED, PRINT);
        }
    }

    /// A bed, a desk at the window, books and a rug.
    pub fn room(&mut self) {
        let on = |x: i16, y: i16, turn: i16| ([x, y, UPPER], turn);
        let plan = &mut self.plan;
        let wall = BACK.at[1] - THICK - PLASTER - 12;
        bed(plan, on(2400, wall, 180), QUILT);
        let at = stand(plan, on(1620, wall - 200, 0));
        plan.table(at, [420, 380, 540], [42, 1], (Pine, STAINED));
        let beside = |x: i16, y: i16, turn: i16| ([1620 + x, wall - 200 + y, UPPER + 540], turn);
        lamp(plan, beside(-60, 30, 0), GREEN);
        pile(plan, beside(85, -95, 100), 2);

        let front = THICK + PLASTER + 12;
        let at = stand(plan, on(2300, front + 290, 0));
        plan.table(at, [1250, 560, 740], [42, 1], (Pine, OILED));
        let desk = |x: i16, y: i16, turn: i16| ([2300 + x, front + 290 + y, UPPER + 740], turn);
        lamp(plan, desk(-470, -90, 0), COBALT);
        newspaper(plan, desk(20, 60, 80));
        mug(plan, desk(330, 40, 40), STONE, true);
        pile(plan, desk(470, -120, 20), 4);
        pot(plan, desk(-250, -170, 0), [85, 100], (Material::Tin, STEEL));
        let at = stand(plan, on(2320, front + 860, 10));
        plan.stool(at, 440, (Pine, STAINED));

        blades(plan, on(560, 560, 0), [300, 290], CLAY);
        let rug = [[1250, 1650, UPPER], [2950, 2610, UPPER + 12]];
        self.lay(rug, Glasswool).paint = KILIM;
        let plan = &mut self.plan;
        let chest = |y: i16, turn: i16| ([570, y, UPPER + 1000], turn - 90);
        herb(plan, chest(3560, 0), 130, STONE);
        let side = THICK + SHEETS[1];
        for (y, size) in [(1250, [430, 560]), (1750, [330, 420])] {
            let at = ([side, y, UPPER + 1450], -90);
            picture(plan, at, size, OILED, PRINT);
        }
    }
}
