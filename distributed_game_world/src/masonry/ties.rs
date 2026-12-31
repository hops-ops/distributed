//! What holds on where a piece broke. Concrete cracks, but the bars that were
//! cast into it only bend, and a rolled beam folds. Neither carries anything
//! there but a pull, so to the search for the balance the parts are apart: a tie
//! only keeps them from falling far from each other.
//!
//! Nobody has to remember ties. They follow from what is left of a piece.
use super::{Breaks, Material, Piece, Plan, Seat, V3};

/// How much of a bar may be bare between two parts that it holds (m).
const BARE: f32 = 0.6;
/// What is cut from a bar in a column or a beam, and in a slab (m²).
const BAR: f32 = 2e-4;
const MESH: f32 = 0.8e-4;

/// Steel that runs through a piece from one end to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rod {
    /// Along this axis of the lattice.
    pub along: usize,
    /// Which voxels it runs through, but for that axis.
    pub at: [u8; 3],
    /// Its cross section (m²).
    pub area: f32,
}

/// Two parts of one piece that steel holds together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tie {
    /// Their places among the parts.
    pub of: [usize; 2],
    /// The middle of what is between them, as it was built.
    pub at: V3,
    /// How much steel that is (m²).
    pub area: f32,
}

impl Seat {
    /// The steel in it. A slab has a mesh, a column and a beam have bars near their
    /// edges, and a rolled member is steel everywhere.
    pub fn rods(&self) -> Vec<Rod> {
        let cast = match (self.material, self.material.traits().breaks) {
            (Material::Reinforced, _) => true,
            (_, Breaks::Folds) => false,
            _ => return Vec::new(),
        };
        let long = self.long();
        let ways = (0..3).filter(|&k| k == long || self.is_board() && self.grid[k] > 1);
        let mut out = Vec::new();
        for along in ways {
            let [a, b] = [(along + 1) % 3, (along + 2) % 3];
            let cell = self.cell();
            for i in 0..self.grid[a] {
                for j in 0..self.grid[b] {
                    let edge = |k: usize, v: u8| v == 0 || v + 1 == self.grid[k];
                    let area = match (cast, self.is_board()) {
                        (false, _) => cell[a] * cell[b] * self.form.fills(),
                        (_, true) => MESH,
                        _ if edge(a, i) && edge(b, j) => BAR,
                        _ => continue,
                    };
                    let mut at = [0; 3];
                    (at[a], at[b]) = (i, j);
                    out.push(Rod { along, at, area });
                }
            }
        }
        out
    }

    /// How far apart the two ends of a tie can get (m): bars bend until what they
    /// are in hangs from them, and a fold hardly gives.
    pub fn slack(&self) -> f32 {
        if self.material == Material::Reinforced {
            let thin = self.size.iter().min().map_or(0., |&v| 1e-3 * f32::from(v));
            0.03 + 0.3 * thin
        } else {
            0.02
        }
    }
}

