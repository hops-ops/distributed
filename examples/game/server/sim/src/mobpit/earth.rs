//! Loose earth under the seeded terrain. Each half-metre post has 32 soil
//! voxels above bedrock. Loose earth settles after a blast. A directed
//! cut through a bank can leave a second, supported interval overhead.
use super::*;
use std::collections::VecDeque;
mod border;
pub mod camera;
mod gallery;
pub(super) use border::Borders;
pub use border::{merge_strip, valid_strip};
pub use gallery::{Bore, Roof};

/// Vertical size of a soil voxel in metres.
pub const LAYER: f32 = 0.1;
const LAYERS: u8 = 32;
pub const RADIUS: f32 = 2.85;
const DEPTH: f32 = 1.42;
// A triangle can slope along both axes. Even the diagonal stays walkable.
const RISE: f32 = TERRAIN_CELL * drainage::GRADE;
const SIDE: usize = ((arena::HALF + PASSAGE) * 2. / TERRAIN_CELL) as usize + 1;
const POSTS: usize = SIDE * SIDE;
const _: () = assert!(POSTS <= u16::MAX as usize);

/// Absolute room state, independent of the order or number of observed blasts.
#[derive(Clone, Debug, Default, PartialEq, GameRecord)]
pub struct EarthReport {
    pub seed: u32,
    pub x: i32,
    pub y: i32,
    pub cuts: Vec<u8>,
}

/// The fallback renderer keeps the seeded grid in its worker cache.
/// Send only the changes, in the same row order as the full terrain
/// (including the passage margin). A negative count means the post
/// is sealed against surface water.
#[derive(Clone, Debug, Default, PartialEq, GameRecord)]
pub struct EarthSurvey {
    pub layer: f32,
    pub layers: Vec<i8>,
    pub roofs: Vec<RoofTile>,
}

/// A solid interval over the quad starting at `post`. Both faces are
/// the collider's exact heights in metres, even on high mountain roads.
#[derive(Clone, Debug, PartialEq, GameRecord)]
pub struct RoofTile {
    pub post: u16,
    pub base: f32,
    pub top: f32,
    /// The four corners' mean cut depth in quarter layers. Zero retains
    /// the original topsoil, even when the tunnel below is deep.
    pub quarters: u8,
}

// Only interior posts can hold caps. Each axis gains one quad where
// they meet the bank. Post indices use at most two varuint bytes.
const _: () = {
    const QUADS: usize = (border::LENGTH + 1) * (border::LENGTH + 1);
    assert!(POSTS <= 1 << 14);
    assert!(16 + POSTS + QUADS * (2 + 4 + 4 + 1) <= distributed_game::prediction::SCRATCH_BYTES);
};

/// Drainage and roof geometry for clients without the native renderer.
/// Reuse the simulation's decoder and supports instead of interpreting
/// run headers, wheel tracks or flood connectivity in JavaScript.
#[game_pure(SurveyEarthFn)]
pub fn survey_earth(report: &EarthReport) -> EarthSurvey {
    let Some(cuts) = Excavation::unpack(&report.cuts).filter(|cuts| !cuts.is_empty()) else {
        return EarthSurvey::default();
    };
    let ctx = PitRoomContext {
        seed: report.seed,
        x: report.x,
        y: report.y,
    };
    KNOWN.with_borrow(|rooms| {
        // A late map query may describe an older cut. Only reuse a
        // published floor when both the room and the excavation match.
        if let Some(room) = rooms
            .iter()
            .find(|r| r.ctx == ctx && r.cuts.same_floor(&cuts))
        {
            room.survey()
        } else {
            Known {
                ctx,
                cuts,
                ..Default::default()
            }
            .survey()
        }
    })
}

/// Unchanged rooms allocate no voxel storage.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Excavation {
    empty: Vec<u8>,
    gallery: gallery::Gallery,
    // Shared cuts connected to water beyond this room's survey.
    inlets: Vec<u16>,
    pub ruts: street::ruts::Ruts,
}

impl Excavation {
    /// Runs of excavated posts, each with a little-endian start, length
    /// and one depth per post. Never replay a growing history of shots.
    pub fn pack(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.ruts.pack(&mut out);
        let mut i = 0;
        while i < self.empty.len() {
            if self.empty[i] == 0 {
                i += 1;
                continue;
            }
            let start = i;
            while i < self.empty.len() && self.empty[i] != 0 && i - start < 255 {
                i += 1;
            }
            out.extend((start as u16).to_le_bytes());
            out.push((i - start) as u8);
            for j in start..i {
                self.gallery.pack(&mut out, j, self.encoded(j));
            }
        }
        out
    }

