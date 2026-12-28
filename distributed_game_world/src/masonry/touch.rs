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
    near: HashMap<[i32; 3], Vec<u16>>,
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
        let mut near: HashMap<_, Vec<u16>> = HashMap::new();
        for (i, seat) in plan.seats.iter().enumerate() {
            let [lo, hi] = plan.box_of(seat).map(|p| p.map(coarse));
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        near.entry([x, y, z]).or_default().push(i as u16);
                    }
                }
            }
        }
        Self { plan, near }
    }

    /// Its lowest and highest ends.
    pub fn ends(&self) -> [V3; 2] {
        let boxes = self.plan.seats.iter().map(|s| self.plan.box_of(s));
        boxes.fold([[f32::MAX; 3], [f32::MIN; 3]], |[a, b], [c, d]| {
            let end =
                |a: V3, c: V3, of: fn(f32, f32) -> f32| std::array::from_fn(|k| of(a[k], c[k]));
            [end(a, c, f32::min), end(b, d, f32::max)]
        })
    }

    /// The first thing on the way from a point, no further than `far`.
    pub fn meet(&self, from: V3, way: V3, far: f32) -> Option<Hold> {
        let end: V3 = std::array::from_fn(|k| from[k] + far * way[k]);
        let [lo, hi]: [[i32; 3]; 2] = [f32::min, f32::max]
            .map(|of: fn(f32, f32) -> f32| std::array::from_fn(|k| coarse(of(from[k], end[k]))));
        let mut tried = Vec::new();
        let mut best: Option<(f32, Hold)> = None;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    for &seat in self.near.get(&[x, y, z]).into_iter().flatten() {
                        if tried.contains(&seat) {
                            continue;
                        }
                        tried.push(seat);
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
        while t < out {
            if let Some(cell) = seat.find(at(t)).filter(|&i| seat.cells.has(i)) {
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
