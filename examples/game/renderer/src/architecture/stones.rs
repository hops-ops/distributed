//! The skin of stones that a wall is built of. Each stone is one smooth surface
//! around its voxels, never their faces: corners go round, courses waver, and
//! what broke off leaves a rough face. Mortar is a second skin around all of
//! them, set back into the joints.
use distributed_game_world::masonry::{turned, Loose, Material, Piece, Plan, V3};
use game_sim::grid::hash32;

/// What a surface is of, in `Skin::uv1`.
const MORTAR: f32 = 2.;
fn kind(material: Material) -> f32 {
    match material {
        Material::Granite => 0.,
        Material::Sandstone => 1.,
    }
}

/// How far a face stands back from its cells, and by how much more its edges
/// do (m).
struct Cut {
    face: f32,
    edge: f32,
    /// Edges that broke, and how far a broken face strays.
    torn: f32,
    rough: f32,
}
const STONE: Cut = Cut {
    face: 0.002,
    edge: 0.020,
    torn: 0.052,
    rough: 0.013,
};
/// It shows only where two stones leave a gap.
const FILL: Cut = Cut {
    face: 0.015,
    edge: 0.030,
    torn: 0.052,
    rough: 0.004,
};

/// A surface in a room's frame, x, up, y.
#[derive(Clone, Default)]
pub(crate) struct Skin {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// Where it was built, for its pattern: x and up, then y and the kind.
    pub uv: Vec<f32>,
    pub uv1: Vec<f32>,
    /// A number of the stone, how near an edge it is, how much its built face
    /// looks up, and how fresh it broke.
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
}

fn unit(key: u32) -> f32 {
    (hash32(key) >> 8) as f32 / 16_777_216.
}

fn cell_key([x, y, z]: [i32; 3], k: u32) -> u32 {
    (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca77)
        ^ (z as u32).wrapping_mul(0xc2b2_ae3d)
        ^ k.wrapping_mul(0x27d4_eb2f)
}

/// Smooth wandering between -1 and 1 over a few cells.
fn wander(p: V3, k: u32) -> f32 {
    let base = p.map(f32::floor);
    let f: V3 = std::array::from_fn(|a| {
        let t = p[a] - base[a];
        t * t * (3. - 2. * t)
    });
    let mut sum = 0.;
    for corner in 0..8 {
        let at: [i32; 3] = std::array::from_fn(|a| base[a] as i32 + (corner >> a & 1));
        let weight: f32 = (0..3)
            .map(|a| {
                if corner >> a & 1 == 1 {
                    f[a]
                } else {
                    1. - f[a]
                }
            })
            .product();
        sum += weight * (2. * unit(cell_key(at, k)) - 1.);
    }
    sum
}

/// Where a corner of the lattice went when the masons laid their courses by
/// eye. It moves whole joints, so stones still fit.
fn laid(plan: &Plan, corner: [i32; 3]) -> V3 {
    let at = plan.corner(corner.map(|v| v as i16));
    let p = corner.map(|v| v as f32);
    let slow = [p[0] / 9., p[1] / 9., p[2] / 7.];
    let quick = p.map(|v| v / 3.1);
    let reach = [0.026, 0.020, 0.024];
    std::array::from_fn(|a| {
        // The foot of a wall stays in the ground, its courses stay level.
        at[a] + reach[a] * (0.62 * wander(slow, a as u32) + 0.38 * wander(quick, 3 + a as u32))
    })
}

