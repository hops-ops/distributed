//! The room sends a five-bit countdown, sometimes skipping or repeating
//! samples. Preserve its contact beat while posing between updates.
use super::mesh::ease;
use game_sim::mobpit::companion::{CHARGE, FLIGHT, GUARD, POUNCE, STRIKE};
use glam::Vec2;

#[derive(Default)]
pub(super) struct Clock {
    state: u8,
    remaining: f32,
}

impl Clock {
    pub fn advance(&mut self, state: u8, dt: f32) -> Action {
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
        Action::at(action, 1. - self.remaining / f32::from(FLIGHT))
    }
}

pub(super) struct Action {
    pub t: f32,
    pub striking: bool,
    pub windup: f32,
    pub impact: f32,
    pub brace: f32,
    pub bark: f32,
    pub leap: f32,
    pub extension: f32,
    pub landing: f32,
    pub plant: f32,
}

impl Action {
    fn at(action: u8, t: f32) -> Self {
        let striking = matches!(action, STRIKE | POUNCE | CHARGE);
        let hit = f32::from(striking);
        let pounce = f32::from(action == POUNCE);
        let charge = f32::from(action == CHARGE);
        let leap = ((t - 0.042) / 0.458).clamp(0., 1.);
        Self {
            t,
            striking,
            windup: hit * ease(0., 0.043, t) * ease(0.175, 0.043, t),
            impact: hit * ease(0.25, 0.479, t) * ease(0.704, 0.514, t),
            brace: charge * ease(0., 0.15, t) * ease(0.68, 0.45, t),
            bark: f32::from(action == GUARD) * ease(0., 0.25, t) * ease(0.93, 0.4, t),
            leap: pounce * 4. * leap * (1. - leap),
            extension: pounce * ease(0., 0.104, t) * ease(0.617, 0.5, t),
            landing: pounce * ease(0.436, 0.529, t) * ease(0.738, 0.545, t),
            plant: charge * ease(0.394, 0.493, t) * ease(0.636, 0.528, t),
        }
    }

    /// Displacement of a paw from its bind point during an attack. The
    /// forepaws reach first. Draw the hind legs under the hips on descent.
    pub fn foot(&self, hind: bool, other: f32, gait: Vec2) -> Vec2 {
        if self.extension > 0. {
            let gather = ease(0.239, 0.493, self.t);
            let stretch = ease(0.047, 0.26, self.t);
            let lead = other - 0.5;
            let target = if hind {
                Vec2::new(
                    -0.292 + 0.425 * gather - 0.031 * lead,
                    self.leap * 0.724 + 0.082 * gather * ease(0.59, 0.45, self.t),
                )
            } else {
                Vec2::new(
                    0.072 + 0.223 * stretch + 0.051 * lead - 0.098 * gather,
                    self.leap * (0.889 - 0.17 * stretch + 0.058 * lead),
                )
            };
            gait.lerp(target, self.extension)
        } else if self.plant > 0. {
            let reach = if hind { -0.167 } else { 0.143 };
            gait.lerp(Vec2::new(reach + 0.06 * (other - 0.5), 0.), self.plant)
        } else {
            gait
        }
    }

    pub fn spine(&self) -> Vec2 {
        let flight = self.leap * 0.651;
        let pitch = self.leap * (0.272 - self.t) * 0.82;
        let fore = flight + pitch
            - 0.05 * self.windup
            - 0.087 * self.landing
            - 0.059 * self.brace
            - 0.054 * self.plant
            - 0.022 * self.bark;
        let hind = flight - pitch - 0.041 * self.windup - 0.049 * self.landing - 0.029 * self.plant;
        Vec2::new(fore, hind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_frames_do_not_reverse_the_leap_or_preempt_contact() {
        for fps in [30, 60, 120] {
            let mut clock = Clock::default();
            let mut prev = 0.;
            let mut apex = 0f32;
            for frame in 0..fps {
                let tick = frame * 30 / fps;
                let stamp = (30 - (tick / 3) * 3) as u8;
                let a = clock.advance((POUNCE << 5) | stamp, 1. / fps as f32);
                assert!(a.t >= prev && (a.t - prev) < 0.08);
                if tick < 15 {
                    assert!(a.t < 0.5);
                }
                if tick == 15 && frame == fps / 2 {
                    assert_eq!(a.leap, 0.);
                    assert!(a.foot(false, 0., Vec2::ONE).y < 1e-5);
                    assert!(a.spine().x < 0.);
                }
                apex = apex.max(a.leap);
                prev = a.t;
            }
            assert!(apex > 0.99);
        }
    }
    #[test]
    fn a_skipped_beat_lands_all_four_hooves_together() {
        let mut clock = Clock::default();
        clock.advance((CHARGE << 5) | 18, 1. / 30.);
        let action = clock.advance((CHARGE << 5) | 12, 1. / 30.);
        assert_eq!(action.t, 0.5);
        for hind in [false, true] {
            let foot = action.foot(hind, 0., Vec2::new(0.2, 0.15));
            assert!(foot.y < 0.005);
            assert_eq!(foot.x < 0., hind);
        }
    }
}
