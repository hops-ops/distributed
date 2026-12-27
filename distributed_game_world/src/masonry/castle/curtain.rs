//! The walls between the towers: two faces of ashlar with rubble in between, and
//! stones that go all the way through in every few courses.
use super::*;

/// How far the inner end of the outer face and the outer end of the inner one
/// lie in.
const CORE: Span = [2650, 3150];
/// Shortest and longest stone of a face, and of those that go through.
const FACE: Span = [650, 1200];
const THROUGH: Span = [600, 950];
/// Courses that go through, of those between plinth and walk.
const TIES: [usize; 2] = [3, 6];
/// Half of an arrow loop outside, and of the niche behind it.
const LOOP: i16 = 65;
const NICHE: i16 = 400;
/// Half of the flat face of a tower that a wall ends at. The jambs of a door
/// above it stand on a part of it.
pub(super) const FLAT: i16 = (WALL[1] - WALL[0]) / 2 + 200;
/// Too wide for a joint, and too narrow to see through.
pub(super) const GAP: i16 = 40;
/// The parapet of the walk.
const PARAPET: Span = [2000, 2380];

/// Something round that a wall ends at.
#[derive(Clone, Copy)]
pub(super) struct Round {
    /// How far along its middle is. That lies in the middle of the wall.
    pub at: i16,
    pub radius: i16,
    /// Half of its flat face for the wall.
    pub half: i16,
}

impl Round {
    pub fn new(at: i16, radius: i16, half: i16) -> Self {
        Self { at, radius, half }
    }

    /// How far from its middle it has a flat face for the wall, where the plinth
    /// does not reach out.
    pub fn face(&self) -> i16 {
        self.beside(self.half)
    }

    /// How far from its middle its face is, so far beside the middle of a wall.
    fn beside(&self, off: i16) -> i16 {
        let [radius, off] = [self.radius, off].map(f32::from);
        (radius * radius - off * off).sqrt().round() as i16
    }
}

/// A way through a wall.
#[derive(Clone, Copy)]
pub(super) struct Arch {
    /// Its middle along the side.
    pub at: i16,
    /// Half of how wide it is.
    pub half: i16,
    /// Where the arch begins, and how deep its stones are.
    pub spring: i16,
    pub ring: i16,
}

impl Arch {
    /// How far from its middle the stones of a course end. Nothing if they
    /// reach over it.
    fn clears(&self, up: Span) -> Option<i16> {
        let out = self.half + self.ring;
        let rise = up[1] - self.spring;
        if rise <= 0 {
            Some(self.half)
        } else {
            let [out, rise] = [out, rise].map(f32::from);
            let clear = (out * out - rise * rise).max(0.).sqrt() as i16 - 50;
            (clear > 0).then_some(clear)
        }
    }

    /// The middle of its ring, with the axis coming out of the wall.
    fn hub(&self, side: usize) -> Frame {
        let [u, z] = [self.at, self.spring].map(|v| f32::from(v) * 1e-3);
        Frame {
            at: [u, 0., z],
            turn: [FRAC_1_SQRT_2, 0., 0., FRAC_1_SQRT_2],
        }
        .on(&side_of(side))
    }
}

/// What leads through a wall.
#[derive(Clone, Copy)]
pub(super) enum Way {
    Arch(Arch),
    /// A part of it that fell.
    Breach,
}

/// A wall from one round thing to another.
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub side: usize,
    pub ends: [Round; 2],
    pub way: Option<Way>,
    /// Between it and what it ends at. With some, each stands or falls alone.
    pub gap: i16,
    /// How far off its middle it is open to a door at both ends. Nothing for
    /// what meets the towers with all of its thickness.
    pub clear: Option<i16>,
}

impl Run {
    fn ends(&self, up: Span) -> Span {
        let [a, b] = self.ends;
        let far = |it: Round| {
            self.gap
                + match self.clear {
                    // Under a tower there are blocks.
                    _ if up[0] == 0 => it.radius + BATTER,
                    Some(off) => it.beside(off),
                    None => it.face(),
                }
        };
        [a.at + far(a), b.at - far(b)]
    }

