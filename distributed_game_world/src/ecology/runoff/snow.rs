//! Reconstruct the finite surface pack, without a snow object per room.
//! Only water in the exposed layer runs off during a thaw. Deeper deposits
//! compact into permanent ice and the surface can hold at most CAPACITY.
//! Time is accelerated and depth is in seconds of full precipitation.
use super::{Front, Rain, PERIOD};

pub(super) const INTERVAL: f32 = 6.;
pub(super) const COUNT: usize = 16;
pub(super) const RATE: f32 = 0.52;
const CAPACITY: f32 = 36.;
const COVER: f32 = 24.;
const OLDER_STEP: f64 = 16.;
const HISTORY: usize = (PERIOD * 8. / OLDER_STEP) as usize;

#[derive(Clone, Copy, Default)]
struct Flux {
    rain: f32,
    snow: f32,
    heat: f32,
}

impl Flux {
    fn new(depth: f32, cold: f32, dt: f32) -> Self {
        let ice = depth * cold;
        Self {
            rain: depth - ice,
            snow: ice,
            // Positive degree-day melt. In a fully frozen catchment this
            // is exactly zero, even days after the last precipitation.
            heat: dt * RATE * (1. - cold).powi(2),
        }
    }
    fn step(&self, depth: &mut f32) -> f32 {
        let water = *depth + self.snow;
        let melt = water.min(self.heat);
        *depth = (water - melt).min(CAPACITY);
        melt
    }
}

/// Amounts in the youngest interval first. Phase is evaluated at the
/// source, including the travel delay for water arriving downstream.
#[derive(Default)]
pub(crate) struct Pack {
    pub snow: f32,
    pub melt: f32,
    pub rain: [f32; COUNT],
    pub releases: [f32; COUNT],
    pub(super) fraction: f32,
}

impl Pack {
    pub(crate) fn at(front: Front, seconds: f64, cold: impl Fn(f64) -> f32) -> Self {
        let rain = Rain::new(front);
        Self::sample(&rain, seconds, &cold)
    }

    pub(super) fn sample(rain: &Rain, seconds: f64, cold: &impl Fn(f64) -> f32) -> Self {
        let dt = f64::from(INTERVAL);
        let flux = |age: f64, span: f64| {
            let chill = cold(seconds - age - span * 0.5).clamp(0., 1.);
            Flux::new(rain.amount(age, span), chill, span as f32)
        };
        // Each interval maps S to clamp(S + snowfall - melt, 0, cap).
        // Compose those maps backwards. As soon as the older pack can no
        // longer affect the answer, both possible endpoints coincide and
        // we can stop. No work scales with the time a room was asleep.
        let (mut low, mut high, mut offset) = (0_f32, CAPACITY, 0_f32);
        for i in 0..HISTORY {
            let age = COUNT as f64 * dt + i as f64 * OLDER_STEP;
            let f = flux(age, OLDER_STEP);
            offset += f.snow - f.heat;
            low = offset.clamp(low, high);
            high = (offset + CAPACITY).clamp(low, high);
            if high <= low {
                break;
            }
        }
        let mut depth = low;
        let mut out = Pack::default();
        let mut liquid = 0.;
        let mut total = 0.;
        for i in (0..COUNT).rev() {
            let f = flux(i as f64 * dt, dt);
            out.rain[i] = f.rain;
            out.releases[i] = f.step(&mut depth);
            liquid += f.rain;
            total += f.rain + f.snow;
        }
        out.snow = (depth / COVER).min(1.);
        out.melt = (out.releases[0] / (INTERVAL * RATE)).min(1.);
        // A trace of historical rain falling out of the window must
        // neither re-wet a glacier nor drain a warm lake in an instant.
        // Anchor the tail to the same thermal history as the snow.
        let mid = seconds - COUNT as f64 * dt * 0.5;
        let residual = 1. - cold(mid).clamp(0., 1.);
        out.fraction = (liquid + 0.25 * residual) / (total + 0.25);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surface_budget_retains_snow_until_heat_arrives() {
        let mut snow = 0.;
        let mut supplied = 0.;
        let mut melted = 0.;
        for (depth, cold) in [(7., 1.), (4., 1.), (0., 1.), (1., 0.5), (0., 0.), (0., 0.)] {
            let f = Flux::new(depth, cold, INTERVAL);
            supplied += depth - f.rain;
            let old = snow;
            let thaw = f.step(&mut snow);
            melted += thaw;
            assert!((snow + melted - supplied).abs() < 1e-5);
            if cold == 1. {
                assert_eq!(thaw, 0.);
                assert_eq!(snow, old + depth);
            }
        }
        assert!(snow > 0. && melted > 0.);
        let f = Flux::new(0., 0., 128.);
        f.step(&mut snow);
        assert_eq!(snow, 0.);
    }
}