    pub fn unpack(mut bytes: &[u8]) -> Option<Self> {
        let ruts = street::ruts::Ruts::read(&mut bytes)?;
        if bytes.is_empty() {
            return Some(Self {
                ruts,
                ..Self::default()
            });
        }
        let mut empty = vec![0; POSTS];
        let mut gallery = gallery::Gallery::default();
        let mut inlets = Vec::new();
        let mut end = 0;
        while !bytes.is_empty() {
            let [lo, hi, n, rest @ ..] = bytes else {
                return None;
            };
            let start = usize::from(u16::from_le_bytes([*lo, *hi]));
            if *n == 0 || start < end {
                return None;
            }
            end = start + usize::from(*n);
            bytes = rest;
            for (offset, value) in empty.get_mut(start..end)?.iter_mut().enumerate() {
                let k = start + offset;
                let sample = gallery.read(&mut bytes, k)?;
                let depth = sample & !border::WET;
                if !(1..=LAYERS).contains(&depth) || border::corner(k) {
                    return None;
                }
                if sample & border::WET != 0 {
                    if !apron(k) {
                        return None;
                    }
                    inlets.push(k as u16);
                }
                *value = depth;
            }
        }
        Some(Self {
            empty,
            gallery,
            inlets,
            ruts,
        })
    }

    /// Geometry and drainage depend only on excavated voxels. Shallow
    /// wheel impressions live below the resolution of the heightfield.
    pub fn same_floor(&self, other: &Self) -> bool {
        self.empty == other.empty && self.inlets == other.inlets && self.gallery == other.gallery
    }

    /// True if the seeded terrain is intact, even with wheel impressions.
    pub fn is_empty(&self) -> bool {
        self.empty.is_empty()
    }

