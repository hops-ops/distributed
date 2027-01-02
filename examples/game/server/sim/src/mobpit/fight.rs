//! In-room fighting. The client sends a choice of target and buttons.
//! A bounded history of *accepted* commands lets a late viewer reproduce the
//! paired poses between updates, including pauses and the lead changing hands.
use super::{
    sparring::{Action, Bout, Fighter, Mode, FINISH, INPUT_MASK, WRESTLE},
    PitInput,
};

/// After a street whip the lead is free once the wrist opens. The
/// receiver takes several more strides before bracing on the pavement.
pub const WHIP_RELEASE: u16 = 26;
pub const STUMBLE_TICKS: u8 = 46;
pub const KNOCKDOWN_TICKS: u8 = 53;

/// The two tracks play the same get-up after different lead-ins.
pub const PAIRED_STAND_START: u16 = 4;
pub const FALL_STAND_START: u8 = 23;

/// Heading of a grounded resident relative to the grip. Both the
/// room and the local follow-through transition use this same turn.
pub fn landing_turn(b: &Bout) -> Option<f32> {
    use super::sparring::ResultKind::{Blocked, Held, Landed};
    use std::f32::consts::{FRAC_PI_2, PI};
    let hit = b.feedback;
    if b.run.is_some() || hit.who != 0 || !matches!(hit.kind, Landed | Blocked | Held) {
        return None;
    }
    match hit.action {
        Action::Slam => Some(-FRAC_PI_2),
        Action::Bridge => Some(0.),
        Action::Sprawl => None,
        a if a.ends_grounded() || a == Action::Mount => Some(PI),
        _ => None,
    }
}

/// A standing throw releases on the pavement. After a double-leg or
/// ground punch the receiver may already have lifted their shoulders
/// while the player was pushing off. Carry those frames into the solo
/// track instead of dropping the receiver back onto the pavement.
pub fn released_knockdown(receiver: &Fighter, knocked_out: bool) -> u8 {
    let elapsed = receiver.age.saturating_sub(PAIRED_STAND_START);
    if knocked_out || receiver.action != Action::Rise || elapsed == 0 {
        return 17;
    }
    u16::from(FALL_STAND_START)
        .saturating_add(elapsed)
        .min(u16::from(KNOCKDOWN_TICKS - 1)) as u8
}

/// A swept circle in the thrower's local [left, forward] plane, in
/// metres from the middle of the grip. The two roots alone miss the
/// receiver's feet rotating sideways in a slam and behind in a toss.
pub struct Clearance {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub radius: f32,
}

const fn sweep(a: [f32; 2], b: [f32; 2], radius: f32) -> Clearance {
    Clearance { a, b, radius }
}

/// Fitted to the swept Vesper limbs on both casts. The renderer test
/// checks these bounds against the motion bank whenever a pose changes.
pub fn throw_space(action: super::sparring::Action) -> &'static [Clearance] {
    use super::sparring::Action::*;
    const TOSS: [Clearance; 2] = [
        sweep([0.03, -0.38], [0.03, 0.68], 0.63),
        sweep([-0.26, -1.35], [-0.21, -0.56], 0.74),
    ];
    const SLAM: [Clearance; 2] = [
        sweep([0.03, -0.20], [0., 0.58], 0.76),
        sweep([-0.92, 0.], [-0.82, 0.38], 0.58),
    ];
    const REAP: [Clearance; 1] = [sweep([0.04, -0.13], [0.06, 0.80], 0.85)];
    const DOUBLE: [Clearance; 2] = [
        sweep([0., -0.35], [0., 0.98], 0.64),
        sweep([0., 1.35], [0., 1.99], 0.83),
    ];
    match action {
        Shoulder | Hip => &TOSS,
        Slam => &SLAM,
        Reap => &REAP,
        Double => &DOUBLE,
        _ => &[],
    }
}

