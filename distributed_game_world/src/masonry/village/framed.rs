//! Rooms with walls of oak timbers, on a floor that lies on more of them.
use super::rubble::on_wall;
use super::*;
use std::f32::consts::FRAC_PI_4;
use Material::{Brick, Glass, Iron, Oak, Pine, Plasterboard};

/// How deep the sill and the posts are, and how wide the timbers between.
pub const SILL: i16 = 170;
pub const POST: i16 = 140;
const STUD: i16 = 100;
const PLATE: i16 = 130;
/// A brick with its joints: along, deep, and high.
const BRICKS: [i16; 3] = [225, 105, 75];
const PLANK: i16 = 25;
const DOOR: i16 = 640;
/// Paint of bricks from a small kiln, which got less soot than most.
const WARM: u8 = 8;

/// Paint of clay between timbers that is white with lime.
const LIME: u8 = 4;

/// What keeps the wind out: bricks or clay between the timbers, or boards before
/// them, some of which leave a gap to look through.
#[derive(Clone, Copy, PartialEq)]
pub enum Fill {
    Bricks,
    Lime,
    Boards,
    Loops,
}

/// A room on a floor (mm). Half of its walls is below their rails, so many courses
/// of bricks high.
pub struct Framed {
    pub size: [i16; 2],
    pub floor: i16,
    pub courses: i16,
    pub fill: Fill,
    /// Whether one gets in at the front.
    pub door: bool,
    /// Whether there are windows.
    pub lights: bool,
}

impl Yard {
    /// Timbers from the left to the right at some places from the front to the back
    /// one, more between their ends, joists, and boards on all of it. Tells how high
    /// that is.
    pub fn platform(&mut self, [long, deep]: [i16; 2], at: &[i16], low: i16) -> i16 {
        let floor = low + SILL;
        let half = SILL / 2;
        // The outer ones are flush with the walls.
        let mut sills = at.to_vec();
        sills[0] = half;
        *sills.last_mut().expect("two at least") = deep - half;
        for y in &sills {
            self.put(0, [[0, y - half, low], [long, y + half, floor]], Oak)
                .paint = GREY;
        }
        let n = (long - 2 * SILL) / 480;
        let xs: Vec<_> = (0..=n)
            .map(|i| {
                let along = i32::from(i) * i32::from(long - 2 * SILL - 120);
                SILL + 60 + (along / i32::from(n.max(1))) as i16
            })
            .collect();
        for y in sills.windows(2) {
            let [a, b] = [y[0] + half, y[1] - half];
            for x in [0, long - SILL] {
                self.put(0, [[x, a, low], [x + SILL, b, floor]], Oak).paint = GREY;
            }
            for &x in &xs {
                self.put(0, [[x - 45, a, floor - 130], [x + 45, b, floor]], Oak);
            }
        }
        let [a, b] = [SILL, long - SILL];
        // No board lies on one of them by its edge only.
        let edges: Vec<_> = sills.iter().flat_map(|y| [y - half, y + half]).collect();
        let rows = self.lengths([SILL, deep - SILL], [140, 200], &edges, 20);
        for y in rows.windows(2) {
            let seat = [[a, y[0], floor], [b, y[1], floor + 28]];
            self.put(0, seat, Pine).paint = OILED;
        }
        floor
    }