    /// Index, room coordinates and depth of each disturbed post.
    pub fn posts(&self) -> impl Iterator<Item = (usize, [f32; 2], f32)> + '_ {
        self.empty
            .iter()
            .enumerate()
            .filter(|(_, d)| **d > 0)
            .map(|(i, &d)| (i, point(i), f32::from(d) * LAYER))
    }

    pub fn depth(&self, index: usize) -> f32 {
        f32::from(self.empty.get(index).copied().unwrap_or(0)) * LAYER
    }

    /// Depth at a terrain vertex, in metres.
    pub fn vertex_depth(&self, x: f32, y: f32) -> f32 {
        let [i, j] = [x, y].map(|v| ((v + arena::HALF + PASSAGE) / TERRAIN_CELL).round() as usize);
        if i < SIDE && j < SIDE {
            self.depth(i + j * SIDE)
        } else {
            0.
        }
    }

    fn corners(&self, x: f32, y: f32) -> Option<[usize; 4]> {
        if self.empty.is_empty() {
            return None;
        }
        let [i, j] = [x, y].map(|v| ((v + arena::HALF + PASSAGE) / TERRAIN_CELL).floor() as isize);
        if i < 0 || j < 0 || i >= SIDE as isize - 1 || j >= SIDE as isize - 1 {
            return None;
        }
        let k = i as usize + j as usize * SIDE;
        Some([k, k + 1, k + SIDE, k + SIDE + 1])
    }

    pub fn disturbed(&self, x: f32, y: f32) -> bool {
        self.corners(x, y)
            .is_some_and(|cell| cell.into_iter().any(|i| !self.intact_top(i)))
    }

    // A roof can preserve the top of a quad with a tunnel below it.
    fn dug(&self, [x, y, _]: [f32; 3]) -> bool {
        self.corners(x, y)
            .is_some_and(|cell| cell.into_iter().any(|i| self.empty[i] != 0))
    }

    pub(super) fn screens(&self, ground: &Colliders, from: [f32; 3], to: [f32; 3]) -> bool {
        if !self.dug(from) && !self.dug(to) {
            return false;
        }
        let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let distance = delta.iter().map(|d| d * d).sum::<f32>().sqrt();
        distance > 0.01
            && ground
                .raycast(&Ray::new(from, delta, distance).mask(LAYER_FLOOR | LAYER_SOIL))
                .is_some()
    }

    /// Layers lost at the four corners of the exposed surface. Snow
    /// banked against a wall can stay on a supported road over a tunnel.
    pub fn around(&self, x: f32, y: f32) -> [u8; 4] {
        self.corners(x, y)
            .map_or([0; 4], |cell| cell.map(|i| self.surface_layers(i)))
    }

    /// Always subtract from the same unmodified samples. This keeps a full
    /// resync bit-identical to a long series of edits, also on Wasm.
    pub fn surface(&self, original: &RoomTerrain) -> RoomTerrain {
        let mut surface = original.clone();
        for (i, h) in surface.heights.iter_mut().enumerate() {
            if *h != TERRAIN_HOLE {
                *h -= self.depth(i);
            }
        }
        surface
    }

    pub(super) fn field(&self, original: &Heightfield) -> Heightfield {
        let (nx, ny) = original.size();
        let heights = original
            .samples()
            .iter()
            .enumerate()
            .map(|(i, h)| h - self.depth(i))
            .collect();
        Heightfield::from_samples(original.min(), original.cell(), nx, ny, heights).triangulated()
    }

    fn carve(
        &mut self,
        field: &Heightfield,
        ctx: PitRoomContext,
        mut supported: impl FnMut(usize) -> bool,
        at: [f32; 3],
        radius: f32,
    ) -> bool {
        let [x, y, z] = at;
        if !at.into_iter().all(f32::is_finite) || field.size() != (SIDE, SIDE) {
            return false;
        }
        let base = field.samples();
        // A demolition charge spreads further across the bed than into
        // it. One pressure front reaches both the floor and the roof.
        let reach = DEPTH * (radius / RADIUS).sqrt();
        let opened = self.gallery.blast(base, &self.empty, at, radius, reach);
        let mut next = self.empty.clone();
        next.resize(POSTS, 0);
        let mut queue = VecDeque::new();
        // Only visit posts inside the bounding square of the impact.
        let [cx, cy] = [x, y].map(|p| (p + arena::HALF + PASSAGE) / TERRAIN_CELL);
        let window = |c: f32| {
            let extent = radius / TERRAIN_CELL;
            (c - extent).ceil() as usize..=((c + extent) as usize).min(SIDE - 1)
        };
        for i in window(cy).flat_map(|row| window(cx).map(move |col| row * SIDE + col)) {
            let h = base[i];
            let [a, b] = point(i);
            let d2 = (a - x).powi(2) + (b - y).powi(2);
            if d2 > radius * radius || h == HOLE || supported(i) {
                continue;
            }
            // Adjacent columns share deposits of harder and softer soil.
            // They form torn lobes along the rim, with fine grain per voxel.
            let at = |p: f32| (p + arena::HALF) * (grid::CELL / ROOM_SIZE);
            let hardness = grid::noise(ctx.seed, 25115, (ctx.x, ctx.y), (at(a), at(b)), 1);
            let horizontal = d2 / (radius * radius) * (0.88 + 0.36 * hardness);
            // A slightly irregular fracture front through the full volume.
            // Compact remaining soil under gravity before relaxing the banks.
            let mut removed = 0u32;
            for layer in next[i]..LAYERS {
                let top = h - f32::from(layer) * LAYER;
                if top - LAYER < drainage::REEF_FLOOR || top < z - reach {
                    break;
                }
                let vertical = (top - LAYER * 0.5 - z) / reach;
                let grit = grid::unit(grid::hash32((i as u32) * 32 + u32::from(layer)));
                if horizontal + vertical * vertical < 0.84 + 0.23 * grit {
                    removed |= 1 << layer;
                }
            }
            if removed != 0 {
                next[i] += removed.count_ones() as u8;
                queue.push_back(i);
            }
        }
        if queue.is_empty() && !opened {
            return false;
        }
        // Slump the lip outwards after deep or overlapping explosions, then
        // let debris settle against immovable rock and foundations. Each pass
        // is monotone, bounded by the 32 cells of each post.
        let mut changed = queue.clone();
        while let Some(i) = queue.pop_front() {
            let low = base[i] - f32::from(next[i]) * LAYER;
            for j in neighbours(i) {
                let [a, b] = point(j);
                if (a - x).powi(2) + (b - y).powi(2) > (radius + RADIUS).powi(2)
                    || base[j] == HOLE
                    || (base[i] - base[j]).abs() > RISE
                {
                    continue;
                }
                let required = ((base[j] - low - RISE) / LAYER).ceil() as u8;
                let depth = required
                    .min(LAYERS)
                    .min(((base[j] - drainage::REEF_FLOOR) / LAYER) as u8);
                if depth > next[j] && !supported(j) {
                    next[j] = depth;
                    queue.push_back(j);
                    changed.push_back(j);
                }
            }
        }
        while let Some(i) = changed.pop_front() {
            let before = self.empty.get(i).copied().unwrap_or(0);
            let mut depth = next[i];
            for j in neighbours(i) {
                let above = base[j] - f32::from(next[j]) * LAYER;
                let limit = ((base[i] - above + RISE) / LAYER).floor() as u8;
                depth = depth.min(limit.max(before));
            }
            if depth < next[i] {
                next[i] = depth;
                changed.extend(
                    neighbours(i)
                        .into_iter()
                        .filter(|&j| next[j] > 0 && !border::outside(j)),
                );
            }
        }
        if !opened && (next == self.empty || next.iter().all(|&d| d == 0)) {
            return false;
        }
        self.ruts.clear_under([x, y], radius);
        self.empty = next;
        true
    }
}

