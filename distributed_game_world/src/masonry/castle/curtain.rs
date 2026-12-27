//! The walls between the towers: two faces of ashlar with rubble in between, and
//! stones that go all the way through in every few courses.
use super::*;

/// How far the inner end of the outer face and the outer end of the inner one
/// lie in.
const CORE: Span = [2660, 3150];
/// Shortest and longest stone of a face, and of those that go through.
const FACE: Span = [650, 1200];
const THROUGH: Span = [600, 950];
/// The course that goes through, of those between plinth and walk.
const TIE: usize = 3;
/// Half of an arrow loop outside, and of the niche behind it.
const LOOP: i16 = 55;
const NICHE: i16 = 400;
/// Half of the flat face of a tower that a wall ends at. The jambs of a door
/// above it stand on a part of it.
pub(super) const FLAT: i16 = (WALL[1] - WALL[0]) / 2 + 200;
/// Too wide for a joint, and too narrow to see through.
pub(super) const GAP: i16 = 12;
/// Rough stones touch from further away.
const ROUGH: i16 = 40;
/// Half of how wide the foot of the wall is gone at the breach.
pub(super) const BREACH: i16 = 3400;
/// Half of how wide the way out of a tower onto the walk is where it ends. Beside
/// it the parapet meets the tower.
const JAMB: i16 = 840;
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

    fn whole(&self) -> bool {
        !matches!(self.way, Some(Way::Breach))
    }

    /// The part of a course that is left out.
    fn way(&self, up: Span) -> Option<Span> {
        match self.way? {
            Way::Arch(arch) => {
                let clear = arch.clears(up)?;
                Some([arch.at - clear, arch.at + clear])
            }
            Way::Breach => Some(fallen(
                up,
                [1, 2].map(|end| (600. * roll(end, up[0] as u32)) as i16),
            )),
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
        // Above its foot a wall breaks between whole stones.
        if run.whole() || up[1] <= PLINTH + BAND {
            holes.extend(run.way(up));
        }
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
        let middle = along[0] / 2 + along[1] / 2;
        if run.way(up).is_some_and(|[a, b]| (a..b).contains(&middle)) {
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
            self.put(seat.paint(CARVED));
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
        let plinth = courses([GRASS, PLINTH], 480).into_iter();
        let plinth = plinth.map(|up| (up, up.map(batter), 0));
        let band = ([PLINTH, PLINTH + BAND], [JUT, 20], CARVED);
        for (up, out, paint) in plinth.chain([band]) {
            let wide = out.map(|v| back - front + 2 * v);
            let deep = [front - out[0], back + out[0]];
            self.course(run, [deep, up], [800, 1300], &[], &mut below, |w, s| {
                w.sloped(narrows, s, wide).paint(paint)
            });
        }

        let body = body();
        let on = body.iter().map(|z| z[0]).collect::<Vec<_>>();
        let faces = [[front, CORE[0]], [CORE[1], back]];
        let mut ends = [below.clone(), below];
        // What the stones that go through leave to the rubble.
        let mut taken: Vec<Span> = Vec::new();
        let torn = (!run.whole()).then(|| self.torn(run));
        let mut from = 0;
        for (row, &up) in body.iter().enumerate() {
            // Around a gate the stones go all the way through, a long one above
            // a short one.
            let mut holes = Vec::new();
            if let Some([a, b]) = run.way(up).filter(|_| run.whole()) {
                let long = if row % 2 == 0 { 650 } else { 1000 };
                for along in [[a - long, a], [b, b + long]] {
                    let seat = self.block(run.side, [along, WALL, up], STONE);
                    self.lay(run, seat.paint(CARVED), along, up);
                }
                holes.push([a - long, b + long]);
                taken.push([a - 1000, b + 1000]);
            }
            if row == TIE {
                // Over a loop one stone reaches from side to side.
                for &at in loops {
                    let along = [at - NICHE - 250, at + NICHE + 250];
                    let seat = self.block(run.side, [along, WALL, up], STONE);
                    self.lay(run, seat.paint(CARVED), along, up);
                    holes.push(along);
                }
                taken.extend(torn);
                self.rubble(run, [on[from], up[0]], &mut taken);
                from = row;
                if run.whole() {
                    let mut below = ends.concat();
                    self.course(run, [WALL, up], THROUGH, &holes, &mut below, |w, s| {
                        w.block(run.side, s, STONE)
                    });
                    ends = [below.clone(), below];
                    from += 1;
                    continue;
                }
                taken.extend(&holes);
            }
            let jamb = if row % 2 == 0 { 600 } else { 380 };
            for (face, deep) in faces.into_iter().enumerate() {
                let mut holes = holes.clone();
                if row < TIE {
                    let half = [LOOP + jamb, NICHE + 700][face];
                    holes.extend(loops.iter().map(|at| [at - half, at + half]));
                }
                self.course(run, [deep, up], FACE, &holes, &mut ends[face], |w, s| {
                    w.block(run.side, s, STONE)
                });
            }
            if row < TIE {
                // The sides of the niches hide the rubble.
                for &at in loops {
                    for sign in [-1, 1] {
                        let mut side = |[a, b]: Span, deep, paint| {
                            let [a, b] = [at + sign * a, at + sign * b];
                            let along = [a.min(b), a.max(b)];
                            let seat = self.block(run.side, [along, deep, up], STONE);
                            self.lay(run, seat.paint(paint), along, up);
                        };
                        side([LOOP, LOOP + jamb], faces[0], CARVED);
                        side([NICHE, NICHE + 700], [CORE[0], back], 0);
                    }
                    taken.push([at - NICHE - 700, at + NICHE + 700]);
                }
            }
        }

        let up = [WALK - SLAB, WALK];
        taken.extend(torn);
        self.rubble(run, [on[from], up[0]], &mut taken);
        let deep = [front - LEDGE, back + LEDGE];
        let mut below = ends.concat();
        self.course(run, [deep, up], [800, 1300], &[], &mut below, |w, s| {
            w.sloped(widens, s, [back - front, back - front + 2 * LEDGE])
        });
        let parapet = Run {
            gap: GAP,
            clear: Some(JAMB),
            ..*run
        };
        self.battlement(&parapet, PARAPET, WALK, narrows, below);
    }

    /// What fills a wall between two courses that go through it. Few large pieces
    /// do for what nobody sees.
    fn rubble(&mut self, run: &Run, up: Span, taken: &mut Vec<Span>) {
        for part in between(run.ends(up), taken) {
            for along in self.bond(part, [1300, 2000], &[]) {
                let seat = self.block(run.side, [along, CORE, up], Material::Concrete);
                self.lay(run, seat, along, up);
            }
        }
        taken.clear();
    }

    /// The core on both sides of a breach: rough stones in mortar, which held
    /// longer than what faced them. Returns what they fill, with the breach.
    fn torn(&mut self, run: &Run) -> Span {
        const CELLS: i16 = 70;
        let up = [PLINTH + BAND, WALK - SLAB];
        let ends = run.ends(up);
        let mut base = side_of(run.side);
        base.at[2] = f32::from(up[0]) * 1e-3;
        let frame = self.frame(base);
        let gone = fallen(up, [300; 2]);
        let snap = |v: i16| v / CELLS * CELLS;
        let whole = [snap(gone[0] - 700), snap(ends[1] - ROUGH)];
        let count = 10;
        let level = |row: i16| (up[1] - up[0]) / CELLS * row / count;
        let mut below = Vec::new();
        let mut last = fallen([up[0]; 2], [0; 2]);
        for row in 0..count {
            let (z, tall) = (level(row), level(row + 1) - level(row));
            let low = up[0] + z * CELLS;
            // No row reaches far over the one below.
            let ragged = [0; 2].map(|_| self.roll(-50, 200));
            let gone = fallen([low, low + tall * CELLS], ragged).map(snap);
            // A loose stone or two lie where a row ends well short of the last.
            for (a, b) in [(gone[0], last[0]), (last[1], gone[1])] {
                if b - a > 380 {
                    let deep = self.roll(CORE[0] + 150, CORE[1] - 150);
                    self.clod([LONG - deep, a / 2 + b / 2, low]);
                }
            }
            last = gone;
            let (left, right) = ([whole[0], gone[0]], [gone[1], whole[1]]);
            let mut ends = Vec::new();
            for part in [left, right] {
                for [a, b] in self.bond(part, [350, 490], &below) {
                    ends.push(b);
                    let [a, b] = [a, b].map(|v| v / CELLS);
                    if b - a < 2 {
                        continue;
                    }
                    let [from, to] = CORE.map(|v| v / CELLS);
                    // Every other row goes through.
                    let middle = if row % 2 == 0 {
                        to
                    } else {
                        from + self.roll(3, 4)
                    };
                    for deep in [[from, middle], [middle, to]] {
                        if deep[0] == deep[1] {
                            continue;
                        }
                        let of = self.fieldstone();
                        let size = [b - a, deep[1] - deep[0], tall];
                        self.put(Seat::rough([a, deep[0], z], size, of).on(frame));
                    }
                }
            }
            below = ends;
        }
        [whole[0], ends[1]]
    }

    /// What lies around everywhere.
    pub(super) fn fieldstone(&mut self) -> Material {
        if self.chance() < 0.35 {
            Material::Granite
        } else {
            Material::Sandstone
        }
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
                self.lay(run, seat.paint(CARVED), along, up);
            }
        }
    }
}

/// The tower at a corner, as a wall next to it sees it.
pub(super) fn corner(at: i16) -> Round {
    Round::new(at, RADIUS, FLAT)
}

/// What is gone of a course of the wall with the breach, and so much more at both
/// ends.
fn fallen(up: Span, ragged: Span) -> Span {
    let middle = LONG / 2;
    let foot = PLINTH + BAND;
    if up[0] < foot {
        return [middle - BREACH, middle + BREACH];
    }
    let high = f32::from(up[1] - foot);
    // The end toward the broken tower came down further, most of it at once.
    let far = if up[0] < WALK {
        let ledge = ((high - 1400.) / 800.).clamp(0., 1.);
        high * 0.4 + 2600. * ledge
    } else {
        9e3
    };
    let near = high * 0.4;
    [
        middle - BREACH - near as i16 - ragged[0],
        middle + BREACH + far as i16 + ragged[1],
    ]
}
