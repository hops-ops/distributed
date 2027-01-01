//! Destructible ground. Half-metre terrain posts carry eleven metres of
//! tenth-metre voxels. Directed charges can leave several supported
//! layers of rock above the deepest floor.
use super::*;
use std::collections::VecDeque;
mod border;
mod column;
use column::{Column, Rock};
pub mod camera;
mod gallery;
mod water;
pub(super) use border::Borders;
pub use border::{merge_strip, valid_strip};
pub use gallery::{Bore, Roof};
pub use water::{DryCuts, Pools, Runoff, Share, WATER_TABLE};

/// Vertical size of a soil voxel in metres.
pub const LAYER: f32 = 0.1;
const LAYERS: u8 = 110;
/// Lowest legal bed, including excavation below a natural reef.
pub const BEDROCK: f32 = drainage::REEF_FLOOR - LAYERS as f32 * LAYER;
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
    /// Optional pairs of lower and upper faces of the rock holding up
    /// water, in layers above the deepest floor. Zeroes mean no shelf.
    pub shelves: Vec<u8>,
    pub roofs: Vec<RoofTile>,
    /// First roof on the next page, or zero for the last page.
    pub next: u16,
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
    pub quarters: u16,
}

#[derive(Clone, Debug, Default, PartialEq, GameRecord)]
pub struct SurveyRequest {
    pub report: EarthReport,
    pub first: u16,
}

// Index and quarter-layer count each fit in two wire bytes. A room
// with several storeys can exceed the prediction buffer in one go.
const PAGE: usize = 3328;
const _: () = {
    assert!(POSTS <= 1 << 14 && POSTS * 5 <= u16::MAX as usize);
    assert!(32 + 3 * POSTS + PAGE * (2 + 4 + 4 + 2) <= distributed_game::prediction::SCRATCH_BYTES);
};