    /// The part of a course that is left out.
    fn way(&self, up: Span) -> Option<Span> {
        match self.way? {
            Way::Arch(arch) => {
                let clear = arch.clears(up)?;
                Some([arch.at - clear, arch.at + clear])
            }
            Way::Breach => Some(fallen(up)),
        }
    }
}

impl Works {
    /// A stone at a side whose section across the wall is wider at its foot
    /// than at its top, or the other way round.
    fn sloped(&self, frame: u16, [u, v, z]: [Span; 3], [foot, top]: [i16; 2]) -> Seat {
        let upright = top >= foot;
        let part = f32::from(foot.min(top)) / f32::from(foot.max(top));
        let [along, up] = if upright {
            [-u[1], z[0]]
        } else {
            [u[0], -z[1]]
        };
        let size = [v[1] - v[0], u[1] - u[0], z[1] - z[0]];
        Seat::new([v[0], along, up], size, STONE)
            .on(frame)
            .form(Form::Wedge(part))
    }

    /// The lattices of a side for what gets wider and narrower as it goes up,
    /// with x going in.
    pub(super) fn slopes(&mut self, side: usize) -> [u16; 2] {
        let half = FRAC_1_SQRT_2;
        [[0., 0., half, half], [half, half, 0., 0.]].map(|turn| {
            let frame = Frame { at: [0.; 3], turn };
            self.frame(frame.on(&side_of(side)))
        })
    }

    /// Lay a course of a wall, but not where there are holes. `below` are the
    /// ends of the stones under it.
    pub(super) fn course(
        &mut self,
        run: &Run,
        [deep, up]: [Span; 2],
        long: Span,
        holes: &[Span],
        below: &mut Vec<i16>,
        shape: impl Fn(&Self, [Span; 3]) -> Seat,
    ) {
        let mut holes = holes.to_vec();
        holes.extend(run.way(up));
        let mut ends = Vec::new();
        for part in between(run.ends(up), &mut holes) {
            for along in self.bond(part, long, below) {
                ends.push(along[1]);
                self.lay(run, shape(self, [along, deep, up]), along, up);
            }
        }
        *below = ends;
    }

    /// Put a stone where nothing leads through, cut to fit around an arch.
    fn lay(&mut self, run: &Run, seat: Seat, along: Span, up: Span) {
        let meets = |[a, b]: Span| along[0] < b && along[1] > a;
        if run.way(up).is_some_and(meets) {
            return;
        }
        let arch = match run.way {
            Some(Way::Arch(arch)) => {
                let out = arch.half + arch.ring;
                let level = up[1] > arch.spring && up[0] < arch.spring + out;
                (level && meets([arch.at - out, arch.at + out])).then_some(arch)
            }
            _ => None,
        };
        let Some(arch) = arch else {
            return self.put(seat);
        };
        let hub = arch.hub(run.side);
        let out = f32::from(arch.half + arch.ring - 30) * 1e-3;
        let ring = |p: V3| {
            let [x, y, _] = hub.find(p);
            y > 0. && x.hypot(y) < out
        };
        if let Some(seat) = self.cut(seat, ring) {
            self.put(seat);
        }
    }

    /// The ring of an arch in a wall, from one depth to another.
    pub(super) fn arch(&mut self, side: usize, arch: &Arch, [front, back]: Span) {
        let hub = arch.hub(side);
        let around = PI * f32::from(arch.half + arch.ring);
        // An odd number has a stone in the middle.
        let count = 2 * (around / 1100.) as u16 + 1;
        let step = PI / f32::from(count);
        for i in 0..count {
            let from = step * f32::from(i);
            let radii = [arch.half, arch.half + arch.ring];
            let deep = [-back, -front];
            let stone = [from, from + step];
            let seat = self.arc(&hub, stone, radii, deep, 0.);
            self.put(seat);
        }
    }

