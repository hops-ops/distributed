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
        if ![depth, grade, exposure, phase]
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
        let amplitude = (0.16 + 0.28 * sea.swell + 0.27 * sea.wind)
            * gain
            * (0.42 + 0.58 * exposure.clamp(0., 1.));
        let height = amplitude.min(depth * 0.78).min(1.35);
        if height < 0.09 {
            return None;
        }
        Some(Self {
            height,
            half_width: (height * 2.1 + 0.22).clamp(0.48, 2.4),
            period,
            travel: (height / grade.max(0.055) * 0.62).clamp(1.4, 5.0),
            phase: phase.rem_euclid(1.),
        })
    }
    pub fn sample(self, seconds: f32) -> BreakerState {
        let p = (seconds / self.period + self.phase).rem_euclid(1.);
        let grow = ease(0., 0.22, p);
        let collapse = ease(0.72, 0.99, p);
        BreakerState {
            phase: p,
            height: self.height * grow * (1. - 0.94 * collapse),
            offset: self.travel * (p - 0.82),
            curl: ease(0.30, 0.64, p) * (1. - ease(0.78, 1., p)),
            foam: ease(0.48, 0.78, p) * (1. - ease(0.91, 1., p)),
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
            [-0.65, 0.08],
            [-0.34, 0.58],
            [0., 1.],
            [0.18 + 0.24 * c, 0.88 - 0.12 * c],
            [0.35 + 0.27 * c, 0.46],
            [0.38 - 0.08 * c, 0.10],
            [0.73, 0.03],
            [1., 0.],
        ];
        let p = u.clamp(0., 1.) * 8.;
        let i = (p.floor() as usize).min(7);
        let t = p - i as f32;
        let a = controls[i.saturating_sub(1)];
        let b = controls[i];
        let d = controls[i + 1];
        let e = controls[(i + 2).min(8)];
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
    fn breaker_shoals_to_depth_limit_and_folds_through_its_leading_lip() {
        let b = Breaker::new(0.72, 0.19, 0.9, SeaState::SQUALL, 0.).unwrap();
        assert!(b.height <= 0.72 * 0.78);
        let s = b.sample(b.period * 0.66);
        let lip = s.profile(b.half_width, 5. / 8.);
        let below = s.profile(b.half_width, 6. / 8.);
        assert!(lip[0] > below[0]);
        assert!(lip[1] > below[1] && below[1] > 0.);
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
