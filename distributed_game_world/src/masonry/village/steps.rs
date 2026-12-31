//! Steps that no longer lead anywhere, and podiums that carried something: courses of
//! cut blocks, solid all through. The front of a flight looks to -y.
use super::*;

/// How high a step is that one walks up, and the least height of what one has to jump
/// up (mm).
const STEP: i16 = 160;
const TIER: i16 = 430;
/// How long the blocks are, and how far in they go (mm).
const LONG: Span = [560, 1050];
const DEEP: Span = [380, 640];
/// How high the plinth and the coping of a podium are, how far they stand out, and how
/// high the courses between them are (mm).
const PLINTH: i16 = 190;
const COPING: i16 = 130;
const OUT: i16 = 45;
const COURSE: i16 = 260;
/// How often feet and frost took something of an upper edge that is in the open, and how
/// far that goes (mm).
const CHIPPED: f32 = 0.5;
const CHIP: Span = [70, 130];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Steps {
    pub region: Region,
    /// Along the front, in from there, and up from the ground (mm).
    pub size: [i16; 3],
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// One can walk up.
    Flight,
    /// It is as steep, but in steps that are too high for that.
    Tiers,
    /// As high everywhere.
    Podium,
}

impl Steps {
    /// How far they go into the ground (m).
    pub const DEPTH: f32 = GROUND as f32 * 1e-3;

    pub fn plan(self, key: u32, on: Frame) -> Plan {
        let mut yard = Yard {
            plan: Plan::new(on),
            key,
            rolls: 0,
        };
        let [wide, deep, high] = self.size;
        // How far each course stands back from the front and from all sides, and its top.
        let mut courses = vec![([0; 2], GROUND)];
        if self.kind == Kind::Podium {
            let body = high - PLINTH - COPING;
            let n = ((f32::from(body) / f32::from(COURSE)).round() as i16).max(1);
            courses.push(([0; 2], GROUND + PLINTH));
            courses.extend((1..=n).map(|i| ([0, OUT], GROUND + PLINTH + body * i / n)));
            courses.push(([0; 2], GROUND + high));
        } else {
            let n = match self.kind {
                Kind::Tiers => high / TIER,
                _ => (high + STEP / 2) / STEP,
            };
            let n = i32::from(n.max(1));
            let part = |of: i16, i: i32| (i32::from(of) * i / n) as i16;
            let step = |i| ([part(deep, i), 0], GROUND + part(high, i + 1));
            courses.extend((0..n).map(step));
        }
        let what = dressed(self.region);
        let (mut z, mut rows, mut ends) = (0, Vec::new(), Vec::new());
        let mut edges = Vec::new();
        for ([back, out], top) in courses {
            rows = yard.lengths([back + out, deep - out], DEEP, &rows, 90);
            for y in rows.windows(2) {
                ends = yard.lengths([out, wide - out], LONG, &ends, 120);
                for x in ends.windows(2) {
                    let lo = [x[0], y[0], z];
                    yard.put(0, [lo, [x[1], y[1], top]], what);
                    if y[0] == rows[0] && top > GROUND {
                        edges.push((yard.plan.seats.len() - 1, [x[0], x[1]], y[0], top));
                    }
                }
            }
            z = top;
        }
        for (seat, along, y, top) in edges {
            let (often, x, wide) = (yard.chance(), yard.roll(along), yard.roll(CHIP));
            if often < CHIPPED {
                yard.plan.seats[seat].chip([x, y, top], wide.into());
            }
        }
        yard.weather(self.region);
        yard.plan
    }
}

/// Level of the grass above their foot (mm).
const GROUND: i16 = 250;
