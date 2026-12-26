//! Synchronous heat exchange over facing dry sites. A wet or paved metre
//! cuts contact in both directions. Only explicit airborne embers can jump.
use super::{
    bed::{address, edge_site, uv, xy},
    *,
};
use crate::combustion::{Conditions, BURN_STEP};

/// Wind at the moving flame front. Use signed world coordinates and the
/// common weather clock, never camera-relative coordinates or wall time.
pub fn gust(world: [f64; 2], time: f64, wind: [f32; 2]) -> [f32; 2] {
    let [x, y] = world;
    let wave = (0.092 * x + 0.041 * y - 1.37 * time).sin() as f32;
    let cross = (0.053 * y - 0.071 * x + 0.81 * time).sin() as f32;
    let along = 1. + 0.19 * wave + 0.09 * cross;
    let side = 0.12 * cross - 0.05 * wave;
    [
        wind[0] * along - wind[1] * side,
        wind[1] * along + wind[0] * side,
    ]
}

const DIRECTIONS: [[i32; 2]; 4] = [[-1, 0], [1, 0], [0, -1], [0, 1]];

fn incident(release: f32, rise: f32, wind: [f32; 2], axis: [i32; 2], radiation: f32) -> f32 {
    if rise.abs() > 1.2 || !rise.is_finite() {
        return 0.;
    }
    let along = wind[0] * axis[0] as f32 + wind[1] * axis[1] as f32;
    let tilt = along / (3. + along.abs());
    // Release is a normalized gas burn rate. One full-rate source can
    // deliver at most three normalized degrees per game second across
    // its four faces. Tilt redistributes power between opposing faces.
    // Energy aimed at water or a wall is lost, never sent around it.
    let contact = (0.50 + 0.54 * tilt + 0.14 * rise).max(0.04);
    release * (contact + 0.22 * radiation.clamp(0., 0.36))
}

fn local_snow(cover: f32, release: f32) -> f32 {
    cover * (1. - 0.78 * release)
}

struct Survey {
    wind: [[f32; 2]; CELLS],
    rain: [f32; CELLS],
    snow: [f32; CELLS],
    blocked: [u16; CELLS],
    wet: [[f32; SITES]; CELLS],
    exposed: [[f32; SITES]; CELLS],
    live: [u16; CELLS],
}

impl Woodland {
    fn prepare(
        &mut self,
        dt: f32,
        wind: [f32; 2],
        weather_at: impl Fn([f32; 2]) -> FuelWeather,
        stage: impl Fn([f32; 2]) -> f32,
    ) -> Survey {
        let mut field = Survey {
            wind: [[0.; 2]; CELLS],
            rain: [0.; CELLS],
            snow: [0.; CELLS],
            blocked: [0; CELLS],
            wet: [[0.; SITES]; CELLS],
            exposed: [[0.; SITES]; CELLS],
            live: [0; CELLS],
        };
        let decay = (-dt * DRYING_RATE).exp();
        for (i, tile) in self.bed.tiles.iter_mut().enumerate() {
            tile.flux = BurnFlux::default();
            let base = self.initial[i];
            if base.fuel <= 0.005 {
                field.blocked[i] = u16::MAX;
                continue;
            }
            let centre = Scar::centre(i);
            let weather = weather_at(centre);
            let [x, y] = self.front.center(i);
            let [u, v] = self.bed.origin.map(f64::from);
            field.wind[i] = gust([u + x, v + y], self.bed.tick as f64 * 0.25, wind);
            let rain = weather.liquid();
            field.rain[i] = rain;
            let floor = weather.moisture_floor(base.moisture);
            let retained = base.moisture + (self.front.moisture[i] - base.moisture) * decay;
            // A live shower wets the exposed litter between analytical
            // weather samples. This also handles direct local rain inputs.
            let wetted = 1. - (1. - retained) * (-0.105 * rain * dt).exp();
            let moisture = wetted.max(floor);
            let snow = weather.snow.clamp(0., 1.);
            field.snow[i] = snow;
            self.front.moisture[i] = moisture;
            tile.drain(decay);
            let mut flooded = 0u16;
            let mut support = 0u16;
            for (j, p) in tile.ground.iter().enumerate() {
                let bit = 1 << j;
                if p.mass.total() <= 0.005 || p.rate <= 0. || !p.elevation.is_finite() {
                    field.blocked[i] |= bit;
                    continue;
                }
                support |= bit;
                if stage(uv(i, j)) + 0.02 >= p.elevation {
                    flooded |= bit;
                    tile.soak[j] = 1.;
                }
                let wet = tile.moisture(j, base.moisture, moisture);
                field.wet[i][j] = wet;
                // A flame can melt the snow at its own base. Never let
                // one burning stem expose the other fifteen metres.
                let release = tile.sites.as_ref().map_or(0., |sites| sites[j].release);
                if wet > SATURATION || local_snow(snow, release) >= SNOW_SHIELD {
                    field.blocked[i] |= bit;
                }
                if let Some(sites) = &mut tile.sites {
                    let s = &mut sites[j];
                    if field.blocked[i] & bit != 0 {
                        s.quench(&mut tile.flux);
                    } else {
                        s.quenched = false;
                        if s.warm() {
                            field.live[i] |= bit;
                        }
                    }
                }
            }
            if support != 0 && flooded == support {
                self.front.moisture[i] = 1.;
            }
            self.front.fuel_rate[i] = if field.blocked[i] == u16::MAX {
                0.
            } else {
                base.fuel_rate * (1. - 0.55 * snow)
            };
        }
        field
    }

