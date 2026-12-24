//! A fuel map in local horizontal metres. Accounts for rain, rising
//! water, downwind ignition and the return of vegetation to a burn scar.
use super::{runoff::Pack, Front};
use crate::combustion::{FireFront, FrontConfig, FuelCell};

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
    /// Integrate retained liquid exposure over the last 48 seconds.
    /// The same pack that feeds the upstream reservoirs also shelters fuel.
    pub fn at(front: Front, seconds: f64, cold_at: impl Fn(f64) -> f32) -> Self {
        let cold = cold_at(seconds).clamp(0., 1.);
        let runoff = Pack::at(front, seconds, cold_at);
        let mut retained = 0.;
        for i in 0..8 {
            let age = 3. + 6. * i as f32;
            retained += (runoff.rain[i] + 0.32 * runoff.releases[i]) * (-DRYING_RATE * age).exp();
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

mod bed;
mod flights;
mod transport;
mod wire;
pub use transport::gust;
#[cfg(test)]
mod behavior;
mod checkpoint;
pub use crate::combustion::{BurnFlux, FuelMass};
pub use wire::{FirePatch, FireRow, FireSample, FireView};
const SIDE: usize = 4;
const SITES: usize = SIDE * SIDE;
const SPAN: usize = SIDE * GRID;

/// Terrain and seasonal dry fuel for the sixteen square metres in a
/// four-metre patch. Local order is east first, then north.
#[derive(Clone, Copy, Debug, Default)]
pub struct FuelBed {
    pub elevation: [f32; SITES],
    pub mass: [FuelMass; SITES],
    pub moisture: [f32; SITES],
}

fn landing_site(ember: &crate::combustion::Ember) -> usize {
    (ember.heat.to_bits() ^ ember.life.to_bits()) as usize % SITES
}

/// A single live, facing metre of a neighbouring room, never a fuel transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Contact {
    pub lane: u8,
    pub generation: u16,
    pub age: f32,
    pub release: f32,
    pub elevation: f32,
}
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

    /// Row-major metre sample inside this four-by-four survey cell.
    pub fn site(uv: [f32; 2]) -> usize {
        let [x, y] = uv.map(|v| {
            let n = (v.clamp(0., 1.) * SPAN as f32).floor() as usize;
            n.min(SPAN - 1) % SIDE
        });
        y * SIDE + x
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
    bed: bed::Bed,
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
            bed: bed::Bed::new(seed, &initial),
            initial,
            awake: false,
            burn_clock: 1.,
            visible: String::new(),
        }
    }

    pub fn kindle(&mut self, point: [f32; 2], strength: f32) -> bool {
        self.kindle_weather(point, strength, FuelWeather::default())
    }

    /// Test the live site against the current fuel-bed conditions.
    /// A rejected ignition in pristine woodland does not start a simulation.
    pub fn can_kindle(&self, point: [f32; 2], weather: FuelWeather, moisture: f32) -> bool {
        let Some((i, j)) = self.address(point) else {
            return false;
        };
        let tile = &self.bed.tiles[i];
        let local = tile.moisture(j, self.initial[i].moisture, moisture);
        let Some((energy, wet)) = self.ignition_conditions(i, j, 1., weather, local) else {
            return false;
        };
        tile.at(j, self.exact_scar(i))
            .can_light(tile.ground[j].mass, energy, wet)
    }

    /// Evaluate an earlier strike with the water present at that event.
    /// A later dousing may shorten its burn but cannot erase a prior scar.
    pub fn can_kindle_history(&self, point: [f32; 2], weather: FuelWeather, moisture: f32) -> bool {
        let Some((i, j)) = self.address(point) else {
            return false;
        };
        let tile = &self.bed.tiles[i];
        let local = bed::Tile::rebase(tile.ground[j].moisture, self.initial[i].moisture, moisture);
        let Some((energy, wet)) = self.ignition_conditions(i, j, 1., weather, local) else {
            return false;
        };
        let mut s = tile.at(j, self.exact_scar(i));
        s.quenched = false;
        s.can_light(tile.ground[j].mass, energy, wet)
    }

    fn ignition_conditions(
        &self,
        i: usize,
        j: usize,
        strength: f32,
        weather: FuelWeather,
        wet: f32,
    ) -> Option<(f32, f32)> {
        let tile = &self.bed.tiles[i];
        let base = tile.ground[j].moisture;
        if tile.ground[j].rate <= 0. || weather.ignition_block(base, wet).is_some() {
            return None;
        }
        let energy = strength * (1. - 0.35 * weather.snow.clamp(0., 1.));
        Some((energy, wet.max(weather.moisture_floor(base))))
    }

    pub fn kindle_weather(&mut self, point: [f32; 2], strength: f32, weather: FuelWeather) -> bool {
        let Some((i, j)) = self.address(point) else {
            return false;
        };
        let local = self.bed.tiles[i].moisture(j, self.initial[i].moisture, self.front.moisture[i]);
        let Some((energy, moisture)) = self.ignition_conditions(i, j, strength, weather, local)
        else {
            return false;
        };
        let base = self.initial[i];
        let legacy = self.exact_scar(i);
        let tile = &mut self.bed.tiles[i];
        let prior = tile.flux.decomposed.total();
        if !tile.strike(j, energy, moisture, legacy) {
            return false;
        }
        self.front.stats.fuel_consumed +=
            f64::from(tile.flux.decomposed.total() - prior) / SITES as f64;
        self.front.moisture[i] = self.front.moisture[i].max(weather.moisture_floor(base.moisture));
        tile.project(i, &mut self.front, base);
        self.awake = true;
        self.encode();
        true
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
        let Some((i, j)) = self.address(point) else {
            return false;
        };
        let base = self.initial[i].fuel;
        if base <= 0.005 {
            return false;
        }
        // Historical deliveries are local. Avoid overwriting an existing
        // stand's gas pool, and never use a cold scar to seed a new fire.
        if self.bed.year.is_some() || self.bed.tiles[i].sites.is_some() {
            let legacy = self.exact_scar(i);
            let tile = &mut self.bed.tiles[i];
            let mass = tile.ground[j].mass;
            let mut site = tile.at(j, legacy);
            if !site.absorb_history(mass, scar.char, scar.heat) {
                return false;
            }
            tile.wake(legacy)[j] = site;
            tile.project(i, &mut self.front, self.initial[i]);
            self.awake = true;
            self.encode();
            return true;
        }
        // Unsurveyed legacy callers have one historical value per patch.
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
        if cell.fuel <= 0.005 {
            return 0;
        }
        Self::drain_time(cell.moisture, moisture)
    }

    fn drain_time(base: f32, moisture: f32) -> u32 {
        if base >= SATURATION || moisture <= SATURATION {
            return 0;
        }
        (-((SATURATION - base) / (moisture - base)).ln() / DRYING_RATE).ceil() as u32
    }

    /// The reach query shares quantization and metre centres with the
    /// observer. The room radius and coordinates here are normalized.
    pub fn can_douse(&self, uv: [f32; 2], radius: f32) -> bool {
        self.bed
            .tiles
            .iter()
            .enumerate()
            .any(|(i, t)| t.patch(i).is_some_and(|p| p.within_reach(uv, radius)))
    }

    /// Compatibility callback for consumers which record only patch ids.
    pub fn douse_with_history(
        &mut self,
        point: [f32; 2],
        radius: f32,
        mut record: impl FnMut(u8, u32),
    ) {
        let mut durations = [0u32; CELLS];
        self.douse_sites(point, radius, |i, _, duration| {
            durations[i as usize] = durations[i as usize].max(duration);
        });
        for (i, duration) in durations.into_iter().enumerate() {
            if duration > 0 {
                record(i as u8, duration);
            }
        }
    }

    /// Wet the same disk in the owner and its neighbors. A partial hit
    /// leaves other flames in the patch eligible to feed their own fronts.
    /// The history callback receives patch, site mask and protection seconds.
    pub fn douse_sites(
        &mut self,
        [x, y]: [f32; 2],
        radius: f32,
        mut record: impl FnMut(u8, u16, u32),
    ) {
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0. {
            return;
        }
        let here = self.address([x, y]);
        let extent = GRID as f32 * self.front.config.cell_size as f32;
        let mut affected = [0u16; CELLS];
        for (i, hit) in affected.iter_mut().enumerate() {
            if self.initial[i].fuel <= 0.005 {
                continue;
            }
            for j in 0..SITES {
                let [u, v] = bed::uv(i, j).map(|a| (a - 0.5) * extent);
                if (u - x).hypot(v - y) <= radius || here == Some((i, j)) {
                    *hit |= 1 << j;
                }
            }
            if *hit == 0 {
                continue;
            }
            let tile = &mut self.bed.tiles[i];
            tile.quench(*hit);
            if tile.sites.is_some() {
                tile.project(i, &mut self.front, self.initial[i]);
            } else {
                // A prior save has no sub-patch position for residual heat.
                self.front.heat[i] = 0.;
                self.front.smoke[i] = 0.;
            }
            if *hit == u16::MAX {
                self.front.moisture[i] = 1.;
            }
            self.awake = true;
            // Shade changes drainage time. Keep a compact interval per
            // distinct expiry, so the sunny side can dry out first.
            let mut durations = [(0u32, 0u16); SITES];
            let mut n = 0;
            for (j, p) in tile.ground.iter().enumerate() {
                if *hit & (1 << j) == 0 || p.mass.total() <= 0.005 {
                    continue;
                }
                let seconds = Self::drain_time(p.moisture, 1.);
                if seconds == 0 {
                    continue;
                }
                if let Some((_, mask)) = durations[..n].iter_mut().find(|v| v.0 == seconds) {
                    *mask |= 1 << j;
                } else {
                    durations[n] = (seconds, 1 << j);
                    n += 1;
                }
            }
            for &(duration, mask) in &durations[..n] {
                record(i as u8, mask, duration);
            }
        }
        self.front.embers.retain(|e| {
            let [ex, ey] = e.to;
            affected[ey * GRID + ex] & (1 << landing_site(e)) == 0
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
        if !self.awake || !dt.is_finite() || dt <= 0. {
            return;
        }
        self.advance_bed(dt.min(1.), wind, weather_at, stage);
    }

    fn exact_scar(&self, i: usize) -> Scar {
        Self::projected(&self.front, self.initial[i], i)
    }

    fn projected(front: &FireFront, cell: FuelCell, i: usize) -> Scar {
        if cell.fuel > 0.005 {
            Scar {
                heat: front.heat[i],
                char: front.char[i] / cell.fuel,
            }
        } else {
            Scar::default()
        }
    }

    pub fn encode(&mut self) {
        self.bed.publish();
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
        self.front.embers.clear();
        for tile in &mut self.bed.tiles {
            tile.sites = None;
            tile.soak.fill(0.);
        }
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
        let at = |when| {
            FuelWeather::at(Front::at(seed, point, when), when, |t| {
                f32::from((peak - 40. ..peak + 20.).contains(&t))
            })
        };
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
