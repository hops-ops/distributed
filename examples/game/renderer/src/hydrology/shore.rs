//! The shoreline simulation outlives an individual meshed room. Pin every
//! resident room until focus changes, then recover old tiles by exact key.
//! Only the GPU copy is quantized. Drainage and ice integrate in f32.
use super::{phase, shore_field, PitRoomContext, RoomTerrain, HALF, ROOM_SIZE};
use distributed_game_world::ecology::WaterField;
use distributed_game_world::water::{
    interaction::Impacts,
    shore::{FoamControls, ShoreForcing, ShoreTile},
    spectral::SeaState,
};
use game_sim::mobpit::{
    drainage::BASIN,
    earth::{DryCuts, Pools, BEDROCK},
    living::{self, CurrentSite, IceSite},
};
use std::{collections::HashSet, ops::Range};

const SHORE_SIZE: usize = 40;
const SHORE_SLOTS: usize = 49;
// A signed rise for each corner of each resident room follows the phase
// table. The shader interpolates the exact same four values as the host.
const INDEX: usize = 32 * 32;
const WEATHER: usize = INDEX;
const ROOM_HEADERS: usize = WEATHER + 8;
// Current nodes include all four edges. Adjacent rooms sample exactly the
// same logical location there, even across the signed world/phase wrap.
const CURRENT_SIZE: usize = 9;
const CURRENT_NODES: usize = CURRENT_SIZE * CURRENT_SIZE;
const ROOM_HEADER: usize = 8 + CURRENT_NODES;
const SHORE_LOOKUP: usize = ROOM_HEADERS + SHORE_SLOTS * ROOM_HEADER;
const SHORE_CELLS: usize = SHORE_SIZE * SHORE_SIZE;
const _: () = assert!(SHORE_SLOTS < 64);
pub(crate) const PHASE_PERIOD: f32 = 32. * ROOM_SIZE;
const SHORE_STEP: f32 = 0.1;
const ICE_BAND: f32 = 0.25;

/// Both smoothstep derivatives are bounded by 1.5. The freezing cover
/// responds to the line over 0.152 and to at most 0.146 scour over the
/// 0.26 m seasonal stage. These conservative slopes also cover clamping.
fn ice_change(old_line: f32, line: f32, old: WaterField, field: WaterField) -> f32 {
    let stage = old
        .0
        .into_iter()
        .zip(field.0)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f32::max);
    38. * (line - old_line).abs() + 2.2 * stage
}

fn cell_bit(i: usize) -> u64 {
    1u64 << ((i % SHORE_SIZE) / 5 + 8 * ((i / SHORE_SIZE) / 5))
}
fn sample_at(i: usize) -> [f32; 2] {
    [i % SHORE_SIZE, i / SHORE_SIZE].map(|v| (v as f32 + 0.5) - HALF)
}
fn sample_uv(i: usize) -> [f32; 2] {
    [i % SHORE_SIZE, i / SHORE_SIZE].map(|v| (v as f32 + 0.5) / SHORE_SIZE as f32)
}

fn current_at(i: usize) -> [f32; 2] {
    [i % CURRENT_SIZE, i / CURRENT_SIZE]
        .map(|v| v as f32 * ROOM_SIZE / (CURRENT_SIZE - 1) as f32 - HALF)
}

fn pack_current(velocity: [f32; 2]) -> [u8; 4] {
    let [x, y] = velocity.map(|v| ((v / 3.).clamp(-1., 1.) * 32767.).round() as i16);
    let [a, b] = x.to_le_bytes();
    let [c, d] = y.to_le_bytes();
    [a, b, c, d]
}

/// A live or intentionally previewed moving band in the same signed game
/// XY metre frame as the catchment. Static manual weather has no band.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShoreWeather {
    pub front: [f64; 2],
    pub heading: [f64; 2],
    pub width: f32,
    pub peak: f32,
    pub live_temperature: bool,
}
impl ShoreWeather {
    fn header(self) -> [f32; 8] {
        [
            (self.front[0] + 20.).rem_euclid(f64::from(PHASE_PERIOD)) as f32,
            (self.front[1] + 20.).rem_euclid(f64::from(PHASE_PERIOD)) as f32,
            self.heading[0] as f32,
            self.heading[1] as f32,
            self.width,
            self.peak,
            if self.live_temperature { 1. } else { 0. },
            0.,
        ]
    }
    fn grid(self, ctx: &PitRoomContext) -> [f32; 9] {
        let sample = if self.live_temperature {
            distributed_game_world::ecology::live_rain_at
        } else {
            distributed_game_world::ecology::rain_at
        };
        std::array::from_fn(|i| {
            let local = [i % 3, i / 3].map(|v| v as f32 * HALF - HALF);
            sample(
                self.peak,
                self.front,
                self.heading,
                self.width,
                living::world(ctx, local),
            )
        })
    }
}
fn rain_grid(grid: &[f32; 9], uv: [f32; 2]) -> f32 {
    let [x, y] = uv.map(|v| v * 2.);
    let ix = (x.floor() as usize).min(1);
    let iy = (y.floor() as usize).min(1);
    let [u, v] = [x - ix as f32, y - iy as f32];
    let q = iy * 3 + ix;
    (grid[q] * (1. - u) + grid[q + 1] * u) * (1. - v)
        + (grid[q + 3] * (1. - u) + grid[q + 4] * u) * v
}

struct RoomShore {
    ctx: PitRoomContext,
    touched: u64,
    resident: bool,
    last_step: Option<f32>,
    observed: Option<f64>,
    air_snowline: f32,
    air_altitudes: [f32; 4],
    tile: ShoreTile,
    phases: Vec<[f32; 2]>,
    current: Vec<f32>,
    current_sites: Box<[CurrentSite; CURRENT_NODES]>,
    current_epoch: u64,
    level: WaterField,
    broken: u64,
    support: Vec<u8>,
    thermal: Vec<u8>,
    local_ice: Vec<Option<u8>>,
    pool_sample: Pools,
    ice_sites: Vec<IceSite>,
    coldest: IceSite,
    ice_reference: (f32, WaterField),
    ice_band: Vec<(u16, f32)>,
    ice_checked: usize,
    epoch: u64,
    stagger: f32,
}