fn point(i: usize) -> [f32; 2] {
    [i % SIDE, i / SIDE].map(|k| k as f32 * TERRAIN_CELL - (arena::HALF + PASSAGE))
}

fn neighbours(i: usize) -> [usize; 4] {
    [i - SIDE, i - 1, i + 1, i + SIDE]
}

// The entire overlap is also simulated by the neighbouring room.
fn apron(i: usize) -> bool {
    point(i)
        .into_iter()
        .any(|v| v.abs() >= arena::HALF - PASSAGE)
}

fn fixed(layout: &PitRoomLayout, sites: &living::Sites, x: f32, y: f32) -> bool {
    let near = |[a, b]: [f32; 2], r| (x - a).hypot(y - b) < r + TERRAIN_CELL;
    let under = |x0: f32, y0: f32, x1: f32, y1: f32| near([x.clamp(x0, x1), y.clamp(y0, y1)], 0.1);
    sites.ruin.is_some_and(|r| !r.clear([x, y], 0.65))
        || sites.tree.is_some_and(|p| near(p, 0.55))
        || sites.smithy.is_some_and(|p| near(p, 1.6))
        || sites.garden.is_some_and(|p| p.contains(x, y))
        || sites.fall.is_some_and(|f| near(f.lip, f.width))
        || (!layout.city.is_empty()
            && street::FITTINGS
                .iter()
                .any(|&(_, a, b, r, _)| near([a, b], r)))
        || layout.obstacles.iter().any(|o| near([o.x, o.y], o.r))
        || layout.portals.iter().any(|p| near([p.x, p.y], 1.))
        || layout
            .platforms
            .iter()
            .any(|p| under(p.x0, p.y0, p.x1, p.y1))
        || layout.ramps.iter().any(|p| under(p.x0, p.y0, p.x1, p.y1))
}

/// Soil above the aquifer holds back seepage. An isolated crater can lie
/// below river level without filling. A cut through the bank or a second
/// deep blast opens the whole connected depression to the local water stage.
/// Recomputed only on terrain changes, never per simulation tick.
#[derive(Default, Clone, Debug)]
pub struct DryCuts(Option<std::sync::Arc<[bool]>>);

impl DryCuts {
    const HIGH: f32 = -BASIN.bank + distributed_game_world::ecology::MAX_RISE;
    const AQUIFER: f32 = -2.;

    pub fn survey(cuts: &Excavation, original: &[f32]) -> Self {
        if cuts.empty.is_empty() || original.len() != POSTS {
            return Self::default();
        }
        // Only newly submerged vertices can be dry. Existing channels
        // and deep springs seed a flood along the terrain triangle edges.
        let mut dry = vec![false; POSTS];
        let mut flood = VecDeque::new();
        let edges = |i: usize| {
            // The opposite authority can excavate our outermost row.
            [(0, -1), (-1, 0), (1, 0), (0, 1), (-1, -1), (1, 1)]
                .into_iter()
                .filter_map(move |(dx, dy)| {
                    let u = (i % SIDE).checked_add_signed(dx)?;
                    let v = (i / SIDE).checked_add_signed(dy)?;
                    (u < SIDE && v < SIDE).then_some(u + v * SIDE)
                })
        };
        let below = |i: usize| {
            original[i] >= drainage::REEF_FLOOR && original[i] - cuts.depth(i) < Self::HIGH
        };
        for (i, &depth) in cuts.empty.iter().enumerate() {
            if depth == 0 || !below(i) {
                continue;
            }
            let source = original[i] < Self::HIGH
                || (original[i] - cuts.depth(i) <= Self::AQUIFER && !cuts.gallery.lined(i))
                || cuts.inlets.binary_search(&(i as u16)).is_ok()
                || edges(i).any(|j| cuts.empty[j] == 0 && below(j));
            if source {
                flood.push_back(i);
            } else {
                dry[i] = true;
            }
        }
        while let Some(i) = flood.pop_front() {
            for j in edges(i) {
                if std::mem::take(&mut dry[j]) {
                    flood.push_back(j);
                }
            }
        }
        Self(dry.contains(&true).then(|| dry.into()))
    }

