//! What stands so far away that rounded edges and the teeth of a cut are finer
//! than a pixel: flat sides, and of those only what one can see.
use super::super::{spans, Cut, Grid, Look, CELL, FULL};
use super::*;

/// A narrower side is not drawn (m), and from afar.
const THIN: f32 = 0.004;
const THIN_AFAR: f32 = 0.025;
/// How much more than a cut piece its outline may hold, as a part of it. The
/// teeth of the cut do not count.
const MORE: f32 = 0.12;
/// Its courses are level and its corners sharp. The shader draws the joints.
const FLAT: Cut = Cut {
    face: 0.002,
    edge: 0.,
    split: 0.,
    torn: 0.,
    rough: 0.,
    loose: 0.,
    sharp: false,
};

struct Side {
    /// Which side of the box it lies on, unless it is a cut.
    on: Option<(usize, u8)>,
    /// Its corners in voxels, and whether they turn right.
    rim: Vec<V3>,
    far: bool,
    /// Two directions along it.
    ways: [V3; 2],
}

impl Side {
    /// Where its corners are from its middle in both directions, and half of what
    /// it measures there, if a voxel is that large (m).
    fn plane(&self, cell: V3) -> (Vec<[f32; 2]>, [f32; 2]) {
        let along = |at: &V3| {
            self.ways
                .map(|way| (0..3).map(|k| at[k] * cell[k] * way[k]).sum::<f32>())
        };
        let mut on: Vec<_> = self.rim.iter().map(along).collect();
        let half = [0, 1].map(|k| {
            let ends = on.iter().fold([f32::MAX, f32::MIN], |[lo, hi], p| {
                [lo.min(p[k]), hi.max(p[k])]
            });
            on.iter_mut()
                .for_each(|p| p[k] -= 0.5 * (ends[0] + ends[1]));
            0.5 * (ends[1] - ends[0])
        });
        (on, half)
    }
}

/// The corners around some rows of voxels, to the left, and twice the area.
fn hull(rows: &[[i32; 2]]) -> (Vec<[i32; 2]>, i32) {
    let full = (0..).zip(rows).filter(|(_, [from, to])| from < to);
    let mut all: Vec<_> = full
        .flat_map(|(y, &[from, to])| [[from, y], [from, y + 1], [to, y], [to, y + 1]])
        .collect();
    all.sort_unstable();
    all.dedup();
    let turn = |[a, b]: [i32; 2], [c, d]: [i32; 2], [e, f]: [i32; 2]| {
        (c - a) * (f - b) - (d - b) * (e - a)
    };
    let half = |points: &mut dyn Iterator<Item = [i32; 2]>| {
        let mut rim: Vec<[i32; 2]> = Vec::new();
        for p in points {
            while let [.., a, b] = rim[..] {
                if turn(a, b, p) > 0 {
                    break;
                }
                rim.pop();
            }
            rim.push(p);
        }
        rim.pop();
        rim
    };
    let mut rim = half(&mut all.iter().copied());
    rim.extend(half(&mut all.iter().rev().copied()));
    let area = (0..rim.len()).map(|i| turn([0; 2], rim[i], rim[(i + 1) % rim.len()]));
    let area = area.sum();
    (rim, area)
}

/// The sides of a block that was cut across one of its axes, or not at all.
/// Nothing if it was cut in more ways than that.
fn sides(seat: &Seat) -> Option<Vec<Side>> {
    let grid = seat.grid.map(i32::from);
    let count = seat.cells.count();
    let across = |k: usize| {
        let (a, b) = ((k + 1) % 3, (k + 2) % 3);
        let mut rows = vec![[i32::MAX, 0]; grid[b] as usize];
        for i in seat.cells.iter() {
            let at = seat.voxel(i);
            let [from, to] = &mut rows[usize::from(at[b])];
            *from = i32::from(at[a]).min(*from);
            *to = (i32::from(at[a]) + 1).max(*to);
        }
        let (rim, area) = hull(&rows);
        let ends = rim.iter().zip(rim.iter().cycle().skip(1));
        // Half a voxel for each step of an edge that runs aslant.
        let teeth: i32 = ends
            .map(|(p, q)| [0, 1].map(|i| (p[i] - q[i]).abs()))
            .filter(|way| way[0].min(way[1]) > 0)
            .map(|way| way[0].max(way[1]))
            .sum();
        let part = |twice: i32| 0.5 * (twice * grid[k]) as f32 / count as f32;
        (k, rim, part(area) - 1., part(teeth))
    };
    let axes = if count == seat.volume() { 2..3 } else { 0..3 };
    let (k, rim, more, teeth) = axes.map(across).min_by(|a, b| a.2.total_cmp(&b.2))?;
    if more - teeth > MORE {
        return None;
    }
    let (a, b) = ((k + 1) % 3, (k + 2) % 3);
    let place = |[x, y]: [i32; 2], z: i32| {
        let mut at = [0.; 3];
        (at[a], at[b], at[k]) = (x as f32, y as f32, z as f32);
        at
    };
    let unit = |axis: usize| std::array::from_fn(|k| f32::from(u8::from(k == axis)));
    let mut all: Vec<_> = [(0, 0), (1, grid[k])]
        .map(|(side, z)| Side {
            on: Some((k, side)),
            rim: rim.iter().map(|&p| place(p, z)).collect(),
            far: side == 1,
            ways: [unit(a), unit(b)],
        })
        .into();
    for (i, &p) in rim.iter().enumerate() {
        let q = rim[(i + 1) % rim.len()];
        let on = [(0, a), (1, b)].into_iter().find_map(|(i, axis)| {
            let side = [0, grid[axis]].iter().position(|&end| end == p[i])?;
            (p[i] == q[i]).then_some((axis, side as u8))
        });
        let cell = seat.cell();
        let way: V3 = std::array::from_fn(|k| (place(q, 0)[k] - place(p, 0)[k]) * cell[k]);
        all.push(Side {
            on,
            rim: vec![
                place(p, 0),
                place(p, grid[k]),
                place(q, grid[k]),
                place(q, 0),
            ],
            far: false,
            ways: [unit(k), norm(way)],
        });
    }
    Some(all)
}