impl RoomShore {
    /// Local pool heads are sampled only after a water observation or on
    /// the authority's quarter-second weather cadence. Natural rooms keep
    /// the existing sparse regional ice update and allocate no local grid.
    fn update_pool_ice(&mut self, dry: &DryCuts, line: f32, quarter_changed: bool) -> u64 {
        let pools = dry.pools();
        if pools.is_empty() {
            if self.local_ice.is_empty() {
                return 0;
            }
            self.local_ice.clear();
            self.pool_sample = Pools::default();
            return u64::MAX;
        }
        if !quarter_changed && self.pool_sample.same_observation(pools) {
            return 0;
        }
        self.pool_sample = pools.clone();
        self.local_ice.resize(SHORE_CELLS, None);
        let mut changed = 0;
        for (i, value) in self.local_ice.iter_mut().enumerate() {
            let cover = dry.local_level(sample_at(i)).map(|level| {
                if level < BEDROCK {
                    0
                } else {
                    self.ice_sites[i].cover(line, level)
                }
            });
            if *value != cover {
                *value = cover;
                changed |= cell_bit(i);
            }
        }
        changed
    }

    fn ice_byte(&self, i: usize) -> u8 {
        if self.broken & cell_bit(i) != 0 {
            0
        } else {
            self.local_ice
                .get(i)
                .copied()
                .flatten()
                .unwrap_or_else(|| self.support[i].max(self.thermal[i]))
        }
    }

    /// Rebuild the visual cover on its staggered cadence. Between those
    /// surveys check only the sites close enough to cross the shared solid
    /// threshold. The checked prefix never shrinks until the next rebuild,
    /// so a site that thawed and then refroze is still reconsidered.
    /// Return affected cells in the same 8×8 mask used by cracked ice.
    fn update_ice(&mut self, line: f32, field: WaterField, full: bool) -> u64 {
        let bound = ice_change(self.ice_reference.0, line, self.ice_reference.1, field);
        if full || bound >= ICE_BAND || !bound.is_finite() {
            self.ice_reference = (line, field);
            self.ice_band.clear();
            self.ice_checked = 0;
            if self.coldest.cold(line) < 0.17 {
                self.support.fill(0);
            } else {
                for (i, (&site, support)) in
                    self.ice_sites.iter().zip(&mut self.support).enumerate()
                {
                    let cover = site.fraction(line, field.at(sample_uv(i)));
                    *support = (cover * 255.).round() as u8;
                    let margin = (cover - living::SOLID_COVER).abs();
                    if margin <= ICE_BAND {
                        self.ice_band.push((i as u16, margin));
                    }
                }
                self.ice_band.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
            }
            return u64::MAX;
        }
        self.ice_checked = self.ice_checked.max(
            self.ice_band
                .partition_point(|&(_, limit)| limit <= bound + 1e-5),
        );
        let mut changed = 0;
        for &(i, _) in &self.ice_band[..self.ice_checked] {
            let i = usize::from(i);
            let cover = self.ice_sites[i].cover(line, field.at(sample_uv(i)));
            if self.support[i] != cover {
                self.support[i] = cover;
                changed |= cell_bit(i);
            }
        }
        changed
    }
}

/// The exact quantized shoreline inputs used by the drawn water surface.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct VisualShore {
    pub level: Option<f32>,
    pub held: f32,
    pub ice: f32,
    pub rain: f32,
    pub flow: f32,
}

/// The header spans the phase lookup, weather and a small velocity grid
/// per room. Each tile after it holds 6,400 bytes of independent history.
/// Staggered ticks normally touch just one or two tiles per frame.
#[derive(Default)]
pub(crate) struct Uploads {
    header: Option<Range<usize>>,
    tiles: u64,
}

impl Uploads {
    fn header(&mut self, word: usize, count: usize) {
        let start = 4 * word;
        let end = 4 * (word + count);
        let span = self.header.get_or_insert(start..end);
        span.start = span.start.min(start);
        span.end = span.end.max(end);
    }

    fn tile(&mut self, slot: usize) {
        self.tiles |= 1 << slot;
    }

    pub fn ranges(self) -> impl Iterator<Item = Range<usize>> {
        let mut tiles = self.tiles;
        // Coalesce adjacent slots, including the full initial window.
        self.header.into_iter().chain(std::iter::from_fn(move || {
            if tiles == 0 {
                return None;
            }
            let first = tiles.trailing_zeros();
            let end = first + (tiles >> first).trailing_ones();
            tiles &= u64::MAX << end;
            let offset = |i: u32| 4 * (SHORE_LOOKUP + i as usize * SHORE_CELLS);
            Some(offset(first)..offset(end))
        }))
    }
}

pub(crate) struct ShoreAtlas {
    rooms: Vec<Option<RoomShore>>,
    clock: u64,
    pub(crate) bytes: Vec<u8>,
    dirty: Uploads,
    weather: Option<ShoreWeather>,
}

impl ShoreAtlas {
    pub(crate) fn new() -> Self {
        Self {
            rooms: (0..SHORE_SLOTS).map(|_| None).collect(),
            clock: 0,
            bytes: vec![0; 4 * (SHORE_LOOKUP + SHORE_SLOTS * SHORE_CELLS)],
            // A world change reuses the GPU allocation. Clear all old
            // phase addresses before any of the new rooms are sampled.
            dirty: Uploads {
                header: Some(0..4 * SHORE_LOOKUP),
                tiles: 0,
            },
            weather: None,
        }
    }
    fn key(ctx: &PitRoomContext) -> usize {
        ctx.y.rem_euclid(32) as usize * 32 + ctx.x.rem_euclid(32) as usize
    }
    // Full 5×5 residency is smaller than the 49-slot history. A room
    // in the centre of a loop can stay in view without ever remeshing.
    pub(crate) fn retain_residents(&mut self, wanted: &HashSet<(i32, i32)>) {
        self.clock += 1;
        for room in self.rooms.iter_mut().flatten() {
            room.resident = wanted.contains(&(room.ctx.x, room.ctx.y));
            if room.resident {
                room.touched = self.clock;
            }
        }
    }

    #[cfg(test)]
    fn occupied_bytes(&self) -> &[u8] {
        // Registration fills the first empty slot and evictions replace
        // in place. No data beyond the occupied prefix needs uploading.
        let n = self.rooms.iter().take_while(|room| room.is_some()).count();
        &self.bytes[..4 * (SHORE_LOOKUP + n * SHORE_CELLS)]
    }

