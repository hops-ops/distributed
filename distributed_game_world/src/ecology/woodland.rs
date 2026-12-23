//! A fuel map in local horizontal metres. Accounts for rain, rising
//! water, downwind ignition and the return of vegetation to a burn scar.
use super::{rain_at, runoff::hydrograph, Front, Runoff, PERIOD, SPEED};
use crate::combustion::{FireFront, FrontConfig, FrontWeather, FuelCell};

pub const GRID: usize = 10;
pub const CELLS: usize = GRID * GRID;
/// Above this moisture fraction a fuel cell cannot accept radiant heat,
/// a burning ember or a direct ignition. A soaked patch stays protected
/// for about 11–13 seconds in a dry forest.
pub const SATURATION: f32 = 0.74;
const DRYING_RATE: f32 = 0.03;
/// Settled snow shields the fuel beneath it. A burning cell melts away
/// part of that cover, while a cold, freshly covered cell cannot kindle.
const SNOW_SHIELD: f32 = 0.52;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FuelBlock {
    SnowCover,
    Rain,
    WetFuel,
}

/// Local weather of a fuel bed, independent of whether a room has been
/// visited. Rain is liquid precipitation, snow the settled local pack,
/// melt the local runoff pulse, and wetness the retained liquid exposure.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FuelWeather {
    pub rain: f32,
    pub snow: f32,
    pub melt: f32,
    pub wetness: f32,
}

impl FuelWeather {
    /// The front's cross-band offset advances linearly and its lateral
    /// position is fixed. Eight six-second midpoint samples recover the
    /// recent liquid input with an exponential drying curve, without a
    /// weather journal or stepping absent rooms. Melt comes from the same
    /// local snow hydrograph used by the water simulation.
    pub fn at(front: Front, seconds: f64, cold_at: impl Fn(f64) -> f32) -> Self {
        let thaw = |f, cold| {
            if cold > 0. {
                hydrograph(f, cold)
            } else {
                Runoff::default()
            }
        };
        let cold = cold_at(seconds).clamp(0., 1.);
        let runoff = thaw(front, cold);
        let mut retained = 0.;
        for i in 0..8 {
            let age = 3. + 6. * i as f64;
            let phase = (front.phase - age).rem_euclid(PERIOD);
            let offset = (phase + PERIOD * 0.5).rem_euclid(PERIOD) - PERIOD * 0.5;
            let cold = cold_at(seconds - age).clamp(0., 1.);
            let liquid = if (offset * SPEED).abs() < f64::from(front.width) && cold < 1. {
                rain_at(
                    1.,
                    [offset * SPEED, 0.],
                    [1., 0.],
                    front.width,
                    [0., front.lateral],
                ) * (1. - cold)
            } else {
                0.
            };
            let melt = thaw(Front { phase, ..front }, cold).melt;
            retained += (liquid + 0.32 * melt) * 6. * (-DRYING_RATE * age as f32).exp();
        }
        Self {
            rain: front.rain * (1. - cold),
            snow: runoff.snow,
            melt: runoff.melt,
            wetness: (1. - (-0.20 * retained).exp()).max(0.78 * runoff.melt),
        }
    }

    fn liquid(self) -> f32 {
        (self.rain + 0.20 * self.melt).clamp(0., 1.)
    }

    fn moisture_floor(self, base: f32) -> f32 {
        base + (1. - base) * self.wetness.clamp(0., 1.)
    }

    pub fn ignition_block(self, base: f32, current: f32) -> Option<FuelBlock> {
        if self.snow >= SNOW_SHIELD {
            Some(FuelBlock::SnowCover)
        } else if self.rain > 0.60 {
            Some(FuelBlock::Rain)
        } else if current.max(self.moisture_floor(base)) > SATURATION {
            Some(FuelBlock::WetFuel)
        } else {
            None
        }
    }
}

/// Six bits of visible state per cell. Preserve exact bytes through string
/// transports, with no quotes or escape characters. Empty means pristine.
const ALPHABET: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_";