    /// Whether a particular bed vertex lies in a sealed depression.
    pub fn sealed(&self, index: usize) -> bool {
        self.0
            .as_ref()
            .is_some_and(|dry| dry.get(index) == Some(&true))
    }

    /// A dry and a flooded low vertex can never share a triangle. Use the
    /// same SW–NE diagonal as Heightfield::triangle_plane.
    pub fn contains(&self, [x, y]: [f32; 2]) -> bool {
        let Some(dry) = &self.0 else { return false };
        let [u, v] = [x, y].map(|p| (p + arena::HALF + PASSAGE) / TERRAIN_CELL);
        let [a, b] = [u as usize, v as usize];
        if a >= SIDE - 1 || b >= SIDE - 1 {
            return false;
        }
        let i = a + b * SIDE;
        dry[i] || dry[i + SIDE + 1] || dry[i + if u.fract() > v.fract() { 1 } else { SIDE }]
    }

    pub fn level(&self, p: [f32; 2], stage: f32) -> f32 {
        if self.contains(p) {
            drainage::REEF_FLOOR - 1.
        } else {
            stage
        }
    }

    /// Clip the water mesh and survey the shoreline against the sealed
    /// bed, while still rendering and walking on the excavated floor.
    pub fn water_bed<'a>(&self, terrain: &'a RoomTerrain) -> std::borrow::Cow<'a, RoomTerrain> {
        let Some(dry) = &self.0 else {
            return std::borrow::Cow::Borrowed(terrain);
        };
        let mut bed = terrain.clone();
        for (h, &sealed) in bed.heights.iter_mut().zip(dry.iter()) {
            if sealed {
                *h = 0.;
            }
        }
        std::borrow::Cow::Owned(bed)
    }
}

impl RoomMovement {
    /// Resolve a blast against the resident floor. The caller owns hit
    /// testing and publishes the resulting settled state.
    pub fn excavate(&mut self, at: [f32; 3]) -> bool {
        self.excavate_radius(at, RADIUS)
    }

    /// Settle a wider demolition crater in one pass before recomputing
    /// water and support. Radius is in metres, resolved by the room.
    pub fn excavate_radius(&mut self, at: [f32; 3], radius: f32) -> bool {
        if !(RADIUS..=2. * RADIUS).contains(&radius)
            || !border::mutable(self.context)
            || self.layout.pattern == CAVERN
        {
            return false;
        }
        let Some(field) = self.original.as_ref().or_else(|| self.ground.terrain()) else {
            return false;
        };
        let ctx = self.context;
        // A blast can erase the very tracks supporting a parked vehicle.
        let prior_ruts = self.excavation.ruts.clone();
        let had_roofs = self.excavation.gallery.has_roofs();
        let changed = self.excavation.carve(
            field,
            ctx,
            border::pins(ctx, &self.layout, &self.sites, &mut self.borders),
            at,
            radius,
        );
        if changed {
            self.set_floor(&prior_ruts, had_roofs);
        }
        changed
    }

    /// An intact roof or bank separates bodies on opposite sides of the
    /// cut. Leave the usual detection rules alone away from edited ground.
    pub fn screened_by_earth(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        self.excavation.screens(&self.ground, from, to)
    }

    pub fn cuts(&self) -> &Excavation {
        &self.excavation
    }

    pub fn dry_cuts(&self) -> &DryCuts {
        &self.dry
    }

    pub fn set_cuts(&mut self, cuts: Excavation) {
        if cuts.same_floor(&self.excavation) {
            self.excavation.ruts = cuts.ruts;
        } else {
            let prior = std::mem::replace(&mut self.excavation, cuts);
            self.set_floor(&prior.ruts, prior.gallery.has_roofs());
        }
    }