    /// Sample the packed atlas at the same phase, including interpolation
    /// across signed room edges, as `water/shore.wgsl`.
    pub(crate) fn visual_sample(&self, point: [f32; 2]) -> VisualShore {
        let word = |index: usize| {
            u32::from_le_bytes(self.bytes[4 * index..4 * index + 4].try_into().unwrap())
        };
        let float = |index| f32::from_bits(word(index));
        let slot = |[x, y]: [i32; 2]| {
            let index = y.rem_euclid(32) as usize * 32 + x.rem_euclid(32) as usize;
            word(index)
                .checked_sub(1)
                .map(|n| n as usize)
                .filter(|&n| n < SHORE_SLOTS)
        };
        let uv = point.map(|v| v / ROOM_SIZE);
        let room = uv.map(|v| v.floor() as i32);
        let f = uv.map(|v| v - v.floor());
        let quad = |n: usize, offset: usize| {
            WaterField(std::array::from_fn(|i| {
                float(ROOM_HEADERS + n * ROOM_HEADER + offset + i)
            }))
            .at(f)
        };
        let owner = slot(room);
        let level = owner.map(|n| BASIN.level() + quad(n, 0));
        let p = point.map(|v| v - 0.5);
        let base = p.map(|v| v.floor() as i32);
        let fraction = p.map(|v| v - v.floor());
        let sample = |[x, y]: [i32; 2]| {
            let [x, y] = [x, y].map(|v| v.rem_euclid((SHORE_SIZE * 32) as i32) as usize);
            let Some(n) = slot([(x / SHORE_SIZE) as i32, (y / SHORE_SIZE) as i32]) else {
                return [0.; 3];
            };
            let cell = (y % SHORE_SIZE) * SHORE_SIZE + x % SHORE_SIZE;
            let offset = (SHORE_LOOKUP + n * SHORE_CELLS + cell) * 4;
            let flow = self.rooms[n].as_ref().map_or(0., |r| r.current[cell]);
            [
                f32::from(self.bytes[offset + 2]) * 0.125 / 255.,
                f32::from(self.bytes[offset + 3]) / 255.,
                flow,
            ]
        };
        let samples = [
            sample(base),
            sample([base[0] + 1, base[1]]),
            sample([base[0], base[1] + 1]),
            sample([base[0] + 1, base[1] + 1]),
        ];
        let [held, ice, flow] =
            std::array::from_fn(|i| WaterField(samples.map(|s| s[i])).at(fraction));
        let width = float(WEATHER + 4);
        let peak = float(WEATHER + 5);
        let rain = if width <= 0. {
            peak
        } else {
            let front = [float(WEATHER), float(WEATHER + 1)];
            let heading = [float(WEATHER + 2), float(WEATHER + 3)];
            let delta: [f32; 2] = std::array::from_fn(|i| {
                let d = point[i] - front[i];
                d - PHASE_PERIOD * (d / PHASE_PERIOD).round()
            });
            let mut across = delta[0] * heading[0] + delta[1] * heading[1];
            let mut along = -delta[0] * heading[1] + delta[1] * heading[0];
            if float(WEATHER + 6) > 0.5 {
                let spacing = distributed_game_world::ecology::SPACING as f32;
                let lane = distributed_game_world::ecology::LANE as f32;
                across -= spacing * (across / spacing + 0.5).floor();
                along -= lane * (along / lane + 0.5).floor();
            }
            let across = across / width.max(1.);
            let along = along.abs();
            let u = ((across.abs() - 0.16) / 0.84).clamp(0., 1.);
            let rain = peak
                * (1. - u * u * (3. - 2. * u))
                * (0.62 + 0.38 * (along * 0.107 + across * 1.6).cos());
            if float(WEATHER + 6) > 0.5 {
                rain * (1. - owner.map_or(0., |n| quad(n, 4)))
            } else {
                rain
            }
        };
        VisualShore {
            level,
            held,
            ice,
            rain,
            flow,
        }
    }

    pub(crate) fn recut(&mut self, ctx: &PitRoomContext, terrain: &RoomTerrain) {
        let Some(room) = self.rooms.iter_mut().flatten().find(|r| r.ctx == *ctx) else {
            return;
        };
        // Keep the atlas slot, cracks, weather, phase and signed currents.
        // Only a bed survey and a fresh shore step are needed.
        let bed: Vec<_> = (0..SHORE_CELLS)
            .map(|i| {
                let [x, y] = sample_at(i);
                -super::water_depth(terrain.surface(x, y).map_or(3., |p| p.0))
            })
            .collect();
        room.tile.set_ground(&bed, SHORE_SIZE);
        room.last_step = None;
        // A freshly surveyed bed is in use, even if its room has not
        // crossed the visibility boundary since the ground changed.
        self.clock += 1;
        room.touched = self.clock;
    }

