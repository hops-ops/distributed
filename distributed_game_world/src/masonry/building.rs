//! All that can be built. Each kind has a file of its own. It lays its pieces
//! on a lattice in millimetres that begins at a corner: x runs along the front,
//! y goes in from it, and level 0 is the foot of its foundations.
use super::{castle, cottage, house, shop, temple, wall, Frame, Plan, CELL};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Building {
    /// An old wall that has come down at one end.
    Wall,
    /// Rubble walls below a roof of oak.
    Cottage,
    /// Studs and sheets, with a kitchen.
    House,
    /// Brick below slate.
    Shop,
    /// Columns below an entablature.
    Temple,
    /// Big stones around a yard.
    Castle,
}

impl Building {
    pub const ALL: [Self; 6] = [
        Self::Wall,
        Self::Cottage,
        Self::House,
        Self::Shop,
        Self::Temple,
        Self::Castle,
    ];

    /// How long and how deep it is (m).
    pub fn size(self) -> [f32; 2] {
        let cells = |v: [i16; 2]| v.map(|v| f32::from(v) * CELL);
        match self {
            Self::Wall => cells([wall::SIZE[0], wall::DEEP]),
            Self::Cottage => cells([cottage::LONG, cottage::DEEP]),
            Self::House => house::SIZE,
            Self::Shop => shop::SIZE,
            Self::Temple => temple::SIZE,
            Self::Castle => castle::SIZE,
        }
    }

    /// How far its roof reaches out beyond that (m).
    pub fn eaves(self) -> f32 {
        match self {
            Self::Wall | Self::Castle => 0.1,
            Self::Cottage => 0.35,
            Self::House => house::EAVES,
            Self::Shop => shop::EAVES,
            Self::Temple => temple::EAVES,
        }
    }

    /// How far its foundations go down from the highest ground below it, which
    /// is the most that the ground may rise there (m).
    pub fn depth(self) -> f32 {
        match self {
            Self::Wall => 0.5,
            // Its floor lies a little above the grass.
            Self::Cottage => f32::from(cottage::FLOOR) * CELL - 0.03,
            Self::House => house::DEPTH,
            Self::Shop => shop::DEPTH,
            Self::Temple => temple::DEPTH,
            Self::Castle => castle::DEPTH,
        }
    }

    /// Where hedges are clipped beside it: from and to, on its lattice (m).
    pub fn hedges(self) -> &'static [[[f32; 2]; 2]] {
        match self {
            Self::House => &house::HEDGES,
            _ => &[],
        }
    }

    /// The ground that it covers: lowest and highest x and y, on its lattice
    /// (m). The rest of its lot is lawn.
    pub fn covers(self) -> Vec<[[f32; 2]; 2]> {
        match self {
            // The old wall stands in the grass.
            Self::Wall => Vec::new(),
            Self::House => house::COVERS.to_vec(),
            Self::Castle => castle::covers(),
            _ => vec![[[0.; 2], self.size()]],
        }
    }

    /// Build one on a lattice. The same key gives the same pieces.
    pub fn plan(self, key: u32, on: Frame) -> Plan {
        match self {
            Self::Wall => wall::wall(key, wall::SIZE, on),
            Self::Cottage => cottage::cottage(key, on),
            Self::House => house::house(key, on),
            Self::Shop => shop::shop(key, on),
            Self::Temple => temple::temple(key, on),
            Self::Castle => castle::castle(key, on),
        }
    }
}
