//! Atmospheric precipitation and real surface runoff. CPU particles and
//! contacts remain in absolute room space; only their GPU upload is rebased.
//! Roofs are rasterized once from the actual streamed architecture batch.
use super::*;
use crate::architecture::stones::Skin;
use crate::exposure::SurfaceRain;
use distributed_game_three::three_rs_wasm::math::Vector2;
use distributed_game_world::{
    architecture::{Mesh as Architecture, Surface},
    ecology::WaterField,
    weather::{
        precipitation::{
            PrecipitationConfig, PrecipitationField, PrecipitationHost, Quality, RainSegment,
            Season as RainSeason, Volume, WeatherInput,
        },
        runoff::{Drop, Runoff, RunoffConfig, RunoffControls, RunoffHost},
    },
};
use game_sim::mobpit::{living, Platform};

const ROOF_CELL: f64 = 0.25;
const ROOF_MARGIN: f64 = 1.;
const ROOF_WIDTH: usize = 168;
const ROOF_MIN: f64 = -(HALF as f64) - ROOF_MARGIN;
const ROOF_PATCHES: usize = 16;
const LEAF_PATCHES: usize = 12;
const RUNOFF_CAPACITY: usize = 96;
const ACTIVE_ROOMS: usize = 6;
const SPLASH_CAPACITY: usize = 80;
const GPU_CAPACITY: usize = 7200;
const RECORD_BYTES: usize = 48;

type RoomKey = (i32, i32);
fn xz(p: Vector3) -> Vector2 {
    Vector2::new(p.x, p.z)
}
fn center(key: RoomKey) -> Vector2 {
    Vector2::new(f64::from(key.0), f64::from(key.1)) * f64::from(ROOM_SIZE)
}
fn key(p: Vector2) -> RoomKey {
    // Match the canonical physical owner, including ties on signed
    // room boundaries; ties belong to the positive side of the cut.
    let cell = p / f64::from(ROOM_SIZE) + Vector2::splat(0.5);
    (cell.x.floor() as i32, cell.y.floor() as i32)
}
fn local(p: Vector3, key: RoomKey) -> Vector3 {
    let c = center(key);
    Vector3::new(p.x - c.x, p.y, p.z - c.y)
}
fn absolute(p: Vector3, key: RoomKey) -> Vector3 {
    let c = center(key);
    Vector3::new(p.x + c.x, p.y, p.z + c.y)
}
fn point(p: [f32; 3]) -> Vector3 {
    Vector3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))
}
fn distance_room(p: Vector2, key: RoomKey) -> f64 {
    ((p - center(key)).abs() - Vector2::splat(f64::from(HALF)))
        .max(Vector2::ZERO)
        .length()
}

#[derive(Clone, Copy)]
struct RoofSample {
    height: f32,
    cover: f32,
}
#[derive(Clone)]
struct RoofGrid {
    cells: Vec<RoofSample>,
}
impl RoofGrid {
    fn empty() -> Self {
        Self {
            cells: vec![
                RoofSample {
                    height: f32::NEG_INFINITY,
                    cover: 0.
                };
                ROOF_WIDTH * ROOF_WIDTH
            ],
        }
    }
    fn coordinate(p: Vector2) -> Vector2 {
        (p - ROOF_MIN) / ROOF_CELL
    }
    fn sample(&self, p: Vector2) -> Option<RoofSample> {
        let q = Self::coordinate(p).floor();
        if q.min_element() < 0. || q.max_element() >= ROOF_WIDTH as f64 {
            return None;
        }
        let sample = self.cells[q.y as usize * ROOF_WIDTH + q.x as usize];
        sample.height.is_finite().then_some(sample)
    }
    fn triangle(&mut self, p: [Vector3; 3], cover: f32) {
        let [a, b, c] = p;
        let u = xz(b - a);
        let v = xz(c - a);
        let det = u.perp_dot(v);
        if det.abs() < 1e-5 {
            return;
        }
        // Only grid centres can catch a drop. Two barycentric weights
        // can be negative at once. Pad by twice the edge tolerance and
        // allow for rounding when a centre lies exactly on that limit.
        const EDGE: f64 = 0.025;
        let min = Self::coordinate(xz(a).min(xz(b)).min(xz(c)));
        let max = Self::coordinate(xz(a).max(xz(b)).max(xz(c)));
        let inset = Vector2::splat(0.5 - 1e-6) - (max - min) * (2. * EDGE);
        let lo = (min + inset.max(Vector2::ZERO)).floor();
        let hi = (max - inset).floor().min(max.ceil());
        if lo.x > hi.x || lo.y > hi.y {
            return;
        }
        let last = Vector2::splat((ROOF_WIDTH - 1) as f64);
        let lo = lo.clamp(Vector2::ZERO, last);
        let hi = hi.clamp(Vector2::ZERO, last);
        for j in lo.y as usize..=hi.y as usize {
            for i in lo.x as usize..=hi.x as usize {
                let q = Vector2::new(i as f64 + 0.5, j as f64 + 0.5) * ROOF_CELL + ROOF_MIN - xz(a);
                let s = q.perp_dot(v) / det;
                let t = u.perp_dot(q) / det;
                if s < -EDGE || t < -EDGE || s + t > 1. + EDGE {
                    continue;
                }
                let y = (a.y + s * (b.y - a.y) + t * (c.y - a.y)) as f32;
                let cell = &mut self.cells[j * ROOF_WIDTH + i];
                if y > cell.height {
                    *cell = RoofSample { height: y, cover };
                }
            }
        }
    }
}

