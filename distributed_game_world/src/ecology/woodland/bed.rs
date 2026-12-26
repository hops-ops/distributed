//! Surface connections live at one metre, grouped by the existing 4 m
//! survey. Only disturbed cells allocate an evolving chemical state.
use super::*;
use crate::combustion::{hash01, Reaction};

#[derive(Clone, Copy, Debug)]
pub(super) struct Ground {
    pub elevation: f32,
    pub mass: FuelMass,
    pub rate: f32,
    pub moisture: f32,
}

pub(super) struct Tile {
    pub ground: [Ground; SITES],
    /// Residual surface water after a local flood. A single low corner
    /// cannot keep the high bank wet or ignite the instant water recedes.
    pub soak: [f32; SITES],
    pub generation: u16,
    pub sites: Option<Box<[Reaction; SITES]>>,
    pub flux: BurnFlux,
}

impl Tile {
    pub fn moisture(&self, j: usize, base: f32, current: f32) -> f32 {
        let floor = self.ground[j].moisture;
        Self::rebase(floor, base, current).max(floor + (1. - floor) * self.soak[j])
    }

    pub fn rebase(floor: f32, base: f32, current: f32) -> f32 {
        let wet = ((current - base) / (1. - base).max(0.0001)).clamp(0., 1.);
        floor + (1. - floor) * wet
    }

    pub fn drain(&mut self, decay: f32) {
        for water in &mut self.soak {
            *water *= decay;
            if *water < 0.02 {
                *water = 0.;
            }
        }
    }

    fn seed(mass: FuelMass, scar: Scar) -> Reaction {
        let mut s = Reaction::new(mass);
        s.absorb_history(mass, scar.char, scar.heat);
        s
    }

    /// Old saves provide a single fraction for the whole patch. Share that
    /// loss across its supported metres exactly once, on first activation.
    pub fn wake(&mut self, legacy: Scar) -> &mut [Reaction; SITES] {
        self.sites
            .get_or_insert_with(|| Box::new(self.ground.map(|p| Self::seed(p.mass, legacy))))
    }

    pub fn at(&self, j: usize, legacy: Scar) -> Reaction {
        self.sites
            .as_ref()
            .map_or_else(|| Self::seed(self.ground[j].mass, legacy), |s| s[j])
    }

    pub fn quench(&mut self, mask: u16) {
        for (j, wet) in self.soak.iter_mut().enumerate() {
            if mask & (1 << j) == 0 {
                continue;
            }
            *wet = 1.;
            if let Some(sites) = &mut self.sites {
                sites[j].quench(&mut self.flux);
            }
        }
    }

    pub fn strike(&mut self, j: usize, energy: f32, moisture: f32, legacy: Scar) -> bool {
        let ground = self.ground[j];
        if ground.mass.total() <= 0.005 || ground.rate <= 0. {
            return false;
        }
        let mut target = self.at(j, legacy);
        if !target.strike(ground.mass, energy, moisture, &mut self.flux) {
            return false;
        }
        let sites = self.wake(legacy);
        let active = sites.iter().any(|s| s.feeding || s.release > 0.);
        sites[j] = target;
        if !active {
            self.generation = self.generation.wrapping_add(1).max(1);
        }
        true
    }

    pub fn patch(&self, index: usize) -> Option<FirePatch> {
        let sites = self.sites.as_ref()?;
        let mut patch = FirePatch {
            index: index as u8,
            generation: self.generation,
            ..Default::default()
        };
        for (j, s) in sites.iter().enumerate() {
            let capacity = self.ground[j].mass;
            if !s.reached || capacity.total() <= 0. {
                continue;
            }
            patch.reached |= 1 << j;
            patch.quenched |= u16::from(s.quenched) << j;
            patch.sites[j] = FireSample {
                release: s.release,
                glow: s.glow,
                smoke: s.smoke,
                heat: s.heat,
                char: s.spent(capacity),
                age: s.age,
                wood: capacity.wood > 0.01,
            };
        }
        (patch.reached != 0).then_some(patch)
    }

    /// The six-bit compatibility projection uses peak gas release for
    /// flame and mass-weighted loss for the scar. Neither is temperature.
    pub fn project(&self, i: usize, front: &mut FireFront, base: FuelCell) {
        let Some(sites) = self.sites.as_ref() else {
            return;
        };
        let mut supplied = 0.;
        let mut remaining = 0.;
        let mut release = 0_f32;
        let mut smoke = 0_f32;
        for (s, p) in sites.iter().zip(self.ground.iter()) {
            supplied += p.mass.total();
            remaining += s.remaining();
            release = release.max(s.release);
            smoke = smoke.max(s.smoke);
        }
        let fuel = if supplied > 0. {
            (remaining / supplied).clamp(0., 1.)
        } else {
            0.
        };
        front.heat[i] = release;
        front.smoke[i] = smoke;
        front.fuel[i] = base.fuel * fuel;
        front.char[i] = if supplied > 0. {
            base.fuel - front.fuel[i]
        } else {
            0.
        };
    }

