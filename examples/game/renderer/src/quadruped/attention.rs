//! A pet standing at heel can see its owner even across a room boundary.
//! Work entirely in the displayed animal's frame. The camera has no part in
//! choosing a target and the feet still belong to the support solver.
use super::gait::Stride;
use super::{mesh::ease, Breed, CAT, DOG, GOAT};
use glam::Vec2;

pub(super) const REST_CYCLE: f32 = 17.;

pub(super) struct Attention {
    delay: f32,
    head: Vec2,
    greeting: f32,
    press: f32,
}

#[derive(Default)]
pub(super) struct Look {
    pub head: Vec2,
    pub eyes: Vec2,
    pub blink: f32,
    pub greeting: f32,
    pub press: f32,
}

impl Attention {
    pub fn new(seed: u8) -> Self {
        Self {
            delay: f32::from(seed.wrapping_mul(79)) / 255.,
            head: Vec2::ZERO,
            greeting: 0.,
            press: 0.,
        }
    }

    pub fn update(
        &mut self,
        breed: Breed,
        step: &Stride,
        age: f32,
        rest: f32,
        moving: f32,
        striking: bool,
    ) -> Look {
        if step.reduced {
            self.head = Vec2::ZERO;
            self.greeting = 0.;
            self.press = 0.;
            return Look::default();
        }
        let dt = step.dt.clamp(0., 0.12);
        let mut target = wander(age) * (1. - 0.77 * moving) * f32::from(!striking);
        let mut blink = eyelids(age, breed.0 == CAT) * f32::from(!striking);
        // Check in after coming to a stop, then again once seated. A
        // grazing goat waits until its head has come back up.
        let later = match breed.0 {
            CAT => 3.38,
            DOG => 5.24,
            _ => 10.42,
        };
        let time = if rest < 2.5 {
            rest - 0.26 - 0.21 * self.delay
        } else {
            rest % REST_CYCLE - later - 0.48 * self.delay
        };
        let mut interest = 0.;
        let visit = game_sim::mobpit::companion::greeting(u32::from(step.state));
        let press = ease(28., 24., f32::from(visit)) * ease(1., 5., f32::from(visit));
        self.press += (press - self.press) * (1. - (-13. * dt).exp());
        if visit > 0 {
            // Keep the brow clear of the approaching hand. Lean into a
            // stroke, then look up again just before the owner lets go.
            let hand = ease(26., 21., f32::from(visit)) * ease(2., 7., f32::from(visit));
            let (mut owner, _) = sightline(breed, step);
            let (turn, lift) = match breed.0 {
                CAT => (0.39, 0.36),
                DOG => (0.36, 0.19),
                _ => (0.21, 0.043),
            };
            owner.x = owner.x.signum() * (turn + 0.057 * (age * 3.8).sin() * hand);
            owner.y = lift - 0.064 * hand + 0.038 * hand * (age * 4.73).sin();
            interest = ease(0., 4., f32::from(visit));
            target = target.lerp(owner, interest);
            let close = if breed.0 == CAT { 0.88 } else { 0.37 };
            blink = blink.max(close * hand * (0.8 + 0.19 * (age * 4.1).sin()));
        } else if (0. ..1.59).contains(&time) && !striking {
            let (mut owner, visible) = sightline(breed, step);
            interest = visible * ease(0., 0.31, time) * ease(1.59, 1.08, time);
            if breed.0 == GOAT {
                owner.y -= 0.17 * ease(0.45, 0.71, time) * ease(1.02, 0.75, time);
            } else if breed.0 == CAT {
                // Hold the gaze before a slow blink.
                let close = ease(0.59, 0.89, time) * ease(1.4, 0.97, time);
                blink = blink.max(close * interest);
            }
            target = target.lerp(owner, interest);
        }
        // The eyes lead. Limit how fast the skull can follow a sudden
        // reversal, even when a room correction moves the owner behind us.
        let response = if striking { 18. } else { 7.8 };
        let change = (target - self.head) * (1. - (-response * dt).exp());
        let limit = Vec2::new(5.3, 3.1) * dt * if striking { 1.7 } else { 1. };
        self.head += change.clamp(-limit, limit);
        self.greeting += (interest - self.greeting) * (1. - (-10. * dt).exp());
        let lead = (target - self.head) * 0.48 + self.head * 0.13;
        let eyes = Vec2::new(
            (lead.x / 0.49).clamp(-0.61, 0.61),
            lead.y.clamp(-0.19, 0.19),
        );
        Look {
            head: self.head,
            eyes,
            blink,
            greeting: self.greeting,
            press: self.press,
        }
    }
}

fn sightline(breed: Breed, step: &Stride) -> (Vec2, f32) {
    let dir = Vec2::from_angle(step.root.heading);
    let offset = step.owner.truncate();
    let [x, y] = breed.head_bind()[1];
    // Positive model Z is on the animal's right. The nose is already
    // part of the way toward an owner standing slightly ahead.
    let horizontal = Vec2::new(dir.dot(offset) - x * breed.scale(), -dir.perp_dot(offset));
    let range = horizontal.length();
    let turn = horizontal.to_angle();
    // Aim at a standing player's face. Leave a little of the arc for
    // eye motion. The neck supplies the last part of an upward glance.
    let lift = 1.56 + step.owner.z - (y + 0.04) * breed.scale();
    let visible = ease(0.31, 0.67, range)
        * ease(3.5, 2.1, range)
        * ease(2.41, 1.69, turn.abs())
        * ease(1.49, 0.82, step.owner.z.abs());
    let (yaw, pitch) = match breed.0 {
        CAT => (1.25, 0.70),
        DOG => (1.26, 0.56),
        _ => (0.98, 0.39),
    };
    let angle = Vec2::new(
        turn.clamp(-yaw, yaw),
        (lift.atan2(range) - 0.061).clamp(-0.12, pitch),
    );
    (angle, visible)
}

fn wander(age: f32) -> Vec2 {
    // Repeatable per-animal, non-uniform pauses. No render-frame randomness.
    let t = (age * 0.48 + 0.15 * (age * 0.98).sin()).floor();
    Vec2::new((2.31 * t + 0.5).sin() * 0.4116, 0.108 * (1.79 * t).cos())
}

fn eyelids(age: f32, cat: bool) -> f32 {
    let t = age % 13.57;
    let blink = |when: f32, width: f32| {
        let elapsed = (t - when) / width;
        ease(0., 0.31, elapsed) * ease(1., 0.42, elapsed)
    };
    blink(0.34, 0.215)
        .max(blink(3.81, if cat { 0.6 } else { 0.19 }))
        .max(blink(8.45, 0.201))
        .max(blink(8.84, 0.158))
        .max(blink(11.72, 0.22))
}