impl Skin {
    /// Put a surface around the cells that `solid` finds between two corners.
    /// `broke` tells whether a face toward an empty cell is a broken one.
    #[allow(clippy::too_many_arguments)]
    fn wrap(
        &mut self,
        plan: &Plan,
        [lo, hi]: [[i32; 3]; 2],
        solid: impl Fn([i32; 3]) -> bool,
        broke: impl Fn([i32; 3]) -> bool,
        cut: &Cut,
        (kind, tone, shift): (f32, f32, V3),
        shown: impl Fn([i32; 3]) -> bool,
    ) {
        let size: [usize; 3] = std::array::from_fn(|k| (hi[k] - lo[k] + 1) as usize);
        let mut vertices = vec![u32::MAX; size.iter().product()];
        let first = self.positions.len() / 3;
        let mut sums: Vec<V3> = Vec::new();
        let from = self.indices.len();
        for z in lo[2]..hi[2] {
            for y in lo[1]..hi[1] {
                for x in lo[0]..hi[0] {
                    let cell = [x, y, z];
                    if !solid(cell) || !shown(cell) {
                        continue;
                    }
                    for axis in 0..3 {
                        for side in [0, 1] {
                            let mut next = cell;
                            next[axis] += 2 * side - 1;
                            if solid(next) {
                                continue;
                            }
                            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                            let mut corners = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[i, j]| {
                                let mut c = cell;
                                c[axis] += side;
                                c[a] += i;
                                c[b] += j;
                                let place = (0..3)
                                    .rev()
                                    .fold(0, |sum, k| sum * size[k] + (c[k] - lo[k]) as usize);
                                if vertices[place] == u32::MAX {
                                    vertices[place] = (first + sums.len()) as u32;
                                    sums.push([0.; 3]);
                                    self.corner(plan, c, &solid, &broke, cut, (kind, tone, shift));
                                }
                                vertices[place]
                            });
                            // Seen from outside it turns left in x, up, y, which
                            // swaps two axes of the lattice.
                            if side == 1 {
                                corners.reverse();
                            }
                            let [p, q, r, s] = corners;
                            self.indices.extend([p, q, r, p, r, s]);
                        }
                    }
                }
            }
        }
        let at = |i: u32| -> V3 {
            let i = 3 * i as usize;
            [
                self.positions[i],
                self.positions[i + 1],
                self.positions[i + 2],
            ]
        };
        for &[a, b, c] in self.indices[from..].as_chunks::<3>().0 {
            let [p, q, r] = [a, b, c].map(at);
            let u: V3 = std::array::from_fn(|k| q[k] - p[k]);
            let v: V3 = std::array::from_fn(|k| r[k] - p[k]);
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for i in [a, b, c] {
                for (sum, n) in sums[i as usize - first].iter_mut().zip(n) {
                    *sum += n;
                }
            }
        }
        for (i, sum) in sums.into_iter().enumerate() {
            let far = sum.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
            self.normals.extend(sum.map(|v| v / far));
            self.colors[4 * (first + i) + 2] = (sum[1] / far).max(0.);
        }
    }

    fn corner(
        &mut self,
        plan: &Plan,
        corner: [i32; 3],
        solid: impl Fn([i32; 3]) -> bool,
        broke: impl Fn([i32; 3]) -> bool,
        cut: &Cut,
        (kind, tone, shift): (f32, f32, V3),
    ) {
        let mut inside = 0;
        let mut torn = 0;
        let mut out = [0; 3];
        for i in 0..8 {
            let side: [i32; 3] = std::array::from_fn(|k| i >> k & 1);
            let cell = std::array::from_fn(|k| corner[k] + side[k] - 1);
            let full = solid(cell);
            inside += i32::from(full);
            torn += i32::from(!full && broke(cell));
            for k in 0..3 {
                let way = 2 * side[k] - 1;
                out[k] += if full { -way } else { way };
            }
        }
        // Above 0 where the surface bends away, below 0 in a nook.
        let bend = (4 - inside) as f32 / 4.;
        let fresh = torn as f32 / (8 - inside).max(1) as f32;
        let edge = if torn > 0 { cut.torn } else { cut.edge };
        let back = cut.face + edge * bend;
        let mut at = laid(plan, corner);
        for k in 0..3 {
            let stray = 2. * unit(cell_key(corner, 11 + k as u32)) - 1.;
            at[k] += shift[k] - f32::from(out[k].signum() as i8) * back + cut.rough * fresh * stray;
        }
        self.positions.extend([at[0], at[2], at[1]]);
        self.uv.extend([at[0], at[2]]);
        self.uv1.extend([at[1], kind]);
        self.colors.extend([tone, bend.abs().min(1.), 0., fresh]);
    }

    /// A single stone, or what is left of it.
    fn stone(&mut self, plan: &Plan, piece: &Piece) {
        let seat = &plan.seats[usize::from(piece.seat)];
        let at = seat.at.map(i32::from);
        let size = seat.size.map(i32::from);
        let inside = |cell: [i32; 3]| {
            let d: [i32; 3] = std::array::from_fn(|k| cell[k] - at[k]);
            (0..3).all(|k| (0..size[k]).contains(&d[k])).then_some(d)
        };
        let solid = |cell| {
            inside(cell).is_some_and(|[x, y, z]| {
                piece.cells.has((x + size[0] * (y + size[1] * z)) as usize)
            })
        };
        let key = hash32(u32::from(piece.seat) ^ 0x51ed_270b);
        // No two stones are set equally deep.
        let shift = [0., 0.016 * (unit(key ^ 1) - 0.5), 0.];
        let hi = std::array::from_fn(|k| at[k] + size[k]);
        let look = (kind(seat.material), unit(key), shift);
        self.wrap(
            plan,
            [at, hi],
            solid,
            |c| inside(c).is_some(),
            &STONE,
            look,
            |_| true,
        );
    }

    /// The mortar around pieces, where `shown` finds a cell.
    fn mortar(&mut self, plan: &Plan, pieces: &[Piece], shown: impl Fn([i32; 3]) -> bool) {
        let (mut lo, mut hi) = ([i32::MAX; 3], [i32::MIN; 3]);
        for piece in pieces {
            let seat = &plan.seats[usize::from(piece.seat)];
            for k in 0..3 {
                lo[k] = lo[k].min(i32::from(seat.at[k]));
                hi[k] = hi[k].max(i32::from(seat.at[k]) + i32::from(seat.size[k]));
            }
        }
        if pieces.is_empty() {
            return;
        }
        let size: [i32; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
        let place = |c: [i32; 3]| {
            let d: [i32; 3] = std::array::from_fn(|k| c[k] - lo[k]);
            (0..3)
                .all(|k| (0..size[k]).contains(&d[k]))
                .then(|| (d[0] + size[0] * (d[1] + size[1] * d[2])) as usize)
        };
        let mut full = vec![false; size.iter().product::<i32>() as usize];
        for piece in pieces {
            let seat = &plan.seats[usize::from(piece.seat)];
            for i in piece.cells.iter() {
                let v = seat.voxel(i);
                let cell = std::array::from_fn(|k| i32::from(seat.at[k]) + i32::from(v[k]));
                if let Some(at) = place(cell) {
                    full[at] = true;
                }
            }
        }
        let solid = |c| place(c).is_some_and(|i| full[i]);
        self.wrap(
            plan,
            [lo, hi],
            solid,
            |_| false,
            &FILL,
            (MORTAR, 0.5, [0.; 3]),
            shown,
        );
    }

    /// Pieces that hold together, where they were built.
    pub fn cluster(plan: &Plan, pieces: &[Piece]) -> Self {
        let mut skin = Self::default();
        for piece in pieces {
            skin.stone(plan, piece);
        }
        if pieces.len() > 1 {
            skin.mortar(plan, pieces, |_| true);
        }
        skin
    }

    /// The part of a standing wall whose stones begin between two places along
    /// it. All parts together are the wall.
    pub fn part(plan: &Plan, pieces: &[Piece], along: std::ops::Range<i32>) -> Self {
        let mut skin = Self::default();
        let begins = |p: &Piece| i32::from(plan.seats[usize::from(p.seat)].at[0]);
        for piece in pieces.iter().filter(|p| along.contains(&begins(p))) {
            skin.stone(plan, piece);
        }
        // Mortar needs the stones next to it as well.
        let near = along.start - 12..along.end + 1;
        let close: Vec<Piece> = pieces
            .iter()
            .filter(|p| near.contains(&begins(p)))
            .copied()
            .collect();
        skin.mortar(plan, &close, |c| along.contains(&c[0]));
        skin
    }

    /// Add another one.
    pub fn join(&mut self, other: &Self) {
        let first = (self.positions.len() / 3) as u32;
        self.positions.extend(&other.positions);
        self.normals.extend(&other.normals);
        self.uv.extend(&other.uv);
        self.uv1.extend(&other.uv1);
        self.colors.extend(&other.colors);
        self.indices.extend(other.indices.iter().map(|i| i + first));
    }
}

