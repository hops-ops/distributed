//! All that can be built. Each kind has a file of its own. It lays its pieces
//! on a lattice in millimetres that begins at a corner: x runs along the front,
//! y goes in from it, and level 0 is the foot of its foundations.
use super::{
    castle, cottage, house, shop, temple, wall, workshop, Fence, Frame, Gate, House, Plan, Steps,
    Village, CELL,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Building {
    /// An old wall that has come down at one end.
    Wall,
    /// Rubble walls below a roof of oak.
    Cottage,
    /// Studs and sheets, with a kitchen.
    House(House),
    /// Brick below slate.
    Shop,
    /// Columns below an entablature.
    Temple,
    /// Big stones around a yard.
    Castle,
    /// Concrete with bars in it below a roof of steel.
    Workshop,
    /// One of the small ones that stand together.
    Village(Village),
    /// Half of a wall between two fields.
    Fence(Fence),
    /// Half of a gate in one.
    Gate(Gate),
    /// Steps, or a podium.
    Steps(Steps),
}

impl Building {
    /// Those that stand alone.
    pub const ALL: [Self; 12] = [
        Self::Wall,
        Self::Cottage,
        Self::House(House::PLAIN),
        Self::House(House {
            fenced: false,
            ..House::PLAIN
        }),
        Self::House(House::PLAIN.higher()),
        Self::House(House {
            fenced: false,
            ..House::PLAIN.higher()
        }),
        Self::House(House::angled()),
        Self::House(House {
            fenced: false,
            ..House::angled()
        }),
        Self::Shop,
        Self::Temple,
        Self::Castle,
        Self::Workshop,
    ];

    /// How long and how deep it is (m).
    pub fn size(self) -> [f32; 2] {
        let cells = |v: [i16; 2]| v.map(|v| f32::from(v) * CELL);
        match self {
            Self::Wall => cells([wall::SIZE[0], wall::DEEP]),
            Self::Cottage => cells([cottage::LONG, cottage::DEEP]),
            Self::House(house) => house.size(),
            Self::Shop => shop::SIZE,
            Self::Temple => temple::SIZE,
            Self::Castle => castle::SIZE,
            Self::Workshop => workshop::SIZE,
            Self::Village(village) => village.size(),
            Self::Fence(fence) => fence.size(),
            Self::Gate(gate) => gate.size(),
            Self::Steps(steps) => [0, 1].map(|k| f32::from(steps.size[k]) * 1e-3),
        }
    }

    /// How far its roof reaches out beyond that (m).
    pub fn eaves(self) -> f32 {
        match self {
            Self::Wall | Self::Castle => 0.1,
            Self::Cottage => 0.35,
            Self::House(_) => house::EAVES,
            Self::Shop => shop::EAVES,
            Self::Temple => temple::EAVES,
            Self::Workshop => workshop::EAVES,
            Self::Village(village) => village.eaves(),
            Self::Fence(_) | Self::Gate(_) | Self::Steps(_) => 0.,
        }
    }

    /// How far its foundations go down from the highest ground below it, which
    /// is the most that the ground may rise there (m).
    pub fn depth(self) -> f32 {
        match self {
            Self::Wall => 0.5,
            // Its floor lies a little above the grass.
            Self::Cottage => f32::from(cottage::FLOOR) * CELL - 0.03,
            Self::House(_) => house::DEPTH,
            Self::Shop => shop::DEPTH,
            Self::Temple => temple::DEPTH,
            Self::Castle => castle::DEPTH,
            Self::Workshop => workshop::DEPTH,
            Self::Village(village) => village.depth(),
            Self::Fence(_) => Fence::DEPTH,
            Self::Gate(_) => Gate::DEPTH,
            Self::Steps(_) => Steps::DEPTH,
        }
    }

    /// Where hedges are clipped beside it: from and to, on its lattice (m).
    pub fn hedges(self) -> Vec<[[f32; 2]; 2]> {
        match self {
            Self::House(house) => house.hedges(),
            _ => Vec::new(),
        }
    }

    /// The ground that it covers: lowest and highest x and y, on its lattice
    /// (m). The rest of its lot is lawn.
    pub fn covers(self) -> Vec<[[f32; 2]; 2]> {
        match self {
            // An old wall stands in the grass, and so does an arch.
            Self::Wall => Vec::new(),
            Self::House(house) => house.covers(),
            Self::Castle => castle::covers(),
            Self::Village(village) if village.is_open() => Vec::new(),
            _ => vec![[[0.; 2], self.size()]],
        }
    }

    /// Build one on a lattice. The same key gives the same pieces.
    pub fn plan(self, key: u32, on: Frame) -> Plan {
        match self {
            Self::Wall => wall::wall(key, wall::SIZE, on),
            Self::Cottage => cottage::cottage(key, on),
            Self::House(house) => house::build(&house, key, on),
            Self::Shop => shop::shop(key, on),
            Self::Temple => temple::temple(key, on),
            Self::Castle => castle::castle(key, on),
            Self::Workshop => workshop::workshop(key, on),
            Self::Village(village) => village.plan(key, on),
            Self::Fence(fence) => fence.plan(key, on),
            Self::Gate(gate) => gate.plan(key, on),
            Self::Steps(steps) => steps.plan(key, on),
        }
    }
}