    pub fn recover(&mut self, seconds: f32, rate: f32) {
        let Some(sites) = &mut self.sites else { return };
        for (site, p) in sites.iter_mut().zip(&self.ground) {
            if site.reached {
                site.recover(p.mass, seconds, rate, &mut self.flux);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Bed {
    pub tiles: Vec<Tile>,
    pub tick: u64,
    pub external_time: bool,
    pub seed: u32,
    pub origin: [i32; 2],
    pub year: Option<f32>,
    pub carry: f64,
    pub publication: wire::Publication,
    pub incoming: [Vec<Contact>; 4],
    /// Mean outgoing power over the just-completed survey, never a
    /// point sample stretched across a much longer neighboring step.
    pub outgoing: [Vec<f32>; 4],
}

pub(super) fn xy(i: usize, j: usize) -> [usize; 2] {
    [i % GRID * SIDE + j % SIDE, i / GRID * SIDE + j / SIDE]
}

pub(super) fn address(x: usize, y: usize) -> (usize, usize) {
    (y / SIDE * GRID + x / SIDE, y % SIDE * SIDE + x % SIDE)
}

pub(super) fn uv(i: usize, j: usize) -> [f32; 2] {
    xy(i, j).map(|n| (n as f32 + 0.5) / SPAN as f32)
}

pub(super) fn edge_site(edge: u8, lane: usize) -> (usize, usize) {
    match edge {
        0 => address(0, lane),
        1 => address(SPAN - 1, lane),
        2 => address(lane, 0),
        _ => address(lane, SPAN - 1),
    }
}

impl Bed {
    pub fn new(seed: u32, initial: &[FuelCell]) -> Self {
        let mut bed = Self {
            seed,
            ..Self::default()
        };
        bed.tiles = initial
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mass = FuelMass {
                    cured: 0.78 * c.fuel,
                    litter: 0.22 * c.fuel,
                    ..FuelMass::default()
                };
                Tile {
                    ground: std::array::from_fn(|j| Ground {
                        mass,
                        moisture: c.moisture,
                        elevation: c.elevation as f32,
                        rate: bed.rate(i, j, c.fuel_rate),
                    }),
                    soak: [0.; SITES],
                    generation: 0,
                    sites: None,
                    flux: BurnFlux::default(),
                }
            })
            .collect();
        bed
    }

    pub fn rate(&self, i: usize, j: usize, speed: f32) -> f32 {
        let [x, y] = self.world(i, j);
        let hash =
            self.seed ^ (x as u32).wrapping_mul(0x75b9_05b3) ^ (y as u32).wrapping_mul(0x038d_4b51);
        // A long undulation and local variation, both fixed in signed
        // world space, stop the trailing edge tracing the survey grid.
        let tuft = (x as f64 * 0.53 + y as f64 * 0.74).sin() as f32;
        speed * 0.365 * (0.84 + 0.32 * hash01(hash) as f32 + 0.11 * tuft)
    }

    fn world(&self, i: usize, j: usize) -> [i64; 2] {
        let [x, y] = xy(i, j);
        [
            i64::from(self.origin[0]) + x as i64 - SPAN as i64 / 2,
            i64::from(self.origin[1]) + y as i64 - SPAN as i64 / 2,
        ]
    }

    pub fn growth(&self) -> f32 {
        self.year.map_or(1., |year| {
            // Sustained warm-season growth, very little in winter.
            (0.65 + 0.52 * (year * std::f32::consts::TAU).sin()).clamp(0.13, 1.)
        })
    }

    pub fn publish(&mut self) {
        self.publication.update(
            self.tick,
            self.tiles
                .iter()
                .enumerate()
                .filter_map(|(i, tile)| tile.patch(i)),
        );
    }
}

impl Woodland {
    /// Use the shared room survey. Origin is the signed world position of
    /// the room centre in metres. Seasonal changes redistribute standing
    /// vegetation, never replacing consumed material with a new full stand.
    pub fn set_landscape(
        &mut self,
        origin: [i32; 2],
        seed: u32,
        year: f32,
        survey: impl Fn(usize) -> FuelBed,
    ) {
        self.bed.origin = origin;
        self.bed.seed = seed;
        self.bed.year = Some(year);
        for i in 0..CELLS {
            let FuelBed {
                elevation: height,
                mass,
                moisture,
            } = survey(i);
            let ground = std::array::from_fn(|j| {
                let valid =
                    height[j].is_finite() && mass[j].valid() && self.initial[i].fuel > 0.005;
                Ground {
                    elevation: height[j],
                    moisture: if moisture[j].is_finite() {
                        moisture[j].clamp(0., 1.)
                    } else {
                        1.
                    },
                    mass: if valid { mass[j] } else { FuelMass::default() },
                    rate: self.bed.rate(i, j, self.initial[i].fuel_rate),
                }
            });
            let tile = &mut self.bed.tiles[i];
            if let Some(sites) = tile.sites.as_mut() {
                for (j, s) in sites.iter_mut().enumerate() {
                    let new = ground[j].mass;
                    if new.total() <= 0.005 || (!s.reached && !s.warm()) {
                        *s = Reaction::new(new);
                        continue;
                    }
                    // Transfer only the surviving share of leaves that
                    // cured, then allow dormant stems to fall into litter.
                    // A change of season never replaces consumed material.
                    let old = tile.ground[j].mass;
                    let drying = (old.green - new.green).max(0.);
                    let cured = s.stock.green * (drying / old.green.max(0.0001)).min(1.);
                    s.stock.green -= cured;
                    s.stock.cured += cured;
                    let fallen = (new.litter - old.litter).max(0.);
                    let drop = s.stock.cured * (fallen / (old.cured + drying).max(0.0001)).min(1.);
                    s.stock.cured -= drop;
                    s.stock.litter += drop;
                }
            }
            tile.ground = ground;
        }
    }

    /// Pass the current authority quarter-second, even for an immediate
    /// action between two integrations. Local replays can omit this call.
    pub fn set_tick(&mut self, tick: u64) {
        self.bed.tick = tick;
        self.bed.external_time = true;
    }

    pub fn fireline(&self) -> &str {
        &self.bed.publication.stamp
    }

    pub fn fire_patches(&self) -> &[FireRow] {
        &self.bed.publication.rows
    }

    pub fn flux(&self, index: usize) -> Option<BurnFlux> {
        self.bed.tiles.get(index).map(|tile| tile.flux)
    }

    pub(super) fn address(&self, [x, y]: [f32; 2]) -> Option<(usize, usize)> {
        let index = self.front.cell_at(x.into(), y.into())?;
        let size = self.front.config.cell_size;
        let axis = |p: f32| {
            ((f64::from(p) / size + GRID as f64 * 0.5).fract() * SIDE as f64)
                .floor()
                .clamp(0., (SIDE - 1) as f64) as usize
        };
        Some((index, axis(x) + SIDE * axis(y)))
    }

    /// Same quantization as the observer, without decoding a wire row
    /// for every fruit or sowing query.
    pub fn site_scar(&self, point: [f32; 2]) -> Scar {
        let Some((i, j)) = self.address(point) else {
            return Scar::default();
        };
        let tile = &self.bed.tiles[i];
        if let Some(sites) = &tile.sites {
            if sites.iter().any(|s| s.reached) {
                let grade = |v: f32| (v * 63.).round() / 63.;
                return Scar {
                    heat: grade(sites[j].release),
                    char: grade(sites[j].spent(tile.ground[j].mass)),
                };
            }
        }
        self.visible
            .as_bytes()
            .get(i)
            .map_or_else(Scar::default, |&b| Scar::decode(b))
    }

    /// Only a patch actually burning gas can loft a brand. A restored
    /// warm symbol or preheated neighbour is never an ignition source.
    pub fn has_flame(&self, i: usize) -> bool {
        self.bed
            .tiles
            .get(i)
            .and_then(|t| t.sites.as_ref())
            .is_some_and(|sites| sites.iter().any(|s| s.release > 0.))
    }

    /// A burning source or an airborne ember can still spread into new fuel.
    /// Consult the reaction state directly. A douse can arrive between two
    /// surveys, and a cold scar can remain visible for a whole season.
    pub fn has_live_fire(&self) -> bool {
        !self.front.embers.is_empty() || (0..CELLS).any(|i| self.has_flame(i))
    }

    /// The precise hazard query. Pre-heating and dark oxidizing char have
    /// no invisible contact damage. Flight and feet height are tested by
    /// the caller on the same ground samples.
    pub fn release_at(&self, point: [f32; 2]) -> f32 {
        self.address(point)
            .and_then(|(i, j)| self.bed.tiles[i].sites.as_ref().map(|s| s[j].release))
            .unwrap_or_default()
    }

    /// West/east edges are ordered by northing, south/north by easting.
    pub fn face(&self, edge: u8) -> Vec<Contact> {
        if edge > 3 || !self.awake {
            return Vec::new();
        }
        (0..SPAN)
            .filter_map(|lane| {
                let (i, j) = edge_site(edge, lane);
                let tile = &self.bed.tiles[i];
                let s = &tile.sites.as_ref()?[j];
                let release = *self.bed.outgoing[edge as usize].get(lane)?;
                (release > 0.025 && !s.quenched && s.age > 0.).then_some(Contact {
                    lane: lane as u8,
                    generation: tile.generation,
                    age: s.age,
                    release,
                    elevation: tile.ground[j].elevation,
                })
            })
            .collect()
    }

    /// Replace (never accumulate) the next survey's incoming face. The
    /// sender owns its fuel, the receiver owns heating and ignition here.
    pub fn receive_face(&mut self, edge: u8, sources: &[Contact]) {
        let Some(pending) = self.bed.incoming.get_mut(edge as usize) else {
            return;
        };
        pending.clear();
        let mut mask = 0u64;
        for &s in sources.iter().take(SPAN) {
            if s.lane as usize >= SPAN
                || mask & (1 << s.lane) != 0
                || !s.elevation.is_finite()
                || !s.age.is_finite()
                || s.age < 0.
                || !(0.025..=1.).contains(&s.release)
            {
                continue;
            }
            pending.push(s);
            mask |= 1 << s.lane;
        }
        self.awake |= !pending.is_empty();
    }
}