    /// Incoming messages supply at most one exposure per face per site for
    /// this survey. Never flood-fill across a corner or re-use a stale pulse.
    fn transfer(&mut self, field: &mut Survey) {
        let radiation = self.front.config.radiation as f32;
        for (i, tile) in self.bed.tiles.iter().enumerate() {
            let Some(sites) = tile.sites.as_ref() else {
                continue;
            };
            let mut active = field.live[i];
            while active != 0 {
                let j = active.trailing_zeros() as usize;
                active &= active - 1;
                let release = sites[j].release;
                if release <= 0.025 {
                    continue;
                }
                let [x, y] = xy(i, j);
                for (edge, [dx, dy]) in DIRECTIONS.into_iter().enumerate() {
                    let x = (x as i32 + dx) as usize;
                    let y = (y as i32 + dy) as usize;
                    if x >= SPAN || y >= SPAN {
                        let lane = if dx == 0 { x } else { y };
                        self.bed.outgoing[edge][lane] += release;
                        continue;
                    }
                    let (to, k) = address(x, y);
                    if field.blocked[to] & (1 << k) != 0 {
                        continue;
                    }
                    let rise = self.bed.tiles[to].ground[k].elevation - tile.ground[j].elevation;
                    field.exposed[to][k] +=
                        incident(release, rise, field.wind[i], [dx, dy], radiation);
                }
            }
        }
        for (edge, contacts) in self.bed.incoming.iter().enumerate() {
            for contact in contacts {
                let (i, j) = edge_site(edge as u8, contact.lane as usize);
                if field.blocked[i] & (1 << j) != 0 {
                    continue;
                }
                let rise = self.bed.tiles[i].ground[j].elevation - contact.elevation;
                field.exposed[i][j] += incident(
                    contact.release,
                    rise,
                    field.wind[i],
                    DIRECTIONS[edge ^ 1],
                    radiation,
                );
            }
        }
    }

    fn land_embers(&mut self, field: &mut Survey) {
        let mut k = 0;
        while k < self.front.embers.len() {
            let flight = &mut self.front.embers[k];
            flight.progress += BURN_STEP / flight.life;
            if flight.progress < 1. {
                k += 1;
                continue;
            }
            let landing = self.front.embers.swap_remove(k);
            let [x, y] = landing.to;
            let i = y * GRID + x;
            // A missed ember lands where it fell. Do not search the cell
            // for a more convenient blade across an intervening firebreak.
            let j = landing_site(&landing);
            let legacy = self.exact_scar(i);
            if field.blocked[i] & (1 << j) == 0
                && field.rain[i] < 0.6
                && self.bed.tiles[i].strike(j, landing.heat, field.wet[i][j], legacy)
            {
                field.live[i] |= 1 << j;
            }
        }
    }

