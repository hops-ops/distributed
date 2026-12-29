//! Wetting and the short shake on returning to dry land. Swim and
//! weather come from existing observations. This is presentation only.
use super::{mesh::ease, Breed};
use distributed_game_world::water::interaction::Droplet;

const DURATION: f32 = 0.87;

fn envelope(t: f32) -> f32 {
    ease(0., 0.134, t) * ease(DURATION, 0.576, t)
}

fn phase(t: f32) -> f32 {
    t * (34.3 - 6.1 * t)
}

/// Sample emission times, not frames. The head sheds water first and
/// the travelling twist flings smaller drops off the withers and rump.
#[derive(Default, Clone, Copy)]
pub(crate) struct Spray {
    from: f32,
    until: f32,
}

impl Spray {
    /// One swish per half-turn. Allow the sound a short attack so it
    /// peaks when the head is travelling fastest. If the animal moves
    /// off early there are no more passes to sound.
    pub fn swish(self) -> Option<f32> {
        const ATTACK: f32 = 0.038;
        let pass = |t: f32| (phase(t + ATTACK) / std::f32::consts::PI) as u32;
        if pass(self.until) == pass(self.from) {
            return None;
        }
        let speed = envelope((self.from + self.until) * 0.5 + ATTACK);
        (speed > 0.1).then_some(speed)
    }