/// Client focus must respect the same walls, parked cars and shops as
/// walking. The authority checks the complete path again on contact.
pub fn in_sight(context: super::PitRoomContext, from: [f32; 3], to: [f32; 3]) -> bool {
    let delta = std::array::from_fn(|i| to[i] - from[i]);
    let distance = delta.iter().map(|v| v * v).sum::<f32>().sqrt();
    distance < 0.01
        || super::among_solids(context, |solids| {
            let mask = super::LAYER_SOLID
                | super::LAYER_PIECE
                | super::LAYER_FIXTURE
                | super::LAYER_PARKED
                | super::LAYER_SOIL;
            solids
                .raycast(&super::Ray::new(from, delta, distance).mask(mask))
                .is_none()
        })
}

/// Only an attempt names a pedestrian. Subsequent input names the
/// short-lived action, so a delayed throw cannot affect a new target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Attempt {
        target: u16,
        keys: u16,
        running: bool,
    },
    /// A second tap in flight before the action id comes back. This
    /// names the opener's input sequence, never another pedestrian.
    Follow {
        opener: u16,
        keys: u16,
        yaw: f32,
    },
    Play {
        action: u16,
        keys: u16,
        yaw: f32,
    },
}

impl PitInput {
    /// Both beds with aim and no-compensation. No shot, fitting, ready
    /// request or companion command can have this exact combination.
    pub fn fight_frame(self) -> bool {
        self.buttons & !Self::EXPLORE == Self::BED_ONE | Self::BED_TWO | Self::AIM | Self::NO_COMP
    }

    pub fn fight(self) -> Option<Command> {
        use super::sparring::{EVADE, GRAB, GUARD, HEAVY, LIGHT};
        let keys = self.shot;
        let id = self.delay_ms;
        if !self.fight_frame()
            || self.my != 0
            || id == 0
            || keys & !INPUT_MASK != 0
            || !self.yaw.is_finite()
        {
            return None;
        }
        match self.mx {
            0 if keys & (LIGHT | HEAVY | GRAB | GUARD | EVADE) != 0 => Some(Command::Attempt {
                target: id,
                keys,
                running: false,
            }),
            2 if keys == LIGHT => Some(Command::Attempt {
                target: id,
                keys,
                running: true,
            }),
            3 if keys & (LIGHT | HEAVY | GRAB) != 0 && keys & (GUARD | EVADE) == 0 => {
                Some(Command::Follow {
                    opener: id,
                    keys,
                    yaw: self.yaw,
                })
            }
            1 => Some(Command::Play {
                action: id,
                keys,
                yaw: self.yaw,
            }),
            _ => None,
        }
    }
}

/// Enough history for ordinary jitter and the 10 Hz observer stream.
/// A checkpoint is self-contained even after a tab sleeps for minutes.
const HISTORY: usize = 10;

#[derive(Clone, Debug, bitcode::Encode, bitcode::Decode)]
pub struct Playback {
    pub base: Bout,
    /// Confirmed lethal contact in the room, on the bout's own clock.
    pub knockout: Option<u32>,
    keys: [u16; HISTORY],
    len: u8,
}

impl Playback {
    pub fn new(bout: &Bout) -> Self {
        Self {
            base: bout.clone(),
            knockout: None,
            keys: [0; HISTORY],
            len: 0,
        }
    }

    pub fn record(&mut self, bout: &mut Bout, keys: u16) {
        if bout.winner.is_some() {
            return;
        }
        let keys = if self.knockout.is_some() {
            FINISH
        } else {
            keys & INPUT_MASK
        };
        let keys = if bout.armed {
            keys & !WRESTLE
        } else {
            keys | WRESTLE
        };
        if usize::from(self.len) == HISTORY {
            self.base.step([self.keys[0], 0]);
            self.keys.rotate_left(1);
        } else {
            self.len += 1;
        }
        self.keys[usize::from(self.len) - 1] = keys;
        bout.step([keys, 0]);
    }

