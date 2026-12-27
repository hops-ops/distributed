//! Meridian's stance and slide limits, counted in the same funded 30 Hz
//! commands as the weapon timers. Healthy input already follows this
//! curve. Allow a tick of disagreement between prediction and the room.
use super::{MoveState, PitInput};
use game_sim::mobpit::arms::{
    moves::{slide_stick, SLIDE_FROM, SLIDE_REST, SLIDE_TICKS, STANCE_REST},
    CROUCH, PRONE, SLIDE, SPRINT,
};

#[derive(Default)]
pub(in crate::zone) struct Stride {
    stance: Option<u8>,
    held: u16,
    sliding: u16,
    rest: u16,
}

impl Stride {
    pub fn judge(&mut self, body: &MoveState, mut input: PitInput) -> PitInput {
        self.rest = self.rest.saturating_sub(1);
        let Some(cmd) = input.firearm() else {
            self.stance = None;
            self.sliding = 0;
            return input;
        };
        let mut stance = match cmd.stance {
            SLIDE | CROUCH => CROUCH,
            PRONE => PRONE,
            _ => 0,
        };
        if let Some(last) = self.stance {
            if self.held < STANCE_REST - 1 && !input.jump() {
                stance = last;
            }
        }
        let mut sliding = false;
        if cmd.stance == SLIDE && stance == CROUCH && !input.jump() {
            let moving = body.vx.hypot(body.vy) >= SLIDE_FROM - 0.4;
            if self.sliding > 0 {
                sliding = self.sliding <= SLIDE_TICKS;
            } else if self.rest == 0 && body.air == 0 && moving {
                sliding = true;
                self.rest = SLIDE_REST - 1;
            }
            if sliding {
                let cap = slide_stick(self.sliding.saturating_sub(1)) * 127. + 2.;
                let (x, y) = (f32::from(input.mx), f32::from(input.my));
                let len = x.hypot(y);
                if len > cap {
                    input.mx = (x * cap / len) as i8;
                    input.my = (y * cap / len) as i8;
                }
                self.sliding += 1;
            }
        }
        if !sliding {
            self.sliding = 0;
        }
        if self.stance == Some(stance) {
            self.held = self.held.saturating_add(1);
        } else {
            self.stance = Some(stance);
            self.held = 1;
        }
        // Keep sprint on a valid standing request. A rejected slide is a
        // crouch. Repack only the pose bits, leaving the action untouched.
        let accepted = if sliding { SLIDE } else { stance };
        if accepted != cmd.stance && !(cmd.stance == SPRINT && stance == 0) {
            input.shot = (input.shot & !0x7c00) | (u16::from(stance) << 10) | (3 << 12);
        }
        input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(stance: u8) -> PitInput {
        let (pose, lean) = if stance == SLIDE {
            (CROUCH, 7)
        } else {
            (stance, 3)
        };
        PitInput {
            mx: 127,
            buttons: PitInput::AIM | (4 * PitInput::SEED_ONE),
            shot: 0x8000 | (lean << 12) | (u16::from(pose) << 10) | 537,
            ..PitInput::default()
        }
    }

    #[test]
    fn a_slide_requires_speed_ground_and_recovery_and_follows_the_shared_curve() {
        let running = MoveState {
            vx: SLIDE_FROM,
            ..MoveState::default()
        };
        let slide = ask(SLIDE);
        for state in [MoveState::default(), MoveState { air: 1, ..running }] {
            let idle = Stride::default().judge(&state, slide).firearm().unwrap();
            assert_eq!(idle.stance, CROUCH);
            assert!(idle.reload && idle.word == 537);
        }
        let mut stride = Stride::default();
        for t in 0..SLIDE_TICKS {
            let mut good = slide;
            good.mx = (slide_stick(t) * 127.).round() as i8;
            assert_eq!(stride.judge(&running, good), good);
        }
        let late = stride.judge(&running, slide);
        assert!(late.mx < 65);
        assert_eq!(
            stride.judge(&running, slide).firearm().unwrap().stance,
            CROUCH
        );
        let mut stride = Stride::default();
        let _ = stride.judge(&running, slide);
        let _ = stride.judge(&running, PitInput::default());
        assert_eq!(
            stride.judge(&running, slide).firearm().unwrap().stance,
            CROUCH
        );
        for _ in 0..SLIDE_REST {
            let _ = stride.judge(&running, ask(0));
        }
        assert_eq!(
            stride.judge(&running, slide).firearm().unwrap().stance,
            SLIDE
        );
    }

    #[test]
    fn standing_cannot_flicker_in_and_out_of_prone() {
        let mut stride = Stride::default();
        let state = MoveState::default();
        assert_eq!(stride.judge(&state, ask(PRONE)), ask(PRONE));
        for _ in 1..STANCE_REST - 1 {
            assert_eq!(stride.judge(&state, ask(0)), ask(PRONE));
        }
        assert_eq!(stride.judge(&state, ask(0)), ask(0));
    }
}
