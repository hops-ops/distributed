//! On wheels the two high travel bits select one of four seats. Only the
//! driver owns the chassis. Passengers carry its last authoritative pose so
//! that a doorway can transfer them independently, in either arrival order.
use super::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Seat(u8);

impl Seat {
    pub const DRIVER: Self = Self(0);
    pub const FRONT: Self = Self(1);
    pub const REAR_LEFT: Self = Self(2);
    pub const REAR_RIGHT: Self = Self(3);
    pub const ALL: [Self; 4] = [Self::DRIVER, Self::FRONT, Self::REAR_LEFT, Self::REAR_RIGHT];

    pub fn of(travel: u8) -> Self {
        Self(travel >> 6)
    }
    pub fn bits(self) -> u8 {
        self.0 << 6
    }
    pub fn mask(self) -> u8 {
        1 << self.0
    }
    pub fn index(self) -> usize {
        usize::from(self.0)
    }
    /// Short-lived target of a pull gesture in this room.
    pub fn handle(self, drive: Drive) -> u16 {
        u16::from_le_bytes([drive.id(), self.0])
    }
    pub fn rear(self) -> bool {
        self.0 >= 2
    }
    pub fn right(self) -> bool {
        self.0 & 1 != 0
    }
    pub fn side(self) -> f32 {
        if self.right() {
            1.
        } else {
            -1.
        }
    }
    pub fn doorway(self, kind: Kind) -> f32 {
        if self.rear() {
            -0.91
        } else {
            kind.doorway()
        }
    }
    pub fn passenger(self) -> bool {
        self != Self::DRIVER
    }
}

impl Kind {
    pub fn seats(self) -> u8 {
        match self {
            Self::Car => 15,
            Self::Truck => 3,
            _ => 1,
        }
    }
}

impl Vehicle {
    pub fn reachable(self, feet: PitState) -> bool {
        self.taxi.is_none_or(|t| t.speed() == 0.)
            && feet.drive == 0
            && feet.travel & living::FLYING == 0
            && feet.travel & living::MODE != living::BOAT
            && (feet.grounded()
                || matches!(feet.travel & living::MODE, living::SWIM | living::DIVE))
            && (self.z - feet.z).abs() <= 1.6
            && self.nearest(feet.x, feet.y) <= 1.08
    }

    /// Pick a door from the pavement. A request behind the centre pillar
    /// favours the rear bench. When full, return no seat.
    pub fn door(self, feet: PitState, mask: u8) -> Option<Seat> {
        let kind = self.drive.kind()?;
        let mask = mask & kind.seats();
        let distance = |seat: Seat| {
            let [x, y] = self.point(seat.doorway(kind), -seat.side() * 0.67);
            (feet.x - x).powi(2) + (feet.y - y).powi(2)
        };
        Seat::ALL
            .into_iter()
            .filter(|s| mask & s.mask() != 0)
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
    }

    pub fn board(self, feet: PitState, seat: Seat) -> PitState {
        Boarding::start(
            PitState {
                x: self.x,
                y: self.y,
                z: self.z,
                travel: WHEELS | seat.bits() | living::USING | (feet.travel & living::LIFT),
                drive: self.drive.0,
                dents: self.dents,
                ambient: feet.ambient,
                ..Default::default()
            },
            feet,
            false,
        )
    }

    pub fn carry(self, rider: &mut PitState) {
        rider.x = self.x;
        rider.y = self.y;
        rider.z = self.z;
        rider.drive = self.drive.0;
        rider.dents = self.dents;
    }
}

impl PitInput {
    /// A distinct chord in the existing command frame. The seed bit with
    /// no bed and INTERACT can never be a planting, fitting or attack.
    pub fn pull(self) -> bool {
        self.buttons & (Self::INTERACT | Self::SEED_ONE) == Self::INTERACT | Self::SEED_ONE
    }
}
