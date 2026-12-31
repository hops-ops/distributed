//! The small buildings of a village: one for each landmark of a settlement, as
//! large as its round plot lets it be, and of what its region has.
use super::{
    roll, strike::gravel, Cells, Form, Frame, Hall, Material, Plan, Seat, CELL, DRUM, MOST, VESSEL,
};
use crate::settlement::{Recipe, Region};
use std::f32::consts::PI;

mod brazier;
mod cabin;
mod fence;
mod framed;
mod gate;
mod granary;
mod hall;
mod house;
mod joinery;
mod obelisk;
mod pillar;
mod pyramid;
mod roof;
mod rubble;
mod ruin;
mod stall;
mod steps;
mod turret;
mod well;

pub use fence::Fence;
pub use gate::Gate;
pub use steps::{Kind as StepsKind, Steps};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Village {
    recipe: Recipe,
    region: Region,
    /// Length and depth, in cells.
    size: [i16; 2],
}

impl Village {
    /// What stands on a plot of a radius (m), if that is built of pieces.
    pub fn on(recipe: Recipe, region: Region, radius: f32) -> Option<Self> {
        // How deep it is for each metre along its front, and the longest one.
        let (share, most) = match recipe {
            Recipe::House => (0.74_f32, 9.),
            Recipe::Pagoda => (1., 3.3),
            Recipe::Market => (0.72, 3.4),
            Recipe::Pavilion => (1., 3.6),
            Recipe::Watchtower => (1., 3.6),
            Recipe::RuinedArch => (0.5, 4.6),
            Recipe::Colonnade => (0.55, 3.4),
            Recipe::Sunspire => (1., 2.9),
            Recipe::Guildhall => (0.72, 6.),
            Recipe::Column => (1., 3.),
            Recipe::Altar => (1., 1.9),
            _ => return None,
        };
        let long = (2. * radius / share.hypot(1.)).min(most);
        Some(Self {
            recipe,
            region,
            size: [long, long * share].map(|v| (v / CELL) as i16),
        })
    }

    pub fn size(self) -> [f32; 2] {
        self.size.map(|v| f32::from(v) * CELL)
    }

    /// Whether grass grows below it.
    pub fn is_open(self) -> bool {
        self.recipe == Recipe::RuinedArch
    }

    /// Whether it is a bowl on a pedestal, in which a fire burns.
    pub fn is_fire(self) -> bool {
        self.recipe == Recipe::Altar
    }

    /// Which kinds come after it in the plan of a room. Rooms remember what broke by the
    /// number of its seat, so that those which were built of pieces later get later ones.
    pub fn rank(self) -> u8 {
        match self.recipe {
            Recipe::Altar => 2,
            Recipe::Column => 1,
            _ => 0,
        }
    }

    pub fn eaves(self) -> f32 {
        0.45
    }

    /// How far the foundations of most go down, and so the most that the ground may
    /// rise below them (m).
    pub const DEPTH: f32 = GRASS as f32 * 1e-3;

    pub fn depth(self) -> f32 {
        match self.recipe {
            Recipe::Column => f32::from(pillar::GROUND) * 1e-3,
            Recipe::Altar => f32::from(brazier::GROUND) * 1e-3,
            _ => Self::DEPTH,
        }
    }

    pub fn plan(self, key: u32, on: Frame) -> Plan {
        let mut yard = Yard {
            plan: Plan::new(on),
            key,
            rolls: 0,
        };
        match self.recipe {
            Recipe::Pagoda => granary::granary(&mut yard, self),
            Recipe::Market => stall::stall(&mut yard, self),
            Recipe::Pavilion => well::well(&mut yard, self),
            Recipe::Watchtower => turret::turret(&mut yard, self),
            Recipe::RuinedArch => ruin::arch(&mut yard, self),
            Recipe::Colonnade => ruin::columns(&mut yard, self),
            Recipe::Sunspire => obelisk::obelisk(&mut yard, self),
            Recipe::Guildhall => hall::hall(&mut yard, self),
            Recipe::Column => pillar::pillar(&mut yard, self),
            Recipe::Altar => brazier::brazier(&mut yard, self),
            _ => house::house(&mut yard, self),
        }
        yard.weather(self.region);
        yard.plan
    }

