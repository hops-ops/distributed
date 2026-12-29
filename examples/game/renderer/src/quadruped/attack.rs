//! The room sends a five-bit countdown, sometimes skipping or repeating
//! samples. Preserve its contact beat while posing between updates.
use super::{mesh::ease, Breed, CAT, DOG, GOAT};
use game_sim::mobpit::companion::{CHARGE, FLIGHT, GUARD, POUNCE, STRIKE};
use glam::Vec2;

#[derive(Default)]
pub(super) struct Clock {
    state: u8,
    remaining: f32,
}

impl Clock {
    pub fn advance(&mut self, breed: Breed, state: u8, dt: f32) -> Action {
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
        Action::at(breed, action, 1. - self.remaining / f32::from(FLIGHT))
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
    pub bite: f32,
    pub rake: f32,
    pub headbutt: f32,
}

impl Action {
    fn at(breed: Breed, action: u8, t: f32) -> Self {
        let striking = matches!(action, STRIKE | POUNCE | CHARGE);
        let hit = f32::from(striking);
        let pounce = f32::from(action == POUNCE);
        let charge = f32::from(action == CHARGE);
        let basic = f32::from(action == STRIKE);
        let bite = basic * f32::from(breed.0 == DOG);
        let rake = basic * f32::from(breed.0 == CAT);
        let headbutt = basic * f32::from(breed.0 == GOAT);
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
            plant: (charge + headbutt + 0.66 * bite)
                * ease(0.394, 0.493, t)
                * ease(0.636, 0.528, t),
            bite: bite * ease(0.15, 0.348, t) * ease(0.711, 0.543, t),
            rake: rake * ease(0.273, 0.421, t) * ease(0.65, 0.526, t),
            headbutt: headbutt * ease(0.105, 0.338, t) * ease(0.67, 0.48, t),
        }
    }

    /// Displacement of a paw from its bind point during an attack. The
    /// forepaws reach first. Draw the hind legs under the hips on descent.
    pub fn foot(&self, hind: bool, other: f32, gait: Vec2) -> Vec2 {
        if !hind && other == 0. && self.rake > 0. {
            // Lift and extend, then sweep the right forepaw down.
            let slash = ease(0.39, 0.557, self.t);
            let target = Vec2::new(
                0.194 + 0.14 * ease(0.385, 0.493, self.t),
                0.326 - 0.21 * slash,
            );
            gait.lerp(target, self.rake)
        } else if self.extension > 0. {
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
            // Give the last bound a real swing phase. The jaw or brow
            // arrives as the paws take weight. Keep that stance through
            // the recoil, even when the stride underneath is still moving.
            let reach = if hind { -0.167 } else { 0.143 };
            let spread = 1. - 0.34 * self.bite;
            let aim = (reach + 0.06 * (other - 0.5)) * spread;
            let rise = ease(0.394, if hind { 0.46 } else { 0.432 }, self.t);
            let swing = 0.088 * rise * ease(0.5, 0.472, self.t);
            let blend = ease(0.394, 0.488, self.t);
            gait.lerp(Vec2::new(aim, 0.), blend) + Vec2::Y * swing
        } else {
            gait
        }
    }

    pub fn dog_jaw(&self, pant: f32) -> f32 {
        // The mouth has already closed on the contact beat.
        let angle = 0.022 + 0.368 * ease(0.5, 0.382, self.t);
        pant + (angle - pant) * self.bite
    }

    pub fn spine(&self) -> Vec2 {
        let flight = self.leap * 0.651;
        let pitch = self.leap * (0.272 - self.t) * 0.82;
        let fore = flight + pitch
            - 0.05 * self.windup
            - 0.087 * self.landing
            - 0.059 * self.brace
            - 0.054 * self.plant
            - 0.022 * self.bark
            - 0.046 * self.headbutt
            + 0.024 * self.rake;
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
                let a = clock.advance(Breed(CAT), (POUNCE << 5) | stamp, 1. / fps as f32);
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
    fn the_basic_strike_uses_the_selected_animals_attack() {
        let at = |kind, t| Action::at(Breed(kind), STRIKE, t);
        assert!(at(DOG, 0.377).dog_jaw(0.09) > 0.355);
        assert!(at(DOG, 0.5).dog_jaw(0.09) < 0.04);
        let paw = |other, t| at(CAT, t).foot(false, other, Vec2::ZERO);
        assert!(paw(0., 0.42).y > 0.3);
        assert!(paw(0., 0.5).x > 0.31 && paw(0., 0.5).y < 0.2);
        assert_eq!(paw(1., 0.5), Vec2::ZERO);
        assert!(at(GOAT, 0.49).spine().x < -0.084);
        for (kind, t) in [(CAT, 0.49), (DOG, 0.37), (GOAT, 0.49)] {
            let a = at(kind, t);
            assert_eq!(
                [a.bite, a.rake, a.headbutt]
                    .iter()
                    .filter(|&&v| v > 0.)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn a_skipped_beat_lands_all_four_hooves_together() {
        let mut clock = Clock::default();
        clock.advance(Breed(GOAT), (CHARGE << 5) | 18, 1. / 30.);
        let action = clock.advance(Breed(GOAT), (CHARGE << 5) | 12, 1. / 30.);
        assert_eq!(action.t, 0.5);
        for hind in [false, true] {
            let foot = action.foot(hind, 0., Vec2::new(0.2, 0.15));
            assert!(foot.y < 0.005);
            assert_eq!(foot.x < 0., hind);
        }
    }
}