    pub(crate) fn register(&mut self, ctx: &PitRoomContext, terrain: &RoomTerrain) {
        self.clock += 1;
        if let Some(room) = self
            .rooms
            .iter_mut()
            .flatten()
            .find(|room| room.ctx == *ctx)
        {
            room.touched = self.clock;
            room.resident = true;
            return;
        }
        // A far warp can alias the bounded phase lattice; replace that room.
        let key = Self::key(ctx);
        let slot = self
            .rooms
            .iter()
            .position(|s| s.as_ref().is_some_and(|r| Self::key(&r.ctx) == key))
            .or_else(|| self.rooms.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                self.rooms
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, r)| r.as_ref().map(|r| (r.resident, r.touched)))
                    .unwrap()
                    .0
            });
        if let Some(old) = &self.rooms[slot] {
            let i = Self::key(&old.ctx) * 4;
            self.bytes[i..i + 4].fill(0);
        }
        self.bytes[4 * key..4 * key + 4].copy_from_slice(&(slot as u32 + 1).to_le_bytes());
        let header = ROOM_HEADERS + slot * ROOM_HEADER;
        self.bytes[4 * header..4 * (header + ROOM_HEADER)].fill(0);
        let start = 4 * (SHORE_LOOKUP + slot * SHORE_CELLS);
        self.bytes[start..start + 4 * SHORE_CELLS].fill(0);
        let (bed, current) = shore_field(ctx, terrain, SHORE_SIZE);
        let tile = ShoreTile::new(
            &bed,
            &current,
            SHORE_SIZE,
            ctx.seed ^ (ctx.x as u32).rotate_left(11) ^ ctx.y as u32,
        );
        let phases = (0..SHORE_CELLS)
            .map(|i| {
                let x = (i % SHORE_SIZE) as f32 + 0.5;
                let y = (i / SHORE_SIZE) as f32 + 0.5;
                phase(
                    ctx,
                    x * ROOM_SIZE / SHORE_SIZE as f32 - HALF,
                    y * ROOM_SIZE / SHORE_SIZE as f32 - HALF,
                )
                .map(|p| p * ROOM_SIZE)
            })
            .collect();
        let ice_sites: Vec<_> = (0..SHORE_CELLS)
            .map(|i| IceSite::new(ctx, sample_at(i)))
            .collect();
        let coldest = *ice_sites
            .iter()
            .max_by(|a, b| a.altitude.total_cmp(&b.altitude))
            .expect("shore survey");
        self.rooms[slot] = Some(RoomShore {
            ctx: *ctx,
            touched: self.clock,
            resident: true,
            last_step: None,
            observed: None,
            air_snowline: 0.564,
            air_altitudes: std::array::from_fn(|i| {
                let local = [i & 1, i >> 1].map(|v| v as f32 * ROOM_SIZE - HALF);
                living::altitude(ctx.seed, living::world(ctx, local))
            }),
            tile,
            phases,
            current,
            current_sites: Box::new(std::array::from_fn(|i| {
                CurrentSite::new(ctx, current_at(i))
            })),
            current_epoch: u64::MAX,
            level: WaterField([0.; 4]),
            broken: 0,
            support: vec![0; SHORE_CELLS],
            thermal: vec![0; SHORE_CELLS],
            local_ice: Vec::new(),
            pool_sample: Pools::default(),
            ice_sites,
            coldest,
            ice_reference: (f32::NAN, WaterField([0.; 4])),
            ice_band: Vec::new(),
            ice_checked: 0,
            epoch: u64::MAX,
            stagger: game_sim::grid::unit(distributed_game_world::variation(
                ctx.seed ^ (ctx.x as u32).rotate_left(7) ^ (ctx.y as u32).rotate_left(19),
            )),
        });
        self.dirty.header(0, header + ROOM_HEADER);
        self.dirty.tile(slot);
    }
    pub(crate) fn set_weather(&mut self, weather: Option<ShoreWeather>) {
        self.weather = weather;
    }
    pub(crate) fn observe(
        &mut self,
        ctx: &PitRoomContext,
        field: WaterField,
        cracks: u64,
        seconds: f64,
        dry: &DryCuts,
    ) {
        let key = Self::key(ctx);
        let index = 4 * key;
        let number = u32::from_le_bytes(self.bytes[index..index + 4].try_into().unwrap());
        let Some(slot) = number.checked_sub(1).map(|i| i as usize) else {
            return;
        };
        let Some(room) = self.rooms[slot].as_mut().filter(|r| r.ctx == *ctx) else {
            return;
        };
        let mut changed = room.broken ^ cracks;
        room.broken = cracks;
        let level = WaterField(field.0.map(|l| l - BASIN.level()));
        let history = room
            .observed
            .replace(seconds)
            .is_none_or(|last| (seconds - last).abs() > 24.)
            && room.tile.has_exposed_bank();
        if history {
            let prior = [6., 18.].map(|age| {
                WaterField(
                    living::water_field(ctx, seconds - age)
                        .0
                        .map(|l| l - BASIN.level()),
                )
            });
            room.tile.seed_history(|i| {
                let uv = sample_uv(i);
                [level.at(uv), prior[0].at(uv), prior[1].at(uv)]
            });
        }
        if room.level != level {
            room.level = level;
            for (i, value) in room.level.0.iter().enumerate() {
                let offset = 4 * (ROOM_HEADERS + slot * ROOM_HEADER + i);
                self.bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
            self.dirty.header(ROOM_HEADERS + slot * ROOM_HEADER, 4);
        }
        let current_epoch = (seconds * 4.).floor() as u64;
        let quarter_changed = room.current_epoch != current_epoch;
        let survey_time = current_epoch as f64 * 0.25;
        if quarter_changed {
            room.current_epoch = current_epoch;
            let start = 4 * (ROOM_HEADERS + slot * ROOM_HEADER + 8);
            for (i, site) in room.current_sites.iter().enumerate() {
                let velocity = site.velocity(ctx, field, survey_time, current_at(i));
                self.bytes[start + i * 4..start + i * 4 + 4]
                    .copy_from_slice(&pack_current(velocity));
            }
            room.air_snowline = living::snowline_height(ctx.seed, survey_time);
            for (i, &altitude) in room.air_altitudes.iter().enumerate() {
                let cold = living::cold_at_altitude(ctx.seed, altitude, survey_time);
                let offset = 4 * (ROOM_HEADERS + slot * ROOM_HEADER + 4 + i);
                self.bytes[offset..offset + 4].copy_from_slice(&cold.to_le_bytes());
            }
            self.dirty
                .header(ROOM_HEADERS + slot * ROOM_HEADER + 4, ROOM_HEADER - 4);
        }
        // The initial sample is immediate. Thereafter each room gets a
        // deterministic phase within the same four-second weather cadence.
        let epoch = ((seconds + f64::from(room.stagger) * 4.) / 4.) as u64;
        let refreshed = room.epoch != epoch;
        if refreshed {
            room.epoch = epoch;
        }
        let line = living::ice_line(ctx.seed, survey_time);
        if refreshed || quarter_changed {
            changed |= room.update_ice(line, field, refreshed);
        }
        changed |= room.update_pool_ice(dry, line, quarter_changed);
        if history {
            for (i, sample) in room.tile.samples().enumerate() {
                let start = 4 * (SHORE_LOOKUP + slot * SHORE_CELLS + i);
                let mut packed = pack(sample);
                packed[3] = room.ice_byte(i);
                self.bytes[start..start + 4].copy_from_slice(&packed);
            }
            self.dirty.tile(slot);
        } else if changed != 0 {
            // Open leads update the GPU's alpha immediately, independent
            // of the slower shore simulation. Thermal ice is retained in
            // a separate byte so thaw/crack changes can also restore it.
            let start = 4 * (SHORE_LOOKUP + slot * SHORE_CELLS);
            for i in 0..SHORE_CELLS {
                if changed & cell_bit(i) != 0 {
                    self.bytes[start + i * 4 + 3] = room.ice_byte(i);
                }
            }
            self.dirty.tile(slot);
        }
    }

    pub(crate) fn advance(
        &mut self,
        _dt: f32,
        time: f32,
        state: SeaState,
        controls: FoamControls,
        impacts: &Impacts,
    ) -> Uploads {
        // Resident rooms each target 10 Hz, but with independent phase
        // offsets. An ordinary 60 Hz frame advances approximately one
        // sixth of the resident shore tiles, instead of all 25 in a burst.
        let mut dirty = std::mem::take(&mut self.dirty);
        let header = self.weather.map_or(
            [0., 0., 0., 0., 0., state.rain, 0., 0.],
            ShoreWeather::header,
        );
        for (i, value) in header.iter().enumerate() {
            let offset = 4 * (WEATHER + i);
            let value = value.to_le_bytes();
            if self.bytes[offset..offset + 4] != value {
                self.bytes[offset..offset + 4].copy_from_slice(&value);
                dirty.header(WEATHER + i, 1);
            }
        }
        for (slot, room) in self.rooms.iter_mut().enumerate() {
            let Some(room) = room else {
                continue;
            };
            let interval = if room.resident { SHORE_STEP } else { 0.8 };
            let (steps, end) = match room.last_step {
                None => (1, time - interval * room.stagger),
                Some(last) => {
                    let due = ((time - last + 1e-5) / interval).floor() as usize;
                    if due == 0 {
                        continue;
                    }
                    (due.min(2), last + due as f32 * interval)
                }
            };
            dirty.tile(slot);
            // Nine front samples per room/tick capture the lateral cells
            // without a transcendental rain evaluation for all 1600 sites.
            let rain = self.weather.map(|weather| weather.grid(&room.ctx));
            let local_temperature = self.weather.is_some_and(|weather| weather.live_temperature);
            for step in 0..steps {
                let t = end - (steps - 1 - step) as f32 * interval;
                let delta = room
                    .last_step
                    .replace(t)
                    .map_or(SHORE_STEP, |last| (t - last).clamp(0., 1.));
                if delta <= 0. {
                    continue;
                }
                let has_contact = room.resident
                    && impacts
                        .events()
                        .iter()
                        .any(|e| t >= e.born && t - e.born < 0.12);
                room.tile.advance(delta, controls, |i| {
                    let [x, z] = room.phases[i];
                    // A grouped incoming bore and its weaker backwash, with
                    // river-flow advection across the surveyed shore.
                    let k = std::f32::consts::TAU / PHASE_PERIOD;
                    let group = 0.58 + 0.42 * ((35. * x + 21. * z) * k - t * 0.68).cos();
                    let runup = ((134. * x + 80. * z) * k - t * 2.12).sin() * group;
                    let uv = sample_uv(i);
                    let frost = if local_temperature {
                        room.ice_sites[i].cold(room.air_snowline)
                    } else {
                        state.frost
                    };
                    let liquid_rain = rain.as_ref().map_or(state.rain, |grid| {
                        rain_grid(grid, uv) * if local_temperature { 1. - frost } else { 1. }
                    });
                    let tide =
                        0.016 * (t * 0.19 + (4. * x + 3. * z) * k).sin() + liquid_rain * 0.021;
                    let level = room.level.at(uv)
                        + tide
                        + runup * (0.038 + 0.044 * state.wind) * (1. - room.current[i] * 0.41);
                    ShoreForcing {
                        level,
                        foam: state.foam * (0.48 + 0.52 * runup.abs()),
                        wind: state.wind,
                        rain: liquid_rain,
                        frost,
                        impact: if has_contact {
                            impacts.local_force([x, z], t, PHASE_PERIOD)
                        } else {
                            0.
                        },
                    }
                });
            }
            for (i, mut sample) in room.tile.samples().enumerate() {
                room.thermal[i] = (sample[3].min(0.28) * 255. + 0.5) as u8;
                sample[3] = 0.;
                let start = 4 * (SHORE_LOOKUP + slot * SHORE_CELLS + i);
                let mut packed = pack(sample);
                packed[3] = room.ice_byte(i);
                self.bytes[start..start + 4].copy_from_slice(&packed);
            }
        }
        dirty
    }
}