mod flights;
pub use flights::Firebrand;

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
    burn_clock: f32,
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
                ember_capacity: flights::LOCAL_LIMIT,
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
            burn_clock: 1.,
            visible: String::new(),
        }
    }

    pub fn kindle(&mut self, point: [f32; 2], strength: f32) -> bool {
        self.kindle_weather(point, strength, FuelWeather::default())
    }

    /// Test the historical or live site against the same fuel-bed conditions.
    /// A rejected ignition in pristine woodland does not start a simulation.
    pub fn can_kindle(&self, point: [f32; 2], weather: FuelWeather, moisture: f32) -> bool {
        let Some(i) = self.front.cell_at(point[0].into(), point[1].into()) else {
            return false;
        };
        self.front.fuel[i] > 0.005
            && weather
                .ignition_block(self.initial[i].moisture, moisture)
                .is_none()
    }

    pub fn kindle_weather(&mut self, point: [f32; 2], strength: f32, weather: FuelWeather) -> bool {
        let [x, y] = point;
        let Some(i) = self.front.cell_at(x.into(), y.into()) else {
            return false;
        };
        if !self.can_kindle(point, weather, self.front.moisture[i]) {
            return false;
        }
        let base = self.initial[i];
        self.front.moisture[i] = self.front.moisture[i].max(weather.moisture_floor(base.moisture));
        let snow = weather.snow.clamp(0., 1.);
        self.front.fuel_rate[i] = base.fuel_rate * (1. - 0.55 * snow);
        let changed = self
            .front
            .ignite(
                x.into(),
                y.into(),
                0.,
                f64::from(strength * (1. - 0.35 * snow)),
            )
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
        self.age_ember_with_warmth(point, age, true)
    }

    pub fn age_ember_with_warmth(&mut self, point: [f32; 2], age: f32, warm: bool) -> bool {
        self.age_disturbance(point, age, warm)
    }

    /// A missed lightning strike leaves a local scar, never a newly active fire.
    pub fn age_strike(&mut self, point: [f32; 2], age: f32) -> bool {
        self.age_disturbance(point, age.max(1.), false)
    }

    fn age_disturbance(&mut self, point: [f32; 2], age: f32, warm: bool) -> bool {
        let mut scar = Scar { heat: 1., char: 0. }.after_sleep(age);
        if !warm {
            scar.heat = 0.;
        }
        self.merge_disturbance(point, scar)
    }

    /// A durable ember can predate a later manual dousing. Preserve the
    /// local char produced before that event, then age the cooled fuel for
    /// the remainder of the gap. Never overwrite newer active heat.
    pub fn age_ember_after_quench(&mut self, point: [f32; 2], age: f32, burn_for: f32) -> bool {
        let burn_for = burn_for.clamp(0., age.max(0.));
        let mut scar = Scar { heat: 1., char: 0. }.after_sleep(burn_for);
        scar.heat = 0.;
        self.merge_disturbance(point, scar.after_sleep(age - burn_for))
    }

    fn merge_disturbance(&mut self, point: [f32; 2], scar: Scar) -> bool {
        let Some(i) = self.front.cell_at(point[0].into(), point[1].into()) else {
            return false;
        };
        let base = self.initial[i].fuel;
        if base <= 0.005 {
            return false;
        }
        let char = scar.char * base;
        let consumed = (char - self.front.char[i]).max(0.).min(self.front.fuel[i]);
        self.front.char[i] += consumed;
        self.front.fuel[i] -= consumed;
        self.front.heat[i] = self.front.heat[i].max(scar.heat);
        let changed = consumed > 0. || scar.heat > 0.;
        if changed {
            self.awake = true;
            self.encode();
        }
        changed
    }

    pub fn douse(&mut self, point: [f32; 2], radius: f32) {
        self.douse_with_history(point, radius, |_, _| {});
    }

    /// Wet fuel protects against delayed ignition until its manual water
    /// has drained to the same saturation threshold as an active bed.
    pub fn protection_seconds(&self, index: usize, moisture: f32) -> u32 {
        let Some(cell) = self.initial.get(index) else {
            return 0;
        };
        let base = cell.moisture;
        if cell.fuel <= 0.005 || base >= SATURATION || moisture <= SATURATION {
            return 0;
        }
        (-((SATURATION - base) / (moisture - base)).ln() / DRYING_RATE).ceil() as u32
    }

    /// Report precisely the wetted fuel cells and the exclusive expiry of
    /// their natural protection relative to the dousing time. The room can
    /// retain this compact record for durable ember deliveries.
    pub fn douse_with_history(
        &mut self,
        [x, y]: [f32; 2],
        radius: f32,
        mut record: impl FnMut(u8, u32),
    ) {
        let here = self.front.cell_at(x.into(), y.into());
        let extent = GRID as f32 * self.front.config.cell_size as f32;
        for i in 0..CELLS {
            let [u, v] = Scar::centre(i).map(|f| (f - 0.5) * extent);
            if (u - x).hypot(v - y) <= radius || Some(i) == here {
                self.front.heat[i] = 0.;
                self.front.moisture[i] = 1.;
                let duration = self.protection_seconds(i, 1.);
                if duration != 0 {
                    self.awake = true;
                    record(i as u8, duration);
                }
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
        self.step_weather_spatial(
            dt,
            wind,
            |uv| FuelWeather {
                rain: rain_at(uv).clamp(0., 1.),
                ..FuelWeather::default()
            },
            stage,
        );
    }

    pub fn step_weather_spatial(
        &mut self,
        dt: f32,
        wind: [f32; 2],
        weather_at: impl Fn([f32; 2]) -> FuelWeather,
        stage: impl Fn([f32; 2]) -> f32,
    ) {
        if !self.awake {
            return;
        }
        let weather: [FuelWeather; CELLS] = std::array::from_fn(|i| {
            if self.initial[i].fuel > 0.005 {
                weather_at(Scar::centre(i))
            } else {
                FuelWeather::default()
            }
        });
        let rains = weather.map(FuelWeather::liquid);
        let mut floors = [0.; CELLS];
        let front = &mut self.front;
        let dt = dt.clamp(0., 1.);
        let decay = (-dt * DRYING_RATE).exp();
        for (i, base) in self.initial.iter().enumerate() {
            let rain = rains[i];
            let standing = stage(Scar::centre(i)) > base.elevation as f32 + 0.01;
            // Recent weather establishes an analytical moisture floor; a
            // local dousing may remain wetter and drains with the same curve.
            floors[i] = if standing && base.fuel > 0.005 {
                1.
            } else {
                weather[i].moisture_floor(base.moisture)
            };
            front.moisture[i] =
                (base.moisture + (front.moisture[i] - base.moisture) * decay).max(floors[i]);
            let snow = weather[i].snow.clamp(0., 1.) * (1. - 0.78 * front.heat[i]);
            let shielded = standing || front.moisture[i] > SATURATION || snow >= SNOW_SHIELD;
            if shielded {
                front.heat[i] = 0.;
            }
            if front.heat[i] < 0.05 && front.char[i] > 0. {
                // Recovery is a fraction of the surveyed stand. A small
                // grassy fringe has the same climate-dependent recovery
                // time as dense cover despite its smaller fuel mass.
                let growth = (dt * base.fuel * (0.004 + 0.013 * rain) * (1. - 0.60 * snow))
                    .min(front.char[i]);
                front.fuel[i] = (front.fuel[i] + growth).min(base.fuel);
                front.char[i] -= growth;
            }
            front.fuel_rate[i] = if shielded {
                0.
            } else {
                base.fuel_rate * (1. - 0.55 * snow)
            };
        }
        // One grid step spans several metres. Scale exposure time so a
        // player can still outrun the head of a fire on foot. Rain and
        // quenching act immediately, even in a coarse survey.
        let exposure = (1. / front.config.cell_size.sqrt()).min(1.);
        let wet = f64::from(rains.iter().sum::<f32>() / CELLS as f32);
        let rate = exposure + (1. - exposure) * wet;
        self.burn_clock = rate as f32;
        front
            .step_spatial(
                f64::from(dt) * rate,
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
                .zip(floors)
                .all(|(m, floor)| *m <= floor + 0.02)
            && front.char.iter().all(|x| *x <= 0.001)
        {
            self.awake = false;
            front.reset();
        }
        self.encode();
    }

    fn exact_scar(&self, i: usize) -> Scar {
        let cell = self.initial[i];
        if cell.fuel > 0.005 {
            Scar {
                heat: self.front.heat[i],
                char: self.front.char[i] / cell.fuel,
            }
        } else {
            Scar::default()
        }
    }

    pub fn encode(&mut self) {
        self.visible.clear();
        let mut changed = false;
        for i in 0..CELLS {
            let symbol = self.exact_scar(i).encode();
            self.visible.push(char::from(symbol));
            changed |= symbol != ALPHABET[0];
        }
        if !changed {
            self.visible.clear();
        }
    }

    /// The public scar remains six bits per cell. A private snapshot keeps
    /// only the changed cells at their original precision, so short sleeps
    /// or a paused authority cannot round away recovery or residual heat.
    pub fn precise_scars(&self) -> Vec<(u8, f32, f32)> {
        (0..CELLS)
            .filter_map(|i| {
                let scar = self.exact_scar(i);
                (scar.heat > 0. || scar.char > 0.).then_some((i as u8, scar.heat, scar.char))
            })
            .collect()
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
                (base.fuel > 0.005 && (moisture - base.moisture).abs() > 0.02)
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
        let scars = self.precise_scars();
        // An in-memory pause does not need either public quantization or
        // quantized moisture storage. The transient front is reset as on
        // a cold wake, while fractional recovery and drying are retained.
        let wet: [f32; CELLS] = std::array::from_fn(|i| self.front.moisture[i]);
        self.front.reset();
        self.awake = false;
        self.restore_precise(&scars, gap);
        let decay = (-DRYING_RATE * gap.max(0.)).exp();
        if decay >= 0.01 {
            for (i, &m) in wet.iter().enumerate() {
                let base = self.initial[i];
                if base.fuel > 0.005 && m > base.moisture + 0.001 {
                    self.front.moisture[i] = base.moisture + (m - base.moisture) * decay;
                    self.awake = true;
                }
            }
        }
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
            if base.fuel <= 0.005 {
                continue;
            }
            self.front.moisture[usize::from(i)] =
                base.moisture + (f32::from(q) / 255. - base.moisture) * decay;
            self.awake = true;
        }
    }

    fn restore_scars(&mut self, scars: [Scar; CELLS], gap: f32) {
        self.awake = false;
        for (i, scar) in scars.into_iter().enumerate() {
            let cell = self.initial[i];
            let scar = if cell.fuel > 0.005 {
                scar.after_sleep(gap)
            } else {
                Scar::default()
            };
            self.front.char[i] = scar.char * cell.fuel;
            self.front.fuel[i] = (1. - scar.char) * cell.fuel;
            self.front.heat[i] = scar.heat;
            self.awake |= scar.char > 0. || scar.heat > 0.;
        }
        self.encode();
    }

    /// Rehydrate an old six-bit snapshot, keeping backwards compatibility
    /// with previously saved room histories.
    pub fn restore(&mut self, encoded: &str, gap: f32) {
        if encoded.len() != CELLS {
            return;
        }
        self.restore_scars(
            std::array::from_fn(|i| Scar::decode(encoded.as_bytes()[i])),
            gap,
        );
    }

    /// Restore the sparse, high-precision private state. Unattended flames
    /// burn out analytically, without a catch-up loop or new seam messages.
    pub fn restore_precise(&mut self, encoded: &[(u8, f32, f32)], gap: f32) {
        let mut scars = [Scar::default(); CELLS];
        for &(index, heat, char) in encoded.iter().take(CELLS) {
            if let Some(scar) = scars.get_mut(usize::from(index)) {
                if heat.is_finite() && char.is_finite() {
                    *scar = Scar {
                        heat: heat.clamp(0., 1.),
                        char: char.clamp(0., 1.),
                    };
                }
            }
        }
        self.restore_scars(scars, gap);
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
    fn a_fractional_fuel_scar_survives_lossless_normalized_restore() {
        let make = |fuel| {
            Woodland::new(42, 40., |_| FuelCell {
                fuel,
                moisture: 0.08,
                ..Default::default()
            })
        };
        let mut thin = make(0.05);
        thin.front.char[0] = 0.05;
        thin.front.fuel[0] = 0.;
        thin.encode();
        assert_eq!(Scar::decode(thin.visible.as_bytes()[0]).char, 1.);
        let mut restored = make(0.05);
        restored.restore(&thin.visible, 0.);
        assert_eq!(restored.front.char[0], 0.05);
        assert_eq!(restored.front.fuel[0], 0.);

        // A prior terrain survey may have included stone as combustible
        // ground. Old heat, char and a wet firebreak must not migrate into
        // the new noncombustible cell.
        let mut legacy = make(0.);
        let saved = char::from(Scar { heat: 1., char: 1. }.encode())
            .to_string()
            .repeat(CELLS);
        legacy.restore(&saved, 0.);
        legacy.restore_wet_cells(&[(0, 255)], 0.);
        assert!(legacy.visible.is_empty());
        assert!(legacy.wet_cells().is_empty());
        assert_eq!(legacy.front.heat[0], 0.);
        assert_eq!(legacy.front.char[0], 0.);
        assert_eq!(legacy.front.fuel[0], 0.);
    }

    #[test]
    fn precise_sleep_cycles_and_pauses_retain_recovery_below_display_grades() {
        let original = [(0, 0., 4. / 7.)];
        let mut resumed = forest();
        resumed.restore_precise(&original, 0.);
        let mut paused = forest();
        paused.restore_precise(&original, 0.);
        for _ in 0..20 {
            let saved = resumed.precise_scars();
            let mut next = forest();
            next.restore_precise(&saved, 5.);
            resumed = next;
            paused.age_existing(5.);
        }
        let expected = 4. / 7. - 100. * 0.004;
        assert!((resumed.front.char[0] - expected).abs() < 0.00001);
        assert!((paused.front.char[0] - expected).abs() < 0.00001);
        assert!((resumed.front.char[0] + resumed.front.fuel[0] - 1.).abs() < 0.00001);
        let mut faint = forest();
        faint.restore_precise(&[(3, 0.03, 0.012)], 0.);
        assert!(faint.visible.is_empty());
        let mut next = forest();
        next.restore_precise(&faint.precise_scars(), 0.);
        assert_eq!(next.front.heat[3], 0.03);
        assert_eq!(next.front.char[3], 0.012);
        assert!(next.visible.is_empty());
    }

    #[test]
    fn historical_quenching_preserves_only_the_char_burned_before_dousing() {
        let mut woods = forest();
        let point = [-2., -2.];
        assert!(woods.age_ember_after_quench(point, 24., 3.));
        let sample = woods.front.sample(-2., -2.);
        let expected = 3. * 0.12 - 24. * 0.004;
        assert!((sample.char - expected).abs() < 0.00001);
        assert_eq!(sample.heat, 0.);
        assert!(woods.kindle([2., 2.], 1.));
        assert!(woods.front.sample(2., 2.).heat > 0.);
        assert!(woods.age_ember_after_quench(point, 26., 4.));
        assert!(woods.front.sample(2., 2.).heat > 0.);
    }

    #[test]
    fn recovery_time_is_fractional_and_rain_accelerates_regrowth() {
        let saved = char::from(Scar { heat: 0., char: 1. }.encode())
            .to_string()
            .repeat(CELLS);
        for fuel in [0.05, 0.8, 1.] {
            let make = || {
                Woodland::new(42, 40., |_| FuelCell {
                    fuel,
                    moisture: 0.08,
                    ..Default::default()
                })
            };
            let mut sleeping = make();
            sleeping.restore(&saved, 10.);
            for rain in [0., 0.8] {
                let mut active = make();
                active.restore(&saved, 0.);
                for _ in 0..40 {
                    active.step_weather_spatial(
                        0.25,
                        [0.; 2],
                        |_| FuelWeather {
                            rain,
                            ..Default::default()
                        },
                        |_| -1.,
                    );
                }
                let expected = 1. - 10. * (0.004 + 0.013 * rain);
                let fraction = active.front.char[0] / fuel;
                assert!(
                    (fraction - expected).abs() < 1e-5,
                    "{fuel}, {rain}: {fraction}"
                );
                assert!((active.front.fuel[0] + active.front.char[0] - fuel).abs() < 1e-5);
                if rain == 0. {
                    assert!((active.front.char[0] - sleeping.front.char[0]).abs() < 1e-5);
                }
            }
        }
    }

    fn storm() -> (u32, [f64; 2], f64) {
        let seed = 42;
        // Choose a strong lane of the actual repeating front.
        (0..40)
            .find_map(|i| {
                let point = [f64::from(i) * 14., 20.];
                let start = 1000.;
                let peak = start + Front::at(seed, point, start).peak_in();
                (Front::at(seed, point, peak).rain > 0.89).then_some((seed, point, peak))
            })
            .expect("strong front lane")
    }

    #[test]
    fn liquid_weather_leaves_a_reconstructible_wet_bed_after_the_shower() {
        let (seed, point, peak) = storm();
        let at = |when| FuelWeather::at(Front::at(seed, point, when), when, |_| 0.);
        let before = at(peak - 60.);
        assert_eq!(before.ignition_block(0.17, 0.17), None);
        let rain = at(peak);
        assert_eq!(rain.ignition_block(0.17, 0.17), Some(FuelBlock::Rain));
        let trailing = at(peak + 32.);
        assert_eq!(trailing.rain, 0.);
        assert_eq!(
            trailing.ignition_block(0.17, 0.17),
            Some(FuelBlock::WetFuel)
        );
        let recovered = at(peak + 78.);
        assert_eq!(recovered.ignition_block(0.17, 0.17), None);
        assert!(trailing.wetness > rain.wetness * 0.85);

        let mut woods = forest();
        assert!(!woods.kindle_weather([2., -2.], 1., trailing));
        assert!(woods.visible.is_empty());
        assert!(
            !woods.awake,
            "weather alone must not activate pristine woodland"
        );
        let queries = std::cell::Cell::new(0);
        woods.step_weather_spatial(
            0.25,
            [3., 0.],
            |_| {
                queries.set(queries.get() + 1);
                rain
            },
            |_| -1.,
        );
        assert_eq!(queries.get(), 0);
        assert!(woods.kindle_weather([2., -2.], 1., recovered));
    }

    #[test]
    fn snow_shields_the_fuel_and_its_melt_wets_the_bed() {
        let (seed, point, peak) = storm();
        let at = |when| FuelWeather::at(Front::at(seed, point, when), when, |_| 1.);
        let snowfall = at(peak - 12.);
        assert!(Front::at(seed, point, peak - 12.).rain > 0.60);
        assert_eq!(snowfall.rain, 0.);
        assert!(snowfall.snow < SNOW_SHIELD);
        assert_eq!(snowfall.ignition_block(0.08, 0.08), None);
        let covered = (0..32)
            .map(|i| at(peak + f64::from(i)))
            .find(|w| w.snow >= SNOW_SHIELD)
            .unwrap();
        assert_eq!(
            covered.ignition_block(0.08, 0.08),
            Some(FuelBlock::SnowCover)
        );
        let melting = (24..90)
            .map(|i| at(peak + f64::from(i)))
            .find(|w| {
                w.snow < SNOW_SHIELD
                    && w.melt > 0.3
                    && w.ignition_block(0.08, 0.08) == Some(FuelBlock::WetFuel)
            })
            .expect("thaw water after the pack thins");
        assert!(melting.wetness > 0.71);
        let mut woods = forest();
        assert!(!woods.kindle_weather([2., -2.], 1., covered));
        assert!(!woods.kindle_weather([2., -2.], 1., melting));
        assert!(woods.kindle_weather([2., -2.], 1., snowfall));
    }

    #[test]
    fn a_thin_cold_snowfall_slows_an_existing_fire_without_liquid_quench() {
        let mut rain = forest();
        let mut snow = forest();
        for woods in [&mut rain, &mut snow] {
            assert!(woods.kindle([-6., -2.], 1.));
        }
        for _ in 0..24 {
            rain.step_weather_spatial(
                0.25,
                [3., 0.],
                |_| FuelWeather {
                    rain: 1.,
                    wetness: 0.9,
                    ..Default::default()
                },
                |_| -1.,
            );
            snow.step_weather_spatial(
                0.25,
                [3., 0.],
                |_| FuelWeather {
                    snow: 0.28,
                    ..Default::default()
                },
                |_| -1.,
            );
        }
        assert_eq!(rain.front.stats.active, 0);
        assert!(snow.front.stats.fuel_consumed > 0.1);
        assert!(snow.front.stats.active > 0);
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
