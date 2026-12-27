//! A fighter nominates both weapons together. Never trust a damage,
//! capacity or timing value from the player. Decode the two sets of
//! fittings against exactly the same table used by a live shot.
use super::grenades::{POUCH, SMOKE};
use super::{Ballistics, Command, LASER};

const PRIMARIES: [u8; 4] = [3, 4, 5, LASER];
const PISTOL: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::zone) struct Loadout {
    pub primary: u8,
    pub sidearm: u8,
    pub parts: [u8; 2],
    pub grenade: u8,
    pub smoke: u8,
}

impl Default for Loadout {
    fn default() -> Self {
        Self {
            primary: 4,
            sidearm: PISTOL,
            parts: [0; 2],
            grenade: 0,
            smoke: POUCH.smoke,
        }
    }
}

impl Loadout {
    /// Only on a join or an edit. The low byte of the interpolation
    /// delay is available for the sidearm because this cannot be a shot.
    pub fn read(cmd: Command) -> Option<Self> {
        let ask = Self {
            primary: cmd.slot,
            sidearm: if cmd.word & 16 == 0 { PISTOL } else { LASER },
            grenade: ((cmd.word >> 5) & 1) as u8,
            smoke: ((cmd.word >> 6) & 3) as u8,
            parts: [cmd.parts, cmd.delay_ms],
        };
        if !matches!(cmd.word & 15, 11 | 13..=15)
            || cmd.word > 255
            || !PRIMARIES.contains(&ask.primary)
            || ask.primary == ask.sidearm
            || ask.smoke >= POUCH.stock + POUCH.smoke
        {
            return None;
        }
        Ballistics::with(ask.primary, ask.parts[0])?;
        Ballistics::with(ask.sidearm, ask.parts[1])?;
        Some(ask)
    }

    /// Echo the accepted kit on the match board. A last edit can arrive
    /// after the countdown. Everyone starts from the room's decision.
    pub fn word(self) -> u32 {
        u32::from_le_bytes([
            self.primary | (self.sidearm << 4),
            self.grenade | (self.smoke << 1),
            self.parts[0],
            self.parts[1],
        ])
    }

    pub fn permits(self, cmd: Command, fire: bool) -> bool {
        if (cmd.slot, cmd.parts) != (self.primary, self.parts[0])
            && (cmd.slot, cmd.parts) != (self.sidearm, self.parts[1])
        {
            return false;
        }
        let action = cmd.word & 15;
        if !fire && (1..=9).contains(&action) {
            let kind = ((action - 1) % 3) as u8;
            return kind == self.grenade || kind == SMOKE && self.smoke > 0;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_fit_or_duplicate_rejects_the_entire_request() {
        let ask = Command {
            slot: 4,
            parts: 64,
            word: 11 | 32 | 128,
            ..Command::default()
        };
        let kit = Loadout::read(ask).unwrap();
        assert_eq!(kit.word().to_le_bytes(), [0x24, 5, 64, 0]);
        for bad in [
            Command { slot: 2, ..ask },
            Command {
                slot: LASER,
                word: 15 | 16,
                ..ask
            },
            Command { parts: 255, ..ask },
            Command {
                delay_ms: 255,
                ..ask
            },
            Command {
                word: 14 | (3 << 6),
                ..ask
            },
            Command {
                word: 13 | 256,
                ..ask
            },
            Command { word: 12, ..ask },
        ] {
            assert_eq!(Loadout::read(bad), None);
        }
        let choose = |slot, parts, word| Command {
            slot,
            parts,
            word,
            ..Command::default()
        };
        for action in [0, 2, 3, 5, 6, 8, 9] {
            assert!(kit.permits(choose(2, 0, action), false));
            assert!(kit.permits(choose(4, 64, action), false));
        }
        for action in [1, 4, 7] {
            assert!(!kit.permits(choose(2, 0, action), false));
            assert!(kit.permits(choose(2, 0, action), true), "shot serial");
        }
        assert!(!kit.permits(choose(4, 0, 1), true));
        assert!(!kit.permits(choose(3, 0, 1), true));
        let pulse = Loadout::read(Command {
            word: 15 | 16,
            ..ask
        })
        .unwrap();
        assert!(pulse.permits(choose(LASER, 0, 1), true));
        assert!(!pulse.permits(choose(LASER, 0, 3), false));
    }
}