    pub fn drops(self, breed: Breed, seed: u8, heading: f32) -> impl Iterator<Item = Droplet> {
        const RATE: f32 = 206.;
        let index = |t: f32| (t * RATE + 0.5) as u32;
        (index(self.from)..index(self.until)).filter_map(move |i| {
            let id = distributed_game_world::variation(u32::from(seed) << 16 | i);
            let rand = |salt: u32| {
                (distributed_game_world::variation(id ^ salt) >> 8) as f32 / 16_777_216.
            };
            let t = (i as f32 + 0.5) / RATE;
            // Follow the direction of the angular velocity at release.
            // Little water comes off at either end of the swing.
            let zone = rand(0x6e31);
            let head = zone < 0.34;
            let lag = if head {
                0.
            } else {
                1.23 + (zone - 0.34) * 1.74
            };
            let sweep = envelope(t) * (phase(t) - lag).cos();
            if sweep.abs() < 0.34 + 0.26 * rand(0x7418) {
                return None;
            }
            let side = if head {
                sweep.signum()
            } else {
                -sweep.signum()
            };
            let force = (0.77 + 1.76 * rand(0xb656)) * sweep.abs();
            let size = breed.scale();
            let [neck, skull] = breed.head_bind();
            let advance = if head {
                skull[0] + 0.14 * (rand(0xa1ec) - 0.5)
            } else {
                0.52 - zone * 0.86
            };
            let high = if head { skull[1] } else { neck[1] + 0.058 };
            let height = high + 0.087 * (rand(0x52a6) - 0.21);
            let flank = if head {
                0.12 + 0.064 * rand(0x8a3e)
            } else {
                0.134 + 0.053 * rand(0x8a3e)
            };
            let forward = 0.84 * (rand(0x311e) - 0.5) + 0.58 * advance;
            let up = (rand(0x836d) - 0.24) * 1.85;
            let radius = 0.0039 + 0.0086 * rand(0x176e).powi(2);
            // Offset from the current pose and time. The water system
            // transforms it once when it takes ownership of the drop.
            let axis = glam::Vec2::from_angle(heading);
            let horizontal = axis.rotate(glam::Vec2::new(forward, -side * force)) * size;
            Some(Droplet {
                position: (axis.rotate(glam::Vec2::new(advance, -side * flank)) * size).to_array(),
                height: height * size,
                velocity: [horizontal.x, up * size, horizontal.y],
                radius: radius * size,
                opacity: 0.69 + rand(0x5187) * 0.31,
                born: t - self.until,
            })
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Exposure {
    pub rain: f32,
    /// Still water above the feet, in the model's bind space.
    pub depth: f32,
}

#[derive(Default)]
pub(super) struct Coat {
    pub wet: f32,
    waterline: f32,
    needs_shake: bool,
    shake: f32,
}

#[derive(Default)]
pub(super) struct Shake {
    pub head: f32,
    pub shoulders: f32,
    pub tail: f32,
    pub squint: f32,
    pub spray: Spray,
}

impl Coat {
    // Guard occupies bit zero. The remaining integer bits hold the
    // wading line and the fraction carries full-body saturation. See
    // coat_water and transform_surface in the quadruped shaders.
    pub fn uniform(&self, guarding: bool) -> f32 {
        (256. * self.waterline).round() * 2. + f32::from(guarding) + 0.5 * self.wet
    }

    pub fn drying_off(&self) -> bool {
        self.needs_shake || self.shake > 0.
    }

    pub fn update(
        &mut self,
        dt: f32,
        swimming: bool,
        exposure: Exposure,
        rest: f32,
        reduced: bool,
    ) -> Shake {
        // A ford can soak the stockings without triggering a full shake.
        // The wet band shrinks slowly once the paws are on the bank.
        let depth = exposure.depth.clamp(0., 0.56);
        self.waterline = depth.max(self.waterline * (-dt * 0.43).exp());
        let target = if swimming {
            1.
        } else {
            0.64 * exposure.rain.clamp(0., 1.)
        };
        let rate = if swimming {
            8.
        } else if self.wet < target {
            0.48
        } else {
            0.103
        };
        self.wet += (target - self.wet) * (1. - (-dt * rate).exp());
        if swimming {
            self.needs_shake = self.wet > 0.66;
        }
        if swimming || rest == 0. || reduced {
            self.shake = 0.;
            if reduced {
                self.needs_shake = false;
            }
            return Shake::default();
        }
        let mut elapsed = dt;
        if self.needs_shake && rest > 0.62 {
            self.needs_shake = false;
            if self.wet > 0.38 {
                // Start at the threshold even when a slow frame spans it.
                elapsed = dt.min(rest - 0.62);
                self.shake = DURATION;
            }
        }
        if self.shake <= 0. {
            return Shake::default();
        }
        let from = DURATION - self.shake;
        self.shake = (self.shake - elapsed).max(0.);
        let t = DURATION - self.shake;
        let envelope = envelope(t);
        let phase = phase(t);
        self.wet -= (self.wet - target).max(0.) * envelope * elapsed * 0.94;
        Shake {
            head: envelope * phase.sin(),
            shoulders: envelope * (phase - 1.23).sin(),
            tail: envelope * (phase - 2.38).sin(),
            squint: envelope,
            spray: Spray { from, until: t },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_swim_leads_to_one_shake_at_the_first_quiet_stop() {
        for reduced in [false, true] {
            let mut coat = Coat::default();
            let dt = 1. / 60.;
            for _ in 0..120 {
                assert_eq!(
                    coat.update(dt, true, Exposure::default(), 0., reduced).head,
                    0.
                );
            }
            assert!(coat.wet > 0.99);
            for _ in 0..60 {
                assert_eq!(
                    coat.update(dt, false, Exposure::default(), 0., reduced)
                        .head,
                    0.
                );
            }
            let mut starts = 0;
            let mut active = false;
            for _ in 0..2 {
                for i in 0..180 {
                    let v = coat.update(dt, false, Exposure::default(), i as f32 * dt, reduced);
                    if reduced {
                        assert!(v
                            .spray
                            .drops(Breed(super::super::DOG), 0, 0.)
                            .next()
                            .is_none());
                    }
                    if v.squint > 0. && !active {
                        starts += 1;
                    }
                    active = v.squint > 0.;
                }
            }
            assert_eq!(starts, if reduced { 0 } else { 1 });
            assert!((0.1..0.53).contains(&coat.wet));
            for _ in 0..1800 {
                coat.update(dt, false, Exposure::default(), 10., reduced);
            }
            assert!(coat.wet < 0.03);
        }
    }
    #[test]
    fn swishes_follow_each_pass_of_the_head_and_stop_with_the_shake() {
        for fps in [24, 30, 60, 120] {
            let dt = 1. / fps as f32;
            for (reduced, interrupt, count) in
                [(false, false, 7), (false, true, 2), (true, false, 0)]
            {
                let mut coat = Coat {
                    needs_shake: true,
                    wet: 1.,
                    ..Default::default()
                };
                let passes = (0..fps)
                    .filter_map(|i| {
                        let t = i as f32 * dt;
                        let rest = if interrupt && t >= 0.22 { 0. } else { t + 1. };
                        coat.update(dt, false, Exposure::default(), rest, reduced)
                            .spray
                            .swish()
                    })
                    .count();
                assert_eq!(passes, count, "at {fps} Hz");
            }
        }
    }

    #[test]
    fn wading_drains_from_the_belly_without_leaking_into_guard_or_a_shake() {
        for fps in [30, 60, 120] {
            let mut coat = Coat::default();
            let dt = 1. / fps as f32;
            for depth in [-0.29, 0.04, 0.173, 0.405] {
                let exposure = Exposure { rain: 0., depth };
                coat.update(dt, false, exposure, 0., false);
                assert!(!coat.drying_off());
                assert_eq!(coat.wet, 0.);
                for guard in [false, true] {
                    let state = coat.uniform(guard);
                    assert_eq!(state as u32 & 1, u32::from(guard));
                    assert!(((state * 0.5).floor() / 256. - depth.max(0.)).abs() < 0.002);
                }
            }
            for step in 1..=15 * fps {
                let dry = Exposure {
                    rain: 0.,
                    depth: -1.,
                };
                assert_eq!(
                    coat.update(dt, false, dry, step as f32 * dt, false).squint,
                    0.
                );
                if step == fps {
                    assert!((0.26..0.27).contains(&coat.waterline));
                }
            }
            assert_eq!(coat.uniform(true), 1.);
        }
    }

    #[test]
    fn rain_wets_the_coat_without_starting_a_swim_response() {
        let mut coat = Coat::default();
        for i in 0..540 {
            let s = coat.update(
                1. / 30.,
                false,
                Exposure {
                    rain: 1.,
                    depth: 0.,
                },
                i as f32 / 30.,
                false,
            );
            assert_eq!(s.squint, 0.);
        }
        assert!((0.63..0.65).contains(&coat.wet));
    }
}