/// A map of the roofs of a building for climate.wgsl: how high they are, in
/// twelfths of a metre from 2 m below the ground, or 0 where there is none.
pub(super) struct Shelter {
    /// Where it begins in its room (m).
    pub from: [f32; 2],
    pub heights: [u8; Self::SIDE * Self::SIDE],
}
impl Shelter {
    pub const SIDE: usize = 64;
    /// How high a roof is that somebody stands below, and not steps or a table (m).
    const STANDS: f32 = 1.8;

    /// Cells twice as wide as those of a grid, around the middle of the roofs in it.
    fn of(grid: &RoofGrid) -> Self {
        let half = ROOF_WIDTH / 2;
        // A wall on its own shelters nothing, so a cell needs a roof all over.
        let roof = |x: usize, y: usize| {
            let all = (0..4).map(|k| (2 * y + k / 2) * ROOF_WIDTH + 2 * x + k % 2);
            all.map(|i| grid.cells[i].height).fold(f32::MAX, f32::min)
        };
        let from = [0, 1].map(|k| {
            let covered = |&i: &usize| {
                (0..half).any(|j| if k == 0 { roof(i, j) } else { roof(j, i) } > Self::STANDS)
            };
            let mut all = (0..half).filter(covered);
            let first = all.next().unwrap_or(0);
            let last = all.next_back().unwrap_or(first);
            (first + last).div_ceil(2).saturating_sub(Self::SIDE / 2)
        });
        let heights = std::array::from_fn(|i| {
            let [x, y] = [from[0] + i % Self::SIDE, from[1] + i / Self::SIDE];
            if x.max(y) >= half {
                return 0;
            }
            ((roof(x, y) + 2.) * 12.).round().clamp(0., 255.) as u8
        });
        Self {
            from: from.map(|v| (ROOF_MIN + 2. * ROOF_CELL * v as f64) as f32),
            heights,
        }
    }
}

/// What crosses a trench.
#[derive(Default)]
struct GroundShapes {
    platforms: Vec<Platform>,
}
impl GroundShapes {
    fn from_layout(layout: &PitRoomLayout) -> Self {
        Self {
            platforms: (layout.platforms.iter())
                .filter(|p| p.height <= 0.)
                .copied()
                .collect(),
        }
    }
    fn ground(&self, p: Vector2, base: f64) -> f64 {
        let mut height = base;
        for platform in &self.platforms {
            if p.x >= f64::from(platform.x0)
                && p.x <= f64::from(platform.x1)
                && p.y >= f64::from(platform.y0)
                && p.y <= f64::from(platform.y1)
            {
                height = height.max(f64::from(platform.height));
            }
        }
        height
    }
}

fn terrain_height(t: &RoomTerrain, p: Vector2) -> Option<f64> {
    t.surface(p.x as f32, p.y as f32).map(|(h, _)| f64::from(h))
}
fn ground_in(
    rooms: &HashMap<RoomKey, RoomChunk>,
    shapes: Option<&GroundShapes>,
    room: RoomKey,
    p: Vector2,
) -> f64 {
    let Some(chunk) = rooms.get(&room) else {
        return -50.;
    };
    let q = p - center(room);
    let level = chunk.stage([q.x as f32, q.y as f32]);
    // Both the precipitation field and roof/leaf runoff strike the
    // current catchment surface. A receding lake exposes the real bed
    // again; holes continue to reject water contacts entirely.
    let height = terrain_height(&chunk.terrain, q).map_or(-50., |h| h.max(f64::from(level)));
    shapes.map_or(height, |s| s.ground(q, height))
}

#[derive(Clone, Copy)]
struct Patch {
    points: [Vector3; 3],
    wind: [[f32; 2]; 3],
    plant: bool,
    area: f64,
    exposure: f64,
}
impl Patch {
    fn new(mut points: [Vector3; 3], mut wind: [[f32; 2]; 3], plant: bool, exposure: f64) -> Self {
        // The lowest vertex is the v=1 tip of the parametrized chart.
        let low = (0..3)
            .min_by(|&a, &b| points[a].y.total_cmp(&points[b].y))
            .unwrap();
        points.swap(2, low);
        wind.swap(2, low);
        let area = 0.5
            * (points[1] - points[0])
                .cross(points[2] - points[0])
                .length();
        Self {
            points,
            wind,
            plant,
            area,
            exposure,
        }
    }
    fn midpoint(&self) -> Vector3 {
        (self.points[0] + self.points[1] + self.points[2]) / 3.
    }
    fn position(&self, uv: Vector2, time: f64, wind: f64) -> Vector3 {
        let points = std::array::from_fn::<_, 3, _>(|i| {
            let p = self.points[i];
            let [phase, flex] = self.wind[i].map(f64::from);
            if flex <= 0. {
                return p;
            }
            // Same meteorological sway as cover.wgsl, before actor collision
            // impulses. The bead remains attached to the sampled triangle.
            let gust = 0.62 + 0.38 * (time + phase).sin();
            let ripple = 0.22 * (2.8 * time - 1.7 * phase).sin();
            let sway = flex * wind * (gust + ripple);
            let flutter = flex * wind * 0.16 * (4.2 * time + phase + p.z * 4.).sin();
            p + Vector3::new(sway, -0.12 * sway, 0.42 * sway + flutter)
        });
        points[0] + (points[1] - points[0]) * uv.x * (1. - uv.y) + (points[2] - points[0]) * uv.y
    }
}

