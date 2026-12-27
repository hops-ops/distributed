//! The gatehouse: two towers with a wall between them, and below that the way in
//! through two arches, with a portcullis drawn up into the slot between them.
use super::curtain::{Arch, Round, Run, Way, FLAT, GAP};
use super::*;

pub(super) const RADIUS: i16 = 2300;
/// From the middle of the way in to those of the towers.
pub(super) const BESIDE: i16 = 4400;
const TOP: i16 = 8350;
/// The upper end of the wall over the gate.
const SILL: i16 = TOP - 490;
/// How high the corbels below its parapet are.
const CORBEL: i16 = 760;
/// The walls over the front arch and the back one, and the slot between them.
const FRONT: Span = [2000, 2650];
const BACK: Span = [2950, 4200];

impl Works {
    pub(super) fn gatehouse(&mut self) {
        let middle = LONG / 2;
        let places = [middle - BESIDE, middle + BESIDE];
        let thick = BACK[1] - LINE + 130;
        for (at, sign) in places.into_iter().zip([1., -1_f32]) {
            // Toward the gate, and toward the wall on the other side.
            let [gate, wall] = if sign > 0. { [0., PI] } else { [PI, 0.] };
            // The walk over the gate begins behind the slot.
            let from = BACK[0] - LINE;
            let to = thick - 180;
            let open = if sign > 0. { [from, to] } else { [-to, -from] };
            let mut tower = Tower {
                at: [at, LINE],
                radius: RADIUS,
                // The arches push at them.
                thick: 1000,
                top: TOP,
                gaps: Vec::new(),
                walls: vec![
                    Meets {
                        toward: gate,
                        half: thick,
                        top: TOP,
                        open: Some(open),
                    },
                    Meets {
                        toward: wall,
                        half: FLAT,
                        top: WALK,
                        open: None,
                    },
                ],
                stands: |_| i16::MAX,
            };
            tower.gaps = vec![
                tower.door(wall, 600., [WALK, WALK + 1900]),
                tower.door(FRAC_PI_2 + sign * 0.3, 640., [0, GRASS + 2150]),
                tower.slit(-FRAC_PI_2, [2400, 3700]),
                tower.slit(-FRAC_PI_2 - sign * 0.8, [2400, 3700]),
                tower.slit(-FRAC_PI_2, [5700, 7000]),
            ];
            self.tower(&tower);
        }
        let drums = |half| places.map(|at| Round::new(at, RADIUS, half));
        // The wall on both sides of it.
        let [left, right] = [LINE, LONG - LINE].map(curtain::corner);
        let [a, b] = drums(FLAT);
        for ends in [[left, a], [b, right]] {
            let run = Run {
                side: 0,
                ends,
                way: None,
                gap: GAP,
                clear: None,
            };
            self.wall(&run, &[ends[0].at / 2 + ends[1].at / 2]);
        }

        let arch = Arch {
            at: middle,
            half: 1300,
            spring: body()[1][0],
            ring: 680,
        };
        let run = Run {
            side: 0,
            ends: drums(thick),
            way: Some(Way::Arch(arch)),
            // The towers take the thrust of the arches.
            gap: 0,
            clear: None,
        };
        let lower = [
            courses([0, GRASS], 500),
            courses([GRASS, PLINTH], 480),
            vec![[PLINTH, PLINTH + BAND]],
            body(),
        ]
        .concat();
        let block = |w: &Self, s| w.block(0, s, STONE);
        let rings = [[FRONT[0] - 40, FRONT[1]], [BACK[0], BACK[1] + 40]];
        for (deep, high, ring) in [(FRONT, SILL - CORBEL, rings[0]), (BACK, WALK, rings[1])] {
            let mut below = Vec::new();
            let mut rows = lower.clone();
            rows.push([WALK - SLAB, WALK]);
            if high > WALK {
                rows.extend(courses([WALK, high], 480));
            }
            for up in rows {
                let mut holes = Vec::new();
                let mut deep = deep;
                if high > WALK && up[0] >= WALK - SLAB {
                    // A window of two lights, so that less lies on the arch, and
                    // one stone over it in a course that ties the towers.
                    let (half, post) = if up[1] < high {
                        (620, 70)
                    } else {
                        deep[1] = BACK[0];
                        (900, 900)
                    };
                    holes.push([middle - half, middle + half]);
                    let along = [middle - post, middle + post];
                    self.put(self.block(0, [along, deep, up], STONE).paint(CARVED));
                }
                self.course(&run, [deep, up], [800, 1300], &holes, &mut below, block);
            }
            self.arch(0, &arch, ring);
        }
        // Between the two walls stands a pier on each side of the slot.
        let piers = Run { way: None, ..run };
        let slot = [FRONT[1], BACK[0]];
        let wide = arch.half + 80;
        let mut below = Vec::new();
        for up in lower {
            let hole = [middle - wide, middle + wide];
            self.course(&piers, [slot, up], [650, 1200], &[hole], &mut below, block);
        }
        self.portcullis(middle, wide);
        self.doors(middle, arch.half);
        self.machicolation(middle, &piers);
    }

