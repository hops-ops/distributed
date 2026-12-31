//! Something that goes off. Stones shield what is behind them.
use super::{strike::away, Breaks, Frame, Piece, Plan, V3};

/// It looks for stones in cells of this size, this many of them each way (m).
const FINE: f32 = 0.2;
const CELLS: usize = 70;
/// A metre of stone takes as much from it as so many metres of air.
const SHIELDS: f32 = 6.;

pub struct Burst {
    at: V3,
    /// Which cells around it are full of stone.
    solid: Vec<bool>,
}

impl Burst {
    pub fn new<'a>(plan: &Plan, at: V3, pieces: impl IntoIterator<Item = &'a Piece>) -> Self {
        let mut solid = vec![false; CELLS.pow(3)];
        let still = Frame::level([0.; 3]);
        let stones = pieces.into_iter().filter(|p| {
            let seat = p.seat(plan);
            let stone = matches!(seat.breaks(), Breaks::Chunks | Breaks::Crumbles);
            stone && away(seat, plan.frame(p).find(at)) < 0.5 * CELLS as f32 * FINE
        });
        for [lo, hi] in stones.flat_map(|p| p.boxes(plan, &still)) {
            // The cells that have their middle in it.
            let ends = |p: V3| std::array::from_fn(|k| cell(p[k] - at[k] + 0.5 * FINE));
            let ([x0, y0, z0], [x1, y1, z1]): ([usize; 3], [usize; 3]) = (ends(lo), ends(hi));
            for z in z0..z1 {
                for y in y0..y1 {
                    solid[CELLS * (CELLS * z + y) + x0..CELLS * (CELLS * z + y) + x1].fill(true);
                }
            }
        }
        Self { at, solid }
    }

    /// How much further away a place would be if there was no stone in between, for as
    /// little to reach it (m).
    pub fn shade(&self, to: V3) -> f32 {
        let off: V3 = std::array::from_fn(|k| to[k] - self.at[k]);
        let far = off.iter().map(|v| v * v).sum::<f32>().sqrt();
        // What is at the place does not shield itself.
        let steps = ((far / FINE) as usize).saturating_sub(1).min(CELLS / 2);
        let between = (1..steps).filter(|&i| {
            let [x, y, z] = off.map(|v| cell(v * i as f32 * FINE / far));
            self.solid[CELLS * (CELLS * z + y) + x]
        });
        SHIELDS * FINE * between.count() as f32
    }
}

/// In which cell something so far from it lies.
fn cell(off: f32) -> usize {
    ((off / FINE + 0.5 * CELLS as f32).max(0.) as usize).min(CELLS)
}