// Matches unpack4x8unorm in render/water/shore.wgsl. A 125 mm range
// includes the largest wind setup and resolves retained water to 0.49 mm.
fn pack([film, foam, held, ice]: [f32; 4]) -> [u8; 4] {
    [film, foam, held * 8., ice].map(|v| (v * 255. + 0.5) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{terrain, DEFAULT_SEED};
    #[test]
    fn a_blast_resurveys_the_bed_in_place_without_resetting_the_local_stage_or_cracks() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 5,
            y: 4,
        };
        let mut atlas = ShoreAtlas::new();
        let mut ground = terrain(&ctx);
        atlas.register(&ctx, &ground);
        let field = WaterField([BASIN.level() + 0.05; 4]);
        atlas.observe(&ctx, field, 0x1234, 130., &DryCuts::default());
        let header = atlas.bytes[..4 * SHORE_LOOKUP].to_vec();
        let current = atlas.rooms[0].as_ref().unwrap().current.clone();
        ground.heights.fill(-1.);
        atlas.recut(&ctx, &ground);
        let tile = atlas.rooms[0].as_ref().unwrap();
        assert_eq!(tile.observed, Some(130.));
        assert_eq!(tile.broken, 0x1234);
        assert_eq!(current, tile.current);
        assert_eq!(header, atlas.bytes[..4 * SHORE_LOOKUP]);
        assert!(!tile.tile.has_exposed_bank());
    }

    #[test]
    fn visual_shore_samples_uploaded_headers_and_signed_seam() {
        let mut atlas = ShoreAtlas::new();
        // Two adjacent signed rooms, meeting at phase 0 / 32. The water
        // stage is continuous and the shore histories interpolate halfway.
        for (key, slot, level, held, ice) in [
            (31, 0, [-0.06, 0.04, -0.06, 0.04], 0.02, 0.2),
            (0, 1, [0.04, 0.08, 0.04, 0.08], 0.06, 0.8),
        ] {
            atlas.bytes[4 * key..4 * key + 4].copy_from_slice(&((slot + 1) as u32).to_le_bytes());
            for (j, value) in level.into_iter().enumerate() {
                let at = 4 * (ROOM_HEADERS + slot * ROOM_HEADER + j);
                atlas.bytes[at..at + 4].copy_from_slice(&(value as f32).to_le_bytes());
            }
            for cell in 0..SHORE_CELLS {
                let at = 4 * (SHORE_LOOKUP + slot * SHORE_CELLS + cell);
                atlas.bytes[at..at + 4].copy_from_slice(&pack([0., 0., held, ice]));
            }
        }
        atlas.bytes[4 * (WEATHER + 5)..4 * (WEATHER + 6)].copy_from_slice(&0.35_f32.to_le_bytes());
        let a = atlas.visual_sample([0., 20.]);
        let b = atlas.visual_sample([1280., 20.]);
        let before = atlas.visual_sample([-0.001, 20.]);
        assert!((a.level.unwrap() - (BASIN.level() + 0.04)).abs() < 1e-6);
        assert!((a.level.unwrap() - before.level.unwrap()).abs() < 0.00001);
        assert!((a.ice - 0.5).abs() < 0.005);
        assert!((a.held - 0.04).abs() < 0.001);
        assert_eq!(a.ice, b.ice);
        assert_eq!(a.held, b.held);
        assert_eq!(a.rain, 0.35);
        assert_eq!(a.flow, 0.);
        assert_eq!(atlas.visual_sample([100., 100.]).level, None);
    }

    #[test]
    fn live_rain_in_the_packed_atlas_keeps_its_world_phase_when_the_observer_changes_lanes() {
        use distributed_game_world::ecology::{rain_at, Front, LANE};
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -999_982,
            y: 999_981,
        };
        let point = living::world(&ctx, [0.; 2]);
        let epoch = 1_798_011_322.125;
        let t = epoch + Front::at(ctx.seed, point, epoch).peak_in() + 12.;
        let own = Front::at(ctx.seed, point, t);
        let [u, v] = own.heading;
        let phase = point.map(|p| (p + 20.).rem_euclid(f64::from(PHASE_PERIOD)) as f32);
        assert!(own.rain > 0.1);
        let mut atlas = ShoreAtlas::new();
        for lane in [-1., 0., 1.] {
            let camera = [point[0] - v * lane * LANE, point[1] + u * lane * LANE];
            let front = Front::at(ctx.seed, camera, t);
            let weather = ShoreWeather {
                front: front.centre,
                heading: front.heading,
                width: front.width,
                peak: 1.,
                live_temperature: true,
            };
            assert!((weather.grid(&ctx)[4] - own.rain).abs() < 0.00001);
            atlas.set_weather(Some(weather));
            atlas.advance(
                0.,
                0.,
                SeaState::HARBOR,
                FoamControls::default(),
                &Impacts::default(),
            );
            assert!((atlas.visual_sample(phase).rain - own.rain).abs() < 0.0006);

            let preview = ShoreWeather {
                live_temperature: false,
                ..weather
            };
            let manual = rain_at(1., front.centre, front.heading, front.width, point);
            assert!((preview.grid(&ctx)[4] - manual).abs() < 0.00001);
            atlas.set_weather(Some(preview));
            atlas.advance(
                0.,
                0.,
                SeaState::HARBOR,
                FoamControls::default(),
                &Impacts::default(),
            );
            assert!((atlas.visual_sample(phase).rain - manual).abs() < 0.0006);
        }
    }

    #[test]
    fn local_rain_and_manual_override_share_the_signed_phase_header() {
        let center = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: 0,
        };
        let weather = ShoreWeather {
            front: [-40., 0.],
            heading: [1., 0.],
            width: 98.,
            peak: 0.94,
            live_temperature: true,
        };
        let grid = weather.grid(&center);
        assert!(rain_grid(&grid, [0.5, 0.5]) > 0.9);
        let dry = weather.grid(&PitRoomContext { x: 3, ..center });
        assert_eq!(rain_grid(&dry, [0.5, 0.5]), 0.);
        let neighbor = weather.grid(&PitRoomContext { x: 0, ..center });
        assert!((rain_grid(&grid, [1., 0.5]) - rain_grid(&neighbor, [0., 0.5])).abs() < 1e-6);

        let mut atlas = ShoreAtlas::new();
        atlas.set_weather(Some(weather));
        assert!(atlas
            .advance(
                0.,
                0.,
                SeaState::HARBOR,
                FoamControls::default(),
                &Impacts::default()
            )
            .ranges()
            .any(|r| r.contains(&(WEATHER * 4))));
        let read = |bytes: &[u8], i: usize| {
            f32::from_le_bytes(
                bytes[(WEATHER + i) * 4..(WEATHER + i + 1) * 4]
                    .try_into()
                    .unwrap(),
            )
        };
        assert_eq!(read(&atlas.bytes, 0), 1260.);
        assert_eq!(read(&atlas.bytes, 4), weather.width);
        assert_eq!(read(&atlas.bytes, 5), weather.peak);
        assert_eq!(read(&atlas.bytes, 6), 1.);
        atlas.set_weather(None);
        let state = SeaState {
            rain: 0.45,
            ..SeaState::HARBOR
        };
        assert!(atlas
            .advance(0., 0., state, FoamControls::default(), &Impacts::default())
            .ranges()
            .any(|r| r.contains(&((WEATHER + 5) * 4))));
        assert_eq!(read(&atlas.bytes, 4), 0.);
        assert_eq!(read(&atlas.bytes, 5), 0.45);
    }

    #[test]
    fn recutting_replaces_the_resident_bed_without_reassigning_adjacent_shores() {
        let mut atlas = ShoreAtlas::new();
        let home = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let next = PitRoomContext { x: 0, ..home };
        let mut bed = terrain(&home);
        atlas.register(&home, &bed);
        atlas.register(&next, &terrain(&next));
        let slots = atlas.bytes[..4 * ROOM_HEADERS].to_vec();
        let touched = atlas.rooms[0].as_ref().unwrap().touched;
        bed.heights.fill(-1.);
        atlas.recut(&home, &bed);
        assert!(atlas.rooms[0].as_ref().unwrap().touched > touched);
        assert_eq!(atlas.bytes[..4 * ROOM_HEADERS], slots);
        assert_eq!(atlas.rooms.iter().flatten().count(), 2);
        assert_eq!(atlas.rooms[1].as_ref().unwrap().ctx, next);
    }

    #[test]
    fn a_visible_shore_survives_a_loop_larger_than_the_history() {
        let mut atlas = ShoreAtlas::new();
        let centre = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let ground = terrain(&centre);
        atlas.register(&centre, &ground);
        assert!(atlas
            .advance(
                0.11,
                0.11,
                SeaState::HARBOR,
                FoamControls::default(),
                &Impacts::default()
            )
            .ranges()
            .any(|r| r.contains(&(SHORE_LOOKUP * 4))));
        let start = 4 * SHORE_LOOKUP;
        let data = atlas.occupied_bytes()[start..].to_vec();
        assert!(data.iter().any(|&x| x != 0));
        let mut prior = HashSet::from([(centre.x, centre.y)]);
        for (dx, dy) in [(-2, -2), (2, -2), (2, 2), (-2, 2), (0, 0)] {
            let mut visible = HashSet::new();
            for y in -2..=2 {
                for x in -2..=2 {
                    visible.insert((centre.x + dx + x, centre.y + dy + y));
                }
            }
            atlas.retain_residents(&visible);
            for &(x, y) in visible.difference(&prior) {
                atlas.register(&PitRoomContext { x, y, ..centre }, &ground);
            }
            for &(x, y) in &visible {
                let ctx = PitRoomContext { x, y, ..centre };
                let k = 4 * ShoreAtlas::key(&ctx);
                let slot = u32::from_le_bytes(atlas.bytes[k..k + 4].try_into().unwrap()) as usize;
                assert_ne!(slot, 0);
                assert!(atlas.rooms[slot - 1]
                    .as_ref()
                    .is_some_and(|r| r.ctx == ctx && r.resident));
            }
            assert_eq!(&atlas.bytes[start..start + data.len()], data.as_slice());
            prior = visible;
        }
        assert_eq!(atlas.occupied_bytes().len(), atlas.bytes.len());
        let warp = PitRoomContext {
            x: centre.x - 32,
            ..centre
        };
        atlas.retain_residents(&HashSet::from([(warp.x, warp.y)]));
        atlas.register(&warp, &ground);
        assert!(atlas.rooms[0].as_ref().is_some_and(|r| r.ctx == warp));
    }
    #[test]
    fn cached_ice_site_matches_authority_after_season_and_signed_room_changes() {
        for (seed, x, y) in [
            (DEFAULT_SEED, -9, -12),
            (DEFAULT_SEED, 6, 8),
            (43, 12345, -6789),
            (u32::MAX, -17, 31),
        ] {
            let ctx = PitRoomContext { seed, x, y };
            let sites: Vec<_> = (0..SHORE_CELLS)
                .step_by(11)
                .map(|i| {
                    let at = sample_at(i);
                    (at, IceSite::new(&ctx, at))
                })
                .collect();
            for seconds in [0., 193.2, 744.7, 1220.1, 1_798_010_000.] {
                let line = living::ice_line(seed, seconds);
                for &(at, site) in &sites {
                    let expected = (living::ice_cover(&ctx, at, seconds) * 255.).round() as u8;
                    let level =
                        living::water_field(&ctx, (seconds * 4.).floor() * 0.25).at(living::uv(at));
                    assert_eq!(
                        site.cover(line, level),
                        expected,
                        "{ctx:?} at {at:?} on {seconds}"
                    );
                }
            }
        }
    }

    #[test]
    fn load_bearing_threshold_updates_between_staggered_surveys_at_the_live_stage() {
        use distributed_game_world::ecology::MAX_RISE;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -9,
            y: -16,
        };
        let ground = terrain(&ctx);
        let sites: Vec<_> = (0..SHORE_CELLS)
            .map(|i| IceSite::new(&ctx, sample_at(i)))
            .collect();
        // Find a real, seasonally marginal channel sample. A centimetre
        // of rising water should be visible at the next authority quarter,
        // well before the full four-second survey is due.
        let (seconds, level, index) = (0..1536)
            .step_by(16)
            .find_map(|t| {
                let seconds = f64::from(t) + 0.5;
                let before = living::ice_line(ctx.seed, seconds);
                let after = living::ice_line(ctx.seed, seconds + 0.25);
                (0..=(MAX_RISE / 0.01) as i32 - 1).find_map(|k| {
                    let level = BASIN.level() + k as f32 * 0.01;
                    sites
                        .iter()
                        .position(|s| {
                            s.cover(before, level) >= 128 && s.cover(after, level + 0.01) < 128
                        })
                        .map(|i| (seconds, level, i))
                })
            })
            .expect("seasonal flow-sensitive ice in the survey");
        let mut atlas = ShoreAtlas::new();
        atlas.register(&ctx, &ground);
        atlas.rooms[0].as_mut().unwrap().stagger = 0.;
        atlas.observe(
            &ctx,
            WaterField([level; 4]),
            0,
            seconds,
            &DryCuts::default(),
        );
        let room = atlas.rooms[0].as_ref().unwrap();
        let epoch = room.epoch;
        let reference = room.ice_reference;
        assert!(room.support[index] >= 128);
        assert_eq!(
            room.air_snowline,
            living::snowline_height(ctx.seed, seconds)
        );
        assert_eq!(reference.0, living::ice_line(ctx.seed, seconds));
        assert_ne!(room.air_snowline, reference.0);
        let start = 4 * (SHORE_LOOKUP + index);
        assert!(atlas.bytes[start + 3] >= 128);

        atlas.observe(
            &ctx,
            WaterField([level + 0.01; 4]),
            0,
            seconds + 0.25,
            &DryCuts::default(),
        );
        let room = atlas.rooms[0].as_ref().unwrap();
        assert_eq!(room.epoch, epoch);
        assert_eq!(room.ice_reference, reference);
        assert!(room.ice_checked > 0 && room.ice_checked < SHORE_CELLS);
        assert!(room.support[index] < 128);
        assert!(atlas.bytes[start + 3] < 128);
        assert_eq!(
            room.air_snowline,
            living::snowline_height(ctx.seed, seconds + 0.25)
        );

        // The same prefix must continue to be checked if the runoff
        // recedes before the next full survey, including a threshold that
        // has already crossed in the opposite direction.
        atlas.observe(
            &ctx,
            WaterField([level; 4]),
            0,
            seconds + 0.5,
            &DryCuts::default(),
        );
        let room = atlas.rooms[0].as_ref().unwrap();
        let actual = sites[index].cover(living::ice_line(ctx.seed, seconds + 0.5), level);
        assert_eq!(room.support[index] >= 128, actual >= 128);
        assert_eq!(atlas.bytes[start + 3] >= 128, actual >= 128);
    }
    #[test]
    fn local_pool_cover_follows_its_head_and_refreezes_when_the_crack_heals() {
        use distributed_game_world::ecology::MAX_RISE;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -9,
            y: -16,
        };
        let ground = terrain(&ctx);
        let sites: Vec<_> = (0..SHORE_CELLS)
            .map(|i| IceSite::new(&ctx, sample_at(i)))
            .collect();
        let pond = -1.;
        let regional = BASIN.level() + MAX_RISE;
        let (seconds, i) = (0..1536)
            .step_by(16)
            .find_map(|t| {
                let seconds = f64::from(t);
                let line = living::ice_line(ctx.seed, seconds);
                sites
                    .iter()
                    .enumerate()
                    .find(|(i, site)| {
                        i % SHORE_SIZE < SHORE_SIZE - 1
                            && site.cover(line, pond) >= 128
                            && site.cover(line, regional) < 128
                    })
                    .map(|(i, _)| (seconds, i))
            })
            .expect("a cold pond beside a thawed regional channel");
        let [x, y] = sample_at(i).map(|p| ((p + 22.) * 2.) as usize);
        let post = y * 89 + x;
        let mut packet = Vec::from((post as u16).to_le_bytes());
        packet.push(1);
        packet.extend((-1000i16).to_le_bytes());
        packet.extend(((post + 2) as u16).to_le_bytes());
        packet.push(1);
        packet.extend(i16::MIN.to_le_bytes());
        let mut dry = DryCuts::default();
        dry.set_pools(Pools::unpack(&packet).unwrap());
        let mut atlas = ShoreAtlas::new();
        atlas.register(&ctx, &ground);
        let field = WaterField([regional; 4]);
        let at = 4 * (SHORE_LOOKUP + i) + 3;
        atlas.observe(&ctx, field, 0, seconds, &dry);
        let frozen = sites[i].cover(living::ice_line(ctx.seed, seconds), pond);
        assert_eq!(atlas.bytes[at], frozen);
        assert_eq!(atlas.bytes[at + 4], 0, "dry corner cannot have ice");
        atlas.observe(&ctx, field, cell_bit(i), seconds, &dry);
        assert_eq!(atlas.bytes[at], 0);
        atlas.observe(&ctx, field, 0, seconds, &dry);
        assert_eq!(atlas.bytes[at], frozen);
        atlas.advance(
            0.1,
            0.1,
            SeaState::HARBOR,
            FoamControls::default(),
            &Impacts::default(),
        );
        assert_eq!(atlas.bytes[at], frozen);
        assert_eq!(atlas.bytes[at + 4], 0);
        atlas.observe(&ctx, field, 0, seconds, &DryCuts::default());
        assert!(atlas.bytes[at] < 128);
    }

    #[test]
    fn cached_shore_initializes_cracks_immediately_and_staggers_resident_ticks() {
        let centre = (-48..=48)
            .flat_map(|y| {
                (-48..=48).map(move |x| PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                })
            })
            .find(|ctx| living::ice_cover(ctx, [0., 0.], 100.) > 0.25)
            .expect("the survey contains a cold room in winter");
        let ground = terrain(&centre);
        let mut atlas = ShoreAtlas::new();
        for y in -2..=2 {
            for x in -2..=2 {
                atlas.register(
                    &PitRoomContext {
                        x: centre.x + x,
                        y: centre.y + y,
                        ..centre
                    },
                    &ground,
                );
            }
        }
        let field = living::water_field(&centre, 100.);
        atlas.observe(&centre, field, 0, 100., &DryCuts::default());
        let slot = u32::from_le_bytes(
            atlas.bytes[4 * ShoreAtlas::key(&centre)..4 * ShoreAtlas::key(&centre) + 4]
                .try_into()
                .unwrap(),
        ) as usize
            - 1;
        let start = 4 * (SHORE_LOOKUP + slot * SHORE_CELLS);
        let support = atlas.rooms[slot].as_ref().unwrap().support.clone();
        let frozen = support
            .iter()
            .position(|&ice| ice > 0)
            .expect("surveyed cold room contains ice");
        assert_eq!(atlas.bytes[start + frozen * 4 + 3], support[frozen]);
        let impacts = Impacts::default();
        let controls = FoamControls::default();
        // Replay the actual writes against a reused GPU allocation. A
        // frame must always leave an exact copy of the occupied prefix.
        let mut gpu = vec![0xaa; atlas.bytes.len()];
        let mut upload = |atlas: &mut ShoreAtlas, dt, time| {
            let updates = atlas.advance(dt, time, SeaState::HARBOR, controls, &impacts);
            let mut end = 0;
            let mut total = 0;
            for range in updates.ranges() {
                assert!(range.start >= end && !range.is_empty());
                assert_eq!((range.start | range.end) % 4, 0);
                total += range.len();
                end = range.end;
                gpu[range.clone()].copy_from_slice(&atlas.bytes[range]);
            }
            let expected = atlas.occupied_bytes();
            assert_eq!(
                expected.iter().zip(&gpu).position(|(a, b)| a != b),
                None,
                "stale byte at {time}s"
            );
            total
        };
        assert_eq!(upload(&mut atlas, 0., 0.), atlas.occupied_bytes().len());
        assert_eq!(upload(&mut atlas, 0., 0.), 0);
        let before = atlas.bytes[start + frozen * 4 + 3];
        let bit = cell_bit(frozen);
        let previous = atlas.rooms[slot].as_ref().unwrap().last_step;
        atlas.observe(&centre, field, bit, 100., &DryCuts::default());
        assert_eq!(upload(&mut atlas, 0., 0.), SHORE_CELLS * 4);
        assert_eq!(atlas.rooms[slot].as_ref().unwrap().last_step, previous);
        assert_eq!(atlas.bytes[start + frozen * 4 + 3], 0);
        atlas.observe(&centre, field, 0, 100., &DryCuts::default());
        assert_eq!(atlas.bytes[start + frozen * 4 + 3], before);
        let mut total = 0;
        let mut maximum = 0;
        for frame in 1..=60 {
            let previous: Vec<_> = atlas.rooms.iter().flatten().map(|r| r.last_step).collect();
            let t = frame as f32 / 60.;
            let now = 100. + f64::from(t);
            atlas.observe(
                &centre,
                living::water_field(&centre, now),
                0,
                now,
                &DryCuts::default(),
            );
            let bytes = upload(&mut atlas, 1. / 60., t);
            let changed = atlas
                .rooms
                .iter()
                .flatten()
                .zip(previous)
                .filter(|(room, last)| room.last_step != *last)
                .count();
            total += changed;
            maximum = maximum.max(changed);
            assert!(bytes <= (changed + 1) * SHORE_CELLS * 4 + ROOM_HEADER * 4);
        }
        // Each room gets ten simulation samples per second. A frame never
        // recreates the previous synchronized 25-room burst.
        assert!((245..=255).contains(&total), "{total} room updates");
        assert!(maximum <= 12, "{maximum} rooms updated on one frame");
    }
    #[test]
    fn film_quantization_resolves_half_a_millimetre() {
        for mm in 0..=125 {
            let level = mm as f32 * 0.001;
            let texel = pack([0., 0.5, level, 1.]);
            assert!((texel[2] as f32 / (8. * 255.) - level).abs() < 0.00025);
            assert_eq!([texel[0], texel[1], texel[3]], [0, 128, 255]);
        }
    }

    #[test]
    fn packed_current_grid_has_shared_signed_edges_and_matches_authority() {
        assert_eq!(ROOM_HEADER, 89);
        assert_eq!(SHORE_LOOKUP, 5393);
        let seconds = 1_798_011_322.;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -999_982,
            y: 999_982,
        };
        let next = PitRoomContext {
            x: ctx.x + 1,
            ..ctx
        };
        let mut atlas = ShoreAtlas::new();
        for room in [ctx, next] {
            let field = living::water_field(&room, seconds);
            atlas.register(&room, &terrain(&room));
            atlas.observe(&room, field, 0, seconds, &DryCuts::default());
        }
        let packed = |slot: usize, i: usize| {
            let offset = 4 * (ROOM_HEADERS + slot * ROOM_HEADER + 8 + i);
            let bytes = &atlas.bytes[offset..offset + 4];
            [0, 2].map(|p| {
                i16::from_le_bytes(bytes[p..p + 2].try_into().unwrap()) as f32 * 3. / 32767.
            })
        };
        for i in 0..CURRENT_NODES {
            let exact = living::water_velocity(
                &ctx,
                living::water_field(&ctx, seconds),
                seconds,
                current_at(i),
            );
            let decoded = packed(0, i);
            for (a, b) in exact.into_iter().zip(decoded) {
                assert!((a - b).abs() < 0.00005);
            }
        }
        for row in 0..CURRENT_SIZE {
            assert_eq!(
                packed(0, row * CURRENT_SIZE + CURRENT_SIZE - 1),
                packed(1, row * CURRENT_SIZE)
            );
        }
    }
}
