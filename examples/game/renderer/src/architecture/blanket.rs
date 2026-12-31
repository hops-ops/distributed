//! The snow on what is built in a room. Seen from above a room is a grid, and each
//! cell of it knows the topmost thing there. On those that are level lies one blanket:
//! it runs on over the joints between stones and is round where they end.
use distributed_game_world::architecture::{Mesh, Surface};
use distributed_game_world::masonry::V3;
use game_sim::mobpit::ROOM_SIZE;
use std::collections::BTreeMap;

/// Edge of a cell, which is also how wide the round rim is (m).
pub(super) const CELL: f32 = 0.1;
/// From the middle of a room to beyond the walls around it.
const REACH: f32 = ROOM_SIZE / 2. + 1.;
pub(super) const SIDE: usize = (2. * REACH / CELL) as usize;
/// Two tops no further apart, square to them, are one to the snow (m).
const STEP: f32 = 0.09;
/// It slides off of what is steeper: how much of a slope is level.
const STEEP: f32 = 0.64;
/// How far it hangs over (m).
const OVER: f32 = 0.012;
/// Cells from one line on which all quads end to the next. There is less snow below a
/// roof, and a long quad only has as much as at its ends: beside one that ends elsewhere
/// it would leave a slit.
const LONGEST: usize = 16;
/// How high the rim is, where 1 is as high as the snow.
const RIM: f32 = 0.55;

/// A triangle that one sees from above, in x, up and y.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Top {
    corners: [V3; 3],
    /// How high it is where x and y are 0, and how much higher for each metre along them.
    plane: V3,
    /// How much of its slope is level.
    level: f32,
    /// Snow stays on it. It keeps that from what is below in any case.
    holds: bool,
}

impl Top {
    fn new(corners: [V3; 3], holds: bool) -> Option<Self> {
        let [a, b, c] = corners;
        let [p, q] = [b, c].map(|v| [v[0] - a[0], v[1] - a[1], v[2] - a[2]]);
        // Twice its area, seen from above.
        let area = p[0] * q[2] - p[2] * q[0];
        if area.abs() < 1e-6 {
            return None;
        }
        let x = (p[1] * q[2] - p[2] * q[1]) / area;
        let y = (p[0] * q[1] - p[1] * q[0]) / area;
        let level = 1. / (1. + x * x + y * y).sqrt();
        (level > 0.05).then_some(Self {
            corners,
            plane: [a[1] - x * a[0] - y * a[2], x, y],
            level,
            holds: holds && level > STEEP,
        })
    }

    /// Both halves of a side. The last of its corners is across from the first.
    pub fn of_side([a, b, c, d]: [V3; 4]) -> impl Iterator<Item = Self> {
        let halves = [[a, b, c], [b, c, d]].into_iter();
        halves.filter_map(|corners| Self::new(corners, true))
    }

    pub(super) fn high(&self, [x, y]: [f32; 2]) -> f32 {
        self.plane[0] + self.plane[1] * x + self.plane[2] * y
    }

    /// From where to where it goes along x or y.
    fn ends(&self, axis: usize) -> [f32; 2] {
        let [a, b, c] = self.corners.map(|v| v[2 * axis]);
        [a.min(b).min(c), a.max(b).max(c)]
    }

    /// Whether it is over or under a place.
    fn covers(&self, [x, y]: [f32; 2]) -> bool {
        let [a, b, c] = self.corners;
        let side = |a: V3, b: V3| (b[0] - a[0]) * (y - a[2]) - (b[2] - a[2]) * (x - a[0]);
        let sides = [side(a, b), side(b, c), side(c, a)];
        // One on the line between two is in both.
        sides.iter().all(|&v| v > -1e-5) || sides.iter().all(|&v| v < 1e-5)
    }
}

