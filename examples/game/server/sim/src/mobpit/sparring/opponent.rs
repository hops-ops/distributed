//! The partner acts on the preceding tick. It can't see today's player input.
use super::{
    Action, Exchange, Fighter, Mode, DOWN, EVADE, GRAB, GRIP_OPEN, GUARD, HEAVY, LEFT, LIGHT,
    MODIFIER, RIGHT, UP,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub(super) struct Opponent {
    pub(super) plan: usize,
    /// Pursuit and initiation are owned by the city, even when the gap
    /// would ordinarily prompt the sparring AI to step forward.
    pub(super) street: bool,
    pub(super) delay: u16,
    active: u16,
    held: u16,
    pub(super) last_throw: Option<(Action, u8)>,
}

impl Opponent {
    // Cover after feeling a combination. Start holding during the flinch
    // so this is an ordinary block when the head comes back up, never
    // an instant parry of the next input. A grab still beats this guard.
    pub(super) fn cover_up(&mut self) {
        self.held = GUARD;
        self.active = 23;
    }

    pub(super) fn command(
        &mut self,
        mode: Mode,
        players: [Fighter; 2],
        pair: Option<Exchange>,
        armed: bool,
        wrestling: bool,
    ) -> u16 {
        if mode == Mode::Practice {
            return 0;
        }
        if let Some(p) = pair {
            self.delay = 18;
            self.active = 0;
            if p.lead == 1 && p.action == Action::Clinch && p.age == GRIP_OPEN + 14 {
                let moves: &[u16] = if wrestling && !armed {
                    &[
                        HEAVY,
                        LIGHT,
                        HEAVY | DOWN,
                        HEAVY | UP,
                        LIGHT | UP,
                        GRAB,
                        MODIFIER | LIGHT,
                    ]
                } else {
                    &[HEAVY, LIGHT, HEAVY | DOWN, HEAVY | UP, LIGHT | UP]
                };
                return moves[(self.plan / 3) % moves.len()];
            }
            if p.lead == 1 && p.action == Action::Control && p.age == 22 {
                return LIGHT;
            }
            if p.lead == 0 && matches!(mode, Mode::Spar | Mode::Arena) {
                if p.action == Action::Ground && p.age >= 10 && self.plan.is_multiple_of(3) {
                    return GUARD;
                }
                if p.action == Action::Control && p.age == 16 && self.plan % 2 == 1 {
                    return GRAB;
                }
                if p.action.reversible() && !p.counter && p.age == 7 {
                    // A quick re-grab can keep the CPU from ever starting
                    // another plan. Read the visible throw after seven ticks
                    // and counter the third identical throw even under that pressure.
                    let count = match self.last_throw {
                        Some((action, count)) if action == p.action => count.saturating_add(1),
                        _ => 1,
                    };
                    if self.plan % 5 == 2 || (wrestling && count >= 3) {
                        self.last_throw = None;
                        self.plan = self.plan.wrapping_add(1);
                        return GUARD;
                    }
                    self.last_throw = wrestling.then_some((p.action, count));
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
        if self.street {
            return 0;
        }
        let gap = (them.x - me.x).abs();
        let far = gap > if armed { 1180 } else { 1060 };
        // Approaching a raider should not spend its entire reaction
        // delay. Otherwise the first jab always beats a requested grab.
        if !(mode == Mode::Arena && self.plan == 0 && far) {
            self.delay = self.delay.saturating_sub(1);
        }
        if !matches!(me.action, Action::Ready | Action::Cover) {
            return 0;
        }
        if far {
            return if them.x > me.x { RIGHT } else { LEFT };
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