    fn integrate(&mut self, field: &mut Survey) {
        self.land_embers(field);
        self.transfer(field);
        for (i, tile) in self.bed.tiles.iter_mut().enumerate() {
            let mut live = field.live[i];
            let mut incoming = 0u16;
            for (j, power) in field.exposed[i].iter().enumerate() {
                if *power > 0. {
                    incoming |= 1 << j;
                }
            }
            if live | incoming == 0 {
                continue;
            }
            tile.wake(Self::projected(&self.front, self.initial[i], i));
            let sites = tile.sites.as_mut().unwrap();
            let old_mass = tile.flux.decomposed.total();
            let mut old_flame = false;
            let mut lit = false;
            live |= incoming;
            field.live[i] = 0;
            while live != 0 {
                let j = live.trailing_zeros() as usize;
                live &= live - 1;
                let s = &mut sites[j];
                old_flame |= s.feeding || s.release > 0.;
                let heat = std::mem::take(&mut field.exposed[i][j]);
                let c = Conditions {
                    dt: BURN_STEP,
                    // Multiple warm faces can dry live material. Cap their
                    // combined power so a merger never doubles the flame.
                    incoming: heat.min(1.85),
                    moisture: field.wet[i][j],
                    rain: field.rain[i],
                    rate: tile.ground[j].rate * (1. - 0.55 * local_snow(field.snow[i], s.release)),
                };
                s.advance(tile.ground[j].mass, c, &mut tile.flux);
                lit |= s.feeding;
                if s.warm() {
                    field.live[i] |= 1 << j;
                }
            }
            if lit && !old_flame {
                tile.generation = tile.generation.wrapping_add(1).max(1);
            }
            let used = (tile.flux.decomposed.total() - old_mass) / SITES as f32;
            if used > 0. {
                self.front.loft(i, used.into(), field.wind[i]);
            }
        }
        self.front.stats.fixed_steps += 1;
    }

    pub(super) fn advance_bed(
        &mut self,
        dt: f32,
        wind: [f32; 2],
        weather_at: impl Fn([f32; 2]) -> FuelWeather,
        stage: impl Fn([f32; 2]) -> f32,
    ) {
        self.bed.carry += f64::from(dt);
        let n = (self.bed.carry * 60. + 1e-7).floor() as u32;
        self.bed.carry = (self.bed.carry - n as f64 / 60.).max(0.);
        // Fifteen integrated steps make one authority quarter. Both the
        // step count and the fractional step carry survive checkpoints.
        if !self.bed.external_time {
            let quarters = (self.front.stats.fixed_steps % 15 + u64::from(n)) / 15;
            self.bed.tick = self.bed.tick.saturating_add(quarters);
        }
        self.bed.external_time = false;
        let mut field = self.prepare(dt, wind, weather_at, stage);
        self.front.stats.time += f64::from(dt);
        for face in &mut self.bed.outgoing {
            face.resize(SPAN, 0.);
            face.fill(0.);
        }
        for _ in 0..n {
            self.integrate(&mut field);
        }
        for lane in self.bed.outgoing.iter_mut().flatten() {
            *lane /= n.max(1) as f32;
        }
        for face in &mut self.bed.incoming {
            face.clear();
        }
        let season = self.bed.growth();
        self.front.stats.burning = 0;
        self.front.stats.active = 0;
        self.front.stats.embers = self.front.embers.len();
        self.awake = !self.front.embers.is_empty();
        for (i, tile) in self.bed.tiles.iter_mut().enumerate() {
            let base = self.initial[i];
            let recovery = (0.004 + 0.013 * field.rain[i]) * (1. - 0.6 * field.snow[i]);
            if tile.sites.is_some() {
                tile.recover(dt, recovery * season);
                tile.project(i, &mut self.front, base);
                self.front.stats.fuel_consumed +=
                    f64::from(tile.flux.decomposed.total()) / SITES as f64;
                if field.live[i] == 0
                    && tile
                        .sites
                        .as_ref()
                        .is_some_and(|ss| ss.iter().all(|s| !s.reached))
                {
                    tile.sites = None;
                }
            } else if self.front.char[i] > 0. || self.front.heat[i] > 0. {
                // Old six-bit saves describe an already settled stand.
                // Cooling is not a source of vapour or contact spread.
                self.front.heat[i] = (self.front.heat[i] - dt / 18.).max(0.);
                if self.front.heat[i] == 0. {
                    self.front.char[i] = (self.front.char[i] - dt * base.fuel * recovery).max(0.);
                    self.front.fuel[i] = base.fuel - self.front.char[i];
                }
            }
            self.front.stats.burning +=
                usize::from(tile.sites.is_some() && self.front.heat[i] > 0.18);
            self.front.stats.active += usize::from(self.front.heat[i] > 0.025);
            self.awake |= tile.sites.is_some()
                || tile.soak.iter().any(|&v| v > 0.)
                || self.front.char[i] > 0.
                || self.front.heat[i] > 0.
                || self.front.moisture[i] > base.moisture + 0.02;
        }
        self.encode();
    }
}
