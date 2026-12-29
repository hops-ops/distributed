//! Wetting and the short shake on returning to dry land. Swim and
//! weather come from existing observations. This is presentation only.
use super::mesh::ease;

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
        if self.needs_shake && rest > 0.62 {
            self.needs_shake = false;
            if self.wet > 0.38 {
                self.shake = 0.87;
            }
        }
        if self.shake <= 0. {
            return Shake::default();
        }
        self.shake = (self.shake - dt).max(0.);
        let t = 0.87 - self.shake;
        let envelope = ease(0., 0.134, t) * ease(0.87, 0.576, t);
        let phase = t * (34.3 - 6.1 * t);
        self.wet -= (self.wet - target).max(0.) * envelope * dt * 0.94;
        Shake {
            head: envelope * phase.sin(),
            shoulders: envelope * (phase - 1.23).sin(),
            tail: envelope * (phase - 2.38).sin(),
            squint: envelope,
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
