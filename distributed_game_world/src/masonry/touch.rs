//! What someone finds who feels for a wall in some direction.
use super::{turned, Form, Plan, V3};
use std::collections::HashMap;

/// Edge of the boxes that it looks for pieces in (m).
const COARSE: f32 = 0.6;
/// How far it goes at a time where a piece is bent or has holes (m).
const STEP: f32 = 0.02;

/// A plan as it was built, sorted by place.
pub struct Touch<'a> {
    pub plan: &'a Plan,
    near: Buckets,
    pieces: Vec<PieceBounds>,
    ends: [V3; 2],
    bounds: [[i32; 3]; 2],
}

struct PieceBounds {
    first: [i32; 3],
    ends: [V3; 2],
}

/// A compact building fits a direct index. Distant islands of the same
/// plan may be far apart, so never allocate their whole bounding volume.
enum Buckets {
    Grid {
        low: [i32; 3],
        stride: [usize; 2],
        seats: Vec<Vec<u16>>,
    },
    Sparse(HashMap<[i32; 3], Vec<u16>>),
}

impl Buckets {
    fn new([low, high]: [[i32; 3]; 2]) -> Self {
        let [x, y, z]: [usize; 3] =
            std::array::from_fn(|k| (low[k].abs_diff(high[k]) as usize).saturating_add(1));
        let n = x.saturating_mul(y).saturating_mul(z);
        // At most 1.5 MiB of bucket headers on wasm32.
        if n <= 128 * 1024 {
            Self::Grid {
                low,
                stride: [y * z, z],
                seats: vec![Vec::new(); n],
            }
        } else {
            Self::Sparse(HashMap::new())
        }
    }

    fn index(at: [i32; 3], low: [i32; 3], stride: [usize; 2]) -> usize {
        (at[0] - low[0]) as usize * stride[0]
            + (at[1] - low[1]) as usize * stride[1]
            + (at[2] - low[2]) as usize
    }

    fn insert(&mut self, at: [i32; 3], seat: u16) {
        match self {
            Self::Grid { low, stride, seats } => seats[Self::index(at, *low, *stride)].push(seat),
            Self::Sparse(s) => s.entry(at).or_default().push(seat),
        }
    }

    fn get(&self, at: [i32; 3]) -> &[u16] {
        match self {
            Self::Grid { low, stride, seats } => &seats[Self::index(at, *low, *stride)],
            Self::Sparse(s) => s.get(&at).map(Vec::as_slice).unwrap_or_default(),
        }
    }
}

/// The first of a piece that is met.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    pub at: V3,
    /// Out of its face there.
    pub out: V3,
    pub seat: u16,
    /// Which of its voxels.
    pub cell: u8,
}

