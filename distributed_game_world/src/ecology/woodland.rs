//! A fuel map in local horizontal metres. Accounts for rain, rising
//! water, downwind ignition and the return of vegetation to a burn scar.
use crate::combustion::{FireFront, FrontConfig, FrontWeather, FuelCell};

pub const GRID: usize = 10;
pub const CELLS: usize = GRID * GRID;
/// Above this moisture fraction a fuel cell cannot accept radiant heat,
/// a burning ember or a direct ignition. A soaked patch stays protected
/// for about 11–13 seconds in a dry forest.
pub const SATURATION: f32 = 0.74;
const DRYING_RATE: f32 = 0.03;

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

    /// A normalized, published scar gates harvest on both the authority
    /// and the player's prompt. Raw fuel mass varies by the initial stand.
    pub fn harvest_blocked(self) -> bool {
        self.char > 0.30 || self.heat > 0.1
    }

    /// Evaluate from the last observed scar. Applying this repeatedly to a
    /// rounded result would make recovery depend on the observer's frame rate.
    pub fn after_sleep(self, elapsed: f32) -> Self {
        let gap = elapsed.max(0.);
        Self {
            heat: self.heat * (1. - gap / 18.).clamp(0., 1.),
            char: (self.char + self.heat * (gap * 0.12).min(1.) - gap * 0.004).clamp(0., 1.),
        }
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
        if self.front.sample(x.into(), y.into()).moisture > SATURATION {
            return false;
        }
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
        self.age_disturbance(point, age, true)
    }

    /// A missed lightning strike leaves a local scar, never a newly active fire.
    pub fn age_strike(&mut self, point: [f32; 2], age: f32) -> bool {
        self.age_disturbance(point, age.max(1.), false)
    }

    fn age_disturbance(&mut self, point: [f32; 2], age: f32, warm: bool) -> bool {
        let Some(i) = self.front.cell_at(point[0].into(), point[1].into()) else {
            return false;
        };
        let base = self.initial[i].fuel;
        if base <= 0.005 {
            return false;
        }
        let scar = Scar { heat: 1., char: 0. }.after_sleep(age);
        let char = scar.char * base;
        let heat = if warm { scar.heat } else { 0. };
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
        self.step_spatial(dt, wind, |_| rain, stage);
    }

    pub fn step_spatial(
        &mut self,
        dt: f32,
        wind: [f32; 2],
        rain_at: impl Fn([f32; 2]) -> f32,
        stage: impl Fn([f32; 2]) -> f32,
    ) {
        if !self.awake {
            return;
        }
        let rains: [f32; CELLS] = std::array::from_fn(|i| rain_at(Scar::centre(i)).clamp(0., 1.));
        let front = &mut self.front;
        let dt = dt.clamp(0., 1.);
        let decay = (-dt * DRYING_RATE).exp();
        for (i, base) in self.initial.iter().enumerate() {
            let rain = rains[i];
            let standing = stage(Scar::centre(i)) > base.elevation as f32 + 0.01;
            if standing && front.heat[i] > 0. {
                front.heat[i] = 0.;
                front.moisture[i] = 1.;
            }
            // Use the same drying curve during play and sleep. A wet strip
            // must stop new embers and heat from its neighbours as well as
            // quench its current flame.
            front.moisture[i] = base.moisture + (front.moisture[i] - base.moisture) * decay;
            let soaked = standing || front.moisture[i] > SATURATION;
            if soaked {
                front.heat[i] = 0.;
            }
            if front.heat[i] < 0.05 && front.char[i] > 0. {
                let growth = (dt * (0.004 + 0.013 * rain)).min(front.char[i]);
                front.fuel[i] = (front.fuel[i] + growth).min(base.fuel);
                front.char[i] -= growth;
            }
            front.fuel_rate[i] = if soaked { 0. } else { base.fuel_rate };
        }
        // One grid step spans several metres. Scale exposure time so a
        // player can still outrun the head of a fire on foot. Rain and
        // quenching act immediately, even in a coarse survey.
        let exposure = (1. / front.config.cell_size.sqrt()).min(1.);
        let wet = f64::from(rains.iter().sum::<f32>() / CELLS as f32);
        front
            .step_spatial(
                f64::from(dt) * (exposure + (1. - exposure) * wet),
                FrontWeather {
                    wind: Some(wind.map(f64::from)),
                    rain: wet,
                    radiation: None,
                },
                &rains,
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

    /// Reconstruct fuel moisture at an event after the last saved survey.
    pub fn moisture_since(&self, point: [f32; 2], cells: &[(u8, u8)], gap: f32) -> f32 {
        let Some(i) = self.front.cell_at(point[0].into(), point[1].into()) else {
            return 1.;
        };
        let base = self.initial[i].moisture;
        let saved = cells
            .iter()
            .find(|&&(index, _)| usize::from(index) == i)
            .map_or(base, |&(_, q)| f32::from(q) / 255.);
        base + (saved - base) * (-DRYING_RATE * gap.max(0.)).exp()
    }

    /// Apply the same sleep ageing when a paused authority resumes ticking.
    pub fn age_existing(&mut self, gap: f32) {
        if !self.awake {
            return;
        }
        let encoded = self.visible.clone();
        let wet = self.wet_cells();
        self.front.reset();
        self.awake = false;
        self.restore(&encoded, gap);
        self.restore_wet_cells(&wet, gap);
    }

    pub fn restore_wet_cells(&mut self, cells: &[(u8, u8)], gap: f32) {
        let decay = (-DRYING_RATE * gap.max(0.)).exp();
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
        for (i, symbol) in encoded.bytes().enumerate() {
            let scar = Scar::decode(symbol).after_sleep(gap);
            let cell = self.initial[i];
            self.front.char[i] = scar.char * cell.fuel;
            self.front.fuel[i] = (1. - scar.char) * cell.fuel;
            self.front.heat[i] = scar.heat;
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
    fn a_shower_quenches_only_the_wet_part_of_the_grid() {
        let mut woods = forest();
        assert!(woods.kindle([-14., -2.], 1.));
        assert!(woods.kindle([14., -2.], 1.));
        for _ in 0..24 {
            woods.step_spatial(
                0.25,
                [0., 0.],
                |[u, _]| if u > 0.5 { 1. } else { 0. },
                |_| -1.,
            );
        }
        assert!(woods.front.sample(-14., -2.).heat > 0.2);
        assert!(woods.front.sample(14., -2.).heat < 0.04);
        assert!(woods.front.sample(14., -2.).moisture > 0.3);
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
    fn a_doused_cell_stays_cold_beside_a_live_downwind_fire_until_it_drains() {
        let mut woods = forest();
        assert!(woods.kindle([2., -2.], 1.));
        // The firefighter reaches from the west. An eastern neighbour
        // remains alight and sends radiation and embers back downwind.
        assert!(woods.kindle([6., -2.], 1.));
        woods.douse([-1.6, -2.], 5.8);
        for n in 1..=32 {
            woods.step(0.25, [-6., 0.], 0., |_| -1.);
            let site = woods.front.sample(2., -2.);
            assert_eq!(site.heat, 0., "reheated after {n} quarter seconds");
            assert!(site.moisture > 0.74);
        }
        assert!(woods.front.stats.fuel_consumed > 0.);
        for _ in 0..48 {
            woods.step(0.25, [-6., 0.], 0., |_| -1.);
        }
        assert!(woods.front.sample(2., -2.).moisture < 0.74);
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