/// Select exposed sloped roof triangles, distributed across structures. A
/// drainage chart ends at a true low eave, rather than an interior roof tile.
fn roofs(structures: &Architecture, built: &Skin) -> (RoofGrid, Vec<Patch>) {
    fn triangles<'a>(
        positions: &'a [f32],
        indices: &'a [u32],
    ) -> impl Iterator<Item = (u32, [Vector3; 3])> + 'a {
        let positions = positions.as_chunks::<3>().0;
        let corners = indices.as_chunks::<3>().0.iter();
        corners.map(|ids| (ids[0], ids.map(|i| point(positions[i as usize]))))
    }
    let mut grid = RoofGrid::empty();
    let mut candidates = Vec::new();
    let grown = triangles(&structures.positions, &structures.indices)
        .map(|(i, p)| (p, structures.materials[i as usize] == Surface::Foliage));
    let built = triangles(&built.positions, &built.indices).map(|(_, p)| (p, false));
    for (p, foliage) in grown.chain(built) {
        let [a, b, c] = p;
        let normal = (b - a).cross(c - a);
        let area = normal.length() * 0.5;
        if area < 0.0001 || normal.y.abs() < 1e-5 || p.iter().all(|p| p.y < 0.12) {
            continue;
        }
        grid.triangle(p, if foliage { 0.55 } else { 1. });
        let vertical = normal.y.abs() / (area * 2.);
        // A folded leaf has a smaller catchment than a slope of slate.
        // Both compete for the same fixed number of visible drip sites.
        let minimum = if foliage { 0.010 } else { 0.035 };
        if (minimum..=9.).contains(&area)
            && vertical > 0.25
            && vertical < 0.985
            && p.iter().all(|p| p.y > 1.35)
        {
            candidates.push(Patch::new(p, [[0., 0.]; 3], foliage, 1.));
        }
    }
    candidates.retain(|patch| {
        let mid = patch.midpoint();
        let low = patch.points[2];
        let visible = grid
            .sample(xz(mid))
            .is_some_and(|s| f64::from(s.height) <= mid.y + 0.30);
        let dir = (xz(low) - xz(mid)).normalize_or_zero();
        let eave = grid
            .sample(xz(low) + dir * 0.46)
            .is_none_or(|s| f64::from(s.height) < low.y - 0.14);
        visible && eave
    });
    candidates.sort_by(|a, b| b.area.total_cmp(&a.area));
    let mut selected: Vec<Patch> = Vec::with_capacity(ROOF_PATCHES);
    for patch in candidates {
        if selected
            .iter()
            .all(|p| xz(p.midpoint()).distance(xz(patch.midpoint())) > 1.2)
        {
            selected.push(patch);
            if selected.len() == ROOF_PATCHES {
                break;
            }
        }
    }
    (grid, selected)
}

fn plant_patches(room: &RoomChunk, listener: Vector3, roof: &RoofGrid) -> Vec<Patch> {
    let mut choices = room
        .drip_sites
        .iter()
        .filter_map(|leaf| {
            let [x, y, z] = leaf.center();
            let p = point([x, y, z]);
            let distance = p.distance_squared(listener);
            if distance > 14. * 14. || y <= room.stage([x, z]) + 0.02 {
                return None;
            }
            let shaded = roof
                .sample(xz(p))
                .is_some_and(|s| f64::from(s.height) > p.y + 0.2);
            Some((distance, leaf, shaded))
        })
        .collect::<Vec<_>>();
    choices.sort_by(|a, b| a.0.total_cmp(&b.0));
    choices
        .into_iter()
        .take(LEAF_PATCHES)
        .map(|(_, leaf, shaded)| {
            Patch::new(
                leaf.points.map(point),
                leaf.wind,
                true,
                if shaded { 0.16 } else { 0.9 },
            )
        })
        .collect()
}

