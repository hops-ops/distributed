//! Continuous weather response. A host chooses the target intensities.
//! No weather phase numbers or frame clocks are part of the game contract.

pub mod air;
pub mod channel;
pub mod clouds;
pub mod directed;
pub mod forecast;
pub mod precipitation;
pub mod runoff;
pub mod storm;
pub mod vortex;

#[cfg(test)]
mod reference_tests;

#[derive(Default, Debug, Clone, Copy)]
pub struct Atmosphere {
    pub rain: f32,
    pub snow: f32,
    pub wetness: f32,
    pub frost: f32,
}

impl Atmosphere {
    pub fn wind(&self) -> f32 {
        0.22 + 0.72 * self.rain + 0.35 * self.snow
    }

    /// Intensities are fractions of a full storm. Precipitation changes
    /// faster than ground cover. Stored moisture dries slowly after a shower.
    pub fn advance(&mut self, seconds: f32, rain: f32, snow: f32) {
        let approach = |current: &mut f32, target: f32, rate: f32| {
            *current += (target - *current) * (1. - (-seconds.max(0.) * rate).exp());
        };
        let rain = rain.clamp(0., 1.);
        approach(&mut self.rain, rain, 1.8);
        approach(&mut self.snow, snow.clamp(0., 1. - rain), 1.8);
        let thaw = if self.rain > 0.25 { 1.4 } else { 0.35 };
        let freeze = if self.snow > self.frost { 1.1 } else { thaw };
        approach(&mut self.frost, self.snow, freeze);
        let soak = self.rain.max((self.frost - self.snow).max(0.));
        let rate = if soak > self.wetness { 2.4 } else { 0.24 };
        approach(&mut self.wetness, soak, rate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn showers_leave_wet_soil_and_rain_thaws_frost() {
        for fps in [30, 60, 120] {
            let mut sky = Atmosphere::default();
            for (rain, snow) in [(0., 1.), (1., 0.), (0., 0.)] {
                for _ in 0..fps * 3 {
                    sky.advance(1. / fps as f32, rain, snow);
                    assert!(sky.rain + sky.snow <= 1.00001);
                }
                if snow > 0. {
                    assert!(sky.frost > 0.88);
                } else if rain > 0. {
                    assert!(sky.frost < 0.1 && sky.wetness > 0.95);
                } else {
                    assert!(sky.rain < 0.01 && sky.wetness > 0.4);
                }
            }
        }
    }
}
