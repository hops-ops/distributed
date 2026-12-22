//! A small fuel bed for a continuously fed brazier. Five coupled cells
//! exchange heat at 20 Hz. Wet wood must dry before the flame can spread.

const STEP: f32 = 0.05;

#[derive(Clone, Debug)]
pub struct Hearth {
    heat: [f32; 5],
    fuel: [f32; 5],
    moisture: [f32; 5],
    carry: f32,
}

impl Default for Hearth {
    fn default() -> Self {
        Self {
            heat: [0.25, 0.5, 1., 0.55, 0.36],
            fuel: [0.8; 5],
            moisture: [0.05; 5],
            carry: 0.,
        }
    }
}

impl Hearth {
    /// Advance the fire by elapsed seconds. Wind and precipitation are in
    /// 0..=1. A sheltered pilot coal keeps the centre alight.
    pub fn advance(&mut self, seconds: f32, wind: f32, precipitation: f32) {
        self.carry += seconds.clamp(0., 0.25);
        while self.carry >= STEP {
            self.carry -= STEP;
            let old = self.heat;
            for (i, &heat) in old.iter().enumerate() {
                let wet = &mut self.moisture[i];
                *wet = (*wet + STEP * (precipitation * 0.59 * (1. - *wet) - heat * 0.88 * *wet))
                    .clamp(0., 1.);
                let upwind = old[i.saturating_sub(1)];
                let downwind = old[(i + 1).min(4)];
                let flow = (upwind - heat) * (1.7 + wind) + (downwind - heat) * (1.7 - wind);
                let fuel = &mut self.fuel[i];
                let burn = (*fuel * 3.).min(1.) * ((heat - 0.12) * 4.).clamp(0., 1.) * (1. - *wet);
                *fuel = (*fuel - STEP * burn * 0.18).max(0.);
                if *fuel < 0.05 {
                    *fuel = 1.;
                    *wet = (*wet + 0.15).min(1.);
                }
                let power = burn * (1.12 + 0.3 * wind) + flow - heat * (1. + 0.22 * precipitation);
                self.heat[i] = (heat + STEP * power).clamp(if i == 2 { 0.85 } else { 0. }, 1.);
            }
        }
    }
    /// Per-cell radiance from upwind to downwind.
    pub fn heat(&self) -> [f32; 5] {
        self.heat
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rain_suppresses_the_edges_and_the_coal_reignites_them() {
        let mut bed = Hearth::default();
        for _ in 0..100 {
            bed.advance(0.1, 0.3, 1.);
        }
        let soaked = bed.heat();
        assert!(soaked[2] >= 0.85 && soaked[0] < 0.65);
        for _ in 0..200 {
            bed.advance(0.1, 0.3, 0.);
        }
        assert!(bed.heat()[0] > soaked[0] && bed.heat()[4] > soaked[4]);
    }
}
