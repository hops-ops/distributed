//! What is in the yard: stairs to the wall walk, a well, a lean-to with a table
//! and a hearth, and stones that fell out of the breach.
use super::*;

/// A cask, widest in the middle.
static CASK: [[f32; 2]; 5] = [[0., 0.8], [0.25, 0.94], [0.5, 1.], [0.75, 0.94], [1., 0.8]];

impl Works {
    pub(super) fn yard(&mut self) {
        self.stairs(3, 16_420);
        self.well([19_600, 7_600]);
        self.shelter([6_900, 22_300], [5_000, 3_850]);
        self.ruins();
    }

    /// What fell out of the breach lies on both sides of the wall, but not in
    /// the way through.
    fn ruins(&mut self) {
        for i in 0..16 {
            let x = if i % 2 == 0 {
                [24_000, 25_400]
            } else {
                [28_800, 29_300]
            };
            let far = 2900 + i / 4 * 1200 + self.roll(0, 300);
            let sign = if i % 4 < 2 { 1 } else { -1 };
            let at = [self.roll(x[0], x[1]), LONG / 2 + sign * far];
            let size = [[620, 1050], [520, 620], [400, 480]].map(|[a, b]| self.roll(a, b));
            let lean = [0.7, 0.7, PI].map(|most| most * (self.chance() - 0.5));
            self.fallen(at, size, lean);
        }
    }

    /// Stairs along the inside of a wall, from a place along it on up to the
    /// walk. Each step is a course.
    fn stairs(&mut self, side: usize, from: i16) {
        // As high as somebody can step, and longer than they are wide.
        const RISE: i16 = 344;
        const RUN: i16 = 410;
        let steps = WALK / RISE + 1;
        let to = from + steps * RUN + 1240;
        let mut below = Vec::new();
        for i in 0..steps {
            let top = WALK - (steps - 1 - i) * RISE;
            let up = [top - RISE, top];
            // The foot of the wall and its walk reach out.
            let over = if up[0] < PLINTH {
                BATTER
            } else if up[1] > WALK - SLAB {
                LEDGE
            } else {
                0
            };
            let deep = [WALL[1] + over, WALL[1] + 1400];
            let stones = self.bond([from + i * RUN, to], [650, 1100], &below);
            for &along in &stones {
                let seat = self.block(side, [along, deep, up], STONE);
                self.put(seat);
            }
            below = stones.iter().map(|s| s[1]).collect();
        }
    }

    /// A stone that lies askew, half sunk into the ground.
    fn fallen(&mut self, [x, y]: [i16; 2], size: [i16; 3], lean: V3) {
        let [a, b, c] = lean.map(|v| (0.5 * v).sin_cos());
        let about = |axis: usize, (s, c): (f32, f32)| {
            let mut turn = [0., 0., 0., c];
            turn[axis] = s;
            Frame { at: [0.; 3], turn }
        };
        let turned = about(0, a).on(&about(1, b)).on(&about(2, c));
        let up = GRASS + size[2] / 2 - 120;
        let frame = self.frame(Frame {
            at: [x, y, up].map(|v| f32::from(v) * 1e-3),
            ..turned
        });
        self.put(Seat::new(size.map(|v| -v / 2), size, STONE).on(frame));
        // What it lies on, for it is only the ground that carries.
        let foot = [360, 360, GRASS + 60];
        self.put(Seat::new([x - 180, y - 180, 0], foot, STONE));
    }

    /// A ring of stones with a windlass over it, and boards on a part of it.
    fn well(&mut self, [x, y]: [i16; 2]) {
        const OUT: i16 = 900;
        const IN: i16 = 580;
        const RIM: i16 = GRASS + 780;
        let hub = Frame::level([f32::from(x) * 1e-3, f32::from(y) * 1e-3, 0.]);
        for [dx, dy] in [[-1, -1], [0, -1], [-1, 0], [0, 0]] {
            let at = [x + dx * 950, y + dy * 950, 0];
            self.put(Seat::new(at, [950, 950, 500], STONE));
        }
        let rows = courses([500, RIM - 160], 380);
        let count = 8_u16;
        for (row, up) in rows.into_iter().chain([[RIM - 160, RIM]]).enumerate() {
            let step = TAU / f32::from(count);
            let over = if up[1] == RIM { 60 } else { 0 };
            for i in 0..count {
                let from = step * (f32::from(i) + 0.5 * (row % 2) as f32);
                let radii = [IN, OUT + over];
                let seat = self.arc(&hub, [from, from + step], radii, up, 0.);
                self.put(seat);
            }
        }
        let mut oak = |at: V3I, size: V3I| self.put(Seat::new(at, size, Material::Oak));
        for side in [-1, 1] {
            oak([x + side * 760 - 70, y - 70, RIM], [140, 140, 1150]);
        }
        oak([x - 900, y - 60, RIM + 1150], [1800, 120, 120]);
        oak([x - 690, y - 70, RIM + 700], [1380, 140, 140]);
        for i in 0..3 {
            let half = [360, 600, 760][usize::from(i as u16)];
            oak(
                [x - half, y + 120 + 240 * (2 - i), RIM],
                [2 * half, 230, 50],
            );
        }
    }

