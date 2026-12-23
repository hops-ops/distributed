//! A fuel map in local horizontal metres. Accounts for rain, rising
//! water, downwind ignition and the return of vegetation to a burn scar.
use crate::combustion::{FireFront, FrontConfig, FrontWeather, FuelCell};

pub const GRID: usize = 10;
pub const CELLS: usize = GRID * GRID;

/// Six bits of visible state per cell. Preserve exact bytes through string
/// transports, with no quotes or escape characters. Empty means pristine.
const ALPHABET: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_";

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Scar {
    pub heat: f32,
    pub char: f32,
}

impl Scar {
    pub fn decode(symbol: u8) -> Self {
        let code = match symbol {
            b'0'..=b'9' => symbol - b'0',
            b'A'..=b'Z' => symbol - b'A' + 10,
            b'a'..=b'z' => symbol - b'a' + 36,
            b'-' => 62,
            b'_' => 63,
            _ => 0,
        };
        Self {
            heat: f32::from(code & 7) / 7.,
            char: f32::from(code >> 3) / 7.,
        }
    }

    pub fn encode(self) -> u8 {
        let quant = |x: f32| (x.clamp(0., 1.) * 7.).round() as usize;
        ALPHABET[quant(self.heat) | (quant(self.char) << 3)]
    }

    pub fn index(uv: [f32; 2]) -> usize {
        let [x, y] = uv.map(|v| ((v * GRID as f32).floor() as usize).min(GRID - 1));
        y * GRID + x
    }

    pub fn at(symbols: &str, uv: [f32; 2]) -> Self {
        symbols
            .as_bytes()
            .get(Self::index(uv))
            .copied()
            .map(Self::decode)
            .unwrap_or_default()
    }

    /// A player can reach the active edge of a fire from adjacent ground.
    /// This uses the same quantized information for input prompts and actions.
    pub fn can_douse(symbols: &str, uv: [f32; 2], radius: f32) -> bool {
        if symbols.is_empty() {
            return false;
        }
        let here = Self::index(uv);
        symbols.bytes().enumerate().any(|(i, c)| {
            if Self::decode(c).heat <= 0.18 {
                return false;
            }
            let [x, y] = Self::centre(i);
            here == i || (x - uv[0]).hypot(y - uv[1]) <= radius
        })
    }

    pub fn centre(index: usize) -> [f32; 2] {
        [index % GRID, index / GRID].map(|i| (i as f32 + 0.5) / GRID as f32)
    }
}

pub struct Woodland {
    pub front: FireFront,
    initial: Vec<FuelCell>,
    awake: bool,
    pub visible: String,
}

impl Woodland {
    pub fn new(seed: u32, extent: f32, mut survey: impl FnMut([f32; 2]) -> FuelCell) -> Self {
        let mut initial = Vec::with_capacity(CELLS);
        let front = FireFront::with_cells(
            FrontConfig {
                columns: GRID,
                rows: GRID,
                seed,
                cell_size: f64::from(extent) / GRID as f64,
                radiation: 0.36,
                ember_capacity: 24,
                ember_rate: 2.8,
                ember_range: 2.8,
                ember_lifetime: 1.45,
                ..Default::default()
            },
            |x, y, _| {
                let fuel = survey([x as f32, y as f32]);
                initial.push(fuel);
                fuel
            },
        )
        .expect("valid landscape survey");
        Self {
            front,
            initial,
            awake: false,
            visible: String::new(),
        }
    }

    pub fn kindle(&mut self, [x, y]: [f32; 2], strength: f32) -> bool {
        let changed = self
            .front
            .ignite(x.into(), y.into(), 0., strength.into())
            .is_ok_and(|n| n > 0);
        self.awake |= changed;
        if changed {
            self.encode();
        }
        changed
    }

