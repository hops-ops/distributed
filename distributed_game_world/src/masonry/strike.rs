//! What a blow does. Its work goes into the mortar around the place where it
//! lands and into the stone there, which chips or cracks.
use super::{roll, Cells, Cluster, Piece, Plan, Seat, CELL, V3};

/// Something that hits.
#[derive(Clone, Copy, Debug)]
pub struct Blow {
    /// Where, on the cluster as it was built.
    pub at: V3,
    /// Work that goes into breaking (J).
    pub work: f32,
}

/// Part of the work that the stone itself takes.
const INTO_STONE: f32 = 0.3;
/// Work that chips a voxel off, per unit of its toughness and of its surface.
const CHIP: f32 = 1.7;
/// How far a blow is felt in the mortar (m).
const FELT: f32 = 0.24;

/// Less than this many voxels of something is gravel.
pub(super) fn gravel(seat: &Seat) -> usize {
    (seat.volume() / 8).clamp(1, 6)
}

fn apart(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

impl Cluster {
    /// The piece that has the voxel closest to a point, no further than `far`.
    pub fn piece_at(&self, plan: &Plan, point: V3, far: f32) -> Option<usize> {
        self.pieces
            .iter()
            .enumerate()
            .filter_map(|(i, piece)| {
                let point = plan.frame(piece).find(point);
                let [lo, hi] = piece.bounds(plan);
                let out = apart(point, std::array::from_fn(|k| point[k].clamp(lo[k], hi[k])));
                if out > far {
                    return None;
                }
                // To the closest place on one of its voxels.
                let seat = piece.seat(plan);
                let half = seat.cell().map(|v| 0.5 * v);
                let near = |i| {
                    let middle = seat.middle(i);
                    let on = |k: usize| point[k].clamp(middle[k] - half[k], middle[k] + half[k]);
                    apart(point, std::array::from_fn(on))
                };
                let d = piece.cells.iter().map(near).fold(f32::MAX, f32::min);
                (d <= far + 0.5 * CELL).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Hit the piece at a place. Ask [`Cluster::shed`] afterwards what is
    /// held by nothing now.
    pub fn strike(&mut self, plan: &Plan, place: usize, blow: Blow, key: u32) {
        let share = |c: V3| (-(apart(c, blow.at) / FELT).powi(2)).exp();
        let all: f32 = self.joints.iter().map(|j| j.area * share(j.center)).sum();
        for i in (0..self.joints.len()).rev() {
            let joint = &mut self.joints[i];
            let part = joint.area * share(joint.center) / all.max(1e-9);
            joint.left -= blow.work * (1. - INTO_STONE) * part;
            if joint.left <= 0. {
                self.part(i);
            }
        }
        let piece = self.pieces[place];
        let parts = crack(plan, piece, blow, key);
        if parts != [piece] {
            self.lift(place);
            for part in parts {
                self.lay(plan, part);
            }
        }
    }

    /// Take a piece out, with its joints.
    fn lift(&mut self, place: usize) {
        self.pieces.swap_remove(place);
        let last = self.pieces.len() as u16;
        let place = place as u16;
        self.joints.retain(|j| !j.of.contains(&place));
        for joint in &mut self.joints {
            for of in &mut joint.of {
                if *of == last {
                    *of = place;
                }
            }
        }
    }
}

/// What a blow leaves of a piece.
fn crack(plan: &Plan, piece: Piece, blow: Blow, key: u32) -> Vec<Piece> {
    let seat = &plan.seats[usize::from(piece.seat)];
    let hit = plan.frame(&piece).find(blow.at);
    let work = blow.work * INTO_STONE;
    let traits = seat.material.traits();
    let (tough, grain) = (traits.toughness, traits.grain);
    // Distance with the way along the grain made longer or shorter.
    let along = |a: V3, b: V3, by: f32| {
        let mut d: V3 = std::array::from_fn(|k| a[k] - b[k]);
        d[seat.long()] *= by;
        apart(d, [0.; 3])
    };
    let mut near: Vec<(f32, usize)> = piece
        .cells
        .iter()
        .map(|i| {
            let uneven = 0.6 + 0.8 * roll(key ^ 0x51f1, i as u32);
            // A cut goes across the grain.
            let far = along(seat.middle(i), hit, if grain > 1. { 3. } else { 1. });
            (far * uneven, i)
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut left = piece.cells;
    let [a, b, c] = seat.cell();
    let chip = CHIP * 2. * (a * b + b * c + c * a) * tough;
    let most = near.len() / 5;
    for (_, i) in near.iter().take(((work / chip) as usize).min(most)) {
        left.take(*i);
    }
    // The easiest crack that goes all the way through, and how lucky the blow
    // is to find it.
    let [lo, hi] = piece.bounds(plan);
    let size: V3 = std::array::from_fn(|k| hi[k] - lo[k]);
    let all = size.iter().product::<f32>();
    let long = seat.long();
    let thick = (0..3)
        .filter(|&k| k != long)
        .map(|k| size[k])
        .fold(0., f32::max);
    let across = all / size.into_iter().fold(0., f32::max) * grain;
    let section = if grain > 1. {
        across.min(all / thick)
    } else {
        across
    };
    let luck = 0.45 + 1.6 * roll(key, 1);
    let spare = work / (tough * section * luck);
    if spare < 1. || left.count() < 2 * gravel(seat) {
        return parts(seat, piece.seat, &[left]);
    }
    // Each voxel goes to the closest of a few points around the blow. Parts of
    // a timber are long splinters.
    let count = 2 + (spare - 1.).min(3.) as u32;
    let cores: Vec<V3> = (0..count)
        .map(|i| {
            std::array::from_fn(|k| {
                let any = lo[k] + size[k] * roll(key, 2 + 3 * i + k as u32);
                hit[k].clamp(lo[k], hi[k]) * 0.35 + any * 0.65
            })
        })
        .collect();
    let mut shares = vec![Cells::default(); cores.len()];
    for i in left.iter() {
        let at = seat.middle(i);
        let of = (0..cores.len())
            .min_by(|&a, &b| {
                along(at, cores[a], 1. / grain).total_cmp(&along(at, cores[b], 1. / grain))
            })
            .expect("there are cores");
        shares[of].put(i);
    }
    parts(seat, piece.seat, &shares)
}

/// Everything in these sets that hangs together, but for gravel.
fn parts(seat: &Seat, of: u16, sets: &[Cells]) -> Vec<Piece> {
    let mut out = Vec::new();
    for set in sets {
        let mut left = *set;
        while let Some(first) = left.iter().next() {
            left.take(first);
            let (mut cells, mut open) = (Cells::default(), vec![first]);
            while let Some(i) = open.pop() {
                cells.put(i);
                let v = seat.voxel(i);
                for (k, side) in [0, 1, 2].into_iter().flat_map(|k| [(k, 0), (k, 2)]) {
                    let mut next = v;
                    // One to either side.
                    next[k] = (v[k] + side).wrapping_sub(1);
                    if next[k] < seat.grid[k] {
                        let next = seat.index(next);
                        if left.has(next) {
                            left.take(next);
                            open.push(next);
                        }
                    }
                }
            }
            if cells.count() >= gravel(seat) {
                out.push(Piece { seat: of, cells });
            }
        }
    }
    out
}
