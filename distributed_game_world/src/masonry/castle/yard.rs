//! What is in the yard: stairs to the wall walk, a well, a lean-to with a table
//! and a hearth, and stones that fell out of the breach.
use super::{curtain::BREACH, *};

/// The lattice of rough stones (mm), and in its cells how high the blocks are
/// that they lie on, and how high and deep a row of them is.
const CELLS: i16 = 70;
const LOW: i16 = 14;
const TALL: i16 = 4;
const ROW: i16 = 5;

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
    /// the way through: the core in heaps at its foot, and blocks on those and
    /// around them.
    fn ruins(&mut self) {
        let faces = [LONG - WALL[1] - BATTER, LONG - WALL[0] + BATTER];
        // More came down next to the broken tower.
        for (y, wide) in [(11_400, 1500), (19_700, 2200)] {
            self.heap([faces[0], y], -1, wide);
            self.heap([faces[1], y], 1, wide.min(1700));
        }
        self.spill(1);
        self.spill(-1);
        for sign in [-1, 1] {
            // Some rolled into the yard, and some lie along the wall.
            let rolled = (0..4).map(|k| ([20_800, 23_300], 3200 + 1200 * k));
            let along = [[24_000, 25_400], [28_800, 29_300]].map(|x| (x, 7600));
            for (x, far) in rolled.chain(along) {
                let far = far + self.roll(0, 800);
                let [x, y] = [self.roll(x[0], x[1]), LONG / 2 + sign * far];
                self.fallen([x, y, GRASS]);
                // What it lies on, for it is only the ground that carries.
                let foot = [360, 360, GRASS + 60];
                self.put(Seat::new([x - 180, y - 180, 0], foot, STONE));
            }
        }
    }

    /// Half a cone of rough stones against a wall, toward a side of it.
    fn heap(&mut self, [x, y]: [i16; 2], sign: i16, wide: i16) {
        let [middle, near] = [y, x + sign * (CELLS + 20)].map(|v| v / CELLS);
        let mut below = Vec::new();
        let (mut rims, mut blocks) = (Vec::new(), Vec::new());
        for layer in 0..4 {
            let reach = wide / CELLS - layer * 6;
            if reach < 8 {
                break;
            }
            let top = (LOW + (layer + 1) * TALL) * CELLS;
            let mut ends = Vec::new();
            for row in 0..reach / ROW {
                let far = f32::from(reach * reach - row * row * ROW * ROW).sqrt() as i16;
                let from = near + sign * row * ROW + if sign < 0 { -ROW } else { 0 };
                // Some at its rim rolled away.
                let gone = [0, 1].map(|_| if layer > 0 { self.roll(0, 3) } else { 0 });
                let along = [middle - far + gone[0], middle + far - gone[1]];
                ends.extend(self.rough(from, along, layer, &below));
            }
            below = ends;
            rims.push([reach, top]);
            // Blocks of the faces lie on top of it. Two of them have room only on
            // a large one.
            let side = reach * CELLS / 3;
            let ends: &[i16] = if side > 400 { &[-1, 1] } else { &[1] };
            for end in ends.iter().filter(|_| layer > 0) {
                let along = end * self.roll(side * 2 / 3, side);
                blocks.push([x + sign * side, y + along]);
                self.fallen([x + sign * side, y + along, top]);
            }
        }
        // Single stones lie on the rim of each layer, clear of the blocks, which
        // are too heavy for them.
        for [reach, top] in rims {
            let (count, far) = (reach / 7, f32::from(reach * CELLS - 210));
            for i in 0..count {
                let turn = (f32::from(i) + 0.2 + 0.6 * self.chance()) / f32::from(count) * PI;
                let [out, along] = [turn.sin(), turn.cos()].map(|v| (far * v) as i16);
                let out = out.min(reach / ROW * ROW * CELLS - 210);
                let at = [x + sign * (out + 90), y + along];
                let off = |b: &[i16; 2]| f32::from(b[0] - at[0]).hypot(f32::from(b[1] - at[1]));
                if blocks.iter().all(|b| off(b) > 850.) {
                    self.clod([at[0], at[1], top]);
                }
            }
        }
    }

    /// The core that lies in the gap itself, from the end of the wall toward its
    /// middle.
    fn spill(&mut self, sign: i16) {
        let end = (LONG / 2 - sign * BREACH) / CELLS + sign.min(0) + 1;
        let from = (LONG - WALL[1] - BATTER) / CELLS + 1;
        for row in 0..(WALL[1] - WALL[0] + 2 * BATTER) / CELLS / ROW {
            for layer in 0..4 {
                let far = end + sign * (15 - 3 * layer + self.roll(-2, 2));
                let along = [end.min(far), end.max(far)];
                self.rough(from + row * ROW, along, layer, &[]);
            }
        }
    }

    /// A row of rough stones that lie where they fell. Returns where they end.
    fn rough(&mut self, x: i16, [from, to]: Span, layer: i16, below: &[i16]) -> Vec<i16> {
        if layer == 0 {
            // It lies on blocks, for the ground may be lower.
            let middle = (from + to) / 2;
            for [a, b] in [[from, middle], [middle, to]] {
                let [at, size] = [[x, a, 0], [ROW, b - a, LOW]].map(|v| v.map(|v| v * CELLS));
                self.put(Seat::new(at, size, STONE));
            }
        }
        let stones = self.bond([from * CELLS, to * CELLS], [480, 840], below);
        for along in &stones {
            let [a, b] = along.map(|v| v / CELLS);
            if b - a > 2 {
                let of = self.fieldstone();
                let at = [x, a, LOW + layer * TALL];
                self.put(Seat::rough(at, [ROW, b - a, TALL], of));
            }
        }
        stones.iter().map(|s| s[1]).collect()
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
            let over = if up[0] < PLINTH + BAND {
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

    /// A block that fell out of a face of the wall.
    fn fallen(&mut self, at: V3I) {
        let size = [[620, 1050], [520, 620], [400, 480]].map(|[a, b]| self.roll(a, b));
        self.askew(at, size[2], Seat::new(size.map(|v| -v / 2), size, STONE));
    }

    /// A stone that fell out of its core.
    pub(super) fn clod(&mut self, at: V3I) {
        let size = [[3, 4], [4, 6], [3, 4]].map(|[a, b]| self.roll(a, b));
        let of = self.fieldstone();
        let seat = Seat::rough(size.map(|v| -v / 2), size, of);
        self.askew(at, size[2] * CELLS, seat);
    }

    /// Lay a stone that has its middle at the origin askew, sunk a little into
    /// what is at a level below it.
    fn askew(&mut self, [x, y, z]: V3I, high: i16, seat: Seat) {
        let lean = [0.7, 0.7, PI].map(|most| most * (self.chance() - 0.5));
        let [a, b, c] = lean.map(|v| (0.5 * v).sin_cos());
        let about = |axis: usize, (s, c): (f32, f32)| {
            let mut turn = [0., 0., 0., c];
            turn[axis] = s;
            Frame { at: [0.; 3], turn }
        };
        let turned = about(0, a).on(&about(1, b)).on(&about(2, c));
        let up = z + high / 4;
        let frame = self.frame(Frame {
            at: [x, y, up].map(|v| f32::from(v) * 1e-3),
            ..turned
        });
        self.put(seat.on(frame));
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