    /// A whole side: its wall, what is cut out of it, and its battlements.
    pub(super) fn curtain(&mut self, side: usize) {
        let ends = [LINE, LONG - LINE].map(corner);
        let gate = Arch {
            at: LONG / 2,
            half: 1000,
            spring: body()[0][1],
            ring: 450,
        };
        let breach = side == 1;
        let run = Run {
            side,
            ends,
            way: Some(if breach { Way::Breach } else { Way::Arch(gate) }),
            gap: GAP,
            clear: None,
        };
        // Not where the wall came down, nor where the stairs lie against it.
        let loops = [8_800, 11_500, 18_500, 21_200];
        self.wall(&run, &loops[..[4, 1, 4, 2][side]]);
        if !breach {
            // A little in front of both faces.
            self.arch(side, &gate, [WALL[0] - 40, WALL[1] + 40]);
        }
    }

    /// A wall with loops at some places along it.
    pub(super) fn wall(&mut self, run: &Run, loops: &[i16]) {
        let [widens, narrows] = self.slopes(run.side);
        let [front, back] = WALL;
        let mut below = Vec::new();
        for up in courses([0, GRASS], 500) {
            let deep = [front - BATTER, back + BATTER];
            self.course(run, [deep, up], [900, 1500], &[], &mut below, |w, s| {
                w.block(run.side, s, STONE)
            });
        }
        let rows = courses([GRASS, PLINTH], 480);
        let wide = |z: i16| back - front + 2 * batter(z);
        for up in rows {
            let [foot, top] = up.map(wide);
            let out = (foot - (back - front)) / 2;
            let deep = [front - out, back + out];
            self.course(run, [deep, up], [800, 1300], &[], &mut below, |w, s| {
                w.sloped(narrows, s, [foot, top])
            });
        }

        let body = body();
        let on = body.iter().map(|z| z[0]).collect::<Vec<_>>();
        let faces = [[front, CORE[0]], [CORE[1], back]];
        let mut ends = [below.clone(), below];
        // What the stones that go through leave to the rubble.
        let mut taken: Vec<Span> = Vec::new();
        let mut from = 0;
        for (row, &up) in body.iter().enumerate() {
            let tie = TIES.contains(&row);
            // Around a gate the stones go all the way through, a long one above
            // a short one.
            let mut holes = Vec::new();
            if let Some([a, b]) = run
                .way(up)
                .filter(|_| !matches!(run.way, Some(Way::Breach)))
            {
                let long = if row % 2 == 0 { 650 } else { 1000 };
                for along in [[a - long, a], [b, b + long]] {
                    let seat = self.block(run.side, [along, WALL, up], STONE);
                    self.lay(run, seat, along, up);
                }
                holes.push([a - long, b + long]);
                taken.push([a - 1000, b + 1000]);
            }
            if tie {
                // Over a loop one stone reaches from side to side.
                if row == TIES[0] {
                    for &at in loops {
                        let along = [at - NICHE - 250, at + NICHE + 250];
                        let seat = self.block(run.side, [along, WALL, up], STONE);
                        self.lay(run, seat, along, up);
                        holes.push(along);
                    }
                }
                let mut below = ends.concat();
                self.course(run, [WALL, up], THROUGH, &holes, &mut below, |w, s| {
                    w.block(run.side, s, STONE)
                });
                ends = [below.clone(), below];
                self.rubble(run, [on[from], up[0]], &mut taken);
                from = row + 1;
                continue;
            }
            for (face, deep) in faces.into_iter().enumerate() {
                let mut holes = holes.clone();
                if row < TIES[0] {
                    let half = if face == 0 { LOOP } else { NICHE + 700 };
                    holes.extend(loops.iter().map(|at| [at - half, at + half]));
                }
                self.course(run, [deep, up], FACE, &holes, &mut ends[face], |w, s| {
                    w.block(run.side, s, STONE)
                });
            }
            if row < TIES[0] {
                // The sides of the niches hide the rubble.
                for &at in loops {
                    for along in [
                        [at - NICHE - 700, at - NICHE],
                        [at + NICHE, at + NICHE + 700],
                    ] {
                        let deep = [CORE[0], back];
                        let seat = self.block(run.side, [along, deep, up], STONE);
                        self.lay(run, seat, along, up);
                        taken.push(along);
                        taken.push([at - NICHE, at + NICHE]);
                    }
                }
            }
        }

        let up = [body[body.len() - 1][1], WALK];
        let deep = [front - LEDGE, back + LEDGE];
        let mut below = ends.concat();
        self.course(run, [deep, up], [800, 1300], &[], &mut below, |w, s| {
            w.sloped(widens, s, [back - front, back - front + 2 * LEDGE])
        });
        let parapet = Run {
            gap: GAP,
            clear: Some(LINE - PARAPET[1]),
            ..*run
        };
        self.battlement(&parapet, PARAPET, WALK, narrows, below);
    }