    /// A roof of boards against the back wall, over a paved floor.
    fn shelter(&mut self, [x, y]: [i16; 2], [long, deep]: [i16; 2]) {
        const FLOOR: i16 = GRASS + 80;
        const LOW: i16 = FLOOR + 2150;
        const HIGH: i16 = LOW + 1350;
        for up in [[0, FLOOR / 2], [FLOOR / 2, FLOOR]] {
            let mut below = Vec::new();
            for j in 0..4 {
                let wide = deep / 4;
                let ends = self.bond([x, x + long], [700, 1300], &below);
                for &[from, to] in &ends {
                    let at = [from, y + j * wide, up[0]];
                    let size = [to - from, wide, up[1] - up[0]];

                    self.put(Seat::new(at, size, STONE));
                }
                below = ends.iter().map(|e| e[1]).collect();
            }
        }
        let back = LONG - WALL[1];
        let mut oak = |at: V3I, size: V3I| self.put(Seat::new(at, size, Material::Oak));
        // Posts and a beam in front, and another beam on the wall.
        for i in 0..4 {
            let at = x + 60 + i * (long - 300) / 3;
            oak([at, y + 100, FLOOR], [180, 180, LOW - FLOOR]);
        }
        oak([x - 100, y + 90, LOW], [long + 200, 200, 220]);
        oak([x - 100, back - 160, HIGH], [long + 200, 160, 220]);
        // A table, two benches and a stool of stone.
        let table = [x + 700, y + 1500];
        for i in 0..2 {
            oak(
                [table[0] + 150 + i * 1300, table[1] + 80, FLOOR],
                [120, 560, 700],
            );
        }
        for i in 0..3 {
            let from = table[1] + i * 240;
            oak([table[0], from, FLOOR + 700], [1720, 240, 60]);
        }
        for side in [-520, 960] {
            for i in 0..2 {
                oak(
                    [table[0] + 200 + i * 1200, table[1] + side, FLOOR],
                    [100, 280, 400],
                );
            }
            oak([table[0], table[1] + side, FLOOR + 400], [1720, 280, 60]);
        }
        // Rafters from the one beam to the other, and boards on them.
        let run = f32::from(back - 160 - y - 90);
        let rise = f32::from(HIGH - LOW);
        let slope = rise.atan2(run);
        let (s, c) = (0.5 * slope).sin_cos();
        let foot = [x, y + 90, LOW + 220].map(|v| f32::from(v) * 1e-3);
        let frame = self.frame(Frame {
            at: foot,
            turn: [s, 0., 0., c],
        });
        let far = (run.hypot(rise)) as i16;
        let mut oak = |at: V3I, size: V3I| self.put(Seat::new(at, size, Material::Oak).on(frame));
        for i in 0..6 {
            let at = -60 + i * (long - 20) / 5;
            oak([at, -350, -30], [140, far + 460, 180]);
        }
        let boards = (far + 460) / 300;
        for i in 0..boards {
            oak([-150, -350 + i * 300, 150], [long + 300, 300, 40]);
        }
        self.hearth([x + long - 1500, y + 1500, FLOOR]);
        for (dx, dy) in [(4300, 350), (4350, 3050), (3650, 3150)] {
            let at = [x + dx - 330, y + dy - 330, FLOOR];
            let cask = Form::Round {
                profile: &CASK,
                flutes: 0,
            };
            self.put(Seat::new(at, [660, 660, 860], Material::Oak).form(cask));
        }
    }

    /// Stones around a fire, with logs in it.
    fn hearth(&mut self, [x, y, z]: V3I) {
        for (at, size) in [
            ([0, 0], [1000, 220]),
            ([0, 780], [1000, 220]),
            ([0, 220], [220, 560]),
            ([780, 220], [220, 560]),
        ] {
            let at = [x + at[0], y + at[1], z];
            self.put(Seat::new(at, [size[0], size[1], 260], STONE));
        }
        for i in 0..3 {
            let at = [x + 220, y + 270 + i * 160, z];
            self.put(Seat::new(at, [560, 120, 120], Material::Oak));
        }
    }
}
