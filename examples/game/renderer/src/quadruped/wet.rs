//! Wetting and the short shake on returning to dry land. Swim and
//! weather come from existing observations. This is presentation only.
use super::mesh::ease;

#[derive(Default)]
pub(super) struct Coat {
    pub wet: f32,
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
    pub fn drying_off(&self) -> bool {
        self.needs_shake || self.shake > 0.
    }

    pub fn update(
        &mut self,
        dt: f32,
        swimming: bool,
        rain: f32,
        rest: f32,
        reduced: bool,
    ) -> Shake {
        let target = if swimming {
            1.
        } else {
            0.64 * rain.clamp(0., 1.)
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
                assert_eq!(coat.update(dt, true, 0., 0., reduced).head, 0.);
            }
            assert!(coat.wet > 0.99);
            for _ in 0..60 {
                assert_eq!(coat.update(dt, false, 0., 0., reduced).head, 0.);
            }
            let mut starts = 0;
            let mut active = false;
            for _ in 0..2 {
                for i in 0..180 {
                    let v = coat.update(dt, false, 0., i as f32 * dt, reduced);
                    if v.squint > 0. && !active {
                        starts += 1;
                    }
                    active = v.squint > 0.;
                }
            }
            assert_eq!(starts, if reduced { 0 } else { 1 });
            assert!((0.1..0.53).contains(&coat.wet));
            for _ in 0..1800 {
                coat.update(dt, false, 0., 10., reduced);
            }
            assert!(coat.wet < 0.03);
        }
    }
    #[test]
    fn rain_wets_the_coat_without_starting_a_swim_response() {
        let mut coat = Coat::default();
        for i in 0..540 {
            let s = coat.update(1. / 30., false, 1., i as f32 / 30., false);
            assert_eq!(s.squint, 0.);
        }
        assert!((0.63..0.65).contains(&coat.wet));
    }
}