    /// A dormant patch can receive a delayed ember from a durable seam.
    /// Apply the same analytical ageing as snapshot restoration, merging
    /// only this fuel cell. A late arrival cannot erase a local fire.
    pub fn age_ember(&mut self, point: [f32; 2], age: f32) -> bool {
        let Some(i) = self.front.cell_at(point[0].into(), point[1].into()) else {
            return false;
        };
        let base = self.initial[i].fuel;
        if base <= 0.005 {
            return false;
        }
        let age = age.max(0.);
        let char = ((age * 0.12).min(1.) - age * 0.004).clamp(0., 1.) * base;
        let heat = (1. - age / 18.).clamp(0., 1.);
        let consumed = (char - self.front.char[i]).max(0.).min(self.front.fuel[i]);
        self.front.char[i] += consumed;
        self.front.fuel[i] -= consumed;
        self.front.heat[i] = self.front.heat[i].max(heat);
        let changed = consumed > 0. || heat > 0.;
        if changed {
            self.awake = true;
            self.encode();
        }
        changed
    }

    pub fn douse(&mut self, [x, y]: [f32; 2], radius: f32) {
        let here = self.front.cell_at(x.into(), y.into());
        let extent = GRID as f32 * self.front.config.cell_size as f32;
        for i in 0..CELLS {
            let [u, v] = Scar::centre(i).map(|f| (f - 0.5) * extent);
            if (u - x).hypot(v - y) <= radius || Some(i) == here {
                self.front.heat[i] = 0.;
                self.front.moisture[i] = 1.;
            }
        }
        self.front.embers.retain(|e| {
            let [u, v] = e
                .to
                .map(|a| (a as f32 + 0.5 - GRID as f32 / 2.) * self.front.config.cell_size as f32);
            (u - x).hypot(v - y) > radius
        });
        self.encode();
    }

    pub fn step(&mut self, dt: f32, wind: [f32; 2], rain: f32, stage: impl Fn([f32; 2]) -> f32) {
        if !self.awake {
            return;
        }
        let front = &mut self.front;
        let dt = dt.clamp(0., 1.);
        for (i, base) in self.initial.iter().enumerate() {
            let standing = stage(Scar::centre(i)) > base.elevation as f32 + 0.01;
            if standing && front.heat[i] > 0. {
                front.heat[i] = 0.;
                front.moisture[i] = 1.;
            }
            // The canopy sheds moisture into the soil in dry weather.
            front.moisture[i] += (base.moisture - front.moisture[i]) * (dt * 0.06);
            if front.heat[i] < 0.05 && front.char[i] > 0. {
                let growth = (dt * (0.004 + 0.013 * rain)).min(front.char[i]);
                front.fuel[i] = (front.fuel[i] + growth).min(base.fuel);
                front.char[i] -= growth;
            }
            // Water-covered plants cannot serve as stepping stones for a front.
            front.fuel_rate[i] = if standing { 0. } else { base.fuel_rate };
        }
        // One grid step spans several metres. Scale exposure time so a
        // player can still outrun the head of a fire on foot. Rain and
        // quenching act immediately, even in a coarse survey.
        let exposure = (1. / front.config.cell_size.sqrt()).min(1.);
        let wet = f64::from(rain.clamp(0., 1.));
        front
            .step(
                f64::from(dt) * (exposure + (1. - exposure) * wet),
                FrontWeather {
                    wind: Some(wind.map(f64::from)),
                    rain: rain.clamp(0., 1.).into(),
                    radiation: None,
                },
            )
            .expect("bounded fuel timestep");
        if front.stats.active == 0
            && front.embers.is_empty()
            && front
                .moisture
                .iter()
                .zip(&self.initial)
                .all(|(m, cell)| *m <= cell.moisture + 0.02)
            && front.char.iter().all(|x| *x <= 0.001)
        {
            self.awake = false;
            front.reset();
        }
        self.encode();
    }

    pub fn encode(&mut self) {
        self.visible.clear();
        let mut changed = false;
        for (i, cell) in self.initial.iter().enumerate() {
            let symbol = Scar {
                heat: self.front.heat[i],
                char: self.front.char[i] / cell.fuel.max(0.1),
            }
            .encode();
            self.visible.push(char::from(symbol));
            changed |= symbol != ALPHABET[0];
        }
        if !changed {
            self.visible.clear();
        }
    }