    pub fn inputs(&self) -> &[u16] {
        &self.keys[..usize::from(self.len)]
    }

    pub fn tick(&self) -> u32 {
        self.base.tick + u32::from(self.len)
    }

    pub fn encode(&self) -> Vec<u8> {
        bitcode::encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let frame: Self = bitcode::decode(bytes).ok()?;
        let b = &frame.base;
        if usize::from(frame.len) > HISTORY
            || b.tick.checked_add(u32::from(frame.len)).is_none()
            || !b.valid_checkpoint()
            || b.winner.is_some() && frame.len != 0
            || frame
                .knockout
                .is_some_and(|end| b.mode != Mode::Arena || end > frame.tick())
            || frame.inputs().iter().enumerate().any(|(i, &key)| {
                let finished = frame.knockout.is_some_and(|end| end <= b.tick + i as u32);
                key & !INPUT_MASK != if finished { FINISH } else { 0 }
            })
        {
            return None;
        }
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::sparring::{DOWN, GRAB, HEAVY, LIGHT, UP};

    #[test]
    fn exclusively_claims_fight_frames_even_when_malformed() {
        let frame = PitInput {
            buttons: PitInput::BED_ONE | PitInput::BED_TWO | PitInput::AIM | PitInput::NO_COMP,
            mx: 0,
            delay_ms: 21,
            shot: LIGHT,
            ..Default::default()
        };
        assert_eq!(
            frame.fight(),
            Some(Command::Attempt {
                target: 21,
                keys: LIGHT,
                running: false
            })
        );
        assert!(!frame.ready() && frame.companion().is_none() && frame.fitting().is_none());
        assert!(frame.firearm().is_none() && frame.sowing().is_none() && !frame.guard());
        assert!(frame.order().is_none() && !frame.sprint());
        for other in [
            PitInput { mx: 8, ..frame },
            PitInput { shot: UP, ..frame },
            PitInput {
                yaw: f32::NAN,
                ..frame
            },
            PitInput { my: -1, ..frame },
            PitInput {
                shot: 1 << 14,
                ..frame
            },
            PitInput {
                delay_ms: 0,
                ..frame
            },
        ] {
            assert_eq!(other.fight(), None);
            assert!(other.order().is_none() && !other.sprint());
            assert_eq!((other.controls().buttons, other.controls().mx), (0, 0));
        }
        for extra in [
            PitInput::FIRE,
            PitInput::ATTACK,
            PitInput::DIVE,
            PitInput::INTERACT,
        ] {
            assert!(!PitInput {
                buttons: frame.buttons | extra,
                ..frame
            }
            .fight_frame());
        }
    }

    #[test]
    fn a_cold_observer_can_recover_every_tick_and_every_contact() {
        for mode in [Mode::Practice, Mode::Spar, Mode::Counter, Mode::Arena] {
            for armed in [false, true] {
                let mut b = if armed {
                    Bout::armed(mode)
                } else {
                    Bout::new(mode)
                };
                let mut tape = Playback::new(&b);
                for i in 0..700 {
                    let input = match i % 140 {
                        0 => GRAB,
                        6 => UP | HEAVY,
                        121 => DOWN | GRAB,
                        129..=136 => LIGHT,
                        _ => 0,
                    };
                    tape.record(&mut b, input);
                    if mode == Mode::Arena && i == 630 {
                        tape.knockout = Some(b.tick);
                    }
                    let wire = tape.encode();
                    assert!(wire.len() < 256);
                    let snap = Playback::decode(&wire).unwrap();
                    let mut restored = snap.base.clone();
                    for &keys in snap.inputs() {
                        restored.step([keys, 0]);
                    }
                    assert_eq!(snap.tick(), b.tick);
                    assert_eq!(restored, b);
                }
            }
        }
        assert!(Playback::decode(&[]).is_none());
    }
}