/// The tops of a mesh, but not those within the `ground`. People walk on some that are
/// level with it; of those the paths are trodden.
pub(crate) fn of_mesh(mesh: &Mesh, ground: impl Fn(f32, f32) -> f32) -> Vec<Top> {
    let points = mesh.positions.as_chunks::<3>().0;
    let faces = mesh.indices.as_chunks::<3>().0.iter();
    let tops = faces.filter_map(|corners| {
        let holds = matches!(
            mesh.materials[corners[0] as usize],
            Surface::Masonry | Surface::Timber | Surface::Roof | Surface::Metal | Surface::Boards
        );
        Top::new(corners.map(|i| points[i as usize]), holds)
    });
    let clear = tops.filter(|top| {
        let [a, b, c] = top.corners;
        let at = [0, 2].map(|k| (a[k] + b[k] + c[k]) / 3.);
        top.high(at) > ground(at[0], at[1]) - 0.02
    });
    clear.collect()
}

/// A corner of the blanket: where it lies, how much higher it gets with the snow, and
/// which way it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    at: V3,
    lift: f32,
    out: V3,
}

/// Four corners, along the first side and then across. What hangs down over the edge
/// is a quad of its own.
type Quad = [[Corner; 2]; 2];

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Blanket {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// How much higher a corner gets with the snow, and 1 for one of a bank.
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Blanket {
    pub fn over(field: &Field) -> Self {
        // What may still grow by the next row: by which side of a cell, and from where
        // to where along the row.
        let mut open: BTreeMap<(usize, usize, usize), (usize, Quad)> = BTreeMap::new();
        let mut done = Vec::new();
        for y in 0..SIDE {
            let mut row: [Option<(usize, usize, Quad)>; 5] = [None; 5];
            let mut close = |side: usize, run: Option<(usize, usize, Quad)>| {
                let Some((from, to, quad)) = run else {
                    return;
                };
                if let Some((last, below)) = open.get_mut(&(side, from, to)) {
                    if *last + 1 == y
                        && !y.is_multiple_of(LONGEST)
                        && runs_on([below[0], below[1]], [quad[0], quad[1]])
                    {
                        below[1] = quad[1];
                        *last = y;
                        return;
                    }
                }
                if let Some((_, old)) = open.insert((side, from, to), (y, quad)) {
                    done.push((side, old));
                }
            };
            for x in 0..SIDE {
                let sides = field.quads(x, y);
                for (side, quad) in sides.into_iter().enumerate() {
                    if let (Some((_, to, last)), Some(next)) = (&mut row[side], &quad) {
                        let across = |q: &Quad, k: usize| [q[0][k], q[1][k]];
                        if *to + 1 == x
                            && !x.is_multiple_of(LONGEST)
                            && runs_on(
                                [across(last, 0), across(last, 1)],
                                [across(next, 0), across(next, 1)],
                            )
                        {
                            for (last, next) in last.iter_mut().zip(next) {
                                last[1] = next[1];
                            }
                            *to = x;
                            continue;
                        }
                    }
                    if let Some(quad) = quad {
                        close(side, row[side].replace((x, x, quad)));
                    }
                }
            }
            for (side, run) in row.into_iter().enumerate() {
                close(side, run);
            }
        }
        done.extend(open.into_iter().map(|((side, ..), (_, quad))| (side, quad)));
        let mut out = Self::default();
        for (side, quad) in done {
            out.add(quad, side == 1 || side == 3);
        }
        out
    }

    /// Both as one.
    pub fn append(&mut self, other: Self) {
        let first = (self.positions.len() / 3) as u32;
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.uv.extend(other.uv);
        self.indices
            .extend(other.indices.into_iter().map(|i| first + i));
    }

    /// Turn each corner the way that the faces around it look when all is white. Steep are
    /// only those that end in a wall.
    pub(super) fn round(&mut self, thick: f32) {
        let points = self.positions.as_chunks::<3>().0;
        let lifts = self.uv.as_chunks::<2>().0;
        let at = |i: u32| {
            let [x, high, y] = points[i as usize];
            [x, high + thick * lifts[i as usize][0], y]
        };
        let normals = self.normals.as_chunks_mut::<3>().0;
        for corners in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(at);
            let [p, q] = [b, c].map(|v| [0, 1, 2].map(|k| v[k] - a[k]));
            let way = [1, 2, 0].map(|k| p[k] * q[(k + 1) % 3] - p[(k + 1) % 3] * q[k]);
            let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
            if way[1] < 0.75 * long {
                continue;
            }
            for &i in corners {
                for (sum, v) in normals[i as usize].iter_mut().zip(way) {
                    *sum += v;
                }
            }
        }
        for normal in normals {
            let long = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
            *normal = if long > 0. {
                normal.map(|v| v / long)
            } else {
                [0., 1., 0.]
            };
        }
    }

    /// Those that look back along x or y are the wrong way `around`.
    fn add(&mut self, [[a, b], [c, d]]: Quad, around: bool) {
        let first = (self.positions.len() / 3) as u32;
        for Corner { at, lift, out } in [a, b, d, c] {
            self.positions.extend(at);
            let long = out.iter().map(|v| v * v).sum::<f32>().sqrt();
            self.normals.extend(out.map(|v| v / long));
            self.uv.extend([lift, 0.]);
        }
        // It folds along the higher one of its diagonals, as snow fills a fold.
        let mut turn = if b.at[1] + c.at[1] > a.at[1] + d.at[1] + 1e-3 {
            [0, 1, 3, 1, 2, 3]
        } else {
            [0, 1, 2, 0, 2, 3]
        };
        if !around {
            turn.reverse();
        }
        self.indices.extend(turn.map(|i: u32| first + i));
    }
}