struct SurfacePool {
    solver: Runoff,
    patches: Vec<Patch>,
    plant_revision: u32,
    leaf_center: Vector3,
    wet_epoch: u64,
    wetness: f64,
}
struct Tile {
    seed: u32,
    roof: RoofGrid,
    static_roof: RoofGrid,
    roof_changed: bool,
    shapes: GroundShapes,
    roof_patches: Vec<Patch>,
    static_patches: Vec<Patch>,
    /// What stands of a wall or a cottage, and its past.
    ruin: Option<([Vec<u8>; 2], RoofGrid, Shelter)>,
    pool: Option<SurfacePool>,
}
impl Tile {
    fn roof(&self, p: Vector2) -> Option<RoofSample> {
        let ruin = self.ruin.as_ref().and_then(|(_, grid, _)| grid.sample(p));
        let other = self.roof.sample(p);
        let higher = |a: &RoofSample, b: &RoofSample| a.height.total_cmp(&b.height);
        ruin.into_iter().chain(other).max_by(higher)
    }
    fn shelter(&mut self, ruin: &ruin::Ruin) {
        if self.ruin.as_ref().is_none_or(|(p, ..)| *p != ruin.past()) {
            let mut grid = RoofGrid::empty();
            for [a, b, c, d] in ruin.faces() {
                grid.triangle([a, b, c].map(point), 1.);
                grid.triangle([b, c, d].map(point), 1.);
            }
            let shelter = Shelter::of(&grid);
            self.ruin = Some((ruin.past().map(<[u8]>::to_vec), grid, shelter));
            self.roof_changed = true;
        }
    }
    fn ensure_pool(&mut self, room: &RoomChunk, listener: Vector3) -> Result<(), String> {
        let changed = self.pool.as_ref().is_none_or(|p| {
            p.plant_revision != room.plant_revision || p.leaf_center.distance(listener) > 10.
        });
        if !changed {
            return Ok(());
        }
        let mut patches = self.roof_patches.clone();
        patches.extend(plant_patches(room, listener, &self.roof));
        let seed = game_sim::grid::mix(room.context.seed, 8371, room.context.x, room.context.y);
        let solver = Runoff::new(RunoffConfig {
            surfaces: patches.len(),
            seed,
            capacity: RUNOFF_CAPACITY,
            direct_rain: true,
        })
        .map_err(|e| e.to_string())?;
        self.pool = Some(SurfacePool {
            solver,
            patches,
            plant_revision: room.plant_revision,
            leaf_center: listener,
            wet_epoch: u64::MAX,
            wetness: 0.,
        });
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct DripHit {
    position: Vector3,
    age: f64,
    size: f64,
}
struct PatchHost<'a> {
    patches: &'a [Patch],
    rooms: &'a HashMap<RoomKey, RoomChunk>,
    room: RoomKey,
    shapes: &'a GroundShapes,
    time: f64,
    wind: f64,
    hits: &'a mut Vec<DripHit>,
    rain: SurfaceRain,
    rain_budget: f64,
}
impl RunoffHost for PatchHost<'_> {
    fn surface(&mut self, surface: usize, uv: Vector2) -> Vector3 {
        self.patches[surface].position(uv, self.time, self.wind)
    }
    fn area(&self, surface: usize) -> Option<f64> {
        Some(
            self.patches[surface]
                .area
                .min(if self.patches[surface].plant {
                    0.018
                } else {
                    0.032
                }),
        )
    }
    fn visibility(&self, surface: usize) -> f64 {
        let patch = &self.patches[surface];
        let mid = patch.midpoint();
        patch.exposure * self.rain.fraction([mid.x, mid.z], self.rain_budget)
    }
    fn ground(&mut self, p: Vector2) -> Option<f64> {
        let abs = p + center(self.room);
        let k = key(abs);
        let y = ground_in(self.rooms, (k == self.room).then_some(self.shapes), k, abs);
        (y > -30.).then_some(y)
    }
    fn impact(&mut self, drop: &Drop, surface: Option<usize>) {
        if surface.is_none() && self.hits.len() < SPLASH_CAPACITY {
            self.hits.push(DripHit {
                position: absolute(drop.position, self.room),
                age: 0.,
                size: (drop.radius * 52.).clamp(0.06, 0.22),
            });
        }
    }
}

fn roof_at(tiles: &HashMap<RoomKey, Tile>, p: Vector2) -> Option<RoofSample> {
    let main = key(p);
    let q = p - center(main);
    let mut result = tiles.get(&main).and_then(|tile| tile.roof(q));
    // The adjoining owner also registers the wall thickness at a room edge.
    if q.abs().max_element() > f64::from(HALF) - ROOF_MARGIN {
        let dx = if q.x.abs() > f64::from(HALF) - ROOF_MARGIN {
            if q.x > 0. {
                1
            } else {
                -1
            }
        } else {
            0
        };
        let dy = if q.y.abs() > f64::from(HALF) - ROOF_MARGIN {
            if q.y > 0. {
                1
            } else {
                -1
            }
        } else {
            0
        };
        for (x, y) in [(dx, 0), (0, dy), (dx, dy)] {
            if x == 0 && y == 0 {
                continue;
            }
            let k = (main.0.wrapping_add(x), main.1.wrapping_add(y));
            if let Some(sample) = tiles
                .get(&k)
                .and_then(|tile| tile.roof.sample(p - center(k)))
            {
                if result.is_none_or(|s| sample.height > s.height) {
                    result = Some(sample);
                }
            }
        }
    }
    result
}

fn precipitation_cold(temperature: &[(RoomKey, WaterField)], p: Vector2) -> f64 {
    let k = key(p);
    temperature
        .iter()
        .find(|(room, _)| *room == k)
        .map_or(0., |(_, field)| {
            let local = p - center(k);
            f64::from(field.at(living::uv([local.x as f32, local.y as f32])))
        })
}