/// How to place a shape that was built around `center` and lies elsewhere now:
/// it turns about its middle. What is drawn swaps two axes, and so turns the
/// other way.
pub fn pose(center: V3, lies: &Loose) -> (V3, [f32; 4]) {
    let off = turned(lies.turn, center);
    let [x, y, up]: V3 = std::array::from_fn(|k| lies.at[k] - off[k]);
    let [i, j, k, w] = lies.turn;
    ([x, up, y], [-i, -k, -j, w])
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::masonry::{center, wall::wall, Cells, CELL};
    use std::collections::HashMap;

    fn plan() -> Plan {
        wall(4, [-60, -4], [120, 41], -0.2)
    }

    /// The volume that a closed surface holds, which is negative if it is
    /// inside out.
    fn volume(skin: &Skin) -> f32 {
        let p = skin.positions.as_chunks::<3>().0;
        let six: f32 = skin
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| p[i as usize]);
                a[0] * (b[1] * c[2] - b[2] * c[1])
                    + a[1] * (b[2] * c[0] - b[0] * c[2])
                    + a[2] * (b[0] * c[1] - b[1] * c[0])
            })
            .sum();
        six / 6.
    }

    #[test]
    fn a_stone_is_closed_and_fills_its_seat() {
        let plan = plan();
        for seat in 0..plan.seats.len() as u16 {
            let piece = plan.whole(seat);
            let skin = Skin::cluster(&plan, &[piece]);
            let mut edges = HashMap::new();
            for t in skin.indices.as_chunks::<3>().0 {
                for k in 0..3 {
                    *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
                }
            }
            assert!(edges
                .iter()
                .all(|(&(a, b), &n)| n == 1 && edges.contains_key(&(b, a))));
            let full = piece.cells.count() as f32 * CELL.powi(3);
            let share = volume(&skin) / full;
            assert!((0.72..1.02).contains(&share), "{share}");
        }
    }

    #[test]
    fn a_broken_stone_shows_a_fresh_face() {
        let plan = plan();
        let seat = 40;
        let mut piece = plan.whole(seat);
        let whole = Skin::cluster(&plan, &[piece]);
        assert!(whole.colors.as_chunks::<4>().0.iter().all(|c| c[3] == 0.));
        let n = plan.seats[usize::from(seat)].volume();
        piece.cells = Cells::full(n / 2);
        let half = Skin::cluster(&plan, &[piece]);
        assert!(half.colors.as_chunks::<4>().0.iter().any(|c| c[3] > 0.9));
        assert!(volume(&half) < 0.65 * volume(&whole));
    }

    #[test]
    fn parts_make_the_whole_wall() {
        let plan = plan();
        let pieces: Vec<Piece> = plan.built().pieces;
        let all = Skin::cluster(&plan, &pieces);
        let mut parts = Skin::default();
        for x in (-60..60).step_by(20) {
            parts.join(&Skin::part(&plan, &pieces, x..x + 20));
        }
        assert_eq!(parts.indices.len(), all.indices.len());
        assert!((volume(&parts) - volume(&all)).abs() < 0.01);
        assert!(all.normals.len() == all.positions.len());
        assert!(all
            .normals
            .iter()
            .chain(&all.positions)
            .all(|v| v.is_finite()));
    }

    #[test]
    fn a_stone_is_drawn_where_it_lies() {
        let plan = plan();
        let piece = plan.whole(7);
        let skin = Skin::cluster(&plan, &[piece]);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        // A quarter turn about each axis.
        for k in 0..3 {
            let mut turn = [0., 0., 0., half];
            turn[k] = half;
            let lies = Loose {
                at: [3., 4., 5.],
                turn,
                pieces: vec![piece],
            };
            let (at, turn) = pose(center(&plan, &[piece]), &lies);
            let [lo, hi] = lies.boxes(&plan)[0];
            for &p in skin.positions.as_chunks::<3>().0 {
                let p = turned(turn, p);
                let [x, up, y]: V3 = std::array::from_fn(|k| at[k] + p[k]);
                for (k, v) in [x, y, up].into_iter().enumerate() {
                    assert!(
                        (lo[k] - 0.04..hi[k] + 0.04).contains(&v),
                        "{k} {v} {lo:?} {hi:?}"
                    );
                }
            }
        }
    }
}