    /// Posts, studs and rails from the floor up, what is between them or before
    /// them, and the plate on top. Tells how high that is.
    pub fn framed(&mut self, room: &Framed) -> i16 {
        let [long, deep] = room.size;
        let panel = room.courses * BRICKS[2];
        let floor = room.floor;
        let rail = [floor + panel, floor + panel + STUD];
        let head = rail[1] + panel;
        for x in [0, long - POST] {
            for y in [0, deep - POST] {
                let seat = [[x, y, floor], [x + POST, y + POST, head]];
                self.put(0, seat, Oak).paint = GREY;
            }
        }
        for wall in 0..4 {
            let on = |a: Span, d: Span, z: Span| on_wall(room.size, wall, a, d, z);
            let panes = room.panes(wall);
            for pair in panes.windows(2) {
                let seat = on([pair[0][1], pair[1][0]], [0, POST], [floor, head]);
                self.put(0, seat, Oak).paint = GREY;
            }
            let ends = if wall < 2 {
                [0, long]
            } else {
                [POST, deep - POST]
            };
            let plate = on(ends, [0, POST], [head, head + PLATE]);
            self.put(0, plate, Oak).paint = GREY;

            let door = (room.door && wall == 0).then_some(panes.len() / 2);
            if let Some(door) = door {
                self.leaf(room.size, panes[door], [floor, head]);
            }
            let walled = panes.iter().enumerate().filter(|(i, _)| Some(*i) != door);
            if matches!(room.fill, Fill::Boards | Fill::Loops) {
                for (_, pane) in walled {
                    let seat = on(*pane, [0, POST - 10], rail);
                    self.put(0, seat, Oak);
                }
                self.boards(room, wall, &panes, [floor, rail[1], head]);
                continue;
            }
            let brace = Brace::new(room.size, wall, panes[0], [floor, head]);
            // A narrow pane needs none.
            let braced = panes[0][1] - panes[0][0] > 350;
            if braced {
                brace.put(self);
            }
            let there = |p| !braced || brace.leaves(p);
            let part =
                |[lo, hi]: Space, what| Seat::new(lo, std::array::from_fn(|k| hi[k] - lo[k]), what);
            for (i, &pane) in walled {
                let seat = part(on(pane, [10, POST - 10], rail), Oak);
                // Its voxels end where the back of a brace is.
                let along = (seat.size[wall / 2] / 40) as u8;
                let grid = if wall < 2 {
                    [along, 3, 2]
                } else {
                    [3, along, 2]
                };
                let seat = Seat::of(seat.at, seat.size, grid, Oak).paint(GREY);
                self.fit(seat, there);
                let inner = i > 0 && i + 1 < panes.len();
                let light = room.lights && inner && i % 2 == 1;
                if light {
                    self.light(room.size, wall, pane, [rail[1], head]);
                }
                let deep = (POST - BRICKS[1]) / 2;
                for low in [floor, rail[1]].into_iter().take(2 - usize::from(light)) {
                    if room.fill == Fill::Lime {
                        let seat = on(pane, [14, 84], [low, low + panel]);
                        self.fit(part(seat, Plasterboard).paint(LIME), there);
                        continue;
                    }
                    for row in 0..room.courses {
                        let z = low + row * BRICKS[2];
                        let mut from = pane[0];
                        // Every other row begins with half of one.
                        let mut next = from + BRICKS[0] / (1 + row % 2);
                        while from < pane[1] {
                            if pane[1] - next < 60 {
                                next = pane[1];
                            }
                            let up = [z, z + BRICKS[2]];
                            let seat = on([from, next], [deep, deep + BRICKS[1]], up);
                            self.fit(part(seat, Brick).paint(WARM), there);
                            (from, next) = (next, next + BRICKS[0]);
                        }
                    }
                }
            }
        }
        head + PLATE
    }

    /// Boards that hide the frame, but not where the door is.
    fn boards(
        &mut self,
        room: &Framed,
        wall: usize,
        panes: &[Span],
        [floor, rail, head]: [i16; 3],
    ) {
        let on = |a: Span, z: Span| on_wall(room.size, wall, a, [-PLANK, 0], z);
        let ends = if wall < 2 {
            [-PLANK, room.size[0] + PLANK]
        } else {
            [0, room.size[1]]
        };
        // One on the sill keeps the rain off it. The others are nailed to the posts
        // and studs only: they carry nothing, and have room to swell.
        for a in self.lengths(ends, [900, 1500], &[], 0).windows(2) {
            self.put(0, on([a[0], a[1]], [floor - 130, floor - 6]), Pine)
                .paint = GREY;
        }
        let runs = if room.door && wall == 0 {
            let [a, b] = panes[panes.len() / 2];
            vec![[ends[0], a - STUD], [b + STUD, ends[1]]]
        } else {
            vec![ends]
        };
        // No nail goes through the very edge of one.
        let edges: Vec<_> = panes.concat();
        for run in runs {
            for a in self.lengths(run, [140, 210], &edges, 20).windows(2) {
                // One that ends at the rail leaves a gap in the middle of a pane.
                let gap = panes
                    .iter()
                    .any(|p| (a[0]..a[1]).contains(&((p[0] + p[1]) / 2)));
                let short = room.fill == Fill::Loops && gap;
                let top = if short { rail } else { head - 10 };
                self.put(0, on([a[0], a[1] - 3], [floor, top]), Pine).paint = GREY;
            }
        }
    }

    /// A door of planks that is shut, with its straps and a bar.
    fn leaf(&mut self, size: [i16; 2], [a, b]: Span, [low, high]: Span) {
        let on = |a: Span, d: Span, z: Span| on_wall(size, 0, a, d, z);
        let planks = 4;
        let at = |i: i16| a + i * (b - a) / planks;
        for i in 0..planks {
            self.put(0, on([at(i), at(i + 1)], [30, 58], [low, high]), Pine)
                .paint = GREY;
        }
        for z in [low + 160, high - 260] {
            self.put(0, on([a, b], [58, 88], [z, z + 110]), Pine);
            self.put(0, on([a, b - 90], [24, 30], [z + 30, z + 75]), Iron);
        }
        let z = (low + high) / 2;
        self.put(0, on([b - 150, b], [18, 30], [z, z + 40]), Iron);
    }