    /// Keep wet firebreaks out of the player-facing scar stream.
    /// The snapshot only needs the cells that departed from equilibrium.
    pub fn wet_cells(&self) -> Vec<(u8, u8)> {
        self.front
            .moisture
            .iter()
            .zip(&self.initial)
            .enumerate()
            .filter_map(|(i, (&moisture, base))| {
                ((moisture - base.moisture).abs() > 0.02)
                    .then_some((i as u8, (moisture * 255.).round() as u8))
            })
            .collect()
    }

    pub fn restore_wet_cells(&mut self, cells: &[(u8, u8)], gap: f32) {
        let decay = (-0.06 * gap.max(0.)).exp();
        if decay < 0.01 {
            return;
        }
        for &(i, q) in cells.iter().take(CELLS) {
            let Some(base) = self.initial.get(usize::from(i)) else {
                continue;
            };
            self.front.moisture[usize::from(i)] =
                base.moisture + (f32::from(q) / 255. - base.moisture) * decay;
            self.awake = true;
        }
    }

    /// Rehydrate after sleeping. No wall-clock catch-up loop or retroactive
    /// neighbour messages. Unattended flames burn out and the scar heals.
    pub fn restore(&mut self, encoded: &str, gap: f32) {
        if encoded.len() != CELLS {
            return;
        }
        let elapsed = gap.max(0.);
        for (i, symbol) in encoded.bytes().enumerate() {
            let scar = Scar::decode(symbol);
            let cell = self.initial[i];
            let consumed =
                (scar.char + scar.heat * (elapsed * 0.12).min(1.) - elapsed * 0.004).clamp(0., 1.);
            self.front.char[i] = consumed * cell.fuel;
            self.front.fuel[i] = (1. - consumed) * cell.fuel;
            self.front.heat[i] = scar.heat * (1. - elapsed / 18.).clamp(0., 1.);
        }
        self.awake = true;
        self.encode();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forest() -> Woodland {
        Woodland::new(42, 40., |_| FuelCell {
            fuel: 1.,
            fuel_rate: 0.73,
            moisture: 0.08,
            ..Default::default()
        })
    }

    #[test]
    fn dry_forest_spreads_and_hard_rain_extinguishes_the_source() {
        let mut dry = forest();
        let mut wet = forest();
        for (woods, rain) in [(&mut dry, 0.), (&mut wet, 1.)] {
            assert!(woods.kindle([-6., -2.], 1.));
            for _ in 0..24 {
                woods.step(0.25, [7., 0.], rain, |_| -1.);
            }
        }
        assert!(dry.front.stats.fuel_consumed > 1.);
        assert!(dry.front.sample(-2., -2.).char > 0.1);
        assert_eq!(wet.front.stats.active, 0);
        let mut restored = forest();
        restored.restore(&dry.visible, 0.);
        assert_eq!(restored.visible, dry.visible);
        restored.restore(&dry.visible, 600.);
        assert!(restored.visible.is_empty());
    }

    #[test]
    fn a_wet_firebreak_douses_the_source_from_the_adjacent_cell() {
        let mut woods = forest();
        assert!(woods.kindle([2., -2.], 1.));
        assert!(Scar::can_douse(&woods.visible, [0.46, 0.45], 4.5 / 40.));
        assert!(!Scar::can_douse(&woods.visible, [0.1, 0.45], 4.5 / 40.));
        woods.douse([-1.6, -2.], 5.8);
        for _ in 0..12 {
            woods.step(0.25, [4., 0.], 0., |_| -1.);
        }
        let site = woods.front.sample(2., -2.);
        assert_eq!(site.heat, 0.);
        assert!(site.moisture > 0.75);
        assert_eq!(woods.front.stats.burning, 0);
    }

    #[test]
    fn flood_separates_fuel_and_visible_state_stays_bounded() {
        let mut woods = forest();
        assert!(woods.kindle([2., -2.], 1.));
        for _ in 0..8 {
            woods.step(0.2, [5., 0.], 0., |_| 1.);
        }
        assert_eq!(woods.front.stats.burning, 0);
        assert!(woods.visible.is_empty());
        for &c in ALPHABET {
            assert_eq!(Scar::decode(c).encode(), c);
        }
    }
}