struct FieldHost<'a> {
    rooms: &'a HashMap<RoomKey, RoomChunk>,
    tiles: &'a mut HashMap<RoomKey, Tile>,
    active: &'a [RoomKey],
    time: f64,
    wind: f64,
    hits: &'a mut Vec<DripHit>,
    error: Option<String>,
    storm: Option<environment::StormFrame>,
    temperature: &'a [(RoomKey, WaterField)],
    rain_scale: f64,
    snow_scale: f64,
}
impl FieldHost<'_> {
    fn fraction(&self, p: Vector2, snow: bool) -> f64 {
        self.storm.map_or(1., |storm| {
            let band = f64::from(storm.rain_at([p.x, -p.y]) / storm.rain.max(0.0001));
            if !storm.live_temperature {
                return if snow { 1. } else { band };
            }
            let cold = precipitation_cold(self.temperature, p);
            let (local, scale) = if snow {
                (cold, self.snow_scale)
            } else {
                (1. - cold, self.rain_scale)
            };
            (band * local / scale.max(0.0001)).clamp(0., 1.)
        })
    }
}
impl PrecipitationHost for FieldHost<'_> {
    fn rain_fraction(&self, p: Vector2) -> f64 {
        self.fraction(p, false)
    }
    fn snow_fraction(&self, p: Vector2) -> f64 {
        self.fraction(p, true)
    }
    fn ground(&mut self, p: Vector2) -> Option<f64> {
        let k = key(p);
        Some(ground_in(
            self.rooms,
            self.tiles.get(&k).map(|t| &t.shapes),
            k,
            p,
        ))
    }
    fn has_roof(&self) -> bool {
        true
    }
    fn roof(&mut self, p: Vector2) -> Option<f64> {
        let sample = roof_at(self.tiles, p)?;
        let k = key(p);
        let ground = ground_in(self.rooms, self.tiles.get(&k).map(|t| &t.shapes), k, p);
        (f64::from(sample.height) > ground + 0.15).then_some(f64::from(sample.height))
    }
    fn has_receiver(&self) -> bool {
        !self.active.is_empty()
    }
    fn receive(&mut self, segment: RainSegment) -> bool {
        let start = key(xz(segment.start));
        let end = key(xz(segment.end));
        let keys = [start, end, (start.0, end.1), (end.0, start.1)];
        for (i, k) in keys.into_iter().enumerate() {
            if keys[..i].contains(&k) || !self.active.contains(&k) {
                continue;
            }
            let Some(tile) = self.tiles.get_mut(&k) else {
                continue;
            };
            let Some(pool) = tile.pool.as_mut() else {
                continue;
            };
            let mut host = PatchHost {
                patches: &pool.patches,
                rooms: self.rooms,
                room: k,
                shapes: &tile.shapes,
                time: self.time,
                wind: self.wind,
                hits: self.hits,
                rain: SurfaceRain::Fixed(1.),
                rain_budget: 1.,
            };
            let local_segment = RainSegment {
                start: local(segment.start, k),
                end: local(segment.end, k),
                ..segment
            };
            match pool.solver.intercept(local_segment, &mut host) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(e) => {
                    self.error = Some(e.to_string());
                    return false;
                }
            }
        }
        false
    }
}

/// Rebased GPU particles. Coordinates are converted only while writing a
/// compact active prefix; the storage record is three aligned vec4s.
fn scene(p: Vector3, origin: Vector2) -> Vector3 {
    Vector3::new(p.x - origin.x, p.y, -(p.z - origin.y))
}
fn world(p: Vector3, origin: Vector2) -> Vector3 {
    Vector3::new(p.x + origin.x, p.y, origin.y - p.z)
}
fn world_origin(gpu: &GpuApp, rooms: &HashMap<RoomKey, RoomChunk>) -> Option<Vector2> {
    let (&key, room) = rooms.iter().next()?;
    let p = gpu.scene().get(room.root).ok()?.position;
    Some(center(key) + Vector2::new(-p.x, p.z))
}
fn record(
    bytes: &mut Vec<u8>,
    position: Vector3,
    alpha: f64,
    motion: Vector3,
    kind: f64,
    detail: [f64; 4],
) {
    if bytes.len() / RECORD_BYTES >= GPU_CAPACITY {
        return;
    }
    for value in [
        position.x, position.y, position.z, alpha, motion.x, motion.y, motion.z, kind, detail[0],
        detail[1], detail[2], detail[3],
    ] {
        bytes.extend_from_slice(&(value as f32).to_le_bytes());
    }
}