/// What holds these parts of one piece together, each two of them at most once.
pub fn ties(plan: &Plan, parts: &[Piece]) -> Vec<Tie> {
    let mut out: Vec<(Tie, f32)> = Vec::new();
    let Some(first) = parts.first() else {
        return Vec::new();
    };
    let seat = first.seat(plan);
    for rod in seat.rods() {
        let Rod { along, at, area } = rod;
        let bare = if seat.material == Material::Reinforced {
            BARE / seat.cell()[along]
        } else {
            0.
        };
        // The last part that it came through, and where it left that.
        let mut last: Option<(usize, u8)> = None;
        for v in 0..seat.grid[along] {
            let mut voxel = at;
            voxel[along] = v;
            let i = seat.index(voxel);
            let Some(part) = parts.iter().position(|p| p.cells.has(i)) else {
                continue;
            };
            let from = last.replace((part, v));
            let Some((other, end)) = from.filter(|&(p, _)| p != part) else {
                continue;
            };
            if f32::from(v - end - 1) > bare {
                continue;
            }
            let mut on = voxel.map(|v| f32::from(v) + 0.5);
            on[along] = 0.5 * f32::from(v + end + 1);
            let on = plan.frame(first).place(seat.point(on));
            let of = [part.min(other), part.max(other)];
            let place = out.iter().position(|(t, _)| t.of == of);
            let place = place.unwrap_or_else(|| {
                let (at, area) = ([0.; 3], 0.);
                out.push((Tie { of, at, area }, 0.));
                out.len() - 1
            });
            let (tie, count) = &mut out[place];
            *count += 1.;
            tie.area += area;
            for (sum, v) in tie.at.iter_mut().zip(on) {
                *sum += (v - *sum) / *count;
            }
        }
    }
    out.into_iter().map(|(tie, _)| tie).collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Blow, Cluster, Form, Frame};
    use super::*;

    fn plan(size: [i16; 3], material: Material) -> Plan {
        let mut plan = Plan::new(Frame::level([0.; 3]));
        plan.seats.push(Seat::new([0; 3], size, material));
        plan
    }

    /// What is left after all voxels are gone that are `out`.
    fn without(plan: &Plan, out: impl Fn([u8; 3]) -> bool) -> Vec<Piece> {
        let mut piece = plan.whole(0);
        let seat = &plan.seats[0];
        for i in 0..seat.volume() {
            if out(seat.voxel(i)) {
                piece.cells.take(i);
            }
        }
        super::super::strike::parts(seat, 0, &[piece.cells])
    }

    #[test]
    fn bars_hold_a_column_that_is_shot_through() {
        let all = plan([300, 300, 2400], Material::Reinforced);
        assert_eq!(all.seats[0].grid, [3, 3, 24]);
        assert_eq!(all.seats[0].rods().len(), 4);
        assert!(ties(&all, &without(&all, |_| false)).is_empty());
        let parts = without(&all, |v| (10..13).contains(&v[2]));
        let [tie] = ties(&all, &parts)[..] else {
            panic!("one tie holds two parts");
        };
        assert!((tie.area - 4. * BAR).abs() < 1e-9);
        let off = [0.15, 0.15, 1.15];
        assert!((0..3).all(|k| (tie.at[k] - off[k]).abs() < 1e-4), "{tie:?}");
        // With a corner gone two of them hold less, and none reaches so far.
        let parts = without(&all, |v| v[2] == 10 || v[2] > 10 && v[0] == 0);
        assert!((ties(&all, &parts)[0].area - 2. * BAR).abs() < 1e-9);
        let parts = without(&all, |v| (8..16).contains(&v[2]));
        assert_eq!(parts.len(), 2);
        assert!(ties(&all, &parts).is_empty());
        // Brick has none.
        let all = plan([300, 300, 2400], Material::Concrete);
        let parts = without(&all, |v| v[2] == 10);
        assert!(parts.len() == 2 && ties(&all, &parts).is_empty());
    }

    #[test]
    fn a_slab_has_a_mesh_and_a_beam_folds() {
        let all = plan([1200, 2400, 120], Material::Reinforced);
        let [x, y, _] = all.seats[0].grid;
        assert_eq!(all.seats[0].rods().len(), usize::from(x) + usize::from(y));
        // Three parts around a crack like a T.
        let parts = without(&all, |v| v[1] == 9 || v[1] > 9 && v[0] == 5);
        assert_eq!(parts.len(), 3);
        assert_eq!(ties(&all, &parts).len(), 3);

        static ANGLE: [[f32; 3]; 4] = [[0., 0., 1.], [0.1, 0., 1.], [0.1, 0., 0.1], [1., 0., 0.1]];
        let mut all = plan([50, 50, 2400], Material::Steel);
        all.seats[0].form = Form::Rolled(&ANGLE);
        assert_eq!(all.seats[0].grid, [1, 1, 20]);
        let whole = all.whole(0);
        // 480 mm² of steel, 3.8 kg to the metre.
        assert!((all.seats[0].rods()[0].area - 4.75e-4).abs() < 1e-6);
        assert!(
            (whole.mass(&all) / 2.4 - 3.7).abs() < 0.1,
            "{}",
            whole.mass(&all)
        );
        // It folds where it is bent too far, and is not held where it was cut.
        let mut beam = Cluster::of(&all, vec![whole], Default::default());
        beam.snap(&all, &[(0, 1.2)]);
        assert_eq!(beam.pieces.len(), 2);
        let tie = ties(&all, &beam.pieces);
        assert!(
            tie.len() == 1 && (tie[0].at[2] - 1.2).abs() < 0.13,
            "{tie:?}"
        );
        assert!(ties(&all, &without(&all, |v| v[2] == 9)).is_empty());
    }

    #[test]
    fn a_shot_goes_through_an_angle_and_not_through_a_joist() {
        static JOIST: [[f32; 3]; 6] = [
            [0., 0., 1.],
            [0.045, 0., 1.],
            [0.045, 0.47, 0.53],
            [0.955, 0.47, 0.53],
            [0.955, 0., 1.],
            [1., 0., 1.],
        ];
        static ANGLE: [[f32; 3]; 4] = [[0., 0., 1.], [0.1, 0., 1.], [0.1, 0., 0.1], [1., 0., 0.1]];
        let cuts = |size: [i16; 3], section| {
            let mut all = plan(size, Material::Steel);
            all.seats[0].form = Form::Rolled(section);
            let hits = |key| {
                let mut one = Cluster::of(&all, vec![all.whole(0)], Default::default());
                let at = [0.02, 0.02, 1.2];
                one.strike(&all, 0, Blow { at, work: 60. }, key);
                one.pieces.len() > 1
            };
            (0..100).filter(|&key| hits(key)).count()
        };
        let (angle, joist) = (cuts([50, 50, 2400], &ANGLE), cuts([100, 200, 2400], &JOIST));
        println!("cut {angle} and {joist} of 100");
        assert!((20..90).contains(&angle) && joist == 0);
    }
}
