//! The partner acts on the preceding tick. It can't see today's player input.
use super::{
    Action, Exchange, Fighter, Mode, DOWN, EVADE, GRAB, GRIP_OPEN, GUARD, HEAVY, LEFT, LIGHT,
    RIGHT, UP,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Opponent {
    plan: usize,
    delay: u16,
    active: u16,
    held: u16,
}

impl Opponent {
    pub(super) fn command(
        &mut self,
        mode: Mode,
        players: [Fighter; 2],
        pair: Option<Exchange>,
        armed: bool,
    ) -> u16 {
        if mode == Mode::Practice {
            return 0;
        }
        if let Some(p) = pair {
            self.delay = 18;
            self.active = 0;
            if p.lead == 1 && p.action == Action::Clinch && p.age == GRIP_OPEN + 14 {
                return [HEAVY, LIGHT, HEAVY | DOWN, HEAVY | UP, LIGHT | UP][(self.plan / 3) % 5];
            }
            if p.lead == 1 && p.action == Action::Control && p.age == 22 {
                return LIGHT;
            }
            if p.lead == 0 && mode == Mode::Spar {
                if p.action == Action::Ground && p.age >= 10 && self.plan.is_multiple_of(3) {
                    return GUARD;
                }
                if p.action == Action::Control && p.age == 16 && self.plan % 2 == 1 {
                    return GRAB;
                }
                if p.action.reversible() && !p.counter && p.age == 7 && self.plan % 5 == 2 {
                    self.plan += 1;
                    return GUARD;
                }
            }
            return 0;
        }
        let [them, me] = players;
        if me.action == Action::Rise {
            return 0;
        }
        if self.active > 0 {
            self.active -= 1;
            return self.held;
        }
        self.delay = self.delay.saturating_sub(1);
        if !matches!(me.action, Action::Ready | Action::Cover) {
            return 0;
        }
        let gap = (them.x - me.x).abs();
        let approach = if them.x > me.x { RIGHT } else { LEFT };
        if gap > if armed { 1180 } else { 1060 } {
            return approach;
        }
        if self.delay > 0 {
            return 0;
        }
        // Counter practice repeats predictable windups. Spar alternates
        // pressure, defense and takedowns without reacting to unseen input.
        const DRILL: [u16; 4] = [HEAVY, GRAB, DOWN | GRAB, LIGHT];
        const SPAR: [u16; 14] = [
            LIGHT,
            HEAVY,
            GUARD,
            GRAB,
            EVADE,
            DOWN | GRAB,
            LIGHT,
            GUARD,
            GRAB,
            HEAVY,
            DOWN | HEAVY,
            DOWN | LIGHT,
            GUARD,
            GRAB,
        ];
        let drill = mode == Mode::Counter;
        let plan: &[u16] = if drill { &DRILL } else { &SPAR };
        self.held = plan[self.plan % plan.len()];
        self.plan = self.plan.wrapping_add(1);
        self.active = match self.held {
            LIGHT if !drill => 17,
            GUARD => 22,
            _ => 0,
        };
        self.delay = if drill {
            76
        } else {
            29 + (self.plan % 10) as u16
        };
        self.held
    }
}
