//! Seeded storms, return strokes and deterministic thunder events.
//! Optical timing follows AllWeatherJS weather/lightning.js.
use super::forecast::smooth;
use crate::variation;
use glam::{dvec3, DVec2, DVec3};
use std::f64::consts::TAU;

pub const LEADER_TIME: f64 = 0.116;

#[derive(Clone, Copy, Default, Debug)]
pub struct Strike {
    pub id: u32,
    pub time: f64,
    pub cloud: DVec3,
    pub ground: DVec2,
    pub strength: f64,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Stroke {
    pub source: Strike,
    pub leader: f64,
    pub return_stroke: f64,
    pub impact: f64,
    pub afterglow: f64,
    pub bolt: f64,
    pub charge: f64,
}
impl Strike {
    /// Time at the observer, accounting for acoustic propagation.
    pub fn audible_at(self, observer: DVec2) -> f64 {
        self.time + self.ground.distance(observer) / 343.
    }
    pub fn at(self, time: f64) -> Stroke {
        let age = time - self.time;
        if !(-LEADER_TIME..2.4).contains(&age) || self.strength <= 0. {
            return Stroke::default();
        }
        let late = self.id.is_multiple_of(2);
        let lead = ((age + LEADER_TIME) / LEADER_TIME).min(1.);
        let power = self.strength;
        let mut s = Stroke {
            source: self,
            leader: lead * (0.91 + 0.09 * lead),
            ..Stroke::default()
        };
        if age < 0. {
            s.bolt = power * (0.008 + 0.041 * lead) * lead;
            s.charge = power * 0.066 * lead * lead;
            return s;
        }
        let second = age - if late { 0.143 } else { 0.154 };
        let last = age - if late { 0.379 } else { 0.307 };
        let decay = |dt: f64, tau: f64| if dt < 0. { 0. } else { (-dt / tau).exp() };
        let flare = decay(age, 0.052) * 1.41
            + decay(second, 0.042) * if late { 1.06 } else { 0.86 }
            + decay(last, 0.064) * if late { 0.73 } else { 0.32 };
        let tail = decay(age, 0.269) + 0.42 * decay(second, 0.19) + 0.53 * decay(last, 0.31);
        s.return_stroke = power * flare.min(1.);
        s.bolt = power * (flare + 0.117 * tail).min(1.) * ((0.96 - age) * 4.).clamp(0., 1.);
        s.impact = power
            * (1.38 * decay(age, 0.081)
                + 0.84 * decay(second, 0.068)
                + decay(last, 0.108) * if late { 0.67 } else { 0.29 })
            .min(1.);
        s.afterglow = power
            * ((1. - (-age * 39.).exp()) * 0.82 * decay(age, 0.47)
                + 0.19 * decay(second, 0.31)
                + 0.17 * decay(last, 0.41))
            .min(1.)
            * ((2.4 - age) * 1.8).min(1.);
        s.charge = (0.71 * s.return_stroke + 0.66 * s.afterglow + 0.12 * s.impact).min(1.);
        s
    }
}

#[derive(Clone, Debug)]
pub struct Lightning {
    seed: u32,
    index: u32,
    due: Option<f64>,
    next: Option<Strike>,
    last: Strike,
}
impl Lightning {
    pub fn new(seed: u32) -> Self {
        Self {
            seed,
            index: 0,
            due: None,
            next: None,
            last: Strike::default(),
        }
    }
    pub fn reset(&mut self) {
        self.due = None;
        self.next = None;
        self.last = Strike::default();
    }
    fn unit(&self, n: u32) -> f64 {
        f64::from(variation(
            self.seed
                .wrapping_add(11_u32.wrapping_mul(self.index))
                .wrapping_add(n),
        )) / 4294967296.
    }
    fn locate(&self, due: f64, strength: f64, observer: DVec2) -> Strike {
        let (x, z) = (TAU * self.unit(1)).sin_cos();
        let ground = observer + (420. + 1590. * self.unit(2)) * DVec2::new(x, -z);
        let height = 385. + self.unit(3) * 197.;
        let (u, v) = (TAU * self.unit(16)).sin_cos();
        Strike {
            id: self.index + 1,
            time: due,
            strength: strength * (0.62 + 0.38 * self.unit(4)),
            ground,
            cloud: dvec3(
                ground.x + height * 0.36 * u,
                height,
                ground.y + height * 0.36 * v,
            ),
        }
    }
    pub fn sample(&mut self, time: f64, strength: f64, observer: DVec2) -> Stroke {
        if strength < 0.15 || !time.is_finite() {
            self.reset();
            return Stroke::default();
        }
        let mut due = self.due.unwrap_or_else(|| time + 1.8 + self.unit(7) * 2.7);
        while due <= time {
            self.last = self
                .next
                .take()
                .unwrap_or_else(|| self.locate(due, strength, observer));
            self.index += 1;
            due += 7. + self.unit(7) * 14.;
        }
        self.due = Some(due);
        if time >= due - LEADER_TIME {
            let next = self
                .next
                .unwrap_or_else(|| self.locate(due, strength, observer));
            self.next = Some(next);
            next.at(time)
        } else {
            self.last.at(time)
        }
    }
}

/// Analytically advected front. The integrated travel is independent of the
/// observer's motion and of the application's frame schedule.
#[derive(Clone, Copy, Debug)]
pub struct Front {
    pub origin: DVec2,
    pub duration: f64,
    pub span: f64,
    pub axis: DVec2,
    pub twist: f64,
    pub strikes: [Strike; 2],
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Passage {
    pub phase: f64,
    pub weight: f64,
    pub local: f64,
    pub gust: f64,
    pub speed: f64,
    pub wind: DVec2,
    pub curtain: f64,
    pub rain: f64,
    pub spray: f64,
    pub storm: f64,
    pub clouds: f64,
    pub fog: f64,
    pub travel: f64,
    pub covered_time: f64,
    pub stroke: Stroke,
}
impl Front {
    pub fn new(origin: DVec2, duration: f64, span: f64, bearing: f64, seed: u32) -> Option<Self> {
        if !origin.is_finite()
            || !(8.0..=3600.).contains(&duration)
            || !span.is_finite()
            || span < 30.
            || !bearing.is_finite()
        {
            return None;
        }
        let (x, z) = bearing.to_radians().sin_cos();
        let axis = DVec2::new(x, -z);
        let twist = f64::from(seed.wrapping_mul(0x9e3779b9)) / 4294967296. * TAU;
        let strike = |id, phase: f64, along: f64, cross: f64, h: f64, strength| {
            let ground = origin + axis * along + axis.perp() * cross;
            let top = ground + DVec2::new(axis.y, axis.x) * if id == 2 { 204. } else { -87. };
            Strike {
                id,
                time: phase * duration / 30.,
                ground,
                cloud: dvec3(top.x, h, top.y),
                strength,
            }
        };
        Some(Self {
            origin,
            duration,
            span,
            axis,
            twist,
            strikes: [
                strike(
                    1,
                    9.56 + 0.31 * twist.sin(),
                    -775.,
                    887. + 135. * twist.cos(),
                    394.,
                    0.97,
                ),
                strike(
                    2,
                    16.81 + 0.42 * twist.cos(),
                    -244.,
                    614. + 82. * twist.sin(),
                    369.,
                    1.,
                ),
            ],
        })
    }
    pub fn sample(&self, seconds: f64, observer: DVec2) -> Passage {
        let phase = 30. * (seconds / self.duration).clamp(0., 1.);
        let delta = (observer - self.origin) * (30. / self.span);
        let cross = self.axis.perp().dot(delta);
        let local = phase - self.axis.dot(delta)
            + 0.61 * (cross * 0.68 + self.twist).sin()
            + 0.24 * (cross * 2.08 - self.twist).sin();
        let band = |a, b, c, d, t| smooth(a, b, t) - smooth(c, d, t);
        let area = |a: f64, b: f64| {
            let u = ((phase - a) / (b - a)).clamp(0., 1.);
            (b - a) * u.powi(3) * (1. - 0.5 * u) + (phase - b).max(0.)
        };
        let weight = band(0., 3., 26., 30., phase);
        let curtain = band(1., 3.8, 24., 28., phase);
        let rain = curtain * band(9., 11.8, 18.1, 22.4, local);
        let squall = band(8.35, 10.7, 19.5, 23., local);
        let eddy = (local * 2.38 + cross * 1.41 + self.twist).sin()
            + 0.46 * (local * 4.8 - cross * 3.1).sin();
        let gust = weight
            * (0.8 * band(3.1, 5., 5.6, 7.45, local) + squall * (0.7 + 0.23 * eddy)).clamp(0., 1.);
        let turn = 0.32 * gust * (local * 1.51 - cross * 2.2 + self.twist).sin();
        let speed = 6.2 + 10. * squall + 15.2 * gust - 4.5 * band(6.7, 7.5, 8., 8.9, local);
        let cloud = band(2., 9.75, 18.8, 24.3, phase);
        let covered_time = (area(0., 3.) - area(26., 30.)) * self.duration / 30.;
        let stroke = self
            .strikes
            .iter()
            .rev()
            .find(|s| seconds >= s.time - LEADER_TIME)
            .map_or_else(Stroke::default, |s| s.at(seconds));
        Passage {
            phase,
            local,
            weight,
            curtain,
            rain,
            gust,
            speed,
            stroke,
            covered_time,
            wind: self.axis.rotate(DVec2::from_angle(turn)) * (0.45 * speed),
            spray: rain * (0.38 + 0.62 * gust),
            storm: band(4., 9.4, 18., 23., phase),
            clouds: 0.42 + 0.45 * cloud - 0.074 * band(21., 24., 26., 30., phase),
            fog: 0.012 + 0.028 * cloud + 0.085 * rain + 0.056 * band(19., 22., 23., 27., local),
            travel: 7. * covered_time
                + 14. * (area(4., 10.) - area(19., 25.)) * self.duration / 30.,
        }
    }
}
