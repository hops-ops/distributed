//! Where somebody went, for whoever comes after them.
use std::collections::VecDeque;

pub(super) type Place = [f32; 3];

/// How far apart they are (m), and how many last.
const APART: f32 = 0.28;
const MOST: usize = 64;
/// Nobody walks this far in one tick (m).
const LEAP: f32 = 3.;

pub(super) fn apart(a: Place, b: Place) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

#[derive(Default)]
pub(super) struct Footsteps {
    places: VecDeque<Place>,
    /// How many came before the first of those.
    gone: u32,
}

impl Footsteps {
    pub fn leave(&mut self, at: Place) {
        match self.places.back().map(|&last| apart(last, at)) {
            Some(far) if far <= APART => return,
            Some(far) if far > LEAP => self.forget(self.places.len()),
            _ if self.places.len() == MOST => self.forget(1),
            _ => {}
        }
        self.places.push_back(at);
    }

    fn forget(&mut self, count: usize) {
        self.places.drain(..count);
        self.gone += count as u32;
    }

    /// One by its number. They are in order.
    pub fn at(&self, number: u32) -> Option<Place> {
        let i = number.checked_sub(self.gone)?;
        self.places.get(i as usize).copied()
    }

    /// The number of the latest one like this, if it came after another.
    pub fn latest(&self, after: Option<u32>, is_one: impl Fn(Place) -> bool) -> Option<u32> {
        let from = after.map_or(0, |n| (n + 1).saturating_sub(self.gone) as usize);
        let late = self.places.iter().enumerate().skip(from).rev();
        let (i, _) = late.into_iter().find(|&(_, &p)| is_one(p))?;
        Some(self.gone + i as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_footstep_keeps_its_number_until_it_is_gone() {
        let mut steps = Footsteps::default();
        for i in 0..100 {
            steps.leave([0.3 * i as f32, 0., 0.]);
            // Who stands still leaves none.
            steps.leave([0.3 * i as f32 + 0.1, 0., 0.]);
        }
        assert_eq!(steps.at(35), None);
        assert_eq!(steps.at(36), Some([0.3 * 36., 0., 0.]));
        assert_eq!(steps.latest(None, |p| p[0] < 15.1), Some(50));
        assert_eq!(steps.latest(Some(49), |p| p[0] < 15.1), Some(50));
        assert_eq!(steps.latest(Some(50), |p| p[0] < 15.1), None);
        assert_eq!(steps.at(100), None);
        // Somewhere else all begins anew, and the numbers go on.
        steps.leave([0., 9., 0.]);
        assert_eq!((steps.at(99), steps.at(100)), (None, Some([0., 9., 0.])));
    }
}