/// Drainage and roof geometry for clients without the native renderer.
/// Reuse the simulation's decoder and supports instead of interpreting
/// run headers, wheel tracks or flood connectivity in JavaScript.
#[game_pure(SurveyEarthFn)]
pub fn survey_earth(request: &SurveyRequest) -> EarthSurvey {
    let report = &request.report;
    let first = usize::from(request.first);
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
            room.survey(first)
        } else {
            Known {
                ctx,
                cuts,
                ..Default::default()
            }
            .survey(first)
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
        let extended = self.empty.iter().enumerate().any(|(i, &d)| {
            d > column::OLD_DEPTH
                || (d != 0 && self.has_gallery() && !self.column(i).legacy(apron(i)))
        });
        if extended {
            out.extend(column::VERSION);
        }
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
                let c = self.column(j);
                if extended {
                    c.write(&mut out);
                } else {
                    c.write_legacy(&mut out);
                }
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
        let extended = bytes.starts_with(&column::VERSION);
        if extended {
            bytes = bytes
                .get(column::VERSION.len()..)
                .filter(|b| !b.is_empty())?;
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
                let c = Column::read(&mut bytes, extended, apron(k))?;
                if c.depth == 0 || border::corner(k) {
                    return None;
                }
                if c.wet {
                    inlets.push(k as u16);
                }
                gallery.set(k, c.rock);
                *value = c.depth;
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
            let mut removed = 0u8;
            for layer in next[i]..LAYERS {
                let top = h - f32::from(layer) * LAYER;
                if top < z - reach {
                    break;
                }
                let vertical = (top - LAYER * 0.5 - z) / reach;
                let grit = grid::unit(grid::hash32((i as u32) * 32 + u32::from(layer)));
                if horizontal + vertical * vertical < 0.84 + 0.23 * grit {
                    removed += 1;
                }
            }
            if removed != 0 {
                next[i] += removed;
                queue.push_back(i);
            }
        }
        if queue.is_empty() && !opened {
            return false;
        }
        // Slump the lip outwards after deep or overlapping explosions, then
        // let debris settle against immovable rock and foundations. Each pass
        // is monotone, bounded by the height of each post.
        let deepest = queue.iter().map(|&i| next[i]).max().unwrap_or_default();
        let extent = radius + RADIUS.max(f32::from(deepest) * LAYER / drainage::GRADE);
        let mut changed = queue.clone();
        while let Some(i) = queue.pop_front() {
            let low = base[i] - f32::from(next[i]) * LAYER;
            for j in neighbours(i) {
                let [a, b] = point(j);
                if (a - x).powi(2) + (b - y).powi(2) > extent.powi(2)
                    || base[j] == HOLE
                    || (base[i] - base[j]).abs() > RISE
                {
                    continue;
                }
                let required = ((base[j] - low - RISE) / LAYER).ceil() as u8;
                let depth = required.min(LAYERS);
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

impl RoomMovement {
    /// Resolve a blast against the resident floor. The caller owns hit
    /// testing and publishes the resulting settled state.
    pub fn excavate(&mut self, at: [f32; 3]) -> bool {
        self.excavate_radius(at, RADIUS)
    }

    /// Its layout but for the steps and podiums of which nothing stands any more: those
    /// that do keep the ground below them.
    fn standing(&self) -> PitRoomLayout {
        let stones: Vec<_> = (self.ruin.iter())
            .flat_map(|plan| {
                let stands = self.stands.iter().flat_map(|(pieces, _)| pieces);
                stands.map(|piece| piece.center(plan))
            })
            .collect();
        let stands = |x0: f32, y0: f32, x1: f32, y1: f32| {
            let on = |[x, y, _]: &[f32; 3]| (x0..x1).contains(x) && (y0..y1).contains(y);
            stones.iter().any(on)
        };
        let mut layout = self.layout.clone();
        (layout.platforms).retain(|p| p.height == 0. || stands(p.x0, p.y0, p.x1, p.y1));
        (layout.ramps).retain(|r| r.height == 0. || stands(r.x0, r.y0, r.x1, r.y1));
        layout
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
        let layout = self.standing();
        // A blast can erase the very tracks supporting a parked vehicle.
        let prior_ruts = self.excavation.ruts.clone();
        let had_roofs = self.excavation.gallery.has_roofs();
        let changed = self.excavation.carve(
            field,
            ctx,
            border::pins(ctx, &layout, &self.sites, &mut self.borders),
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

    /// Update a client's watched street from the last received survey.
    /// A destination mesh can be available before its first packet. Once
    /// observed, even an empty survey supersedes that mesh until it catches up.
    pub fn sync_observed_ground(&mut self, displayed: &Excavation, levels: &Pools) {
        let (next, pools) = KNOWN.with_borrow(|rooms| {
            let (cuts, pools) = rooms
                .iter()
                .rev()
                .find(|r| r.ctx == self.context)
                .map_or((displayed, levels), |r| (&r.cuts, &r.pools));
            ((self.cuts() != cuts).then(|| cuts.clone()), pools.clone())
        });
        if let Some(next) = next {
            self.set_cuts(next);
        }
        // A recut creates a new bed. Apply the matching water after it,
        // including a water-only change since the last prediction.
        if !self.dry.pools().same_observation(&pools) {
            self.dry.set_pools(pools);
        }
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
        self.excavation
            .gallery
            .settle(original.samples(), &self.excavation.empty);
        self.dry = DryCuts::survey(&self.excavation, original.samples());
        self.excavation
            .remember_inlets(self.context, original.samples());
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
                        .roofs_at(bed.samples(), at)
                        .find(|roof| roof.top <= v.z + STONE_STEP)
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
    pools: Pools,
    // Only Babylon needs a separate bed for its camera and combat decals.
    // The native renderer has both of these for the visible mesh.
    original: std::cell::OnceCell<RoomTerrain>,
    display: std::cell::OnceCell<(RoomTerrain, DryCuts)>,
}

impl Known {
    fn display(&self) -> &(RoomTerrain, DryCuts) {
        self.display.get_or_init(|| {
            let original = self.original.get_or_init(|| terrain(&self.ctx));
            let mut dry = DryCuts::survey(&self.cuts, &original.heights);
            dry.set_pools(self.pools.clone());
            (self.cuts.surface(original), dry)
        })
    }
    fn survey(&self, first: usize) -> EarthSurvey {
        let (bed, dry) = self.display();
        let cuts = &self.cuts;
        let layers = cuts
            .empty
            .iter()
            .take(if first == 0 { POSTS } else { 0 })
            .enumerate()
            .map(|(i, &d)| if dry.sealed(i) { -(d as i8) } else { d as i8 })
            .collect();
        let mut roofs = Vec::new();
        let mut next = 0;
        if cuts.has_gallery() {
            let all = cuts.roofs(&bed.heights);
            if all.len() > first + PAGE {
                next = (first + PAGE) as u16;
            }
            for roof in all.into_iter().skip(first).take(PAGE) {
                roofs.push(RoofTile {
                    post: roof.post as u16,
                    base: roof.base,
                    top: roof.top,
                    quarters: (roof.depth * (4. / LAYER)).round() as u16,
                });
            }
        }
        EarthSurvey {
            layer: LAYER,
            layers,
            shelves: if first == 0 {
                dry.shelf_layers(&bed.heights)
            } else {
                Vec::new()
            },
            roofs,
            next,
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

pub(super) fn known_pools(ctx: &PitRoomContext, apply: impl FnOnce(&Pools)) {
    KNOWN.with_borrow(|rooms| {
        if let Some(room) = rooms.iter().find(|r| r.ctx == *ctx) {
            apply(&room.pools);
        }
    });
}

pub(super) fn water_level(ctx: PitRoomContext, p: [f32; 2], feet: f32, stage: f32) -> f32 {
    KNOWN.with_borrow(|rooms| {
        rooms
            .iter()
            .find(|r| r.ctx == ctx && (!r.cuts.is_empty() || !r.pools.is_empty()))
            .map_or(stage, |r| r.display().1.level_at_feet(p, feet, stage))
    })
}

#[derive(Clone, Debug, Default, PartialEq, GameRecord)]
pub struct PoolReport {
    pub seed: u32,
    pub x: i32,
    pub y: i32,
    pub pools: Vec<u8>,
}

#[game_pure(TellPoolsFn)]
pub fn tell_pools(report: &PoolReport) -> bool {
    let ctx = PitRoomContext {
        seed: report.seed,
        x: report.x,
        y: report.y,
    };
    observe_pools(ctx, &report.pools)
}

/// A water-only change leaves the terrain, supports and aiming BVH alone.
pub fn observe_pools(ctx: PitRoomContext, bytes: &[u8]) -> bool {
    let Some(pools) = Pools::unpack(bytes) else {
        return false;
    };
    for cache in [&PREDICTED_ROOM, &AIMED_ROOM] {
        cache.with_borrow_mut(|slot| {
            if let Some(room) = slot.as_mut().filter(|r| r.context == ctx) {
                room.dry.set_pools(pools.clone());
            }
        });
    }
    KNOWN.with_borrow_mut(|rooms| {
        if let Some(r) = rooms.iter_mut().find(|r| r.ctx == ctx) {
            if let Some((_, dry)) = r.display.get_mut() {
                dry.set_pools(pools.clone());
            }
            r.pools = pools;
        }
    });
    true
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
        // A connected pond can move even in an unedited neighbour. Keep
        // the same 25 room slots and insertion order as the client.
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
            room.pools = Pools::default();
        }
        rooms.push(room);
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
    fn a_watched_street_uses_the_last_water_level_before_the_mesh_catches_up() {
        let mut road = RoomMovement::new(ORIGIN);
        let ground = Excavation::default();
        let level = |mm: i16| {
            let [low, high] = mm.to_le_bytes();
            [1, 1, 1, low, high]
        };
        let displayed = Pools::unpack(&level(-25)).unwrap();
        road.sync_observed_ground(&ground, &displayed);
        assert!(road.dry.pools().same_observation(&displayed));

        observe(ORIGIN, ground.clone());
        let wet = level(-70);
        assert!(observe_pools(ORIGIN, &wet));
        road.sync_observed_ground(&ground, &displayed);
        assert_eq!(road.dry.pools(), &Pools::unpack(&wet).unwrap());
        assert!(observe_pools(ORIGIN, &[]));
        road.sync_observed_ground(&ground, &displayed);
        assert!(road.dry.pools().is_empty());
    }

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
                    assert!(h >= BEDROCK - 1e-5);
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
    fn the_ground_below_a_podium_gives_way_once_its_stones_are_gone() {
        use crate::mobpit::ruin::PiecesReport;
        use distributed_game_world::masonry::{wire, Piece};
        let rooms = (0..40).map(|i| RoomMovement::new(PitRoomContext { x: i, ..ORIGIN }));
        let mut dug = 0;
        for mut room in rooms {
            let Some(podium) = room.layout.platforms.iter().find(|p| p.height > 0.5) else {
                continue;
            };
            let podium = [podium.x0, podium.y0, podium.x1, podium.y1];
            let [x0, y0, x1, y1] = podium;
            let at = [0.5 * (x0 + x1), 0.5 * (y0 + y1)];
            let plan = room.ruin.clone().expect("a podium has stones");
            let on = |p: &Piece| {
                let [x, y, _] = p.center(&plan);
                (x0..x1).contains(&x) && (y0..y1).contains(&y)
            };
            let stands: Vec<_> = room.stands.iter().flat_map(|s| s.0.clone()).collect();
            let few = stands.iter().copied().filter(|p| !on(p));
            // One of its stones is enough to keep the ground.
            let last = stands.iter().copied().find(on);
            let height = |room: &RoomMovement| room.ground.terrain().unwrap().height_at(at);
            let before = height(&room);
            for (stands, keeps) in [
                (few.clone().chain(last).collect(), true),
                (few.collect(), false),
            ] {
                let stands: Vec<Piece> = stands;
                room.tell(&PiecesReport {
                    damage: wire::pack_damage(&plan, &stands).concat(),
                    ..PiecesReport::default()
                });
                room.excavate_radius([at[0], at[1], before.unwrap().0], 2. * RADIUS);
                assert_eq!(height(&room) == before, keeps, "{:?}", room.context);
            }
            dug += 1;
        }
        assert!(dug > 5, "{dug}");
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
    fn dry_pits_stay_masked_until_the_first_water_observation() {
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
        assert!(linked.contains(at(0)) && linked.contains(at(10)));
        cuts.empty[center + 10] = 76;
        let full = DryCuts::survey(&cuts, &base);
        assert!(full.contains(at(10)));
    }

    #[test]
    fn collapsed_roof_no_longer_separates_water_from_the_floor_below() {
        let center = POSTS / 2;
        let original = vec![0.; POSTS];
        let mut room = RoomMovement::new(ORIGIN);
        room.original = Some(Heightfield::from_samples(
            [-22., -22.],
            TERRAIN_CELL,
            SIDE,
            SIDE,
            original.clone(),
        ));
        let mut cuts = Excavation {
            empty: vec![0; POSTS],
            ..Default::default()
        };
        for i in [center, center - 1, center + 1, center - SIDE, center + SIDE] {
            cuts.empty[i] = 50;
        }
        cuts.gallery.set(
            center,
            Rock {
                slabs: (1u128 << 25) - (1u128 << 5),
                lined: true,
            },
        );
        assert!(DryCuts::survey(&cuts, &original).below_pool(point(center), -4.));
        room.set_cuts(cuts);
        assert!(!room.cuts().gallery.has_roofs());
        assert!(!room.dry_cuts().below_pool(point(center), -4.));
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
    fn cross_an_isolated_double_cut_and_climb_out_without_jumping() {
        let mut room = RoomMovement::new(ORIGIN);
        for _ in 0..2 {
            let z = room.terrain().surface(7., 0.).unwrap().0;
            assert!(room.excavate([7., 0., z]));
        }
        let mut runoff = Runoff::default();
        runoff.recut(&mut room, |_| BASIN.level());
        for _ in 0..120 {
            runoff.advance(&mut room, |_| BASIN.level());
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
            !swam && state.y > 5.8 && state.z > low + 0.45 && state.grounded(),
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