pub(super) struct Rain {
    pub shelter: f32,
    pub drips: f32,
    pub gutter: f32,
    field: PrecipitationField,
    storm: Option<environment::StormFrame>,
    tiles: HashMap<RoomKey, Tile>,
    hits: Vec<DripHit>,
    node: Object3D,
    buffer: GpuBuffer,
    bytes: Vec<u8>,
}
impl Rain {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let buffer = GpuBuffer::zeroed(
            gpu.renderer(),
            (GPU_CAPACITY * RECORD_BYTES) as u64,
            BufferAccess::Read,
        )
        .map_err(|e| e.to_string())?;
        let source = format!(
            "{}\n{}",
            include_str!("climate.wgsl"),
            include_str!("rain/particles.wgsl")
        );
        let shader = ShaderProgram::new(gpu.renderer(), &source, &[climate, &buffer])
            .await
            .map_err(|e| e.to_string())?;
        let mut material = MeshBasicMaterial::default();
        let p = &mut material.properties;
        p.transparent = true;
        p.depth_write = false;
        p.force_single_pass = true;
        p.side = Side::Double;
        p.fog = true;
        p.vertex_program = Some(Arc::new(shader));
        let mut geometry = environment::cards([[0., 0., 0.]])?;
        geometry.instance_count = Some(GPU_CAPACITY as u32);
        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let node = gpu
                .spawn_with_material(
                    root,
                    Arc::new(geometry),
                    Arc::new(Material::Basic(material)),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.frustum_culled = false;
            item.render_order = 8;
            item.instance_count = Some(0);
            item.visible = false;
            let field = PrecipitationField::new(PrecipitationConfig {
                quality: Quality::High,
                seed: 0x93a1_114d,
                volume: Some(Volume {
                    radius: 18.,
                    above: 10.,
                    below: 14.,
                }),
                rain_density: 1.45,
                snow_density: 1.,
                ..PrecipitationConfig::default()
            })
            .map_err(|e| e.to_string())?;
            Ok(Self {
                shelter: 0.,
                drips: 0.,
                gutter: 0.,
                field,
                storm: None,
                tiles: HashMap::new(),
                hits: Vec::with_capacity(SPLASH_CAPACITY),
                node,
                buffer,
                bytes: Vec::with_capacity(GPU_CAPACITY * RECORD_BYTES),
            })
        }))
    }

    pub fn set_storm(&mut self, storm: Option<environment::StormFrame>) {
        self.storm = storm;
    }

    pub fn register(
        &mut self,
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        structures: &Architecture,
        built: &Skin,
    ) {
        let key = (ctx.x, ctx.y);
        let (roof, roof_patches) = roofs(structures, built);
        self.tiles.insert(
            key,
            Tile {
                seed: ctx.seed,
                static_roof: roof.clone(),
                roof_changed: true,
                roof,
                shapes: GroundShapes::from_layout(layout),
                static_patches: roof_patches.clone(),
                roof_patches,
                ruin: None,
                pool: None,
            },
        );
    }

    /// The roofs of what was built in a room.
    pub(super) fn shelter(&self, room: RoomKey) -> Option<&Shelter> {
        Some(&self.tiles.get(&room)?.ruin.as_ref()?.2)
    }

    /// On an actual tree-scar transition rasterize only the living tree
    /// batch. The permanent roofs remain cached, and the same merged sample
    /// supplies both falling rain contacts and exposed drainage channels.
    pub(super) fn tree_roofs(&mut self, ctx: &PitRoomContext, trees: &Architecture) {
        let Some(tile) = self.tiles.get_mut(&(ctx.x, ctx.y)) else {
            return;
        };
        let (tree_roof, tree_patches) = roofs(trees, &Skin::default());
        tile.roof = tile.static_roof.clone();
        tile.roof_changed = true;
        for (roof, canopy) in tile.roof.cells.iter_mut().zip(tree_roof.cells) {
            if canopy.height > roof.height {
                *roof = canopy;
            }
        }
        let mut candidates = tile.static_patches.clone();
        candidates.extend(tree_patches);
        candidates.sort_by(|a, b| b.area.total_cmp(&a.area));
        tile.roof_patches.clear();
        for patch in candidates {
            let mid = patch.midpoint();
            let visible = tile
                .roof
                .sample(xz(mid))
                .is_some_and(|sample| f64::from(sample.height) <= mid.y + 0.30);
            if visible
                && tile
                    .roof_patches
                    .iter()
                    .all(|old| xz(old.midpoint()).distance(xz(mid)) > 1.2)
            {
                tile.roof_patches.push(patch);
                if tile.roof_patches.len() == ROOF_PATCHES {
                    break;
                }
            }
        }
        tile.pool = None;
    }

    /// Fraction of overhead cover at an absolute, Y-up renderer position.
    /// Rain's horizontal grid uses north where the view uses negative Z.
    pub(super) fn cover_at(&self, [x, height, z]: [f64; 3]) -> f32 {
        roof_at(&self.tiles, Vector2::new(x, -z))
            .filter(|s| f64::from(s.height) > height + 0.2)
            .map_or(0., |s| s.cover)
    }

    /// Keep the geometry cache live when the observer goes underground.
    /// The same changed tiles invalidate the light survey before this draw.
    pub(super) fn sync_roofs(
        &mut self,
        rooms: &HashMap<RoomKey, RoomChunk>,
        mut notify: impl FnMut(RoomKey),
    ) {
        self.tiles
            .retain(|k, t| rooms.get(k).is_some_and(|room| room.context.seed == t.seed));
        for (key, tile) in &mut self.tiles {
            if let Some(ruin) = &rooms[key].ruin {
                tile.shelter(ruin);
            }
            if std::mem::take(&mut tile.roof_changed) {
                notify(*key);
            }
        }
    }

    pub(super) fn hide(&self, gpu: &mut GpuApp) -> Result<(), String> {
        let node = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        node.visible = false;
        node.instance_count = Some(0);
        Ok(())
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        sky: &atmosphere::SkyCycle,
        rooms: &HashMap<RoomKey, RoomChunk>,
        eye: Vector3,
        listener: Vector3,
        dt: f32,
    ) -> Result<(), String> {
        let Some(origin) = world_origin(gpu, rooms) else {
            return self.hide(gpu);
        };
        let eye = world(eye, origin);
        let listener = world(listener, origin);
        let c = sky.weather.conditions;
        let peak = self.storm.map_or(c.rain, |storm| {
            // Only activate the peak budget when the camera's falling
            // volume intersects the approaching front.
            let near = [eye, listener].into_iter().any(|p| {
                let across = storm.across([p.x, -p.z]);
                across.abs() < f64::from(storm.width) + 28.
            });
            if near {
                f64::from(storm.rain)
            } else {
                0.
            }
        });
        // Temperature is evaluated on the same four signed terrain corners
        // as the shore shader. Only rooms touching the active falling
        // volume are needed, keeping per-particle admission inexpensive.
        let temperature: Vec<_> = self
            .storm
            .filter(|storm| storm.live_temperature)
            .map_or_else(Vec::new, |storm| {
                rooms
                    .iter()
                    .filter(|(&k, _)| {
                        distance_room(xz(eye), k) < 30. || distance_room(xz(listener), k) < 30.
                    })
                    .map(|(&k, room)| {
                        let corners = std::array::from_fn(|i| {
                            let local = [i & 1, i >> 1].map(|v| v as f32 * ROOM_SIZE - HALF);
                            living::cold(
                                room.context.seed,
                                living::world(&room.context, local),
                                storm.elapsed,
                            )
                        });
                        (k, WaterField(corners))
                    })
                    .collect()
            });
        let (rain_scale, snow_scale) = if temperature.is_empty() {
            (1., 0.)
        } else {
            let (min, max) = temperature
                .iter()
                .flat_map(|(_, f)| f.0)
                .fold((1_f32, 0_f32), |(low, high), value| {
                    (low.min(value), high.max(value))
                });
            (f64::from(1. - min), f64::from(max))
        };
        let rain = peak * rain_scale;
        let snow = if self.storm.is_some_and(|storm| storm.live_temperature) {
            peak * snow_scale
        } else {
            c.snow
        };
        let dt = f64::from(dt.clamp(0., 0.1));
        let smooth = (1. - (-dt * 5.).exp()) as f32;
        let mut cover = 0.;
        for delta in [
            Vector2::ZERO,
            Vector2::X * 0.55,
            -Vector2::X * 0.55,
            Vector2::Y * 0.55,
            -Vector2::Y * 0.55,
        ] {
            if let Some(s) = roof_at(&self.tiles, xz(listener) + delta)
                .filter(|s| f64::from(s.height) > listener.y + 0.2)
            {
                cover += s.cover;
            }
        }
        self.shelter += (cover / 5. - self.shelter) * smooth;
        let mut active: Vec<_> = self
            .tiles
            .keys()
            .copied()
            .filter(|&k| distance_room(xz(listener), k) < 18. || distance_room(xz(eye), k) < 16.)
            .collect();
        active.sort_by(|&a, &b| {
            distance_room(xz(listener), a)
                .total_cmp(&distance_room(xz(listener), b))
                .then(a.cmp(&b))
        });
        active.truncate(ACTIVE_ROOMS);
        let time = sky.weather.elapsed * 2.;
        let wind = sky.weather.wind();
        // The front moves in rendered XZ. The precipitation and chart
        // solvers retain game room XY, whose second axis is reflected.
        let wind = if self.storm.is_some() {
            Vector2::new(wind.x, -wind.y)
        } else {
            wind
        };
        let wind_force = 0.07 + 0.26 * (c.speed / 13.5).clamp(0.1, 1.);
        let mut runoff_controls = RunoffControls {
            rain: rain * 0.72,
            water: sky.weather.deposits.leaf_water,
            wind,
        };
        let mut drip_target = 0.;
        let mut gutter_target = 0.;
        for &k in &active {
            let Some(tile) = self.tiles.get_mut(&k) else {
                continue;
            };
            let Some(room) = rooms.get(&k) else { continue };
            let patch_rain = self.storm.map_or(SurfaceRain::Fixed(rain), |storm| {
                let p = center(k);
                SurfaceRain::Band {
                    front: [storm.front[0] - p.x, storm.front[1] + p.y],
                    heading: storm.heading,
                    width: storm.width,
                    peak: storm.rain,
                    cold: storm.live_temperature.then(|| {
                        temperature
                            .iter()
                            .find(|(key, _)| *key == k)
                            .map_or(WaterField([0.; 4]), |(_, field)| *field)
                    }),
                }
            });
            let source_rain = patch_rain.budget();
            runoff_controls.rain = source_rain * 0.72;
            if source_rain > 0.018 {
                tile.ensure_pool(room, local(listener, k))?;
            }
            let Some(pool) = tile.pool.as_mut() else {
                continue;
            };
            if source_rain <= 0.018 && pool.solver.drops().is_empty() {
                continue;
            }
            // Retained leaf/roof water follows the local climate clock. A
            // short cache keeps the drying controls independent of the eye.
            runoff_controls.water = if let Some(storm) = self.storm.filter(|f| f.live_temperature) {
                let epoch = (storm.elapsed * 4.).floor() as u64;
                if pool.wet_epoch != epoch {
                    pool.wet_epoch = epoch;
                    pool.wetness = f64::from(
                        living::fuel_weather(&room.context, [0.; 2], epoch as f64 * 0.25).wetness,
                    );
                }
                pool.wetness
            } else {
                sky.weather.deposits.leaf_water
            };
            let mut host = PatchHost {
                patches: &pool.patches,
                rooms,
                room: k,
                shapes: &tile.shapes,
                time,
                wind: wind_force,
                hits: &mut self.hits,
                rain: patch_rain,
                rain_budget: source_rain,
            };
            pool.solver
                .update(runoff_controls, dt, &mut host)
                .map_err(|e| e.to_string())?;
            let local_listener = local(listener, k);
            for p in pool.solver.drops().iter().filter(|p| p.flying) {
                let d = p.position.distance(local_listener);
                if d > 12. {
                    continue;
                }
                let gain = (1. - d / 12.).powi(2);
                let plant = p.source.is_some_and(|i| pool.patches[i].plant);
                if plant {
                    drip_target += gain * 0.15;
                } else {
                    gutter_target += gain * 0.13;
                }
            }
        }
        self.drips += ((drip_target as f32).clamp(0., 1.) - self.drips) * smooth;
        self.gutter += ((gutter_target as f32).clamp(0., 1.) - self.gutter) * smooth;
        self.hits.retain_mut(|p| {
            p.age += dt;
            p.age < 0.33
        });
        // Center the falling volume between listener and orbit eye, so the
        // shallow angle sees world contacts near the player as well as rain.
        let field_eye = Vector3::new(
            eye.x * 0.62 + listener.x * 0.38,
            eye.y.min(listener.y + 10.),
            eye.z * 0.62 + listener.z * 0.38,
        );
        if rain > 0.0001
            || snow > 0.0001
            || !self.field.impacts().is_empty()
            || !self.field.rain().is_empty()
            || !self.field.snow().is_empty()
        {
            let season = match sky.weather.clock.season {
                0 => RainSeason::Summer,
                1 => RainSeason::Spring,
                2 => RainSeason::Autumn,
                _ => RainSeason::Winter,
            };
            let weather = WeatherInput {
                time: Some(sky.weather.elapsed),
                wind,
                wind_strength: (c.speed / 14.).clamp(0., 2.),
                rain,
                snow,
                wetness: Some(sky.weather.deposits.wetness),
                season,
            };
            let mut host = FieldHost {
                rooms,
                tiles: &mut self.tiles,
                active: &active,
                time,
                wind: wind_force,
                hits: &mut self.hits,
                error: None,
                storm: self.storm,
                temperature: &temperature,
                rain_scale,
                snow_scale,
            };
            self.field
                .update(field_eye, weather, Some(dt), &mut host)
                .map_err(|e| e.to_string())?;
            if let Some(error) = host.error {
                return Err(error);
            }
        }
        self.bytes.clear();
        for p in self.field.rain().iter().filter(|p| p.alpha > 0.015) {
            let velocity = Vector3::new(p.velocity.x, -p.speed, -p.velocity.y);
            let length = (velocity.length() * 0.027).clamp(0.17, 0.68);
            record(
                &mut self.bytes,
                scene(p.position, origin),
                p.alpha,
                velocity,
                0.,
                [length, 0.007 + p.size * 0.75, p.angle, 0.],
            );
        }
        for p in self.field.snow().iter().filter(|p| p.alpha > 0.015) {
            record(
                &mut self.bytes,
                scene(p.position, origin),
                p.alpha,
                Vector3::ZERO,
                1.,
                [p.size * 1.6, 0., p.angle, 0.],
            );
        }
        for p in self.field.impacts() {
            let pos = p.position + Vector3::new(p.drift.x, 0.014, p.drift.y);
            record(
                &mut self.bytes,
                scene(pos, origin),
                1. - p.age / p.life,
                Vector3::new(p.slope.x, p.slope.y, 0.),
                if p.snow { 3. } else { 2. },
                [p.age / p.life, p.margin, p.wetness, p.angle],
            );
        }
        for &k in &active {
            if let Some(pool) = self.tiles.get(&k).and_then(|tile| tile.pool.as_ref()) {
                for p in pool.solver.drops() {
                    let pos = absolute(p.position, k);
                    let velocity = Vector3::new(p.velocity.x, p.velocity.y, -p.velocity.z);
                    let distance = pos.distance(eye);
                    if distance > 24. {
                        continue;
                    }
                    let length = (velocity.length() * 0.023).clamp(0.028, 0.16);
                    record(
                        &mut self.bytes,
                        scene(pos, origin),
                        if p.flying { 0.85 } else { 0.62 },
                        velocity,
                        if p.flying { 5. } else { 4. },
                        [length, (p.radius * 2.5).clamp(0.006, 0.019), 0., 0.],
                    );
                }
            }
        }
        for hit in &self.hits {
            record(
                &mut self.bytes,
                scene(hit.position + Vector3::Y * 0.012, origin),
                1. - hit.age / 0.33,
                Vector3::ZERO,
                2.,
                [hit.age / 0.33, hit.size, 1., 0.],
            );
        }
        for (&k, room) in rooms {
            let falls = room.tree_cover.iter().flat_map(|trees| &trees.boughs.falls);
            for puff in falls.flat_map(|fall| fall.puffs([wind.x, wind.y].map(|v| v as f32))) {
                let turn = f64::from(puff.key) * std::f64::consts::TAU;
                record(
                    &mut self.bytes,
                    scene(absolute(point(puff.at), k), origin),
                    f64::from(puff.alpha),
                    Vector3::ZERO,
                    6.,
                    [f64::from(puff.radius), f64::from(puff.lump), turn, 0.],
                );
            }
        }
        let count = (self.bytes.len() / RECORD_BYTES) as u32;
        if count > 0 {
            self.buffer
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
        }
        let node = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        node.visible = count > 0;
        node.instance_count = Some(count);
        Ok(())
    }
}
