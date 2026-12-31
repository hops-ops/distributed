//! Walls between two fields. Each is two walls that stand back to back, and this is
//! one of them: x runs along it and y from its face to its back.
use super::*;

/// How long and deep one is, how high, and how much of that is in the ground, in cells.
pub(super) const SIZE: [i16; 2] = [244, 5];
/// How much shorter it is beside a gate, for the pier of that.
pub(super) const JAMB: i16 = 13;
const HIGH: i16 = 26;
pub(super) const FOOT: i16 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fence {
    pub region: Region,
    /// Of blocks that were cut, and not of what lay in the fields.
    pub cut: bool,
    /// Whether it ends at the pier of a gate.
    pub gate: bool,
}

impl Fence {
    /// How far it goes into the ground, and how high it is from there (m).
    pub const DEPTH: f32 = FOOT as f32 * CELL;
    pub const HIGH: f32 = HIGH as f32 * CELL;

    fn cells(self) -> [i16; 2] {
        [SIZE[0] - if self.gate { JAMB } else { 0 }, SIZE[1]]
    }

    /// How long and deep it is (m).
    pub fn size(self) -> [f32; 2] {
        self.cells().map(|v| f32::from(v) * CELL)
    }

    pub fn plan(self, key: u32, on: Frame) -> Plan {
        let mut yard = Yard {
            plan: Plan::new(on),
            key,
            rolls: 0,
        };
        // How high each course is, and how long its stones are: a plinth, courses and a
        // coping in mm, or beds of field stones below slabs in cells.
        let mut courses: Vec<(i16, Span)> = Vec::new();
        if self.cut {
            courses.extend([390, 305, 305, 305, 305].map(|high| (high, [450, 950])));
            courses.push((210, [900, 1400]));
        } else {
            let slab = 2;
            let mut left = HIGH - slab;
            while left > 0 {
                let high = match left {
                    ..=5 => left,
                    6 | 7 => 3,
                    _ => yard.roll([3, 5]),
                };
                courses.push((high, [6, 10]));
                left -= high;
            }
            courses.push((slab, [7, 11]));
        }
        let what = if self.cut {
            dressed(self.region)
        } else {
            stone(self.region)
        };
        let unit = if self.cut { MM } else { 1 };
        let [long, deep] = self.cells().map(|v| v * unit);
        let (mut below, mut z) = (Vec::new(), 0);
        for (high, each) in courses {
            let ends = yard.lengths([0, long], each, &below, each[0] / 3);
            for x in ends.windows(2) {
                let (at, size) = ([x[0], 0, z], [x[1] - x[0], deep, high]);
                yard.add(if self.cut {
                    Seat::new(at, size, what)
                } else {
                    Seat::rough(at, size, what)
                });
            }
            below = ends;
            z += high;
        }
        yard.plan
    }
}
