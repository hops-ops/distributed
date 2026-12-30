//! What a shop shows to the street: gilt letters on a board under a cornice,
//! pilasters beside its windows, lanterns, and pipes that carry off the rain.
use super::works::*;
use super::*;

/// The strokes of a letter, between points in rows of three from its foot up.
fn strokes(letter: u8) -> &'static [[u8; 2]] {
    match letter {
        b'A' => &[[0, 9], [9, 13], [13, 11], [11, 2], [6, 8]],
        b'B' => &[
            [0, 12],
            [12, 13],
            [13, 11],
            [11, 7],
            [6, 7],
            [7, 5],
            [5, 1],
            [1, 0],
        ],
        b'D' => &[[0, 12], [12, 13], [13, 11], [11, 5], [5, 1], [1, 0]],
        b'E' => &[[0, 12], [12, 14], [6, 7], [0, 2]],
        b'I' => &[[1, 13]],
        b'K' => &[[0, 12], [6, 14], [6, 2]],
        b'L' => &[[0, 12], [0, 2]],
        b'N' => &[[0, 12], [12, 2], [2, 14]],
        b'O' => &[[13, 9], [9, 3], [3, 1], [1, 5], [5, 11], [11, 13]],
        b'P' => &[[0, 12], [12, 13], [13, 11], [11, 7], [7, 6]],
        b'R' => &[[0, 12], [12, 13], [13, 11], [11, 7], [7, 6], [7, 2]],
        b'S' => &[[11, 13], [13, 9], [9, 5], [5, 1], [1, 3]],
        b'T' => &[[1, 13], [12, 14]],
        _ => unreachable!("no sign has this letter"),
    }
}

impl Shop<'_> {
    /// Letters this high around `x`, on a board whose face is at `z`.
    fn lettering(&mut self, word: &[u8], [x, h, z]: Point, high: f32) {
        let (wide, step) = (0.55 * high, 0.86 * high);
        let first = x - 0.5 * (step * (word.len() - 1) as f32 + wide);
        for (i, &letter) in word.iter().enumerate() {
            let at = |p: u8| {
                let [u, v] = [p % 3, p / 3].map(f32::from);
                [
                    first + step * i as f32 + 0.5 * wide * u,
                    h + 0.25 * high * v,
                ]
            };
            for ends in strokes(letter) {
                let [p, q] = ends.map(at);
                // They run a little into each other.
                let way = [q[0] - p[0], q[1] - p[1]];
                let more = 0.06 * high / way[0].hypot(way[1]);
                let [p, q] =
                    [(p, -more), (q, more)].map(|(p, k)| [p[0] + k * way[0], p[1] + k * way[1]]);
                self.strip([p, q], 0.15 * high, [z - 0.012, z], of::BRASS);
            }
        }
    }

    /// The board over one bay of a shop, or the box that its awning rolls into.
    pub(super) fn fascia(&mut self, [a, b]: [f32; 2], z: f32) {
        let (x, w, paint) = (0.5 * (a + b), b - a, of::painted(self.paint));
        for u in [a + 0.09, b - 0.09] {
            self.mount([u, 0.312, z], [0.18, 2.2, 0.17], paint);
            self.mount([u, 0.312, z], [0.215, 0.24, 0.215], paint);
            self.mount([u, 2.44, z], [0.215, 0.05, 0.215], paint);
        }
        if self.awning {
            self.mount([x, 2.71, z - 0.02], [w, 0.17, 0.25], paint);
            self.canopy(a, b, z);
            return;
        }
        self.mount([x, 2.5, z], [w, 0.39, 0.13], paint);
        self.mount([x, 2.5, z], [w, 0.04, 0.18], paint);
        self.mount([x, 2.845, z - 0.02], [w, 0.05, 0.27], paint);
        for u in [a + 0.09, b - 0.09] {
            // A bracket, deeper the higher up.
            self.mount([u, 2.49, z - 0.01], [0.17, 0.17, 0.22], paint);
            self.mount([u, 2.66, z - 0.02], [0.17, 0.19, 0.29], paint);
        }
        let words: [&[u8]; 2] = match self.b.trade {
            Trade::Books => [b"BOOKS", b"PRINTS"],
            Trade::Cloth => [b"DRAPER", b"TAILOR"],
            _ => [b"ALES", b"DINNERS"],
        };
        let word = words[usize::from(x > 0.)];
        self.lettering(word, [x, 2.585, z - 0.065], 0.2);
    }

    /// An iron lantern with glass around its flame.
    pub(super) fn lantern(&mut self, [x, y, z]: Point, k: f32) {
        self.block([x, y, z], [0.2 * k, 0.28 * k, 0.2 * k], of::LAMP);
        let hood = [
            [0., 0.185],
            [0.02, 0.185],
            [0.12, 0.07],
            [0.17, 0.07],
            [0.2, 0.02],
        ]
        .map(|[h, r]| [h * k, r * k]);
        let top = [x, y + 0.28 * k, z];
        if !self.state.near() {
            self.turn(top, &[hood[0], hood[4]], 4, of::IRON);
            return;
        }
        self.turn(top, &hood, 6, of::IRON);
        let candle = [[0., 0.032], [0.13, 0.028], [0.15, 0.003]];
        self.turn(
            [x, y, z],
            &candle.map(|[h, r]| [h * k, r * k]),
            5,
            of::PLASTER,
        );
        self.block(
            [x, y - 0.03 * k, z],
            [0.25 * k, 0.03 * k, 0.25 * k],
            of::IRON,
        );
        for (u, v) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            let at = [x + 0.106 * k * u, y, z + 0.106 * k * v];
            self.piece(at, [0.02 * k, 0.28 * k, 0.02 * k], of::IRON, |axis, _| {
                axis != 1
            });
        }
    }

    /// A lantern that lights the room it is in.
    pub(super) fn room_lamp(&mut self, [x, y, z]: Point, k: f32) {
        self.lantern([x, y, z], k);
        self.works.rooms.push(Lamp {
            at: self.point([x, y + 0.14 * k, z]),
            out: [0.; 2],
            half: [0.1 * k, 0.14 * k],
            power: 1.6 * k.powi(3),
        });
    }

    /// The stretch of a downpipe on one storey, a hand before the wall.
    pub(super) fn downpipe(&mut self, x: f32, [low, top]: [f32; 2], z: f32) {
        let v = z - 0.16;
        let foot = if low == 0. { 0.2 } else { low };
        let near = self.state.near();
        let sides = if near { 8 } else { 5 };
        self.turn(
            [x, foot, v],
            &[[0., 0.041], [top - foot, 0.041]],
            sides,
            of::IRON,
        );
        if low == 0. {
            self.beam([x, 0.23, v], [x, 0.1, v - 0.12], 0.075, of::IRON);
        }
        if near {
            for h in [foot + 0.06, 0.5 * (foot + top)] {
                self.turn([x, h, v], &[[0., 0.054], [0.07, 0.054]], 6, of::IRON);
                self.mount([x, h + 0.015, z - 0.07], [0.15, 0.035, 0.14], of::IRON);
            }
        }
    }
}