/// Whether two quads that share an edge are as good as one: `a` and `b` are the edges
/// of both across the way that they run.
fn runs_on([a0, a1]: [[Corner; 2]; 2], [b0, b1]: [[Corner; 2]; 2]) -> bool {
    let near = |p: V3, q: V3| (0..3).all(|k| (p[k] - q[k]).abs() < 1e-3);
    (0..2).all(|k| {
        let [from, mid, to] = [a0[k], a1[k], b1[k]];
        let long = |p: V3, q: V3| (p[0] - q[0]).hypot(p[2] - q[2]);
        let part = long(from.at, mid.at) / long(from.at, to.at);
        let straight = std::array::from_fn(|k| from.at[k] + part * (to.at[k] - from.at[k]));
        let turned = |p: Corner| (0..3).any(|k| (p.out[k] - from.out[k]).abs() > 0.02);
        let same = |p: Corner| p.lift == from.lift && !turned(p);
        near(mid.at, b0[k].at) && near(mid.at, straight) && same(mid) && same(to)
    })
}

/// Which it is along x and along y.
type Cell = [isize; 2];

/// Where a part of a cell is (m).
pub(super) fn place(cell: isize, part: f32) -> f32 {
    (cell as f32 + part) * CELL - REACH
}

/// The middle of the edge between two cells.
fn between([a, b]: [Cell; 2]) -> [f32; 2] {
    [0, 1].map(|k| 0.5 * (place(a[k], 0.5) + place(b[k], 0.5)))
}

pub(crate) struct Field<'a> {
    tops: &'a [Top],
    /// Which of them is the highest over each cell.
    cells: Vec<Option<u32>>,
}

impl<'a> Field<'a> {
    pub fn new(tops: &'a [Top]) -> Self {
        let mut cells: Vec<Option<u32>> = vec![None; SIDE * SIDE];
        for (i, top) in tops.iter().enumerate() {
            let [x, y] = [0, 1].map(|axis| {
                let [from, to] = top.ends(axis).map(|v| (v + REACH) / CELL - 0.5);
                from.ceil().max(0.) as usize..(to.floor() + 1.).clamp(0., SIDE as f32) as usize
            });
            for (x, y) in y.flat_map(|y| x.clone().map(move |x| (x, y))) {
                let at = [x, y].map(|v| place(v as isize, 0.5));
                let cell = &mut cells[y * SIDE + x];
                let higher = cell.is_none_or(|old| tops[old as usize].high(at) < top.high(at));
                if higher && top.covers(at) {
                    *cell = Some(i as u32);
                }
            }
        }
        let mut field = Self { tops, cells };
        field.bridge();
        field
    }

