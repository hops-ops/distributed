//! Depth-limited travelling breakers for surveyed shorelines. The folded
//! material profile follows the plunging-sheet construction in WateryJS
//! (MIT). The world host supplies depth, grade and sea exposure.
use super::spectral::{shoaling, SeaState};

fn ease(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breaker {
    pub height: f32,
    pub half_width: f32,
    pub period: f32,
    pub travel: f32,
    pub phase: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreakerState {
    pub phase: f32,
    pub height: f32,
    pub offset: f32,
    pub curl: f32,
    pub foam: f32,
}

impl Breaker {
    pub fn new(depth: f32, grade: f32, exposure: f32, sea: SeaState, phase: f32) -> Option<Self> {
        if ![depth, grade, exposure, phase, sea.swell, sea.wind]
            .iter()
            .all(|v| v.is_finite())
            || depth < 0.1
            || grade < 0.018
            || exposure <= 0.04
        {
            return None;
        }
        let period = 3.6 + sea.swell.clamp(0., 1.) * 1.8;
        let deep_k = (std::f32::consts::TAU / period).powi(2) / 9.81;
        let (_, gain) = shoaling(depth, deep_k);
        // A short fetch gives a spilling wave. A long fetch at the outer
        // shelf can draw up a full plunging face. In either case the
        // available water column is the hard limit at the break point.
        let amplitude = (0.16 + 0.56 * sea.swell.clamp(0., 1.) + 0.42 * sea.wind.clamp(0., 1.))
            * gain
            * (0.18 + 0.82 * exposure.clamp(0., 1.));
        let height = amplitude.min(depth * 0.78).min(1.35);
        if height < 0.09 {
            return None;
        }
        Some(Self {
            height,
            half_width: (height * 1.38 + 0.24).clamp(0.38, 2.1),
            period,
            travel: (height / grade.max(0.055) * 0.62).clamp(1.4, 5.0),
            phase: phase.rem_euclid(1.),
        })
    }
    pub fn sample(self, seconds: f32) -> BreakerState {
        self.at_phase((seconds / self.period + self.phase).rem_euclid(1.))
    }
    /// Keep the front moving continuously when the wind changes period.
    /// Replaying the entire elapsed clock at a new rate would teleport
    /// the crest and trigger impacts multiple times in a single cycle.
    pub fn advance(self, previous: BreakerState, elapsed: f32) -> BreakerState {
        self.at_phase((previous.phase + elapsed.max(0.) / self.period).rem_euclid(1.))
    }
    fn at_phase(self, p: f32) -> BreakerState {
        let grow = ease(0., 0.22, p);
        let collapse = ease(0.74, 0.99, p);
        BreakerState {
            phase: p,
            height: self.height * grow * (1. - collapse),
            offset: self.travel * (p - 0.82),
            curl: ease(0.24, 0.64, p) * (1. - ease(0.76, 0.95, p)),
            foam: ease(0.31, 0.73, p) * (1. - ease(0.86, 1., p)),
        }
    }
}

impl BreakerState {
    /// Cross-shore interval in material order. The leading lip turns back
    /// over the hollow face. Unlike a height field, it can represent a tube.
    pub fn profile(self, half_width: f32, u: f32) -> [f32; 2] {
        let c = self.curl;
        let controls = [
            [-1., 0.],
            [-0.67, 0.13],
            [-0.34, 0.56],
            [-0.10, 0.94],
            [0.12 + 0.11 * c, 0.93 + 0.07 * c],
            [0.19 + 0.33 * c, 0.72 + 0.10 * c],
            [0.27 + 0.35 * c, 0.50 - 0.22 * c],
            [0.39 - 0.16 * c, 0.25 + 0.26 * c],
            [0.56 - 0.30 * c, 0.095],
            [0.75, 0.02],
            [1., 0.],
        ];
        let last = controls.len() - 1;
        let p = u.clamp(0., 1.) * last as f32;
        let i = (p.floor() as usize).min(last - 1);
        let t = p - i as f32;
        let a = controls[i.saturating_sub(1)];
        let b = controls[i];
        let d = controls[i + 1];
        let e = controls[(i + 2).min(last)];
        std::array::from_fn(|j| {
            let value = 0.5
                * ((2. * b[j])
                    + (-a[j] + d[j]) * t
                    + (2. * a[j] - 5. * b[j] + 4. * d[j] - e[j]) * t * t
                    + (-a[j] + 3. * b[j] - 3. * d[j] + e[j]) * t * t * t);
            if j == 0 {
                value * half_width
            } else {
                value.max(0.) * self.height
            }
        })
    }
    /// Exactly one crossing per period is the plunging lip's impact.
    pub fn has_collapsed(self, previous: Self) -> bool {
        previous.phase < 0.77 && self.phase >= 0.77
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wind_change_preserves_the_phase_and_impact_count() {
        let calm = Breaker::new(1.6, 0.15, 1., SeaState::HARBOR, 0.3).unwrap();
        let storm = Breaker::new(1.6, 0.15, 1., SeaState::SQUALL, 0.3).unwrap();
        assert!(storm.height > calm.height);
        let mut last = calm.sample(1612.5);
        let mut sum = last.phase;
        let mut impacts = 0;
        for i in 0..600 {
            let model = if i % 2 == 0 { storm } else { calm };
            let now = model.advance(last, 1. / 60.);
            sum += 1. / 60. / model.period;
            assert!((now.phase - sum.fract()).abs() < 0.0001);
            impacts += usize::from(now.has_collapsed(last));
            last = now;
        }
        assert_eq!(impacts, 2);
        assert!(Breaker::new(
            2.,
            0.15,
            1.,
            SeaState {
                wind: f32::NAN,
                ..SeaState::HARBOR
            },
            0.
        )
        .is_none());
    }

    #[test]
    fn breaker_shoals_to_depth_limit_and_folds_through_its_leading_lip() {
        let b = Breaker::new(0.72, 0.19, 0.9, SeaState::SQUALL, 0.).unwrap();
        assert!(b.height <= 0.72 * 0.78);
        let s = b.sample(b.period * 0.66);
        let lip = s.profile(b.half_width, 0.6);
        let hollow = s.profile(b.half_width, 0.7);
        let foot = s.profile(b.half_width, 0.8);
        assert!(lip[0] > hollow[0] && lip[0] > foot[0]);
        assert!(hollow[1] > lip[1] && lip[1] > foot[1] && foot[1] > 0.);
        let section: Vec<_> = (0..=96)
            .map(|j| s.profile(b.half_width, j as f32 / 96.))
            .collect();
        // Two disjoint water intervals with an air pocket under the lip.
        let spans = super::super::hydraulics::breaker_column(&section, b.half_width * 0.36, -0.72);
        assert_eq!(spans.len(), 2);
        assert!(spans[0][1] < spans[1][0]);
        assert!(s.height > 0.25);
        assert!(b
            .sample(b.period * 0.78)
            .has_collapsed(b.sample(b.period * 0.76)));
        assert!(!b
            .sample(b.period * 0.02)
            .has_collapsed(b.sample(b.period * 0.99)));
        assert!(Breaker::new(0.04, 0.19, 0.9, SeaState::SQUALL, 0.).is_none());
    }
}
