//! The bare edges of old blocks. Feet, carts and frost have rounded them off and
//! bitten pieces out of them, so that no step and no coping ends in a straight line.
use super::*;

/// How far an edge has gone back at least and at most (m), and that next to the
/// smallest side of the stone.
const BACK: [f32; 2] = [0.006, 0.045];
const PART: f32 = 0.2;
/// The same where the next stone begins. More would leave a gap between them.
const TIGHT: f32 = 0.0015;
/// About how far apart the corners of a worn edge are (m).
const STEP: f32 = 0.07;
/// A stone that is thinner still has the edges that a mason gave it (m).
const THIN: f32 = 0.06;
/// Paint of what was sawn for a house in a town.
const SAWN: [u8; 2] = [3, 9];

/// How far the two sides that meet at an edge go back from it, at each corner of
/// it: the second side of [`others`] first.
type Worn = Vec<[f32; 2]>;

/// The other two axes, in the order in which the first turns into the second.
fn others(axis: usize) -> [usize; 2] {
    [(axis + 1) % 3, (axis + 2) % 3]
}

/// Which edge runs along an axis between these ends of the [`others`].
fn number(axis: usize, [i, j]: [usize; 2]) -> usize {
    4 * axis + 2 * i + j
}

/// All ends of two axes.
const ENDS: [[usize; 2]; 4] = [[0, 0], [1, 0], [1, 1], [0, 1]];

impl Dress<'_> {
    fn is_bare(&self, axis: usize, side: usize, along: usize, end: usize) -> bool {
        let mut others = self.order.into_iter().filter(|&k| k != axis);
        let i = others.position(|k| k == along).unwrap_or(0);
        (self.bare[axis][side][i] / BARE) as usize >> end & 1 == 1
    }

    /// The worn edges of a whole block, or nothing if it has none.
    fn wear(&self, shown: &[(usize, u8)]) -> Option<[Option<Worn>; 12]> {
        let (seat, size) = (self.seat, self.seat.size.map(|v| 1e-3 * f32::from(v)));
        let least = size.into_iter().fold(f32::MAX, f32::min);
        let old = matches!(
            seat.material,
            Material::Sandstone | Material::Granite | Material::Limestone | Material::Marble
        );
        if seat.form != Form::Block || !old || least < THIN || SAWN.contains(&seat.paint) {
            return None;
        }
        let shows = |axis: usize, side: usize| shown.contains(&(axis, side as u8));
        let open = |axis: usize, ends: [usize; 2]| {
            let [a, b] = others(axis);
            let [i, j] = ends;
            shows(a, i) && shows(b, j) && self.is_bare(a, i, b, j) && self.is_bare(b, j, a, i)
        };
        let key = hash32(self.tone.to_bits() ^ 0x3b1d);
        // Some stones are softer than others.
        let soft = BACK[0] + 0.016 * unit(key);
        let most = BACK[1].min(PART * least);
        let edges = std::array::from_fn(|n| {
            let (axis, ends) = (n / 4, [n / 2 % 2, n % 2]);
            if !open(axis, ends) {
                return None;
            }
            let ([a, b], count) = (others(axis), (size[axis] / STEP).round().clamp(2., 14.));
            let corner = |i: usize| {
                let end = match i {
                    0 => Some(0),
                    i if i == count as usize => Some(1),
                    _ => None,
                };
                // Three worn edges meet there, or the next stone begins.
                let free = |end: usize| {
                    let along = |k: usize, other: usize| {
                        let mut at = [0; 3];
                        (at[axis], at[other]) = (end, if other == a { ends[0] } else { ends[1] });
                        open(k, others(k).map(|k| at[k]))
                    };
                    along(a, b) && along(b, a)
                };
                if end.is_some_and(|end| !free(end)) {
                    return [TIGHT; 2];
                }
                let roll = |k: u32| unit(hash32(key ^ (n as u32) << 8 ^ (i as u32) << 3 ^ k));
                let bite = if roll(1) > 0.75 { 0.035 * roll(2) } else { 0. };
                let back = soft * (0.6 + 0.8 * roll(3)) + bite;
                [4, 5].map(|k| (back * (0.7 + 0.6 * roll(k))).min(most))
            };
            Some((0..=count as usize).map(corner).collect())
        });
        edges.iter().any(Option::is_some).then_some(edges)
    }
}