    /// Two or three panes of glass between bars of oak.
    fn light(&mut self, size: [i16; 2], wall: usize, [a, b]: Span, [low, high]: Span) {
        const BAR: i16 = 45;
        let on = |a: Span, d: Span, z: Span| on_wall(size, wall, a, d, z);
        for z in [[low, low + BAR], [high - BAR, high]] {
            self.put(0, on([a, b], [30, 100], z), Oak).paint = GREY;
        }
        let up = [low + BAR, high - BAR];
        let n = (b - a + 100) / 230;
        let at = |i: i16| a + i * (b - a - BAR) / n;
        for i in 0..=n {
            self.put(0, on([at(i), at(i) + BAR], [30, 100], up), Oak)
                .paint = GREY;
        }
        for i in 0..n {
            self.put(0, on([at(i) + BAR, at(i + 1)], [60, 66], up), Glass);
        }
    }
}

impl Framed {
    /// How long a wall is.
    fn along(&self, wall: usize) -> i16 {
        self.size[wall / 2]
    }

    /// Between the timbers of a wall, from its left end on. The door is the middle
    /// one.
    fn panes(&self, wall: usize) -> Vec<Span> {
        let side = self.along(wall);
        let mut panes = Vec::new();
        let mut part = |[from, to]: Span, least: i16| {
            let n = ((to - from + 300) / 620).max(least);
            let at =
                |i: i16| from + (i32::from(i) * i32::from(to - from + STUD) / i32::from(n)) as i16;
            panes.extend((0..n).map(|i| [at(i), at(i + 1) - STUD]));
        };
        if self.door && wall == 0 {
            let [a, b] = [(side - DOOR) / 2, (side + DOOR) / 2];
            part([POST, a - STUD], 1);
            part([a, b], 1);
            part([b + STUD, side - POST], 1);
        } else {
            part([POST, side - POST], 2);
        }
        panes
    }
}

/// Two timbers in each wall that lean toward one another and keep it square. They
/// are let into the front of the others, and the bricks are cut behind them.
struct Brace {
    size: [i16; 2],
    wall: usize,
    /// Its middle, out from that of the wall and up, and which way it goes.
    middle: [f32; 2],
    way: [f32; 2],
    long: f32,
}

impl Brace {
    const WIDE: i16 = 110;
    const DEEP: i16 = 52;

    /// From the sill at the corner up to the plate at the end of the first pane.
    fn new(size: [i16; 2], wall: usize, pane: Span, up: Span) -> Self {
        let out = pane.map(|a| f32::from(size[wall / 2]) / 2. - f32::from(a));
        let up = up.map(f32::from);
        let by = [out[1] - out[0], up[1] - up[0]];
        let long = by[0].hypot(by[1]);
        Self {
            size,
            wall,
            middle: [(out[0] + out[1]) / 2., (up[0] + up[1]) / 2.],
            way: by.map(|v| v / long),
            long,
        }
    }

    /// Whether something at a place of its wall is not in its way. It covers the
    /// edges of what is cut.
    fn leaves(&self, [x, y, z]: [f32; 3]) -> bool {
        let [long, deep] = self.size.map(f32::from);
        let [along, deep] = match self.wall {
            0 => [x - long / 2., y],
            1 => [x - long / 2., deep - y],
            2 => [y - deep / 2., x],
            _ => [y - deep / 2., long - x],
        };
        let out = along.abs() - self.middle[0];
        let off = out * self.way[1] - (z - self.middle[1]) * self.way[0];
        deep > f32::from(Self::DEEP) || off.abs() > f32::from(Self::WIDE) / 2. - 35.
    }

    fn put(&self, yard: &mut Yard) {
        let half = self.size.map(|v| f32::from(v) / 2.);
        let turn = [0., 2., 3., 1.][self.wall] * FRAC_PI_4;
        let wall = Frame {
            at: [half[0] * 1e-3, half[1] * 1e-3, 0.],
            turn: [0., 0., turn.sin(), turn.cos()],
        };
        let out = half[1 - self.wall / 2];
        let face = Frame::level([0., -out * 1e-3, 0.]).on(&wall);
        let [foot, head] =
            [-0.5, 0.5].map(|k| [0, 1].map(|i| self.middle[i] + k * self.long * self.way[i]));
        for way in [-1., 1.] {
            let ends = [foot, head].map(|[out, up]| [way * out, up]);
            yard.strut(&face, ends, [6, Self::DEEP], Self::WIDE, |[x, z]| {
                (head[0]..foot[0]).contains(&(way * x)) && (foot[1]..head[1]).contains(&z)
            });
        }
    }
}