    /// The snow runs on over what is steep and no wider than a cell, like the end of a
    /// board on a ridge.
    fn bridge(&mut self) {
        let mut over = Vec::new();
        for (i, &cell) in self.cells.iter().enumerate() {
            let [x, y] = [i % SIDE, i / SIDE].map(|v| v as isize);
            let at = [x, y].map(|v| place(v, 0.5));
            let Some(steep) = cell.map(|i| &self.tops[i as usize]) else {
                continue;
            };
            if steep.level > STEEP {
                continue;
            }
            let beside = |x: isize, y: isize| {
                let near = |top: &&Top| (top.high(at) - steep.high(at)).abs() * top.level <= STEP;
                let top = self.at([x, y]).filter(|top| top.holds).filter(near)?;
                Some((top.high(at), self.cells[y as usize * SIDE + x as usize]))
            };
            let across = [(1, 0), (0, 1), (1, 1), (1, -1)].into_iter();
            let sides = across.filter_map(|(dx, dy)| {
                let [a, b] = [beside(x + dx, y + dy)?, beside(x - dx, y - dy)?];
                Some(if a.0 > b.0 { a.1 } else { b.1 })
            });
            over.extend(sides.take(1).map(|top| (i, top)));
        }
        for (i, top) in over {
            self.cells[i] = top;
        }
    }

    pub(super) fn at(&self, [x, y]: Cell) -> Option<&Top> {
        let inside = |v: isize| (0..SIDE as isize).contains(&v);
        let cell = (inside(x) && inside(y)).then(|| self.cells[y as usize * SIDE + x as usize]);
        cell.flatten().map(|i| &self.tops[i as usize])
    }

    /// Whether two tops meet between their cells, over a ridge or in a valley. Which of
    /// those is told by the first: it is above where the other one goes on.
    fn bend(&self, cells: [Cell; 2]) -> Option<bool> {
        let [a, b] = [self.at(cells[0])?, self.at(cells[1])?];
        let [p, q] = cells.map(|cell| cell.map(|v| place(v, 0.5)));
        let over = [b.high(p) - a.high(p), a.high(q) - b.high(q)];
        let ridge = over.iter().all(|&v| v > 1e-3);
        (ridge || over.iter().all(|&v| v < -1e-3)).then_some(ridge)
    }

    /// Whether the snow runs on from a cell to one beside it.
    fn joins(&self, cells: [Cell; 2]) -> bool {
        let tops = cells.map(|cell| self.at(cell).filter(|top| top.holds));
        let [Some(a), Some(b)] = tops else {
            return false;
        };
        let at = between(cells);
        let apart = (a.high(at) - b.high(at)).abs() * a.level.min(b.level);
        apart <= STEP || self.bend(cells).is_some()
    }

    /// Whether a cell is lower than the snow at a height there, which ends toward it.
    /// Against what is higher it lies.
    fn falls(&self, cell: Cell, at: [f32; 2], high: f32) -> bool {
        self.at(cell)
            .is_none_or(|top| top.high(at) < high + if top.holds { 0. } else { STEP })
    }