impl Skin {
    /// A whole block with its bare edges worn. Whether it has any.
    pub(super) fn worn(&mut self, plan: &Plan, dress: &Dress, shown: &[(usize, u8)]) -> bool {
        let Some(edges) = dress.wear(shown) else {
            return false;
        };
        let grid = dress.seat.grid.map(f32::from);
        let box_ = [[0.; 3], grid].map(|at| dress.seat.point(at));
        let inward = |k: usize, end: usize, far: f32| box_[end][k] + [far, -far][end];
        let out = |axis: usize, side: usize| -> V3 {
            let mut out = [0.; 3];
            out[axis] = [-1., 1.][side];
            turned(dress.frame.turn, out)
        };
        let insides: Vec<_> = shown
            .iter()
            .map(|&(axis, side)| ((axis, side), dress.whole(plan, axis, side).0))
            .collect();
        let inside = |axis: usize, side: usize| {
            let on = insides.iter().find(|(on, _)| *on == (axis, side as u8));
            on.is_some_and(|(_, inside)| *inside)
        };
        // A corner on a side, or next to it, that looks some way.
        let put = |skin: &mut Self, (axis, side): (usize, usize), p: V3, way: V3| {
            let mut at = [0.; 3];
            at[axis] = side as f32 * grid[axis];
            let inside = inside(axis, side);
            let number = dress.corner(skin, inside, Some(axis), (at, p), 0.);
            let [x, y, up] = way;
            skin.normals.extend([x, up, y]);
            if !inside {
                skin.colors[4 * number as usize + 2] = up.max(0.);
            }
            number
        };
        // How far the rim of a side goes back at an end of an edge of it.
        let back = |edge: usize, which: usize, end: usize| {
            let worn = edges[edge].as_ref();
            worn.map_or(0., |w| w[end * (w.len() - 1)][which])
        };
        // The corner of a side at these ends of its other two axes.
        let corner = |axis: usize, side: usize, [i, j]: [usize; 2]| -> V3 {
            let [a, b] = others(axis);
            let mut p = [0.; 3];
            p[axis] = box_[side][axis];
            p[a] = inward(a, i, back(number(b, [side, i]), 1, j));
            p[b] = inward(b, j, back(number(a, [j, side]), 0, i));
            p
        };
        // The rim of one of the two sides at an edge, from one end to the other.
        let rim = |axis: usize, ends: [usize; 2], which: usize| -> Vec<V3> {
            let (on, other) = (others(axis)[which], others(axis)[1 - which]);
            let at = |end: usize| {
                let of = others(on).map(|k| if k == axis { end } else { ends[1 - which] });
                corner(on, ends[which], of)
            };
            let Some(worn) = &edges[number(axis, ends)] else {
                return vec![at(0), at(1)];
            };
            let last = worn.len() - 1;
            let along = |i: usize| {
                let mut p = [0.; 3];
                p[on] = box_[ends[which]][on];
                p[other] = inward(other, ends[1 - which], worn[i][1 - which]);
                let part = i as f32 / last as f32;
                p[axis] = box_[0][axis] + part * (box_[1][axis] - box_[0][axis]);
                p
            };
            let middle = (1..last).map(along);
            std::iter::once(at(0))
                .chain(middle)
                .chain([at(1)])
                .collect()
        };

        for &(axis, side) in shown {
            let (side, [a, b]) = (usize::from(side), others(axis));
            let mut around = Vec::new();
            for (i, &from) in ENDS.iter().enumerate() {
                // It runs along `a` first, where `b` ends.
                let mut part = if i % 2 == 0 {
                    rim(a, [from[1], side], 1)
                } else {
                    rim(b, [side, from[0]], 0)
                };
                if i > 1 {
                    part.reverse();
                }
                part.pop();
                around.extend(part);
            }
            let middle = std::array::from_fn(|k| {
                if k == axis {
                    box_[side][k]
                } else {
                    0.5 * (box_[0][k] + box_[1][k])
                }
            });
            around.push(around[0]);
            let way = out(axis, side);
            let mut numbers = vec![put(self, (axis, side), middle, way)];
            numbers.extend(around.iter().map(|&p| put(self, (axis, side), p, way)));
            self.fan(&numbers, side == 1);
        }
        for (n, _) in edges.iter().enumerate().filter(|(_, e)| e.is_some()) {
            let (axis, ends) = (n / 4, [n / 2 % 2, n % 2]);
            let sides = others(axis);
            // One pattern goes on around it: that of the side that lies flat.
            let flat = usize::from(sides[1] == 2);
            let on = (sides[flat], ends[flat]);
            let rims = [0, 1].map(|i| {
                let way = out(sides[i], ends[i]);
                let rim = rim(axis, ends, i).into_iter();
                rim.map(|p| put(self, on, p, way)).collect::<Vec<_>>()
            });
            for (p, q) in rims[0].windows(2).zip(rims[1].windows(2)) {
                self.fan(&[p[0], q[0], q[1], p[1]], ends[0] == ends[1]);
            }
        }
        // What is left between three of them.
        for at in 0..8 {
            let at = [0, 1, 2].map(|k| at >> k & 1);
            let worn = |axis: usize| edges[number(axis, others(axis).map(|k| at[k]))].is_some();
            if (0..3).all(worn) {
                let three = [0, 1, 2].map(|axis| {
                    let p = corner(axis, at[axis], others(axis).map(|k| at[k]));
                    put(self, (2, at[2]), p, out(axis, at[axis]))
                });
                self.fan(&three, at.iter().sum::<usize>() % 2 == 1);
            }
        }
        true
    }
}