    /// Some of each kind in each region, from the smallest plots to the largest.
    pub fn all() -> impl Iterator<Item = Self> {
        use Recipe::*;
        use Region::*;
        const ALL: &[Region] = &[Highlands, Steppe, Forest, Meadow];
        let plots: [(_, _, &[f32]); 11] = [
            (House, ALL, &[2.25, 2.85, 3.5]),
            (Pagoda, &[Forest, Meadow], &[1.06, 1.5, 1.8, 3.5]),
            (Market, ALL, &[1., 1.27, 1.5, 1.8]),
            (Pavilion, ALL, &[0.65, 0.8, 1., 1.2, 1.47, 2.5]),
            (Watchtower, &[Highlands], &[1.47, 2., 3.5]),
            (RuinedArch, ALL, &[0.8, 1., 1.25, 1.8, 2.5]),
            (Colonnade, &[Steppe, Forest, Meadow], &[1.48, 1.78]),
            (Sunspire, &[Steppe], &[1.13, 1.5, 2., 3.5]),
            (Guildhall, ALL, &[3.5]),
            (Column, ALL, &[0.8, 1., 1.1, 1.5, 2.]),
            (Altar, ALL, &[0.6, 0.8, 1., 1.5]),
        ];
        plots.into_iter().flat_map(|(recipe, regions, radii)| {
            regions.iter().flat_map(move |&region| {
                radii
                    .iter()
                    .filter_map(move |&radius| Self::on(recipe, region, radius))
            })
        })
    }
}

/// What walls are built of.
fn stone(region: Region) -> Material {
    match region {
        Region::Highlands | Region::Forest => Material::Granite,
        Region::Steppe | Region::Meadow => Material::Sandstone,
    }
}

/// What pillars and pedestals are cut from.
fn dressed(region: Region) -> Material {
    match region {
        Region::Highlands => Material::Granite,
        Region::Steppe => Material::Sandstone,
        Region::Forest | Region::Meadow => Material::Limestone,
    }
}

/// Edge of a cell (mm).
const MM: i16 = (CELL * 1e3) as i16;
/// Level of the floors, in cells. The grass is a little below it.
const FLOOR: i16 = 3;

/// Level of the grass above the first course (mm).
const GRASS: i16 = 180;

/// Paint of a floor, of wood that rain and sun turned grey, and of the sandstone of
/// the steppe.
const OILED: u8 = 4;
const GREY: u8 = 15;
const OCHRE: u8 = 8;
/// Rough stones that were cut from one bed of it, and look alike.
const ONE_BED: u8 = 1;

/// Some of a lattice: its lower and its upper corner (mm).
type Space = [[i16; 3]; 2];
/// From where to where along one axis.
type Span = [i16; 2];

/// Where one is built: what is there already, and the dice.
struct Yard {
    plan: Plan,
    key: u32,
    rolls: u32,
}

impl Yard {
    /// The sandstone of the steppe is redder than others.
    fn weather(&mut self, region: Region) {
        if region == Region::Steppe {
            let seats = self.plan.seats.iter_mut();
            for seat in seats.filter(|s| s.material == Material::Sandstone) {
                seat.paint |= OCHRE;
            }
        }
    }

    /// From 0 to 1.
    fn chance(&mut self) -> f32 {
        self.rolls += 1;
        roll(self.key, self.rolls)
    }

    fn roll(&mut self, [from, to]: Span) -> i16 {
        from + (self.chance() * f32::from(to + 1 - from)) as i16
    }

    /// Leave room for something on the left of what is built from here on (mm).
    fn shift(&mut self, by: i16) {
        let first = &mut self.plan.frames[0];
        *first = Frame::level([f32::from(by) * 1e-3, 0., 0.]).on(first);
    }

    /// One more lattice, on that of the building.
    fn lattice(&mut self, frame: Frame) -> u16 {
        self.plan.frames.push(frame.on(&self.plan.frames[0]));
        self.plan.frames.len() as u16 - 1
    }

    /// Put something on a lattice of its own whose corner is so far away (m).
    fn beside(&mut self, [x, y]: [f32; 2], build: impl FnOnce(&mut Self)) {
        let on = Frame::level([x, y, 0.]).on(&self.plan.frames[0]);
        let main = std::mem::replace(&mut self.plan, Plan::new(on));
        build(self);
        let beside = std::mem::replace(&mut self.plan, main);
        self.plan.join(beside);
    }