    /// A corner of the snow on a cell. All around it that the snow joins have the same.
    fn corner(&self, cell: Cell, side: [usize; 2]) -> Corner {
        let way = side.map(|s| 2 * s as isize - 1);
        // Those around it, this one first, and on which side of it they are.
        let sides =
            [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(|v: [isize; 2]| [0, 1].map(|k| v[k] * way[k]));
        let ring = sides.map(|v| [0, 1].map(|k| cell[k] + (v[k] + way[k]) / 2));
        // Most lie in the middle of something flat.
        let flat = |top: &Top, own: &Top| {
            let even = |k: usize| (top.plane[k] - own.plane[k]).abs() < 1e-4;
            top.holds && (0..3).all(even)
        };
        let own = self.at(cell);
        if let Some(own) = own.filter(|own| {
            let mut ring = ring.iter().map(|&cell| self.at(cell));
            ring.all(|top| top.is_some_and(|top| flat(top, own)))
        }) {
            let at = [0, 1].map(|k| place(cell[k], side[k] as f32));
            return Corner {
                at: [at[0], own.high(at), at[1]],
                lift: 1.,
                out: [-own.plane[1], 1., -own.plane[2]],
            };
        }
        let joins: [bool; 4] = std::array::from_fn(|i| self.joins([ring[i], ring[(i + 1) % 4]]));
        let mut one = [true, joins[0], false, joins[3]];
        one[2] = one[1] && joins[1] || one[3] && joins[2];
        one[1] |= one[2] && joins[1];
        one[3] |= one[2] && joins[2];
        let those = || {
            (0..4)
                .filter(|&i| one[i])
                .filter_map(|i| Some((i, self.at(ring[i])?)))
        };
        // What sticks out over a ridge is no part of the roof, and else the highest counts.
        let high = |at: [f32; 2]| {
            let over = |i: usize, j: usize| self.bend([ring[i], ring[j]]) == Some(true);
            let each = those().map(|(i, top)| {
                let ridges = those().filter(|&(j, _)| j != i && over(i, j));
                ridges
                    .map(|(_, top)| top.high(at))
                    .fold(top.high(at), f32::min)
            });
            each.fold(f32::MIN, f32::max)
        };
        let mut at = [0, 1].map(|k| place(cell[k], side[k] as f32));
        let here = high(at);
        let ends = [0, 1, 2, 3].map(|i| !one[i] && self.falls(ring[i], at, here));
        // On a rim it looks half up.
        let mut out = [0.; 3];
        for (_, top) in those() {
            let part = 1. / those().count() as f32;
            for (out, v) in out.iter_mut().zip([-top.plane[1], 1., -top.plane[2]]) {
                *out += part * v;
            }
        }
        for k in 0..2 {
            let beyond = [[1, 2], [2, 3]][k];
            let d = way[k] as f32;
            if !beyond.iter().any(|&i| one[i]) && beyond.iter().any(|&i| ends[i]) {
                // One of many triangles may end further on.
                let edges = those().map(|(_, top)| top.ends(k)[side[k]]);
                let edges = edges.filter(|edge| (edge - at[k]).abs() < CELL);
                let edge = edges.map(|edge| d * edge).reduce(f32::max);
                at[k] = edge.map_or(at[k], |edge| d * edge) + d * OVER;
            }
            let away = (0..4).filter(|&i| ends[i]).map(|i| sides[i][k]);
            out[2 * k] += away.sum::<isize>().signum() as f32;
        }
        Corner {
            at: [at[0], high(at), at[1]],
            lift: if ends.contains(&true) { RIM } else { 1. },
            out,
        }
    }

    /// The snow on a cell, and what hangs over its four sides.
    fn quads(&self, x: usize, y: usize) -> [Option<Quad>; 5] {
        let cell = [x as isize, y as isize];
        let Some(top) = self.at(cell).filter(|top| top.holds) else {
            return [None; 5];
        };
        let ends = |dx: isize, dy: isize| {
            let cells = [cell, [cell[0] + dx, cell[1] + dy]];
            let at = between(cells);
            !self.joins(cells) && self.falls(cells[1], at, top.high(at))
        };
        let [a, b, c, d] = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|side| self.corner(cell, side));
        let foot = |corner: Corner, out: V3| Corner {
            lift: 0.,
            out,
            ..corner
        };
        let hang = |p: Corner, q: Corner, out: V3| [[p, q], [foot(p, out), foot(q, out)]];
        // Those along y have their edges the other way round, to run on by rows.
        let aside = |p: Corner, q: Corner, out: V3| [[p, foot(p, out)], [q, foot(q, out)]];
        [
            Some([[a, b], [c, d]]),
            ends(0, -1).then(|| hang(a, b, [0., 0., -1.])),
            ends(0, 1).then(|| hang(c, d, [0., 0., 1.])),
            ends(-1, 0).then(|| aside(a, c, [-1., 0., 0.])),
            ends(1, 0).then(|| aside(b, d, [1., 0., 0.])),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rectangle that is so high at both ends along x.
    fn slope(lo: [f32; 2], hi: [f32; 2], high: [f32; 2]) -> Vec<Top> {
        let corner = |x: usize, y: usize| [[lo[0], hi[0]][x], high[x], [lo[1], hi[1]][y]];
        Top::of_side([corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)]).collect()
    }

    fn top(lo: [f32; 2], hi: [f32; 2], high: f32) -> Vec<Top> {
        slope(lo, hi, [high; 2])
    }

    /// The area of all that looks up. No face may look the wrong way.
    fn area(blanket: &Blanket) -> f32 {
        let (points, normals) = (
            blanket.positions.as_chunks::<3>().0,
            blanket.normals.as_chunks::<3>().0,
        );
        let lifts = blanket.uv.as_chunks::<2>().0;
        let mut sum = 0.;
        for corners in blanket.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|i| {
                let [x, high, y] = points[i as usize];
                [x, high + 0.1 * lifts[i as usize][0], y]
            });
            let [p, q]: [[f32; 3]; 2] = [b, c].map(|v| std::array::from_fn(|k| v[k] - a[k]));
            let way = [
                p[1] * q[2] - p[2] * q[1],
                p[2] * q[0] - p[0] * q[2],
                p[0] * q[1] - p[1] * q[0],
            ];
            // What hangs down looks away, and all else up.
            let hangs = corners.iter().map(|&i| normals[i as usize]);
            let hangs = hangs.into_iter().find(|n| n[1] == 0.);
            let out = hangs.unwrap_or([0., 1., 0.]);
            assert!((0..3).map(|k| out[k] * way[k]).sum::<f32>() > 0.);
            sum += way[1] / 2.;
        }
        sum
    }

    #[test]
    fn it_covers_a_slab_to_its_edge_and_hangs_over() {
        let blanket = Blanket::over(&Field::new(&top([-0.18, -0.13], [1.38, 0.51], 2.)));
        let wide = (1.56 + 2. * OVER) * (0.64 + 2. * OVER);
        assert!((area(&blanket) - wide).abs() < 1e-3);
        // The middle, a rim with corners and what hangs down.
        let most = 2 * (9 + 4 * 3);
        assert_eq!(blanket.indices.len() / 3, most);
        assert!(blanket
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| p[1] == 2.));
    }

    #[test]
    fn it_gets_as_thick_as_the_snow_beside_it() {
        // There may be less at any corner, so all quads have to end on the same lines.
        let blanket = Blanket::over(&Field::new(&top([-3., 0.], [3., 5.], 1.)));
        let points = blanket.positions.as_chunks::<3>().0;
        let long = LONGEST as f32 * CELL + OVER + 1e-3;
        for corners in blanket.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|i| points[i as usize]);
            for k in [0, 2] {
                let ends = [a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k])];
                assert!(ends[1] - ends[0] < long, "{ends:?}");
                let first = ((ends[0] + REACH + 1e-3) / CELL) as usize / LONGEST;
                let last = ((ends[1] + REACH - 2. * OVER) / CELL) as usize / LONGEST;
                assert!(last <= first, "{ends:?}");
            }
        }
    }

    #[test]
    fn it_runs_on_over_the_joints_of_stones() {
        let one = Blanket::over(&Field::new(&top([0., 0.], [3., 0.5], 1.)));
        let stones = [0., 0.83, 1.6, 2.41, 3.];
        let many: Vec<_> = stones
            .windows(2)
            .flat_map(|x| top([x[0], 0.], [x[1], 0.5], 1.))
            .collect();
        assert_eq!(Blanket::over(&Field::new(&many)), one);
    }

    #[test]
    fn it_lies_on_a_gentle_slope_as_one() {
        let blanket = Blanket::over(&Field::new(&slope([0., 0.], [1.2, 1.], [1., 1.36])));
        assert_eq!(blanket.indices.len() / 3, 2 * (9 + 4 * 3));
        for [x, high, _] in blanket.positions.as_chunks::<3>().0 {
            assert!((high - 1. - 0.3 * x).abs() < 1e-3);
        }
    }

    #[test]
    fn none_lies_under_a_steep_roof_or_on_it() {
        let mut tops = top([0., 0.], [2., 2.], 1.);
        tops.extend(slope([1., -1.], [3., 3.], [3., 6.]));
        let blanket = Blanket::over(&Field::new(&tops));
        let mut corners = blanket.positions.as_chunks::<3>().0.iter();
        assert!(corners.all(|p| p[0] <= 1. + 1e-3 && (p[1] - 1.).abs() < 1e-3));
        assert!(area(&blanket) > 1.9);
    }

    #[test]
    fn it_lies_against_a_wall_with_no_rim() {
        let mut tops = top([0., 0.], [1., 1.], 1.);
        tops.extend(top([1., 0.], [1.5, 1.], 2.));
        let blanket = Blanket::over(&Field::new(&tops));
        let corners = blanket.positions.as_chunks::<3>().0.iter();
        let mut lifts = corners.zip(blanket.uv.as_chunks::<2>().0);
        assert!(lifts.any(|(p, uv)| p[1] == 1. && (p[0] - 1.).abs() < 1e-3 && uv[0] == 1.));
    }

    #[test]
    fn the_snow_of_a_whole_castle_is_light() {
        use distributed_game_world::masonry::{wire, Building, Frame};
        let plan = Building::Castle.plan(7, Frame::level([0.; 3]));
        let standing = wire::unpack_damage(&plan, &[]);
        let sides = standing.iter().flat_map(|piece| piece.sides(&plan));
        let sides = sides.map(|side| side.map(|[x, y, z]| [x, z, y]));
        let tops: Vec<_> = sides.flat_map(Top::of_side).collect();
        let blanket = Blanket::over(&Field::new(&tops));
        let count = blanket.indices.len() / 3;
        assert!(area(&blanket) > 50. && count < 20_000, "{count}");
    }

    #[test]
    fn it_runs_on_over_the_ridges_of_a_roof() {
        use distributed_game_world::architecture::{Recipe::*, Region::*};
        use distributed_game_world::masonry::{wire, Building, Frame, Village};
        for (what, region, radius) in [
            (Pavilion, Highlands, 1.2),
            (Pavilion, Highlands, 1.47),
            (Pavilion, Forest, 1.2),
            (Pavilion, Forest, 1.47),
            (Watchtower, Highlands, 1.47),
        ] {
            let village = Village::on(what, region, radius).expect("built of pieces");
            let plan = Building::Village(village).plan(5, Frame::level([0.; 3]));
            // The turned end of the post in the middle.
            let post = plan.seats.iter().max_by_key(|s| s.at[2]).expect("a roof");
            let at = [0, 1].map(|k| 1e-3 * (f32::from(post.at[k]) + 0.5 * f32::from(post.size[k])));
            let standing = wire::unpack_damage(&plan, &[]);
            let sides = standing.iter().flat_map(|piece| piece.sides(&plan));
            let sides = sides.map(|side| side.map(|[x, y, z]| [x, z, y]));
            let tops: Vec<_> = sides.flat_map(Top::of_side).collect();
            let blanket = Blanket::over(&Field::new(&tops));
            let points = blanket.positions.as_chunks::<3>().0.iter();
            let near = points.zip(blanket.uv.as_chunks::<2>().0).filter(|(p, _)| {
                let far = (p[0] - at[0]).abs().max((p[2] - at[1]).abs());
                (0.35..0.8).contains(&far)
            });
            let lifts: Vec<_> = near.map(|(_, uv)| uv[0]).collect();
            let rims = lifts.iter().filter(|&&lift| lift < 1.).count();
            assert!(
                lifts.len() > 400 && rims * 50 < lifts.len(),
                "{village:?}: {rims}"
            );
        }
    }

    #[test]
    fn it_lies_on_the_walls_of_a_room() {
        use game_sim::mobpit::{pit_room, terrain, PitRoomContext, DEFAULT_SEED};
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 1,
            y: 2,
        };
        let ground = terrain(&ctx);
        let (mesh, _) = super::super::build_finished(&ctx, &pit_room(&ctx), &ground);
        let tops = of_mesh(&mesh, |x, y| ground.surface(x, y).map_or(0., |s| s.0));
        let blanket = Blanket::over(&Field::new(&tops));
        for (axis, side) in [(0, -1.), (0, 1.), (2, -1.), (2, 1.)] {
            let beside = |p: &V3| (side * p[axis] - ROOM_SIZE / 2.).abs() < 0.4;
            let there = tops.iter().filter(|top| top.corners.iter().all(beside));
            let points = blanket.positions.as_chunks::<3>().0.iter();
            assert_eq!(points.clone().any(beside), there.count() > 0);
        }
        let count = blanket.indices.len() / 3;
        assert!(count < 20_000, "{count}");
    }
}
