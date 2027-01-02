//! Street timing. World movement can take over on the follow-through.
//! The same predicates drive the room, local controls and spectator replay.
use super::{Action, Bout, Fighter, ATTACK, DOWN, GRIP_OPEN, LEFT, LIGHT, MODIFIER, RIGHT, UP};

const DIRECTION: u16 = LEFT | RIGHT | UP | DOWN;

impl Fighter {
    // The cue is the point of contact. Leave a few frames for the fist
    // to travel through the target before linking or taking a step.
    fn follow_through(self) -> Option<u16> {
        use Action::*;
        let ticks = match self.action {
            Jab | Cross => 2,
            Hook | BodyShot => 3,
            Uppercut => 4,
            // An entry still here at its cue failed to find a grip.
            Reach | Shoot | Lift => 4,
            _ => return None,
        };
        self.action.contact().map(|cue| cue + ticks)
    }

    /// A third light press can arrive before the jab has linked to its cross.
    pub fn cross_queued(&self) -> bool {
        self.action == Action::Jab
            && self.buffer != 0
            && self.queue & (ATTACK | MODIFIER | DOWN) == LIGHT
    }

    pub(super) fn street_link(&mut self, edge: u16) {
        let Some(link) = self.follow_through() else {
            return;
        };
        // A second tap during the windup, including one wholly inside
        // hit-stop, is worth exactly one follow-up. Reach owns its own
        // directional grapple queue until the hands close.
        if self.action != Action::Reach && edge & ATTACK != 0 {
            self.queue = self.previous | edge;
            self.buffer = self.buffer.max(link.saturating_sub(self.age) as u8 + 1);
        }
        if self.resolved && self.age >= link && (self.buffer != 0 || edge & ATTACK != 0) {
            self.start(Action::Ready);
        }
    }
}

impl Bout {
    pub fn grip_open(&self) -> u16 {
        // At six ticks the street roots have closed to the grip. A
        // buffered throw can begin without another idle beat.
        if self.opponent.street {
            6
        } else {
            GRIP_OPEN
        }
    }

    /// A replay starting in the middle of a mount also needs the exact
    /// exit pose of the last throw. Only impact paused the throw clock.
    pub fn landing_age(&self) -> u16 {
        let action = self.feedback.action;
        let end = action.duration();
        let Some(mount) = self
            .exchange
            .filter(|p| self.opponent.street && p.action == Action::Mount)
        else {
            return end;
        };
        let Some(cue) = action.impact() else {
            return end;
        };
        let pause = self.pause_ticks(action.combat_spec(false, true).hit_stop);
        let elapsed = self
            .tick
            .saturating_sub(self.feedback.tick)
            .saturating_sub(u32::from(mount.age) + u32::from(pause));
        cue + elapsed.min(u32::from(end - cue)) as u16
    }

    /// The owner may step away or switch targets. Never interrupt a live
    /// grip, a queued mount, the scoring pause, or the owner's own fall.
    pub fn street_can_move(&self) -> bool {
        self.street_move_in() == Some(0)
    }

    /// Ticks left in a confirmed follow-through. No estimate during
    /// windup, an opponent's move, or a decision such as a queued mount.
    /// An old snapshot can finish this interval without inventing a hit.
    pub fn street_move_in(&self) -> Option<u16> {
        if !self.opponent.street || self.run.is_some() {
            return None;
        }
        use Action::*;
        let [me, other] = self.players;
        let remaining = |age: u16, end: u16| {
            let ticks = end.saturating_sub(age) + u16::from(self.hit_stop);
            (ticks == 0 || me.stopped_edges & ATTACK == 0).then_some(ticks)
        };
        if let Some(pair) = self.exchange {
            if pair.lead != 0 || self.mount_choice() == Some(true) {
                return None;
            }
            let settle = match pair.action {
                Knee => 4,
                Kick => 6,
                Shoulder | Hip => 4,
                Slam | Reap => 5,
                Break => return remaining(pair.age, 6),
                _ => return None,
            };
            let cue = pair.action.impact()?;
            if pair.age < cue {
                return None;
            }
            return remaining(pair.age, cue + settle);
        }
        // A counter already on the way must be resolved at the real
        // position. A missed swing cannot keep the defender trapped.
        if !other.resolved && other.action.contact().is_some() {
            return None;
        }
        if me.action == Rise && self.feedback.who == 0 {
            let settle = match self.feedback.action {
                Hip | Shoulder | Slam | Reap => 0,
                Double | Mount | Ground | Bridge => 9,
                Sprawl => 15,
                _ => return None,
            };
            return remaining(me.age, settle);
        }
        if me.resolved && me.buffer == 0 {
            if let Some(end) = me.follow_through() {
                // A miss or a block may leave the other person free to
                // respond. Only anticipate a strike that actually landed.
                if self.feedback.who == 0
                    && self.feedback.kind == super::ResultKind::Landed
                    && self.feedback.action == me.action
                {
                    return remaining(me.age, end);
                }
                return (self.hit_stop == 0 && me.age >= end).then_some(0);
            }
        }
        let free = match me.action {
            Ready => me.guard_hold == 0,
            Slip => me.age >= 7,
            Hit => me.age >= 6,
            Fold => me.age >= 9,
            Stagger => me.age >= 12,
            _ => false,
        };
        (self.hit_stop == 0 && free).then_some(0)
    }

    /// A player on top can push off the ground without waiting for the
    /// entire control window. A chosen ground move takes precedence.
    pub(super) fn pushing_off(&self) -> bool {
        let Some(pair) = self.exchange else {
            return false;
        };
        if !self.opponent.street || pair.lead != 0 {
            return false;
        }
        let me = self.players[0];
        if me.previous & DIRECTION == 0 || me.previous & ATTACK != 0 || me.grapple_queue != 0 {
            return false;
        }
        match pair.action {
            Action::Double | Action::Ground => {
                pair.action.impact().is_some_and(|cue| pair.age >= cue + 6)
            }
            Action::Control => true,
            _ => false,
        }
    }
}