    /// What fills a wall between two courses that go through it.
    fn rubble(&mut self, run: &Run, up: Span, taken: &mut Vec<Span>) {
        for part in between(run.ends(up), taken) {
            for along in self.bond(part, [1300, 2000], &[]) {
                let seat = self.block(run.side, [along, CORE, up], Material::Concrete);
                self.lay(run, seat, along, up);
            }
        }
        taken.clear();
    }

    /// A parapet that begins at a level, and merlons on it.
    pub(super) fn battlement(
        &mut self,
        run: &Run,
        deep: Span,
        from: i16,
        narrows: u16,
        mut below: Vec<i16>,
    ) {
        let sill = from + 900;
        let head = sill + 850;
        for up in courses([from, sill], 450) {
            self.course(run, [deep, up], FACE, &[], &mut below, |w, s| {
                w.block(run.side, s, STONE)
            });
        }
        let [from, to] = run.ends([sill, head]);
        // Merlons and gaps between them, with half a merlon at each end.
        let count = ((to - from) / 2000).max(1);
        let step = (to - from) / count;
        let half = step / 10 * 3;
        for i in 0..=count {
            let at = from + step * i;
            let along = [(at - half).max(from), (at + half).min(to)];
            let fell = |[a, b]: Span| along[0] < b && along[1] > a;
            if run.way([sill, head]).is_some_and(fell) {
                continue;
            }
            // The weather took the upper part of some.
            let worn = self.chance() < 0.12;
            for (row, up) in courses([sill, head], 425).into_iter().enumerate() {
                let long = if row == 0 { [2000; 2] } else { [500, 800] };
                for along in self.bond(along, long, &[]) {
                    if row > 0 && worn {
                        continue;
                    }
                    let seat = self.block(run.side, [along, deep, up], STONE);
                    self.lay(run, seat, along, up);
                }
            }
            if !worn {
                let up = [head, head + 210];
                let over = [deep[0] - 60, deep[1]];
                let seat = self.sloped(narrows, [along, over, up], [over[1] - over[0], 200]);
                self.lay(run, seat, along, up);
            }
        }
    }
}

/// The tower at a corner, as a wall next to it sees it.
pub(super) fn corner(at: i16) -> Round {
    Round::new(at, RADIUS, FLAT)
}

/// What is gone of a course of the wall with the breach.
fn fallen(up: Span) -> Span {
    let middle = LONG / 2;
    let high = f32::from((up[1] - GRASS - 700).max(0));
    let ragged = |k| 300. * roll(k, up[0] as u32);
    // The end toward the broken tower came down further.
    let far = if up[0] < WALK {
        high * 1.3 + ragged(2)
    } else {
        9e3
    };
    let near = high * 0.45 + ragged(1);
    [middle - 2600 - near as i16, middle + 2600 + far as i16]
}