impl Skin {
    /// What was built of a dressed piece, without the sides that something `buries`.
    /// Whether that could be done.
    pub(in super::super) fn outline(
        &mut self,
        plan: &Plan,
        piece: &Piece,
        distant: bool,
        near: &[u16],
        buries: impl Fn(usize, u8) -> bool,
    ) -> bool {
        let seat = piece.seat(plan);
        if seat.form != Form::Block || piece.cells != seat.cells {
            return false;
        }
        let Some(sides) = sides(seat) else {
            return false;
        };
        let dress = Dress::of(plan, piece, distant, near);
        // What is thin all around is not left out.
        let bar = f32::from(seat.size[dress.order[1]]) * 1e-3 < 2. * THIN_AFAR;
        let thin = if distant && !bar { THIN_AFAR } else { THIN };
        // Of what covers a roof one does not see the lower side, and from afar
        // the upper one and the edge that shows its rows.
        let covers = matches!(
            seat.material,
            Material::Slate | Material::Tile | Material::Shingle
        );
        let (first, from) = (self.positions.len() / 3, self.indices.len());
        for side in sides {
            let (_, half) = side.plane(seat.cell());
            let narrow = half[0].min(half[1]) < 0.5 * thin;
            let up = side.on.map(|(axis, end)| {
                let mut out = [0.; 3];
                out[axis] = 2. * f32::from(end) - 1.;
                (axis == dress.order[2], turned(dress.frame.turn, out)[2])
            });
            let shown = match up {
                Some((true, up)) if covers => up > 0.,
                Some((false, up)) if covers && distant => up < -0.1,
                None if covers => !distant,
                _ => !narrow,
            };
            if !shown || side.on.is_some_and(|(axis, end)| buries(axis, end)) {
                continue;
            }
            let middle = std::array::from_fn(|k| {
                side.rim.iter().map(|p| p[k]).sum::<f32>() / side.rim.len() as f32
            });
            let inside = side
                .on
                .is_some_and(|on| within(plan, &dress, seat.point(middle), on));
            let corner = |&at: &V3| {
                let axis = side.on.map(|on| on.0);
                dress.corner(self, inside, axis, (at, dress.point(at)), 0.)
            };
            let corners: Vec<_> = side.rim.iter().map(corner).collect();
            self.fan(&corners, side.far);
        }
        self.smooth(first, from);
        true
    }

    /// The same of a rough one among the stones around it. Its corners carry where
    /// they are on the side from its middle, and half of what that measures and the
    /// kind as numbers below 0.
    pub(in super::super) fn slab(
        &mut self,
        plan: &Plan,
        piece: &Piece,
        around: Option<&Grid>,
    ) -> bool {
        let seat = piece.seat(plan);
        if piece.cells != seat.cells {
            return false;
        }
        let Some(sides) = sides(seat) else {
            return false;
        };
        let [lo, size] = spans(seat);
        let own = Look::of(plan, piece);
        let look = Look {
            cut: &FLAT,
            shift: [0.; 3],
            kind: -1. - own.kind,
            ..own
        };
        let alone;
        let cells = match around.filter(|_| seat.material != Material::Oak) {
            Some(around) => around,
            None => {
                alone = Grid::of(plan, &[piece]);
                &alone
            }
        };
        let hidden = |(axis, end): (usize, u8)| {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            (0..size[a] * size[b]).all(|i| {
                let mut next = lo;
                next[axis] += if end == 1 { size[axis] } else { -1 };
                next[a] += i % size[a];
                next[b] += i / size[a];
                cells.at(next) == FULL
            })
        };
        let (first, from) = (self.positions.len() / 3, self.indices.len());
        for side in sides.iter().filter(|s| !s.on.is_some_and(hidden)) {
            let (on, half) = side.plane([CELL; 3]);
            let mut corners = Vec::with_capacity(on.len());
            for (at, on) in side.rim.iter().zip(on) {
                let at = std::array::from_fn(|k| lo[k] + at[k] as i32);
                let number = self.corner(plan.frame(piece), at, cells, &look);
                self.uv2[2 * number as usize..].copy_from_slice(&on);
                let color = &mut self.colors[4 * number as usize..];
                (color[1], color[3]) = (-half[0], -half[1]);
                corners.push(number);
            }
            self.fan(&corners, side.far);
        }
        self.smooth(first, from);
        true
    }
}
