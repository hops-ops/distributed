//! In-room fighting. The client sends a choice of target and buttons.
//! A bounded history of *accepted* commands lets a late viewer reproduce the
//! paired poses between updates, including pauses and the lead changing hands.
use super::{
    sparring::{Bout, Mode, FINISH, INPUT_MASK, WRESTLE},
    PitInput,
};

pub const LIVE: i8 = 1;
pub const SPAR: i8 = 2;
pub const PRACTICE: i8 = 3;
pub const COUNTER: i8 = 4;
pub const LEAVE: i8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Start {
        target: u16,
        mode: Mode,
        armed: bool,
        keys: u16,
    },
    Play {
        round: u16,
        keys: u16,
    },
    Leave {
        round: u16,
    },
}

impl PitInput {
    /// Both beds with aim and no-compensation. No shot, fitting, ready
    /// request or companion command can have this exact combination.
    pub fn fight_frame(self) -> bool {
        self.buttons & !Self::EXPLORE == Self::BED_ONE | Self::BED_TWO | Self::AIM | Self::NO_COMP
    }

    pub fn fight(self) -> Option<Command> {
        let keys = self.shot;
        let id = self.delay_ms;
        if !self.fight_frame() || keys & !INPUT_MASK != 0 || !matches!(self.my, 0 | 1) {
            return None;
        }
        let mode = match self.mx {
            0 if id != 0 && self.my == 0 => return Some(Command::Play { round: id, keys }),
            LEAVE if id != 0 && keys == 0 && self.my == 0 => {
                return Some(Command::Leave { round: id })
            }
            LIVE if id != 0 => Mode::Arena,
            SPAR if id == 0 => Mode::Spar,
            PRACTICE if id == 0 => Mode::Practice,
            COUNTER if id == 0 => Mode::Counter,
            _ => return None,
        };
        Some(Command::Start {
            target: id,
            mode,
            armed: self.my == 1,
            keys,
        })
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
            mx: LIVE,
            delay_ms: 21,
            shot: LIGHT,
            ..Default::default()
        };
        assert_eq!(
            frame.fight(),
            Some(Command::Start {
                target: 21,
                mode: Mode::Arena,
                armed: false,
                keys: LIGHT
            })
        );
        assert!(!frame.ready() && frame.companion().is_none() && frame.fitting().is_none());
        assert!(frame.firearm().is_none() && frame.sowing().is_none() && !frame.guard());
        for other in [
            PitInput { mx: 8, ..frame },
            PitInput { mx: SPAR, ..frame },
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