    fn set_floor(&mut self, prior_ruts: &street::ruts::Ruts, had_roofs: bool) {
        let original = self
            .original
            .get_or_insert_with(|| self.ground.terrain().expect("room floor").clone());
        self.dry = DryCuts::survey(&self.excavation, original.samples());
        self.excavation
            .gallery
            .settle(original.samples(), &self.excavation.empty, &self.dry);
        self.excavation
            .remember_inlets(&self.dry, original.samples());
        let bed = self.excavation.field(original);
        let mut moved = false;
        // Only drop wheels that were resting on the old bed. A vehicle
        // standing on a bridge or a sheet of ice stays on that support.
        if let Some(prior) = self.ground.terrain() {
            for v in &mut self.parking.0 {
                let at = [v.x, v.y];
                if let (Some((was, _)), Some((now, _))) = (prior.height_at(at), bed.height_at(at)) {
                    let was = self
                        .ground
                        .ground_below(at, v.z + STONE_STEP, LAYER_SOIL)
                        .map_or(was, |roof| roof.height.max(was));
                    let now = self
                        .excavation
                        .roof_at(bed.samples(), at)
                        .filter(|roof| roof.top <= v.z + STONE_STEP)
                        .map_or(now, |roof| roof.top.max(now));
                    let old_support = was - prior_ruts.support(*v);
                    let new_support = now - self.excavation.ruts.support(*v);
                    let on_bed = (v.z - was).abs() < 0.025 || (v.z - old_support).abs() < 0.025;
                    if on_bed && (new_support - old_support).abs() > 0.001 {
                        v.end_service();
                        v.z = new_support;
                        moved = true;
                    }
                }
            }
        }
        self.ground = std::mem::take(&mut self.ground).with_terrain(bed, LAYER_FLOOR);
        if moved || had_roofs || self.excavation.gallery.has_roofs() {
            self.install_loose();
        }
    }
}

// These caches live in each Wasm instance. Server rooms own their cuts directly.
#[derive(Default)]
struct Known {
    ctx: PitRoomContext,
    cuts: Excavation,
    // Only Babylon needs a separate bed for its camera and combat decals.
    // The native renderer has both of these for the visible mesh.
    original: std::cell::OnceCell<RoomTerrain>,
    display: std::cell::OnceCell<(RoomTerrain, DryCuts)>,
}

impl Known {
    fn display(&self) -> &(RoomTerrain, DryCuts) {
        self.display.get_or_init(|| {
            let original = self.original.get_or_init(|| terrain(&self.ctx));
            let dry = DryCuts::survey(&self.cuts, &original.heights);
            (self.cuts.surface(original), dry)
        })
    }
    fn survey(&self) -> EarthSurvey {
        let (bed, dry) = self.display();
        let cuts = &self.cuts;
        let layers = cuts
            .empty
            .iter()
            .enumerate()
            .map(|(i, &d)| if dry.sealed(i) { -(d as i8) } else { d as i8 })
            .collect();
        let mut roofs = Vec::new();
        if cuts.has_gallery() {
            for roof in cuts.roofs(&bed.heights) {
                roofs.push(RoofTile {
                    post: roof.post as u16,
                    base: roof.base,
                    top: roof.top,
                    quarters: (roof.depth * (4. / LAYER)).round() as u8,
                });
            }
        }
        EarthSurvey {
            layer: LAYER,
            layers,
            roofs,
        }
    }
}

