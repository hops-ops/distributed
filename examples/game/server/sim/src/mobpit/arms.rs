//! Meridian firearms in a Mob Pit command. A seed with no bed was unused:
//! the five low seed bits hold the equipped slot and sights. Bed commands,
//! including guard, wardrobe and every crop, retain their original meaning.
//! See client/src/mobpit/arms/command.ts for the writer.

use super::PitInput;

pub mod ballistics;
pub mod grenades;
pub mod loadouts;
pub mod moves;
pub mod range;
pub mod regions;
pub mod smoke;
pub mod surface;
pub mod yard;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Command {
    pub slot: u8,
    pub parts: u8,
    pub ads: bool,
    pub reload: bool,
    pub stance: u8,
    pub lean: i8,
    pub delay_ms: u8,
    /// A serial on FIRE, a gear action on other frames.
    pub word: u16,
}

pub const CROUCH: u8 = 1;
pub const PRONE: u8 = 2;
pub const SPRINT: u8 = 3;
pub const SLIDE: u8 = 4;
pub const SEQUENCE: u16 = 1023;

impl PitInput {
    pub fn firearm(self) -> Option<Command> {
        if !self.aims() || self.buttons >= Self::BED_ONE {
            return None;
        }
        let code = self.buttons / Self::SEED_ONE;
        let slot = (code & 15) as u8;
        if !matches!(slot, 2..=5 | loadouts::LASER | loadouts::LAUNCHER) {
            return None;
        }
        let stance = ((self.shot >> 10) & 3) as u8;
        let lean = ((self.shot >> 12) & 7) as i8;
        let ads = code & 16 != 0;
        let stance = if stance == CROUCH && lean == 7 && !ads {
            SLIDE
        } else {
            stance
        };
        Some(Command {
            slot,
            parts: (self.delay_ms >> 8) as u8,
            ads,
            reload: self.shot & 0x8000 != 0,
            stance,
            lean: if stance >= PRONE { 0 } else { lean.min(6) - 3 },
            delay_ms: self.delay_ms as u8,
            word: self.shot & SEQUENCE,
        })
    }
}

impl Command {
    pub fn eye(self) -> f32 {
        match self.stance {
            PRONE => 0.59,
            CROUCH | SLIDE => 1.14,
            _ => super::ruin::EYES,
        }
    }

    pub fn offset(self, yaw: f32) -> [f32; 3] {
        let across = f32::from(self.lean) * 0.15;
        [yaw.sin() * across, -yaw.cos() * across, 0.]
    }

    /// Keep the maximum stick length under the world's ordinary speed cap.
    /// Full speed with a weapon is a sprint.
    pub fn pace(self) -> f32 {
        let (walk, aim) = match self.slot {
            2 => (1., 0.86),
            3 => (0.92, 0.52),
            4 => (0.96, 0.72),
            5 => (0.95, 0.8),
            loadouts::LAUNCHER => (0.88, 0.5),
            _ => (1., 0.85),
        };
        let speed = if self.ads {
            let modifier = loadouts::fitted(self.slot, self.parts)
                .unwrap_or_default()
                .into_iter()
                .flatten()
                .fold(1., |m, a| m * a.row[16] as f32 / 100.);
            aim * modifier
        } else {
            walk
        };
        speed
            * match self.stance {
                SPRINT | SLIDE if !self.ads => 1.,
                CROUCH => 0.48,
                PRONE => 0.25,
                _ => 0.78,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diagonal_stick_and_the_unarmed_dash_cannot_cancel_a_stance_penalty() {
        for (stance, scale) in [(CROUCH, 0.48), (PRONE, 0.25), (SPRINT, 1.)] {
            let pace = 0.96 * scale; // Carbine, hip fire.
            for (mx, my) in [(127, 0), (127, -127), (-128, 127), (48, 64)] {
                let input = PitInput {
                    mx,
                    my,
                    buttons: PitInput::AIM | PitInput::DASH | (4 * PitInput::SEED_ONE),
                    shot: (u16::from(stance) << 10) | (3 << 12),
                    ..PitInput::default()
                };
                let moved = input.movement();
                assert_eq!(moved.buttons, 0);
                // Each component rounds separately. Two rounded lengths can
                // differ by more than one unit even at exactly the same pace.
                let length = f32::from(mx).hypot(f32::from(my));
                let allowed = length.min(127.) * pace;
                for (before, after) in [(mx, moved.mx), (my, moved.my)] {
                    let target = f32::from(before) / length * allowed;
                    assert!((f32::from(after) - target).abs() <= 0.5);
                }
            }
        }
    }

    #[test]
    fn sliding_keeps_sprint_momentum_and_a_low_eye_without_a_lean() {
        let input = PitInput {
            mx: 127,
            buttons: PitInput::AIM | (4 * PitInput::SEED_ONE),
            shot: (1 << 10) | (7 << 12),
            ..Default::default()
        };
        let slide = input.firearm().unwrap();
        assert_eq!((slide.stance, slide.lean, slide.eye()), (SLIDE, 0, 1.14));
        let crouch = PitInput {
            shot: (1 << 10) | (3 << 12),
            ..input
        };
        assert!(input.movement().mx > crouch.movement().mx);
        assert!(input.movement().mx < 127);
    }

    #[test]
    fn arms_never_alias_any_bed_or_the_ordinary_laser() {
        let mut i = PitInput {
            buttons: PitInput::AIM | PitInput::FIRE,
            shot: 0xf7ab,
            delay_ms: 0x1540,
            ..Default::default()
        };
        assert_eq!(i.firearm(), None);
        for code in 2..=5 {
            i.buttons = PitInput::AIM | ((code + 16) * PitInput::SEED_ONE);
            let cmd = i.firearm().unwrap();
            assert_eq!(cmd.slot, code as u8);
            assert_eq!((cmd.parts, cmd.delay_ms, cmd.word), (21, 64, 939));
            assert!(cmd.ads && cmd.reload && cmd.stance == CROUCH);
            assert!(!i.guard() && i.fitting().is_none() && i.sowing().is_none());
            for bed in 1..=3 {
                let sow = PitInput {
                    buttons: i.buttons | (bed * PitInput::BED_ONE),
                    ..i
                };
                assert!(sow.firearm().is_none() && sow.sowing().is_some());
            }
        }
    }
}
