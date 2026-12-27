//! A mount or dismount reserves the vehicle for that player until both
//! feet are clear. The predictor and room step the same 30 Hz clock.
//! During this stationary interval the unused dash, yaw and pedal bytes
//! describe the journey. No second vehicle entity or animation RPC.
use super::*;

const OUT: u8 = 0x80;
const PULLED: u8 = 0x40;
const COUNT: u8 = 0x3f;
const UNIT: f32 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boarding {
    pub exiting: bool,
    pub pulled: bool,
    pub remaining: u8,
    /// Foot position in chassis coordinates, metres forward and right.
    pub along: f32,
    pub right: f32,
}

impl Boarding {
    pub fn read(dash: u8, cd: u8, buf: u8) -> Option<Self> {
        let remaining = dash & COUNT;
        (remaining != 0).then_some(Self {
            exiting: dash & OUT != 0,
            pulled: dash & PULLED != 0,
            remaining,
            along: f32::from(cd as i8) * UNIT,
            right: f32::from(buf as i8) * UNIT,
        })
    }

    pub fn ticks(self, kind: Kind) -> u8 {
        let base = match kind {
            Kind::Car => 40,
            Kind::Truck => 46,
            Kind::Motorcycle | Kind::Bicycle | Kind::Moped => 27,
            Kind::Skateboard | Kind::Skates => 19,
        };
        let approach = (self.along - kind.doorway()).abs();
        (base + ((approach - 0.29).max(0.) * 7.).round().min(31.) as u8).min(COUNT)
    }

    pub(super) fn start(mut state: PitState, feet: PitState, exiting: bool) -> PitState {
        let drive = Drive(state.drive);
        let [u, v] = drive.axis();
        let [x, y] = [feet.x - state.x, feet.y - state.y];
        let encode = |m: f32| (m / UNIT).round() as i8 as u8;
        state.cd = encode(u * x + v * y);
        state.buf = encode(v * x - u * y);
        let motion = Self::read(1, state.cd, state.buf).unwrap();
        state.dash = motion.ticks(drive.kind().unwrap()) | if exiting { OUT } else { 0 };
        state.vx = 0.;
        state.vy = 0.;
        state.held = false;
        if exiting {
            state.drive = Drive::new(drive.id(), drive.yaw(), 0.).0 | 1 << 29;
        }
        canonicalize(state)
    }

    pub fn pull(state: PitState, feet: PitState) -> PitState {
        let mut pulled = Self::start(state, feet, true);
        pulled.dash |= PULLED;
        pulled
    }

    pub(super) fn step(self, room: &RoomMovement, mut state: PitState) -> PitState {
        if self.remaining > 1 {
            state.dash -= 1;
            state.drive |= 1 << 29;
            return state;
        }
        if self.exiting {
            // A second vehicle or falling wall may have blocked the first
            // landing since we opened the door. Only let go on safe ground.
            if let Some(feet) =
                room.leave_on_side(state, self.right > 0., self.pulled.then_some(self.along))
            {
                return feet;
            }
        }
        state.dash = 0;
        state.buf = 0;
        state.cd = 0;
        state
    }
}

impl Kind {
    /// Longitudinal foot position at the door or saddle. The truck has a
    /// forward cab and the step is behind the front wheel.
    pub fn doorway(self) -> f32 {
        match self {
            Self::Truck => 1.23,
            Self::Car => -0.07,
            _ => 0.,
        }
    }
}
