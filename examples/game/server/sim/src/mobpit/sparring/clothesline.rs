//! A running strike passes beside the other person. Positive lateral
//! offsets are left of the heading. The sim and poses share this path,
//! including the stationary frames at forearm contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Clothesline {
    gap_mm: u16,
    left: bool,
    rear: bool,
}

impl Clothesline {
    pub const CONTACT: u16 = 9;
    pub const RELEASE: u16 = 16;
    pub const MIN_GAP: u16 = 850;
    pub const MAX_GAP: u16 = 1730;

    pub fn new(gap_mm: u16, left: bool) -> Option<Self> {
        (Self::MIN_GAP..=Self::MAX_GAP)
            .contains(&gap_mm)
            .then_some(Self {
                gap_mm,
                left,
                rear: false,
            })
    }

    /// A runner overtaking a walker contacts the upper back. Keep
    /// the same verified lane, but preserve the walker's facing.
    #[must_use]
    pub fn rear(self) -> Self {
        Self { rear: true, ..self }
    }

    pub fn from_behind(self) -> bool {
        self.rear
    }

    pub(super) fn valid(self) -> bool {
        Self::new(self.gap_mm, self.left).is_some()
    }

    pub fn side(self) -> f64 {
        if self.left {
            1.
        } else {
            -1.
        }
    }

    /// [lateral, forward] in metres from the pedestrian at commitment.
    pub fn positions(self, age: f64) -> [[f64; 2]; 2] {
        let step = (age / f64::from(Self::CONTACT)).clamp(0., 1.);
        let through = ((age - f64::from(Self::CONTACT)) / f64::from(Self::RELEASE - Self::CONTACT))
            .clamp(0., 1.);
        let side = self.side();
        let gap = f64::from(self.gap_mm) * 0.001;
        let toward = 1. - (1. - step).powi(2);
        [
            [
                side * (0.61 * toward + 0.28 * through),
                -gap * (1. - step) - 0.185 * step + 0.93 * through,
            ],
            [-side * 0.24 * through, 0.28 * through],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_passing_lanes_clear_the_body_without_a_jump() {
        for left in [false, true] {
            for gap in [850, 1000, 1400, 1730] {
                let pass = Clothesline::new(gap, left).unwrap();
                let mut prev = pass.positions(0.)[0];
                for tick in 0..=Clothesline::RELEASE * 8 {
                    let [p, q] = pass.positions(f64::from(tick) / 8.);
                    assert!((q[0] - p[0]).hypot(q[1] - p[1]) > 0.55);
                    assert!((p[0] - prev[0]).hypot(p[1] - prev[1]) * 240. < 6.7);
                    prev = p;
                }
                assert!(prev[1] > 0.7);
            }
        }
    }
}
