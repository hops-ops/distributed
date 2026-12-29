//! Tail carriage follows activity, attention and the inertia of the brush.
use super::*;

/// The thick part of a brush answers first. The lighter tip follows
/// after the hips change direction. Integrate a linear input between
/// samples so a slow frame doesn't add a full frame's delay to the tip.
#[derive(Default)]
pub(super) struct Sweep {
    last: f32,
    base: f32,
    end: f32,
    grade: Vec2,
    reverse: bool,
}

pub(super) struct Carriage {
    pub angles: [f32; 2],
    pub swim: f32,
    pub ground: GroundContact,
}

impl Sweep {
    fn follow(&mut self, target: f32, dt: f32, reset: bool) -> Vec2 {
        let track = |now: f32, from: f32, to: f32, rate: f32| {
            let step = dt * rate;
            if reset {
                return to;
            }
            if step == 0. {
                return now;
            }
            let weight = -(-step).exp_m1();
            now + (from - now) * weight + (to - from) * (1. - weight / step)
        };
        let old = self.base;
        self.base = track(self.base, self.last, target, 27.);
        self.end = track(self.end, old, self.base, 9.);
        self.last = target;
        Vec2::new(self.base, (self.end - self.base) * 1.34)
    }
}

impl Motion {
    fn carriage(&self, cycle: &Cycle, look: &attention::Look) -> (f32, f32, f32) {
        let Cycle {
            lower,
            running,
            moving,
            breath,
            relax,
            ..
        } = *cycle;
        let age = self.age;
        let notice = look.greeting.max(look.press).max(cycle.beat.bark) * relax;
        let breed = self.breed;
        let alert = notice * (1. - running);
        // Let a bout finish. Carry through a turn without restarting
        // the rhythm. At rest a change in attention can start one early.
        let pulse = (age * 1.61 + 0.73 * (age * 0.92).sin()).cos();
        match breed.0 {
            DOG => {
                let lift = ease(0.13, 0.94, pulse).max(0.48 * moving);
                let lively = lift * (1. - alert) + alert;
                let arc = 0.023 + 0.253 * lift;
                let phase = 6.5 * age - 0.82 * (age * 1.47).cos();
                let rest = arc * phase.sin();
                let wag =
                    rest + (0.52 * (age * 11.8).sin() - rest) * alert + 0.067 * (age * 1.6).sin();
                // Clear an extending hock before the gallop is in full swing.
                let carry = 0.44 * running + 0.117 * moving * (1. - running);
                let up = 0.063 + carry + 0.087 * lively * relax + 0.23 * alert;
                (wag * (1. - 0.72 * lower), 0., -up - 0.044 * breath)
            }
            CAT => {
                // A slow balancing arc and a separate twitch confined
                // to the hooked end. Keep the curl still by the feet.
                let twitch = ease(0.46, 0.95, pulse).max(look.press);
                let lash = 0.45 * twitch * (age * 8.6).sin();
                let arc = 0.24 + 0.079 * alert + 0.078 * (age * 1.15).cos();
                let phase = age * 1.91 + 0.5 * (age * 1.15).sin();
                let wag = arc * phase.cos() * (1. - 0.935 * lower);
                (wag, lash * (1. - running), 0.71 * running - 0.043 * alert)
            }
            _ => {
                // Quick flicks of the short tail lift the white
                // underside into view.
                let twitch = ease(0.32, 0.95, pulse).max(0.89 * notice);
                let wag = 0.49 * twitch * (13.3 * age - 0.77 * (age * 1.62).cos()).sin();
                (
                    wag,
                    0.,
                    -0.08 - 0.22 * running - 0.23 * twitch * relax - 0.06 * breath,
                )
            }
        }
    }

    pub(super) fn tail(
        &mut self,
        cycle: &Cycle,
        body: &Support,
        look: &attention::Look,
        floor: &impl Fn(Vec2) -> Option<f32>,
    ) -> Carriage {
        let (sway, flick, pitch) = self.carriage(cycle, look);
        let breed = self.breed;
        let dt = cycle.input.dt;
        let Cycle {
            lower,
            breath,
            relax,
            ..
        } = *cycle;
        // The brush trails with the water instead of the running cadence.
        let swim = (self.water * (1. - lower) * 1024.).round() / 1024.;
        let pitch = pitch * (1. - lower) * (1. - swim)
            + (0.14 * f32::from(breed.0 == GOAT) + 0.019 * breath) * swim;
        let drive = (sway + self.turn * 0.063) * relax + 0.28 * cycle.shake.tail;
        let mut yaw = self
            .sweep
            .follow(drive, dt, cycle.travel.reset || cycle.input.reduced);
        yaw.y = (yaw.y + flick * relax) * (1. - lower);
        yaw *= 1. - 0.79 * swim;
        // Let the slope settle between steps. Curl on the high
        // side, keeping that choice until the feet are clear again.
        let weight = if cycle.travel.reset {
            1.
        } else {
            -(-18. * dt).exp_m1()
        };
        self.sweep.grade += (body.grade - self.sweep.grade) * weight;
        let grade = self.sweep.grade * (1. - swim);
        if lower == 0. {
            self.sweep.reverse = grade.y < -0.02;
        }
        let reverse = lower > 0. && self.sweep.reverse;
        if breed.0 == CAT {
            // Leave the curled tip just outside the front paw.
            let space = 0.014 + 0.043 * ease(0., 0.32, grade.x.abs());
            yaw.x += lower * if reverse { -space } else { space };
        }
        let swing = tail::Swing::new(yaw, pitch, lower, swim, grade, reverse);
        let contact = if cycle.input.swimming {
            tail::Contact::default()
        } else {
            let [x, y, _, _] = breed.tail()[0];
            let rear = body.back.shift(Vec2::new(x, y), false) + Vec2::Y * body.rear;
            swing.contact(breed, rear, floor)
        };
        let clearance = contact.lift;
        // Lift immediately over a rock, ease down on the far side.
        self.tail_lift = if cycle.travel.reset {
            clearance
        } else {
            clearance + (self.tail_lift - clearance).max(0.) * (-dt * 12.).exp()
        };
        let weight = if cycle.input.swimming || cycle.input.descent > 0. {
            0.
        } else {
            ease(0.32, 0.03, cycle.beat.leap)
        };
        Carriage {
            angles: swing.packed(),
            swim,
            ground: GroundContact {
                floor: [grade.x, grade.y, lower, weight],
                brush: contact.raised(breed, self.tail_lift),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_reverses_at_the_hip_before_the_tip() {
        let mut reference = None;
        for hz in [30, 60, 120] {
            let mut sweep = Sweep::default();
            let dt = 1. / hz as f32;
            let mut hip = (0., 0.);
            let mut tip = (0., 0.);
            for frame in 0..=hz {
                let time = frame as f32 * dt;
                let arc = 0.45 * (time * TAU).sin();
                let yaw = sweep.follow(arc, dt, false);
                if yaw.x > hip.1 {
                    hip = (time, yaw.x);
                }
                if yaw.x + yaw.y > tip.1 {
                    tip = (time, yaw.x + yaw.y);
                }
            }
            assert!((0.08..0.16).contains(&(tip.0 - hip.0)));
            assert!(tip.1 < hip.1);
            let last = sweep.follow(0., 0., false);
            assert!((last - *reference.get_or_insert(last)).abs().max_element() < 0.004);
            assert_eq!(sweep.follow(0., dt, true), Vec2::ZERO);
        }
    }
}