    /// Two leaves of oak that stand open against the wall on the side of the yard,
    /// on straps of iron.
    fn doors(&mut self, middle: i16, half: i16) {
        let wall = BACK[1];
        let mut add = |sign: i16, [a, b]: Span, v: Span, z: Span, of| {
            let ends = [middle + sign * a, middle + sign * b];
            let u = [ends[0].min(ends[1]), ends[0].max(ends[1])];
            let seat = self.block(0, [u, v, z], of);
            self.put(seat);
        };
        for sign in [-1, 1] {
            let from = half + 30;
            for z in [GRASS + 450, GRASS + 1450] {
                let strap = [wall, wall + 45];
                add(
                    sign,
                    [from, from + 1170],
                    strap,
                    [z, z + 90],
                    Material::Iron,
                );
            }
            for i in 0..4 {
                let plank = [from + i * 290, from + i * 290 + 290];
                let deep = [wall + 45, wall + 115];
                let top = GRASS + 2640 - 90 * i;
                add(sign, plank, deep, [GRASS + 60, top], Material::Oak);
                // Heads of the nails that hold the boards on their back.
                for z in [240, 640, 1060, 1640, 2060, 2240].map(|z| GRASS + z) {
                    let stud = [wall + 115, wall + 135];
                    let [u, up] = [plank[0] + 120, z].map(|v| [v, v + 50]);
                    add(sign, u, stud, up, Material::Iron);
                }
            }
            // A ring to pull it shut.
            let ring = [from + 1000, from + 1090];
            add(
                sign,
                ring,
                [wall + 115, wall + 150],
                [GRASS + 1160, GRASS + 1300],
                Material::Iron,
            );
        }
    }

    /// A grid of oak shod with iron, held by the piers beside its slot.
    fn portcullis(&mut self, middle: i16, wide: i16) {
        let [low, high] = [3700, 6600];
        let mut add = |u: Span, v: Span, z: Span, of| {
            let seat = self.block(0, [u, v, z], of);
            self.put(seat);
        };
        for i in -3..=3 {
            let at = middle + i * 430;
            add([at - 50, at + 50], [2780, 2850], [low, high], Material::Oak);
            add(
                [at - 30, at + 30],
                [2790, 2840],
                [low - 160, low],
                Material::Iron,
            );
        }
        for i in 0..6 {
            let z = low + 150 + i * 480;
            let across = [middle - wide, middle + wide];
            add(across, [2710, 2780], [z, z + 90], Material::Oak);
        }
    }

    /// A parapet in front of the wall over the gate, on corbels. What is
    /// dropped behind it falls before the gate.
    fn machicolation(&mut self, middle: i16, run: &Run) {
        // It leans out, and must not pull at the towers.
        let run = &Run { gap: GAP, ..*run };
        let at = [-5, -3, -1, 1, 3, 5].map(|i| middle + i * 470);
        let holes = at.map(|u| [u - 150, u + 150]);
        let block = |w: &Self, s| w.block(0, s, STONE);
        let reach = [FRONT[0] - 200, FRONT[0] - 320];
        for (up, front) in courses([SILL - CORBEL, SILL], 380).into_iter().zip(reach) {
            for along in holes {
                let seat = self.block(0, [along, [front, BACK[0]], up], STONE);
                self.put(seat.paint(CARVED));
            }
            // Its weight behind the wall is as much as that in front.
            let deep = [FRONT[0], BACK[0]];
            let mut below = Vec::new();
            self.course(run, [deep, up], [500, 1000], &holes, &mut below, block);
        }
        // The crowns of the towers reach further than the towers.
        let ends = run.ends.map(|it| Round {
            radius: it.radius + tower::OUT,
            ..it
        });
        let run = Run {
            ends,
            clear: Some(LINE - reach[1] - 280),
            ..*run
        };
        let [_, narrows] = self.slopes(0);
        let front = [reach[1], reach[1] + 280];
        self.battlement(&run, front, SILL, narrows, Vec::new());
    }
}