impl<'a> Touch<'a> {
    pub fn new(plan: &'a Plan) -> Self {
        let mut pieces = Vec::with_capacity(plan.seats.len());
        let mut ends = [[f32::MAX; 3], [f32::MIN; 3]];
        for seat in &plan.seats {
            let [lo, hi] = plan.box_of(seat);
            for k in 0..3 {
                ends[0][k] = ends[0][k].min(lo[k]);
                ends[1][k] = ends[1][k].max(hi[k]);
            }
            pieces.push(PieceBounds {
                first: lo.map(coarse),
                ends: [lo, hi],
            });
        }
        let bounds = ends.map(|p| p.map(coarse));
        let mut near = Buckets::new(bounds);
        for (i, piece) in pieces.iter().enumerate() {
            let lo = piece.first;
            let hi = piece.ends[1].map(coarse);
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        near.insert([x, y, z], i as u16);
                    }
                }
            }
        }
        Self {
            plan,
            near,
            pieces,
            ends,
            bounds,
        }
    }

    /// Its lowest and highest ends.
    pub fn ends(&self) -> [V3; 2] {
        self.ends
    }

    /// The first thing on the way from a point, no further than `far`.
    pub fn meet(&self, from: V3, way: V3, far: f32) -> Option<Hold> {
        let end: V3 = std::array::from_fn(|k| from[k] + far * way[k]);
        // The buckets can also contain stones beside the ray. Reject
        // those before transforming the ray into the stone's frame.
        // Leave a millimetre for rounding at turned faces.
        let low: V3 = std::array::from_fn(|k| from[k].min(end[k]) - 1e-3);
        let high: V3 = std::array::from_fn(|k| from[k].max(end[k]) + 1e-3);
        let lo: [i32; 3] =
            std::array::from_fn(|k| coarse(from[k].min(end[k])).max(self.bounds[0][k]));
        let hi: [i32; 3] =
            std::array::from_fn(|k| coarse(from[k].max(end[k])).min(self.bounds[1][k]));
        if (0..3).any(|k| lo[k] > hi[k]) {
            return None;
        }
        let mut best: Option<(f32, Hold)> = None;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    for &seat in self.near.get([x, y, z]) {
                        // A seat fills a rectangular range of buckets. Its
                        // first overlap with the query is the componentwise
                        // maximum of their lower corners. Test it there once,
                        // preserving the visit order even for equal hits.
                        let PieceBounds {
                            first,
                            ends: [base, top],
                        } = self.pieces[usize::from(seat)];
                        if x != lo[0].max(first[0])
                            || y != lo[1].max(first[1])
                            || z != lo[2].max(first[2])
                        {
                            continue;
                        }
                        if (0..3).any(|k| low[k] > top[k] || high[k] < base[k]) {
                            continue;
                        }
                        let far = best.map_or(far, |b| b.0);
                        best = self.enter(seat, from, way, far).or(best);
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// How far it is to a piece, if that is closer than `far`.
    fn enter(&self, number: u16, from: V3, way: V3, far: f32) -> Option<(f32, Hold)> {
        let seat = &self.plan.seats[usize::from(number)];
        let frame = &self.plan.frames[usize::from(seat.frame)];
        let [x, y, z, w] = frame.turn;
        let (from, way) = (frame.find(from), turned([-x, -y, -z, w], way));
        let [lo, hi] = seat.ends().map(|p| p.map(|v| f32::from(v) * 1e-3));
        // Where the way goes into its box and out again, and through which side.
        let (mut near, mut out, mut side) = (0_f32, far, None);
        for k in 0..3 {
            if way[k].abs() < 1e-6 {
                if !(lo[k]..hi[k]).contains(&from[k]) {
                    return None;
                }
                continue;
            }
            let [a, b] = [lo[k], hi[k]].map(|v| (v - from[k]) / way[k]);
            if a.min(b) > near {
                (near, side) = (a.min(b), Some(k));
            }
            out = out.min(a.max(b));
        }
        let at = |t: f32| -> V3 { std::array::from_fn(|k| from[k] + t * way[k]) };
        let mut t = near + 1e-3;
        let first = t;
        let hit = |t: f32| seat.find(at(t)).filter(|&i| seat.cells.has(i));
        while t < out {
            if let Some(mut cell) = hit(t) {
                // It went past its face on the last step.
                let mut before = if t > first { t - STEP } else { t };
                for _ in 0..5 {
                    let half = 0.5 * (before + t);
                    match hit(half) {
                        Some(i) => (t, cell) = (half, i),
                        None => before = half,
                    }
                }
                let mut normal = [0.; 3];
                match side {
                    Some(k) if t == first && seat.form == Form::Block => {
                        normal[k] = -way[k].signum();
                    }
                    _ => normal = seat.face(at(t), way),
                }
                return Some((
                    t,
                    Hold {
                        at: frame.place(at(t)),
                        out: turned(frame.turn, normal),
                        seat: number,
                        cell: cell as u8,
                    },
                ));
            }
            t += STEP;
        }
        None
    }
}

fn coarse(v: f32) -> i32 {
    (v / COARSE).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::super::{Building, Frame};
    use super::*;

    #[test]
    fn compact_and_sparse_buckets_find_the_same_first_contact_as_testing_every_stone() {
        let (s, c) = 0.37_f32.sin_cos();
        let frame = Frame {
            at: [-6.4, -3.2, 1.2],
            turn: [0., 0., s, c],
        };
        let mut plan = Building::Wall.plan(3, frame);
        let empty = Plan::new(frame);
        assert_eq!(Touch::new(&empty).meet([0.; 3], [1., 0., 0.], 40.), None);
        for sparse in [false, true] {
            if sparse {
                plan.join(Building::Wall.plan(2, Frame::level([300., 300., 0.])));
            }
            let touch = Touch::new(&plan);
            assert_eq!(matches!(touch.near, Buckets::Sparse(_)), sparse);
            let mut hits = 0;
            for k in 0..48 {
                let x = Building::Wall.size()[0] * (k as f32 + 0.5) / 48.;
                let from = frame.place([x, -2., 1.05]);
                let way = turned(frame.turn, [0., 1., 0.]);
                for far in [0.2, 4.] {
                    let expected = (0..plan.seats.len())
                        .filter_map(|seat| touch.enter(seat as u16, from, way, far))
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, hold)| hold);
                    assert_eq!(touch.meet(from, way, far), expected);
                    hits += usize::from(expected.is_some());
                }
            }
            assert!(hits > 0);
        }
    }

    #[test]
    fn a_hand_finds_the_outside_of_every_wall() {
        for what in Building::ALL {
            let plan = what.plan(3, Frame::level([0.; 3]));
            let touch = Touch::new(&plan);
            let [long, deep] = what.size();
            let mut found = 0;
            for i in 0..200 {
                let x = long * (i as f32 + 0.5) / 200.;
                let z = 1.05 + 0.4 * (i % 3) as f32;
                let Some(hold) = touch.meet([x, -1., z], [0., 1., 0.], deep + 1.) else {
                    continue;
                };
                found += 1;
                assert!(hold.out[1] < 0.3, "{what:?} {hold:?}");
                let long: f32 = hold.out.iter().map(|v| v * v).sum();
                assert!((long - 1.).abs() < 1e-3, "{what:?} {hold:?}");
                // A little further on there is that piece.
                let seat = &plan.seats[usize::from(hold.seat)];
                let frame = &plan.frames[usize::from(seat.frame)];
                assert_eq!(seat.find(frame.find(hold.at)), Some(usize::from(hold.cell)));
            }
            assert!(found > 40, "{what:?} {found}");
        }
    }
}
