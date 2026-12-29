//! The room sends a five-bit countdown, sometimes skipping or repeating
//! samples. Preserve its contact beat while posing between updates.
use game_sim::mobpit::companion::FLIGHT;

#[derive(Default)]
pub(crate) struct Clock {
    state: u8,
    remaining: f32,
}

impl Clock {
    pub fn advance(&mut self, state: u8, dt: f32) -> f32 {
        let action = state >> 5;
        let ticks = state & 31;
        let stamp = f32::from(ticks);
        let last = self.state & 31;
        let contact = FLIGHT / 2;
        if action == 0 || action != self.state >> 5 || ticks > last {
            self.remaining = stamp.min(f32::from(FLIGHT));
        } else if last > contact && ticks <= contact {
            self.remaining = f32::from(contact);
        } else {
            // Allow a short extrapolation. Don't start the recoil or the
            // impact rings before the room has actually confirmed a hit.
            let edge = if ticks > contact {
                f32::from(contact) + 0.5
            } else {
                0.
            };
            let predicted = (self.remaining - dt * 30.).max(stamp - 3.).max(edge);
            self.remaining = if ticks < last {
                (predicted + (stamp - predicted) * 0.42)
                    .clamp(edge, self.remaining)
                    .min(stamp + 0.7)
            } else {
                predicted
            };
        }
        self.state = state;
        1. - self.remaining / f32::from(FLIGHT)
    }
}