    /// A stone of a ring whose middle is that of a lattice: it spans so much of it to
    /// both sides from where z points, between two radii, and from here to there
    /// along the axis, which is y.
    fn arc(&mut self, on: u16, half: f32, [inner, outer]: Span, along: Span, what: Material) {
        let [near, far] = [inner, outer].map(f32::from);
        let wide = (far * half.sin()) as i16;
        let lo = [-wide, along[0], (near * half.cos()) as i16];
        self.put(on, [lo, [wide, along[1], outer]], what).form = Form::Arc {
            half,
            inner: near / far,
            lean: 0.,
        };
    }

    /// A lattice on the ground at a place, askew.
    fn sunk(&mut self, [x, y]: [f32; 2]) -> u16 {
        let yaw = 0.5 * PI * self.chance();
        let [a, b] = [0, 1].map(|_| 0.16 * (self.chance() - 0.5));
        let tilt = Frame {
            // No corner sinks below the ground of the building.
            at: [x, y, 0.05],
            turn: [a, b, 0., (1. - a * a - b * b).sqrt()],
        };
        let turned = Frame {
            at: [0.; 3],
            turn: [0., 0., yaw.sin(), yaw.cos()],
        };
        let on = self.lattice(turned.on(&tilt));
        self.plan.ground.push(on);
        on
    }

    fn put(&mut self, on: u16, [lo, hi]: Space, what: Material) -> &mut Seat {
        let size = std::array::from_fn(|k| hi[k] - lo[k]);
        self.add(Seat::new(lo, size, what).on(on))
    }

    fn add(&mut self, seat: Seat) -> &mut Seat {
        self.plan.seats.push(seat);
        self.plan.seats.last_mut().expect("just added")
    }

    /// A timber that leans in an upright plane from one point of it to another (along
    /// and up, mm), so deep there and so wide, as far as it is `there`.
    fn strut(
        &mut self,
        plane: &Frame,
        [from, to]: [[f32; 2]; 2],
        deep: Span,
        wide: i16,
        there: impl Fn([f32; 2]) -> bool,
    ) {
        let by = [to[0] - from[0], to[1] - from[1]];
        let long = by[0].hypot(by[1]);
        let [c, s] = by.map(|v| v / long);
        let middle = [0, 1].map(|k| 0.5 * (from[k] + to[k]));
        let half = -0.5 * s.atan2(c);
        let on = Frame {
            at: [middle[0] * 1e-3, 0., middle[1] * 1e-3],
            turn: [0., half.sin(), 0., half.cos()],
        };
        let on = self.lattice(on.on(plane));
        let long = long as i16 + 2 * wide;
        let size = [long, deep[1] - deep[0], wide];
        // Small voxels, so that its ends fit what it leans on.
        let grid = [(long / 22).min(84) as u8, 1, 3];
        let seat = Seat::of([-long / 2, deep[0], -wide / 2], size, grid, Material::Oak);
        self.fit(seat.on(on).paint(GREY), |[x, _, z]| {
            there([middle[0] + x * c - z * s, middle[1] + x * s + z * c])
        });
    }

    /// Put as much of something as is `there`, by the place of its voxels (mm).
    /// Nothing if hardly any of it is left.
    fn fit(&mut self, mut seat: Seat, there: impl Fn([f32; 3]) -> bool) -> bool {
        let mut cells = Cells::default();
        for i in 0..seat.volume() {
            if there(seat.middle(i).map(|v| v * 1e3)) {
                cells.put(i);
            }
        }
        seat.cells = cells;
        let left = cells.count() >= gravel(&seat);
        if left {
            self.add(seat);
        }
        left
    }

    /// Part a length into some that are each about as long as a roll of the dice,
    /// with no joint close to one of those before.
    fn lengths(&mut self, [from, to]: Span, each: Span, before: &[i16], apart: i16) -> Vec<i16> {
        let mut ends = vec![from];
        let mut at = from;
        while at < to {
            let left = to - at;
            let mut next = left;
            for _ in 0..8 {
                next = match left - self.roll(each) {
                    rest if rest <= 0 => left,
                    rest if rest < each[0] && left <= each[1] => left,
                    rest if rest < each[0] => (left - each[0]).max(left / 2),
                    rest => left - rest,
                };
                if next == left || before.iter().all(|b| (b - at - next).abs() >= apart) {
                    break;
                }
            }
            at += next;
            ends.push(at);
        }
        ends
    }
}

/// The turn of something that rises by so much for each metre inward.
fn leans(rise: f32) -> [f32; 4] {
    let half = 0.5 * rise.atan();
    [half.sin(), 0., 0., half.cos()]
}
