//! Walls of rubble around a rectangle, one stone thick. All of it is in cells.
use super::*;

/// Shortest and longest stone, and the lowest and the highest course.
const LONG: Span = [4, 8];
const TALL: Span = [2, 4];
/// How far a lintel or a sill reaches into the wall beside it.
pub const BEARS: i16 = 3;
pub const LINTEL: i16 = 3;
const SILL: i16 = 2;

/// Between two places along a wall and two levels there is no stone. The walls
/// are the front, the back, the left and the right one.
#[derive(Clone, Copy)]
pub struct Opening {
    pub wall: usize,
    pub along: Span,
    pub up: Span,
}

impl Opening {
    /// Whether it is one to walk through.
    fn door(&self) -> bool {
        self.up[0] == 0
    }

    /// What is in the way of a course that begins at a level.
    fn gap(&self, z: i16) -> Option<Span> {
        let [low, high] = self.up;
        let sill = !self.door() && (low - SILL..low).contains(&z);
        let lintel = (high..high + LINTEL).contains(&z);
        if sill || lintel {
            Some([self.along[0] - BEARS, self.along[1] + BEARS])
        } else {
            (low..high).contains(&z).then_some(self.along)
        }
    }
}

pub struct Rubble<'a> {
    pub size: [i16; 2],
    pub thick: i16,
    pub openings: &'a [Opening],
    /// Up to here the walls are whole.
    pub top: i16,
    /// Where the timbers of the roof lie on the front and the back.
    pub timbers: &'a [Span],
    pub stone: Material,
}

impl Yard {
    /// Lay the walls, and above their top whatever cells are `there`, by the
    /// place of their middle (mm).
    pub fn rubble(&mut self, walls: &Rubble, there: impl Fn([f32; 3]) -> bool) {
        let Rubble {
            size: [long, deep],
            thick,
            top,
            ..
        } = *walls;
        let mut levels: Vec<_> = walls
            .openings
            .iter()
            .flat_map(|o| [o.up[0] - SILL, o.up[0], o.up[1], o.up[1] + LINTEL])
            .chain([top])
            .collect();
        levels.sort_unstable();
        let mut below: [Vec<i16>; 4] = Default::default();
        let mut z = 0;
        for level in 0.. {
            let tall = match levels.iter().find(|&&l| l > z).map(|l| l - z) {
                Some(left @ ..=4) => left,
                Some(5) => 3,
                _ => self.roll(TALL),
            };
            let mut any = false;
            for (wall, below) in below.iter_mut().enumerate() {
                let along = if wall < 2 { long } else { deep };
                // The walls take turns at the corners.
                let own = (level % 2 == 0) == (wall < 2);
                let (mut from, to) = if own {
                    (0, along)
                } else {
                    (thick, along - thick)
                };
                let mut gaps: Vec<_> = walls
                    .openings
                    .iter()
                    .filter(|o| o.wall == wall)
                    .filter_map(|o| o.gap(z))
                    .collect();
                if z >= top && wall < 2 {
                    gaps.extend_from_slice(walls.timbers);
                }
                gaps.sort_unstable();
                gaps.push([to, to]);
                let mut ends = Vec::new();
                for [gap, after] in gaps {
                    let joints = self.lengths([from, gap], LONG, below, 2);
                    for ends in joints.windows(2) {
                        let (from, size) = (ends[0], ends[1] - ends[0]);
                        let far = [deep - thick, long - thick][wall / 2] * (wall % 2) as i16;
                        let seat = if wall < 2 {
                            Seat::rough([from, far, z], [size, thick, tall], walls.stone)
                        } else {
                            Seat::rough([far, from, z], [thick, size, tall], walls.stone)
                        };
                        any |= self.fit(seat, |p| z < top || there(p));
                    }
                    ends.extend(joints);
                    from = after;
                }
                *below = ends;
            }
            z += tall;
            if z > top && !any {
                break;
            }
        }
        for opening in walls.openings {
            self.dress(walls, opening);
        }
    }

    /// A stone over an opening with a beam of oak behind it, and one below a
    /// window that sticks out in front.
    fn dress(&mut self, walls: &Rubble, opening: &Opening) {
        let [low, high] = opening.up;
        let along = [opening.along[0] - BEARS, opening.along[1] + BEARS];
        let face = walls.thick / 2;
        let mut add = |deep, up, what| {
            let [lo, hi] = on_wall(walls.size, opening.wall, along, deep, up);
            self.add(Seat::rough(
                lo,
                std::array::from_fn(|k| hi[k] - lo[k]),
                what,
            ));
        };
        add([0, face], [high, high + LINTEL], walls.stone);
        add([face, walls.thick], [high, high + LINTEL], Material::Oak);
        if !opening.door() {
            add([-1, walls.thick], [low - SILL, low], walls.stone);
        }
    }
}

/// A chimney outside of a gable, in cells: its breast below, and a narrower stack
/// that stays away from the roof.
pub struct Stack {
    /// The middle of the gable, how wide the breast is, and up to where.
    pub middle: i16,
    pub wide: i16,
    pub breast: i16,
    pub top: i16,
    pub stone: Material,
}

/// How far it reaches out from the gable, and how far from there the stack is.
pub const BREAST: i16 = 7;
const AWAY: i16 = 2;

impl Yard {
    /// Lay one on the left of a building, or on the right of one so long.
    pub fn stack(&mut self, stack: &Stack, right: Option<i16>) {
        let mut before = Vec::new();
        let mut z = 0;
        let lay = |yard: &mut Self, out: Span, y: Span, up: Span| {
            let x = right.map_or([-out[1], -out[0]], |long| out.map(|d| long + d));
            let size = [x[1] - x[0], y[1] - y[0], up[1] - up[0]];
            yard.add(Seat::rough([x[0], y[0], up[0]], size, stack.stone));
        };
        while z < stack.top {
            // Its shoulders are two steps.
            let step = (z - stack.breast + 3).div_euclid(3).clamp(0, 2);
            let half = stack.wide / 2 - [0, 2, 4][step as usize];
            let left = if step < 2 {
                (stack.breast + 3 * step - z).max(0)
            } else {
                stack.top - z
            };
            let tall = match left {
                1..=4 => left,
                5 => 3,
                _ => self.roll(TALL),
            };
            let out = [if z < stack.breast { 0 } else { AWAY }, BREAST];
            let y = [stack.middle - half, stack.middle + half];
            let ends = self.lengths(y, LONG, &before, 2);
            for y in ends.windows(2) {
                lay(self, out, [y[0], y[1]], [z, z + tall]);
            }
            before = ends;
            z += tall;
        }
        // Four stones on it carry a slab, and the smoke leaves between them.
        let half = stack.wide / 2 - 4;
        let [a, b] = [stack.middle - half, stack.middle + half];
        for y in [[a, a + 2], [b - 2, b]] {
            for x in [[AWAY, AWAY + 2], [BREAST - 2, BREAST]] {
                lay(self, x, y, [z, z + 2]);
            }
        }
        lay(self, [AWAY - 1, BREAST], [a - 1, b + 1], [z + 2, z + 3]);
    }
}

/// Some of a wall around a rectangle: so far along it, in from its outer face,
/// and up.
pub fn on_wall([long, deep]: [i16; 2], wall: usize, along: Span, d: Span, up: Span) -> Space {
    let back = |far: i16| [far - d[1], far - d[0]];
    let [x, y] = match wall {
        0 => [along, d],
        1 => [along, back(deep)],
        2 => [d, along],
        _ => [back(long), along],
    };
    [0, 1].map(|i| [x[i], y[i], up[i]])
}