thread_local! {
    static KNOWN: RefCell<Vec<Known>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn known(ctx: &PitRoomContext, apply: impl FnOnce(&Excavation)) {
    KNOWN.with_borrow(|rooms| {
        if let Some(room) = rooms.iter().find(|r| r.ctx == *ctx) {
            apply(&room.cuts);
        }
    });
}

/// The fallback uses a fixed water stage. Sealed galleries and isolated
/// craters stay dry even where their beds are far below the waterline.
pub(super) fn sealed(ctx: PitRoomContext, p: [f32; 2]) -> bool {
    KNOWN.with_borrow(|rooms| {
        rooms
            .iter()
            .find(|r| r.ctx == ctx && !r.cuts.is_empty())
            .is_some_and(|r| r.display().1.contains(p))
    })
}

#[game_pure(TellEarthFn)]
pub fn tell_earth(report: &EarthReport) -> bool {
    let Some(cuts) = Excavation::unpack(&report.cuts) else {
        return false;
    };
    let ctx = PitRoomContext {
        seed: report.seed,
        x: report.x,
        y: report.y,
    };
    observe(ctx, cuts);
    true
}

/// Share the renderer's decoded cut with the predictor in the same module.
pub fn observe(ctx: PitRoomContext, cuts: Excavation) {
    for cache in [&PREDICTED_ROOM, &AIMED_ROOM] {
        cache.with_borrow_mut(|slot| {
            if let Some(room) = slot.as_mut().filter(|r| r.context == ctx) {
                room.set_cuts(cuts.clone());
            }
        });
    }
    KNOWN.with_borrow_mut(|rooms| {
        let old = rooms
            .iter()
            .position(|r| r.ctx == ctx)
            .map(|i| rooms.remove(i));
        let changed = old.as_ref().is_none_or(|r| !cuts.same_floor(&r.cuts));
        if changed {
            GROUNDS.with_borrow_mut(|grounds| {
                grounds.retain(|(key, _)| *key != (ctx.seed, ctx.x, ctx.y))
            });
        }
        if !cuts.is_empty() || !cuts.ruts.is_empty() {
            // Keep the entire streamed five-by-five room window.
            if rooms.len() >= 25 {
                rooms.remove(0);
            }
            let mut room = Known {
                ctx,
                cuts,
                ..old.unwrap_or_default()
            };
            if changed {
                room.display.take();
            }
            rooms.push(room);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: PitRoomContext = PitRoomContext {
        x: 0,
        y: 0,
        seed: DEFAULT_SEED,
    };

    #[test]
    fn overlapping_blasts_only_remove_voxels_and_preserve_passages_and_footings() {
        for (x, y) in [(0, 0), (2, -7), (-4, 3), (6, 8)] {
            let ctx = PitRoomContext { x, y, ..ORIGIN };
            let mut room = RoomMovement::new(ctx);
            let seed = room.terrain();
            let mut prior = seed.clone();
            let wide = RADIUS + 2.4;
            for (x, y, radius) in [
                (0., 0., RADIUS),
                (1., 0., RADIUS),
                (1., 0., wide),
                (2., 0., RADIUS),
                (0., 17.5, wide),
                (-18., -12., wide),
                (9., 9., RADIUS),
            ] {
                let Some((z, _)) = prior.surface(x, y) else {
                    continue;
                };
                room.excavate_radius([x, y, z], radius);
                let packed = room.cuts().pack();
                let cuts = Excavation::unpack(&packed).unwrap();
                let now = room.terrain();
                assert_eq!(cuts.surface(&seed), now);
                for (i, &h) in now.heights.iter().enumerate() {
                    assert!(h <= prior.heights[i]);
                    if h == seed.heights[i] {
                        continue;
                    }
                    let [a, b] = point(i);
                    assert!(!border::corner(i) && !fixed(&room.layout, &room.sites, a, b));
                    assert!(h >= drainage::REEF_FLOOR - 1e-5);
                    for j in neighbours(i) {
                        if now.heights[j] != TERRAIN_HOLE {
                            assert!(
                                now.heights[j] - h <= RISE + 1e-5,
                                "{ctx:?} {a} {b} {h} {}",
                                now.heights[j]
                            );
                        }
                    }
                }
                prior = now;
            }
        }
    }

    #[test]
    fn a_charge_removes_only_intersected_layers_and_a_second_hit_digs_deeper() {
        let mut room = RoomMovement::new(ORIGIN);
        let top = room.terrain().surface(7., 0.).unwrap().0;
        assert!(!room.excavate([7., 0., top + 5.]));
        assert!(!room.excavate([f32::NAN, 0., top]));
        assert!(room.cuts().pack().is_empty());
        assert!(room.excavate([7., 0., top]));
        let first = room.terrain().surface(7., 0.).unwrap().0;
        assert!(top - first >= 1., "{top} -> {first}");
        assert!(room.cuts().pack().len() < 260);
        assert!(room.excavate([7., 0., first]));
        let second = room.terrain().surface(7., 0.).unwrap().0;
        assert!(second < first - 0.3, "{first} -> {second}");
        for _ in 0..8 {
            let at = room.terrain().surface(7., 0.).unwrap().0;
            room.excavate([7., 0., at]);
        }
        assert!(room.cuts().vertex_depth(7., 0.) <= LAYER * f32::from(LAYERS));
        assert!(!room.excavate([7., 0., room.terrain().surface(7., 0.).unwrap().0]));
    }

    #[test]
    fn predictor_laser_and_slam_patch_replace_even_cached_ground_and_reset_cleanly() {
        let mut room = RoomMovement::new(ORIGIN);
        let z = room.terrain().surface(7., 0.).unwrap().0;
        let shot = LaserShot {
            x: 7.,
            seed: ORIGIN.seed,
            z: z + 2.,
            dz: -1.,
            ..Default::default()
        };
        let patch = FloorPatch {
            x: 7.,
            seed: ORIGIN.seed,
            ..Default::default()
        };
        let mut state = PitState {
            x: 7.,
            z,
            ..Default::default()
        };
        let input = PitInput::default();
        let _ = pit_step(&state, &input, &ORIGIN, 0.);
        assert!((laser_path(&shot)[0].z - z).abs() < 0.001);
        assert_eq!(floor_patch(&patch)[0], z);
        assert!(room.excavate([7., 0., z]));
        let report = EarthReport {
            seed: ORIGIN.seed,
            cuts: room.cuts().pack(),
            ..Default::default()
        };
        assert!(tell_earth(&report));
        assert!(tell_earth(&report));
        let bottom = room.terrain().surface(7., 0.).unwrap().0;
        assert!((laser_path(&shot)[0].z - bottom).abs() < 0.001);
        assert_eq!(floor_patch(&patch)[0], bottom);
        for _ in 0..30 {
            let predicted = pit_step(&state, &input, &ORIGIN, 0.);
            state = room.step(state, input);
            assert_eq!(state, predicted);
        }
        assert!(state.z < z - 0.3);
        assert!(tell_earth(&EarthReport {
            seed: ORIGIN.seed,
            ..Default::default()
        }));
        assert_eq!(floor_patch(&patch)[0], z);
    }

    #[test]
    fn dry_pit_takes_water_only_when_a_cut_reaches_a_channel_or_the_aquifer() {
        let mut base = vec![0.; POSTS];
        let mut cuts = Excavation {
            empty: vec![0; POSTS],
            ..Default::default()
        };
        let center = POSTS / 2;
        // A second, unrelated pit must stay dry when the first fills.
        cuts.empty[center + 10] = 14;
        cuts.empty[center] = 14;
        base[center + 4] = -0.7;
        let at = |i| point(center + i);
        let dry = DryCuts::survey(&cuts, &base);
        assert!(dry.contains(at(0)) && dry.contains(at(10)));
        assert_eq!(dry.level(at(4), -0.4), -0.4);
        let field = Heightfield::from_samples([-22., -22.], TERRAIN_CELL, SIDE, SIDE, base.clone());
        let terrain = cuts.surface(&RoomTerrain::from_heightfield(&field));
        assert!(dry.water_bed(&terrain).heights[center] > DryCuts::HIGH);
        assert!(terrain.heights[center] < -1.);
        cuts.empty[center + 1..center + 4].fill(9);
        let linked = DryCuts::survey(&cuts, &base);
        assert!(!linked.contains(at(0)) && linked.contains(at(10)));
        cuts.empty[center + 10] = 21;
        let full = DryCuts::survey(&cuts, &base);
        assert!(!full.contains(at(10)));
    }

    #[test]
    fn an_isolated_excavation_is_walkable_and_cannot_launch_a_boat_or_form_ice() {
        let mut room = RoomMovement::new(PitRoomContext { x: 4, ..ORIGIN });
        let (x, y) = (-0.5, 4.5);
        let top = room.terrain().surface(x, y).unwrap().0;
        assert!(room.excavate([x, y, top]));
        let z = room.terrain().surface(x, y).unwrap().0;
        assert!(z < -1. && room.dry.contains([x, y]), "{z}");
        for solid in [false, true] {
            let ambient = living::WaterContact {
                level: -0.23,
                velocity: [0., 0.],
                solid,
            }
            .encode();
            let state = PitState {
                x,
                y,
                z,
                ambient,
                ..Default::default()
            };
            let input = PitInput {
                buttons: PitInput::INTERACT,
                ..Default::default()
            };
            let next = room.step(state, input);
            assert_eq!(next.travel & living::MODE, living::FOOT);
            assert!((next.z - z).abs() < 0.002 && next.grounded());
        }
    }

    #[test]
    fn cross_a_flooded_double_cut_and_climb_out_without_jumping() {
        let mut room = RoomMovement::new(ORIGIN);
        for _ in 0..2 {
            let z = room.terrain().surface(7., 0.).unwrap().0;
            assert!(room.excavate([7., 0., z]));
        }
        let mut state = PitState {
            x: 7.,
            y: -5.,
            z: room.terrain().surface(7., -5.).unwrap().0,
            ..Default::default()
        };
        let input = PitInput {
            my: 127,
            ..Default::default()
        };
        let mut low = state.z;
        let mut swam = false;
        for _ in 0..150 {
            state = room.step(state, input);
            low = low.min(state.z);
            swam |= state.travel & living::MODE == living::SWIM;
            if state.y > 5.8 {
                break;
            }
        }
        assert!(
            swam && state.y > 5.8 && state.z > low + 0.45 && state.grounded(),
            "low {low}, end {state:?}"
        );
    }

    #[test]
    fn reject_truncated_overlapping_or_out_of_bounds_soil_runs() {
        for invalid in [
            vec![1],
            vec![0, 0, 1, 1],
            vec![255, 255, 1, 1],
            vec![123, 12, 1, 1, 123, 12, 1, 1],
            vec![123, 12, 1, 33],
            vec![123, 12, 0],
            vec![123, 12, 2, 1],
            vec![123, 12, 1, 0],
        ] {
            assert_eq!(Excavation::unpack(&invalid), None, "{invalid:?}");
        }
    }
}
