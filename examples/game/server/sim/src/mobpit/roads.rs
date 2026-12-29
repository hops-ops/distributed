//! Shared road occupancy on the Mob Pit terrain lattice.
use super::{
    drainage::BASIN,
    living::{Sites, EMBARK_DEPTH, SKIFF_CLEARANCE_RADIUS},
    ruin::Site,
    PitRoomContext, PitRoomLayout, RoomTerrain, DOOR_HALF, DWELLING_FOUNDATION_LOOK,
};
use crate::{
    arena::{HALF, PLAYER_RADIUS},
    grid,
};
use distributed_game_world::{
    ecology::MAX_RISE,
    settlement::{plan_settlement, ObjectKind, ObjectSite, Recipe, Region, SiteSurvey},
};
use std::{cmp::Reverse, collections::BinaryHeap};

pub fn region(biome: u8) -> Region {
    match biome {
        0 => Region::Highlands,
        1 => Region::Steppe,
        2 => Region::Forest,
        _ => Region::Meadow,
    }
}

/// Survey an entire site's reserved circle, including shoreline access.
/// Heights and slopes come from the same field that players stand on.
fn site_surveys(terrain: &RoomTerrain, sites: &[ObjectSite]) -> Vec<SiteSurvey> {
    let wet = terrain
        .heights
        .iter()
        .enumerate()
        .filter_map(|(i, &h)| {
            (h > -100. && h < BASIN.level()).then_some([
                terrain.min_x + (i % usize::from(terrain.nx)) as f32 * terrain.cell,
                terrain.min_y + (i / usize::from(terrain.nx)) as f32 * terrain.cell,
            ])
        })
        .collect::<Vec<_>>();
    sites
        .iter()
        .map(|site| {
            let [x, z] = site.center;
            let (elevation, _) = terrain.surface(x, z).unwrap_or_default();
            let mut dry = 0.;
            let mut access = 0.;
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for i in 0..9 {
                let a = std::f32::consts::TAU * i as f32 / 8.;
                let r = if i == 8 { 0. } else { site.radius };
                if i < 8 {
                    let r = site.radius + 1.8;
                    if terrain
                        .surface(x + r * a.cos(), z + r * a.sin())
                        .is_some_and(|(h, slope)| {
                            h > BASIN.level() + 0.09 && slope[0].hypot(slope[1]) < 0.65
                        })
                    {
                        access += 1.;
                    }
                }
                if let Some((h, _)) = terrain.surface(x + r * a.cos(), z + r * a.sin()) {
                    lo = lo.min(h);
                    hi = hi.max(h);
                    if h > BASIN.level() + 0.06 {
                        dry += 1.;
                    }
                }
            }
            let water_distance = wet
                .iter()
                .map(|p| (p[0] - x).hypot(p[1] - z))
                .fold(24., f32::min);
            let gate_distance = [(HALF, 0.), (-HALF, 0.), (0., HALF), (0., -HALF)]
                .into_iter()
                .map(|(u, v)| (u - x).hypot(v - z))
                .fold(50., f32::min);
            SiteSurvey {
                elevation,
                slope: ((hi - lo) / (2. * site.radius)).max(0.),
                water_distance,
                gate_distance,
                dry_fraction: dry / 9.,
                access_fraction: access / 8.,
            }
        })
        .collect()
}

fn object_sites(layout: &PitRoomLayout) -> Vec<ObjectSite> {
    layout
        .obstacles
        .iter()
        .map(|o| ObjectSite {
            center: [o.x, o.y],
            radius: o.r,
            kind: match o.look {
                1 | super::temple::UNLISTED_LOOK => ObjectKind::Boulder,
                2 => ObjectKind::Tree,
                3 => ObjectKind::Crystal,
                DWELLING_FOUNDATION_LOOK => ObjectKind::Foundation,
                _ => ObjectKind::Column,
            },
        })
        .collect()
}

/// A solid site where a facade can be tried out: cover on dry ground that one
/// gets to. Trees, crystals, hearths and buildings stay what they are.
pub fn preview_site(
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    recipes: &[Recipe],
) -> Option<usize> {
    let sites = object_sites(layout);
    let surveys = site_surveys(terrain, &sites);
    (0..sites.len())
        .filter(|&i| {
            matches!(recipes[i], Recipe::Column | Recipe::Boulder)
                && sites[i].radius >= 0.8
                && surveys[i].dry_fraction >= 0.78
                && surveys[i].slope < 0.5
        })
        .max_by(|&a, &b| {
            let order = sites[a].radius.total_cmp(&sites[b].radius);
            order.then(b.cmp(&a))
        })
}

/// Select what stands on the reserved sites before building the road network,
/// vegetation masks or mesh. The world location hint can ask the same questions
/// for an unstreamed tile.
pub fn settlement_recipes(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Vec<Recipe> {
    let sites = object_sites(layout);
    recipes(ctx, layout, &sites, &site_surveys(terrain, &sites))
}

/// The obstacles that are trees. That takes no survey of the ground.
pub fn trees(ctx: &PitRoomContext, layout: &PitRoomLayout) -> Vec<usize> {
    let recipes = recipes(ctx, layout, &object_sites(layout), &[]);
    let trees = recipes.iter().enumerate();
    trees
        .filter_map(|(i, &recipe)| (recipe == Recipe::Tree).then_some(i))
        .collect()
}

fn recipes(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    sites: &[ObjectSite],
    surveys: &[SiteSurvey],
) -> Vec<Recipe> {
    if layout.pattern == super::city::CITY || layout.pattern == super::CAVERN {
        return sites
            .iter()
            .map(|site| match site.kind {
                ObjectKind::Boulder => Recipe::Boulder,
                ObjectKind::Crystal => Recipe::Crystal,
                _ => Recipe::Altar,
            })
            .collect();
    }
    let seed = grid::mix(ctx.seed, 7219, ctx.x, ctx.y);
    let mut recipes = plan_settlement(seed, region(layout.biome), sites, surveys);
    let high = super::upland::upland(ctx.seed, (ctx.x, ctx.y)).high();
    if high || super::wonders::wood(ctx.seed, (ctx.x, ctx.y)) {
        // Nobody settled up there, but somebody keeps a fire for those who pass.
        let fire = recipes.iter().position(|r| high && *r == Recipe::Altar);
        return sites
            .iter()
            .enumerate()
            .map(|(i, site)| match site.kind {
                _ if fire == Some(i) => Recipe::Altar,
                ObjectKind::Tree => Recipe::Tree,
                ObjectKind::Crystal => Recipe::Crystal,
                _ => Recipe::Boulder,
            })
            .collect();
    }
    let star = super::wonders::fallen_star(ctx, layout);
    if let Some(i) = star {
        recipes[i] = Recipe::RuinedArch;
    }
    recipes
}

const STEP: f32 = 1.;
const GRID: usize = (2. * HALF / STEP) as usize + 1;
pub const TILE: f32 = 0.5;
pub const TILES: usize = (2. * HALF / TILE) as usize;
const UNREACHABLE: u32 = u32::MAX;
const WALK_CLEARANCE: f32 = PLAYER_RADIUS + 0.025;
const DRY_TILE: f32 = -BASIN.bank + 0.025;
const DRY_PATH: f32 = -BASIN.bank + 0.07;
const HIGH_WATER: f32 = -BASIN.bank + MAX_RISE;
const DIRECTIONS: [(i32, i32); 8] = [
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, -1),
    (0, 1),
    (1, -1),
    (1, 0),
    (1, 1),
];

#[derive(Clone, Copy)]
struct Sample {
    height: f32,
    cost: u32,
}

#[derive(Clone, Copy, Debug)]
struct Landing {
    bank: [f32; 2],
    water: [f32; 2],
}

#[derive(Clone, Copy)]
enum Exclusion {
    Rect { min: [f32; 2], max: [f32; 2] },
    Circle { center: [f32; 2], radius: f32 },
}

impl Exclusion {
    fn contains(self, p: [f32; 2], margin: f32) -> bool {
        match self {
            Self::Rect { min, max } => {
                (0..2).all(|i| p[i] >= min[i] - margin && p[i] <= max[i] + margin)
            }
            Self::Circle { center, radius } => distance(p, center) <= radius + margin,
        }
    }
}

fn exclusions(layout: &PitRoomLayout) -> Vec<Exclusion> {
    layout
        .ramps
        .iter()
        .map(|r| Exclusion::Rect {
            min: [r.x0, r.y0],
            max: [r.x1, r.y1],
        })
        .chain(layout.platforms.iter().map(|p| Exclusion::Rect {
            min: [p.x0, p.y0],
            max: [p.x1, p.y1],
        }))
        .chain(layout.holes.iter().map(|h| Exclusion::Rect {
            min: [h.x0, h.y0],
            max: [h.x1, h.y1],
        }))
        .collect()
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn clear(layout: &PitRoomLayout, exclusions: &[Exclusion], p: [f32; 2], clearance: f32) -> bool {
    exclusions.iter().all(|e| !e.contains(p, clearance))
        && layout
            .obstacles
            .iter()
            .all(|o| distance(p, [o.x, o.y]) > o.r + clearance)
}

fn adjacent(node: usize, direction: usize) -> Option<usize> {
    let (x, z) = ((node % GRID) as i32, (node / GRID) as i32);
    let (dx, dz) = DIRECTIONS[direction];
    let (x, z) = (x + dx, z + dz);
    (x >= 0 && z >= 0 && x < GRID as i32 && z < GRID as i32).then(|| z as usize * GRID + x as usize)
}

fn point(node: usize) -> [f32; 2] {
    [
        -HALF + STEP * (node % GRID) as f32,
        -HALF + STEP * (node / GRID) as f32,
    ]
}

pub fn tile_center(tile: usize) -> [f32; 2] {
    [
        -HALF + TILE * (tile % TILES) as f32 + TILE * 0.5,
        -HALF + TILE * (tile / TILES) as f32 + TILE * 0.5,
    ]
}

fn grid_node(p: [f32; 2]) -> usize {
    let col = ((p[0] + HALF) / STEP).round().clamp(0., (GRID - 1) as f32) as usize;
    let row = ((p[1] + HALF) / STEP).round().clamp(0., (GRID - 1) as f32) as usize;
    row * GRID + col
}

fn distance_segment_squared(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dz = b[1] - a[1];
    let t =
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / (dx * dx + dz * dz).max(0.001)).clamp(0., 1.);
    (p[0] - (a[0] + t * dx)).powi(2) + (p[1] - (a[1] + t * dz)).powi(2)
}

// One survey of the full half-metre paving grid. Its actual corner heights
// are also the terrain used for the pavement mesh, so an accepted routing
// edge cannot disappear later when the underlying tile is validated.
fn paving_tiles(
    layout: &PitRoomLayout,
    exclusions: &[Exclusion],
    ground: &RoomTerrain,
) -> Vec<bool> {
    let side = TILES + 1;
    let corners: Vec<_> = (0..side * side)
        .map(|i| {
            ground
                .surface(
                    -HALF + (i % side) as f32 * TILE,
                    -HALF + (i / side) as f32 * TILE,
                )
                .is_some_and(|(h, _)| h >= DRY_TILE)
        })
        .collect();
    (0..TILES * TILES)
        .map(|tile| {
            let corner = tile / TILES * side + tile % TILES;
            [corner, corner + 1, corner + side, corner + side + 1]
                .into_iter()
                .all(|i| corners[i])
                && clear(layout, exclusions, tile_center(tile), TILE * 0.71)
        })
        .collect()
}

fn paving_at(tiles: &[bool], p: [f32; 2]) -> bool {
    // On a tile boundary require both adjacent tiles; on a diagonal grid
    // corner require all four. The visible path then has four-connected
    // coverage along the entire segment rather than touching at a point.
    [-0.001, 0.001].into_iter().all(|dx| {
        [-0.001, 0.001].into_iter().all(|dz| {
            let x = ((p[0] + dx + HALF) / TILE).floor() as i32;
            let z = ((p[1] + dz + HALF) / TILE).floor() as i32;
            x < 0
                || z < 0
                || x >= TILES as i32
                || z >= TILES as i32
                || tiles[z as usize * TILES + x as usize]
        })
    })
}

fn segment_hits_box(a: [f32; 2], b: [f32; 2], min: [f32; 2], max: [f32; 2], radius: f32) -> bool {
    let mut lo = 0_f32;
    let mut hi = 1_f32;
    for axis in 0..2 {
        let d = b[axis] - a[axis];
        let lower = min[axis] - radius;
        let upper = max[axis] + radius;
        if d.abs() < 1e-6 {
            if a[axis] < lower || a[axis] > upper {
                return false;
            }
        } else {
            let t0 = (lower - a[axis]) / d;
            let t1 = (upper - a[axis]) / d;
            lo = lo.max(t0.min(t1));
            hi = hi.min(t0.max(t1));
            if lo > hi {
                return false;
            }
        }
    }
    true
}

struct WalkSurvey<'a> {
    layout: &'a PitRoomLayout,
    exclusions: &'a [Exclusion],
    ground: &'a RoomTerrain,
    tiles: &'a [bool],
}

impl WalkSurvey<'_> {
    fn clear_segment(&self, a: [f32; 2], b: [f32; 2], radius: f32) -> bool {
        let misses = |center, r: f32| distance_segment_squared(center, a, b) > (r + radius).powi(2);
        self.layout
            .obstacles
            .iter()
            .all(|o| misses([o.x, o.y], o.r))
            && self.exclusions.iter().all(|e| match *e {
                Exclusion::Circle { center, radius: r } => misses(center, r),
                Exclusion::Rect { min, max } => !segment_hits_box(a, b, min, max, radius),
            })
    }

    fn segment(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        self.segment_height(a, b).is_some()
    }

    fn segment_height(&self, a: [f32; 2], b: [f32; 2]) -> Option<f32> {
        if !self.clear_segment(a, b, WALK_CLEARANCE) {
            return None;
        }
        let steps = ((distance(a, b) / 0.24).ceil() as usize).max(1);
        // Include actual half-metre lattice and diagonal crossings as
        // well as the finer swept substeps. Cardinal links span exactly
        // two tiles; diagonal links cross an exact tile corner halfway.
        let steps = steps.div_ceil(2) * 2;
        let mut low = f32::INFINITY;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let (h, slope) = self.ground.surface(p[0], p[1])?;
            if h < DRY_PATH || slope[0].hypot(slope[1]) > 0.69 || !paving_at(self.tiles, p) {
                return None;
            }
            low = low.min(h);
        }
        Some(low)
    }

    // Survey a traversable bank and an actual open skiff-sized pocket at
    // low water. The shore path ends on dry land; it adds no new pier or
    // supporting collision surface. A steep cliff never qualifies.
    fn landing(&self, bank: [f32; 2], direction: [f32; 2]) -> Option<Landing> {
        let at = |d: f32| [bank[0] + direction[0] * d, bank[1] + direction[1] * d];
        let near = at(1.5);
        if self
            .ground
            .surface(near[0], near[1])
            .is_none_or(|(h, _)| h > HIGH_WATER + 0.05)
        {
            return None;
        }
        for distance in [2.5, 3., 3.5, 4., 4.5] {
            let water = at(distance);
            if water[0].abs().max(water[1].abs()) > HALF - SKIFF_CLEARANCE_RADIUS {
                break;
            }
            if self
                .ground
                .surface(water[0], water[1])
                .is_none_or(|(h, _)| h > BASIN.level() - EMBARK_DEPTH)
            {
                continue;
            }
            if !clear(self.layout, self.exclusions, water, SKIFF_CLEARANCE_RADIUS) {
                continue;
            }
            let hull_wet = [[0., 0.], [-1.1, 0.], [1.1, 0.], [0., 0.62], [0., -0.62]]
                .into_iter()
                .all(|[along, across]| {
                    let p = [
                        water[0] + direction[0] * along - direction[1] * across,
                        water[1] + direction[1] * along + direction[0] * across,
                    ];
                    self.ground
                        .surface(p[0], p[1])
                        .is_some_and(|(h, _)| h <= BASIN.level() - 0.24)
                });
            if !hull_wet || !self.clear_segment(bank, water, WALK_CLEARANCE) {
                continue;
            }
            let safe = (0..=(distance / 0.25) as usize).all(|i| {
                let p = at(i as f32 * 0.25);
                self.ground
                    .surface(p[0], p[1])
                    .is_some_and(|(_, slope)| slope[0].hypot(slope[1]) <= 0.72)
            });
            if safe {
                return Some(Landing { bank, water });
            }
        }
        None
    }

    fn links(&self, samples: &[Option<Sample>]) -> Vec<Links> {
        let mut links = vec![Links::default(); samples.len()];
        for (node, sample) in samples.iter().enumerate() {
            if sample.is_none() {
                continue;
            }
            for direction in 4..8 {
                let Some(next) = adjacent(node, direction) else {
                    continue;
                };
                if samples[next].is_none() {
                    continue;
                }
                if let Some(h) = self.segment_height(point(node), point(next)) {
                    links[node].valid |= 1 << direction;
                    links[next].valid |= 1 << (7 - direction);
                    if h < HIGH_WATER + 0.025 {
                        links[node].tidal |= 1 << direction;
                        links[next].tidal |= 1 << (7 - direction);
                    }
                }
            }
        }
        links
    }
}

#[derive(Clone, Copy, Default)]
struct Links {
    valid: u8,
    tidal: u8,
}

// Label walkable banks once. A landing serves a building or tended garden
// on its own reachable component, even if that component has no gateway.
fn bank_components(samples: &[Option<Sample>], links: &[Links]) -> Vec<usize> {
    let mut components = vec![usize::MAX; samples.len()];
    for node in 0..samples.len() {
        if samples[node].is_none() || components[node] != usize::MAX {
            continue;
        }
        components[node] = node;
        let mut pending = vec![node];
        while let Some(here) = pending.pop() {
            for direction in 0..8 {
                if links[here].valid & (1 << direction) == 0 {
                    continue;
                }
                let next = adjacent(here, direction).expect("surveyed link");
                if components[next] == usize::MAX {
                    components[next] = node;
                    pending.push(next);
                }
            }
        }
    }
    components
}

/// Rasterize each bounded one-metre path segment into nearby half-metre
/// tiles. Testing only the segment's expanded rectangle preserves the same
/// stroke distance and seam-width rule without scanning the entire room.
fn segment_classes(segments: &[([f32; 2], [f32; 2], f32)]) -> Vec<u8> {
    let mut classes = vec![0; TILES * TILES];
    for &(a, b, width) in segments {
        let margin = width.max(0.95);
        let bounds = |i: usize| {
            let index = |v: f32| ((v + HALF) / TILE - 0.5).clamp(0., (TILES - 1) as f32);
            (index(a[i].min(b[i]) - margin).floor() as usize)
                ..=(index(a[i].max(b[i]) + margin).ceil() as usize)
        };
        for row in bounds(1) {
            for col in bounds(0) {
                let tile = row * TILES + col;
                let p = tile_center(tile);
                let seam_distance = HALF - p[0].abs().max(p[1].abs());
                let width = if seam_distance < 1.5 { 0.95 } else { width };
                if distance_segment_squared(p, a, b) < width * width {
                    classes[tile] = classes[tile].max(if width >= 0.9 { 2 } else { 1 });
                }
            }
        }
    }
    classes
}

/// Doorway coordinates shared by both adjacent owners. Positive inset
/// moves toward this room. The terrain halo supplies the other owner's
/// neighbouring half-metre tile as well.
fn gate_point(edge: usize, lateral: f32, inset: f32) -> [f32; 2] {
    match edge {
        0 => [HALF - inset, lateral],
        1 => [-HALF + inset, lateral],
        2 => [lateral, HALF - inset],
        _ => [lateral, -HALF + inset],
    }
}

fn shared_gate_tile(ground: &RoomTerrain, edge: usize, lateral: f32) -> bool {
    [-TILE, 0., TILE].into_iter().all(|inset| {
        [-TILE * 0.5, TILE * 0.5].into_iter().all(|offset| {
            let [x, z] = gate_point(edge, lateral + offset, inset);
            ground
                .surface(x, z)
                .is_some_and(|(h, _)| h >= BASIN.level() + 0.025)
        })
    })
}

/// The pavement mask is also useful to keep decorative ground cover out of
/// the walking lanes. Approaches point from a site's facade to its path.
pub struct RoadNetwork {
    tiles: Vec<u8>,
    approaches: Vec<Option<f32>>,
    plaza: [f32; 2],
    landings: Vec<Landing>,
}

impl RoadNetwork {
    pub(super) fn empty(sites: usize) -> Self {
        Self {
            tiles: vec![0; TILES * TILES],
            approaches: vec![None; sites],
            plaza: [0.; 2],
            landings: Vec::new(),
        }
    }

    /// Build the road mask from the same recipes and measurements as the renderer.
    pub fn for_room(
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        recipes: &[Recipe],
        sites: &Sites,
    ) -> Self {
        if layout.pattern == super::CAVERN {
            return Self::empty(layout.obstacles.len());
        }
        let garden = sites.garden.map(|garden| {
            let [x, z] = garden.center;
            let [w, d] = if garden.east_west {
                [2.6, 1.8]
            } else {
                [1.8, 2.6]
            };
            ([x - w, z - d], [x + w, z + d])
        });
        Self::plan(
            layout,
            terrain,
            recipes,
            garden,
            sites.smithy,
            sites.tree,
            sites.ledge(),
        )
    }

    pub fn approaches(&self) -> &[Option<f32>] {
        &self.approaches
    }

    pub fn tiles(&self) -> &[u8] {
        &self.tiles
    }

    pub fn plaza(&self) -> [f32; 2] {
        self.plaza
    }

    pub fn plan(
        layout: &PitRoomLayout,
        ground: &RoomTerrain,
        recipes: &[Recipe],
        garden: Option<([f32; 2], [f32; 2])>,
        smithy: Option<[f32; 2]>,
        tree: Option<[f32; 2]>,
        ledges: impl IntoIterator<Item = ([f32; 2], f32, f32)>,
    ) -> Self {
        let mut excluded = exclusions(layout);
        excluded.extend(
            ledges
                .into_iter()
                .map(|(center, radius, _)| Exclusion::Circle { center, radius }),
        );
        if let Some((min, max)) = garden {
            excluded.push(Exclusion::Rect { min, max });
        }
        for (center, radius) in [(smithy, 1.28), (tree, 0.49)] {
            if let Some([x, z]) = center {
                excluded.push(Exclusion::Rect {
                    min: [x - radius, z - radius],
                    max: [x + radius, z + radius],
                });
            }
        }
        let tiles = paving_tiles(layout, &excluded, ground);
        let survey = WalkSurvey {
            layout,
            exclusions: &excluded,
            ground,
            tiles: &tiles,
        };
        let samples = (0..GRID * GRID)
            .map(|node| {
                let p = point(node);
                let (height, slope) = ground.surface(p[0], p[1])?;
                if height < DRY_PATH
                    || slope[0].hypot(slope[1]) > 0.69
                    || !clear(layout, &excluded, p, WALK_CLEARANCE)
                    || !paving_at(&tiles, p)
                {
                    return None;
                }
                // Gate mouths stay within the real doorway. A broader open
                // boundary still uses the central road crossing agreed by its neighbour.
                let edge = p[0].abs().max(p[1].abs()) == HALF;
                if edge && p[0].abs().min(p[1].abs()) > DOOR_HALF - 0.4 {
                    return None;
                }
                let grade = slope[0].hypot(slope[1]);
                Some(Sample {
                    height,
                    cost: ((grade * grade * 85.)
                        + 12. * (0.2 - height).max(0.)
                        + 180. * (HIGH_WATER + 0.06 - height).max(0.))
                        as u32,
                })
            })
            .collect::<Vec<_>>();
        let links = survey.links(&samples);
        let components = bank_components(&samples, &links);
        let mut occupied_nodes = Vec::new();
        let nearest = |p: [f32; 2], radius: f32| {
            samples
                .iter()
                .enumerate()
                .filter(|(_, s)| s.is_some())
                .map(|(node, _)| (node, distance(point(node), p)))
                .filter(|(_, d)| *d <= radius)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(node, _)| node)
        };
        let mut road = Self::empty(recipes.len());
        let houses = layout.obstacles.iter().zip(recipes).filter(|(_, r)| {
            matches!(
                r,
                Recipe::House | Recipe::Market | Recipe::Guildhall | Recipe::Colonnade
            )
        });
        // Draw the village's meeting place toward its actual civic and
        // residential group, but leave the central battle lanes open.
        let (mut centroid, mut weight) = ([0.; 2], 2.);
        for (o, recipe) in houses {
            let w = if matches!(recipe, Recipe::Market | Recipe::Guildhall) {
                2.
            } else {
                1.
            };
            centroid[0] += o.x * w;
            centroid[1] += o.y * w;
            weight += w;
        }
        let hub_target = centroid.map(|v| v / weight);
        let wide = weight >= 5.;
        let Some(hub) = nearest(hub_target, HALF * 1.42) else {
            return road;
        };
        road.plaza = point(hub);
        let mut network = vec![false; samples.len()];
        network[hub] = true;
        let mut segments = Vec::new();
        let street_width = if wide { 1.13 } else { 0.90 };
        let mut mouths = [None; 4];
        for (edge, mouth) in mouths.iter_mut().enumerate() {
            // Both owners test the same actual terrain halo, including the
            // first tile across the seam. A saturated river mouth cannot
            // acquire pavement from either owner.
            let crossing = [0., -1., 1., -2., 2.].into_iter().find(|&lateral| {
                let [x, z] = gate_point(edge, lateral, 0.);
                ground
                    .surface(x, z)
                    .is_some_and(|(h, _)| h >= BASIN.level() + 0.10)
                    && shared_gate_tile(ground, edge, lateral)
            });
            *mouth = crossing;
            let crossing = crossing.map(|v| grid_node(gate_point(edge, v, 0.)));
            if let Some(node) = crossing.filter(|&n| samples[n].is_some()) {
                let mut approach = vec![node];
                let [x, z] = point(node);
                let inward = match edge {
                    0 => [-1., 0.],
                    1 => [1., 0.],
                    2 => [0., -1.],
                    _ => [0., 1.],
                };
                for k in [1., 2.] {
                    let next = grid_node([x + k * inward[0], z + k * inward[1]]);
                    let previous = *approach.last().expect("gate mouth");
                    if samples[next].is_none() || !survey.segment(point(previous), point(next)) {
                        break;
                    }
                    approach.push(next);
                }
                let inner = *approach.last().expect("gate mouth");
                if let Some(path) = route(inner, &network, &samples, &links) {
                    append(&mut network, &mut segments, &path, street_width);
                }
                // Each reachable bank can have its own pedestrian network.
                // The first gateway on an isolated bank seeds its local path.
                append(&mut network, &mut segments, &approach, 0.95);
            }
        }
        let village = super::village::sites(layout, recipes, ground);
        for (i, (o, recipe)) in layout.obstacles.iter().zip(recipes).enumerate() {
            if !recipe.building() {
                continue;
            }
            let center = [o.x, o.y];
            // One gets to a door from the front.
            let before = |p: [f32; 2], d: f32| {
                village[i].is_none_or(|site| {
                    let [dx, dy] = Site::facing(site.turn);
                    (p[0] - o.x) * dx + (p[1] - o.y) * dy > 0.86 * d
                })
            };
            let mut candidates = samples
                .iter()
                .enumerate()
                .filter(|(_, s)| s.is_some())
                .filter_map(|(node, _)| {
                    let p = point(node);
                    let d = distance(p, center);
                    if d < o.r + 0.4 || d > o.r + 1.65 || !before(p, d) {
                        return None;
                    }
                    let path_distance = network
                        .iter()
                        .enumerate()
                        .filter(|(_, in_path)| **in_path)
                        .map(|(n, _)| distance(p, point(n)))
                        .fold(f32::INFINITY, f32::min);
                    Some((node, d * 1.65 + path_distance * 0.72))
                })
                .collect::<Vec<_>>();
            candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
            let path = candidates
                .iter()
                .take(12)
                .find_map(|&(node, _)| route(node, &network, &samples, &links))
                .or_else(|| candidates.first().map(|&(node, _)| vec![node]));
            if let Some(path) = path {
                let approach = point(path[0]);
                occupied_nodes.push(path[0]);
                // Frame::point rotates local +Z toward negative X.
                road.approaches[i] = Some(-(approach[0] - o.x).atan2(approach[1] - o.y));
                let width = if matches!(
                    recipe,
                    Recipe::Guildhall | Recipe::Market | Recipe::Colonnade
                ) {
                    0.88
                } else {
                    0.65
                };
                append(&mut network, &mut segments, &path, width);
                // Continue the paving to the same circle as the collidable
                // doorstep, even when the nearest routing node is off-grid.
                let d = distance(approach, center);
                let landing = [0, 1]
                    .map(|axis| center[axis] + (approach[axis] - center[axis]) * (o.r + 0.68) / d);
                if survey.segment(approach, landing) {
                    segments.push((approach, landing, width));
                }
            }
        }
        // Tended plots and the orchard join the same pedestrian network
        // from the outside of their reserved soil, never through the beds.
        let mut destinations = Vec::new();
        if let Some(center) = smithy {
            destinations.push((vec![center], 3.8));
        }
        if let Some(center) = tree {
            destinations.push((vec![center], 2.4));
        }
        if let Some((min, max)) = garden {
            let mid = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
            destinations.push((
                vec![
                    [min[0] - 0.8, mid[1]],
                    [max[0] + 0.8, mid[1]],
                    [mid[0], min[1] - 0.8],
                    [mid[0], max[1] + 0.8],
                ],
                1.9,
            ));
        }
        for (targets, radius) in destinations {
            let mut candidates: Vec<_> = samples
                .iter()
                .enumerate()
                .filter_map(|(n, s)| {
                    let sample = s.as_ref()?;
                    let d = targets
                        .iter()
                        .map(|&p| distance(point(n), p))
                        .fold(f32::INFINITY, f32::min);
                    (d <= radius).then_some((n, d + 0.018 * sample.cost as f32))
                })
                .collect();
            candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
            let path = candidates
                .iter()
                .take(12)
                .find_map(|&(node, _)| route(node, &network, &samples, &links))
                .or_else(|| candidates.first().map(|&(node, _)| vec![node]));
            if let Some(path) = path {
                occupied_nodes.push(path[0]);
                append(&mut network, &mut segments, &path, 0.64);
            }
        }
        // A few safe launch pockets serve the occupied banks. Survey only
        // where genuinely navigable water exists, and favor actual homes.
        if !occupied_nodes.is_empty()
            && ground
                .heights
                .iter()
                .any(|&h| h > -100. && h <= BASIN.level() - EMBARK_DEPTH)
        {
            let mut candidates = Vec::new();
            for (node, sample) in samples.iter().enumerate() {
                let Some(sample) = sample else { continue };
                let bank = point(node);
                let component = components[node];
                let nearby = occupied_nodes
                    .iter()
                    .copied()
                    .filter(|&n| components[n] == component)
                    .map(|n| distance(point(n), bank))
                    .fold(f32::INFINITY, f32::min);
                if !nearby.is_finite()
                    || sample.height < HIGH_WATER + 0.025
                    || sample.height > HIGH_WATER + 0.72
                    || bank[0].abs().max(bank[1].abs()) > HALF - 2.
                {
                    continue;
                }
                for (dx, dz) in DIRECTIONS {
                    let length = (dx as f32).hypot(dz as f32);
                    let direction = [dx as f32 / length, dz as f32 / length];
                    let Some(landing) = survey.landing(bank, direction) else {
                        continue;
                    };
                    let score =
                        nearby + distance(bank, landing.water) * 0.55 + sample.cost as f32 * 0.01;
                    candidates.push((node, landing, score));
                    break;
                }
            }
            candidates.sort_by(|a, b| a.2.total_cmp(&b.2));
            let mut served = Vec::new();
            for (node, landing, _) in candidates {
                if served.contains(&components[node]) {
                    continue;
                }
                if road
                    .landings
                    .iter()
                    .any(|old| distance(old.bank, landing.bank) < 8.)
                {
                    continue;
                }
                if let Some(path) = route(node, &network, &samples, &links) {
                    append(&mut network, &mut segments, &path, 0.62);
                    road.landings.push(landing);
                    served.push(components[node]);
                    if road.landings.len() == 3 {
                        break;
                    }
                }
            }
        }
        if segments.is_empty() && mouths.iter().all(Option::is_none) {
            return road;
        }
        let plaza = wide
            && segments
                .iter()
                .any(|&(a, b, _)| a == road.plaza || b == road.plaza);
        let classes = segment_classes(&segments);
        for (tile, &segment_class) in classes.iter().enumerate() {
            let p = tile_center(tile);
            let seam_distance = HALF - p[0].abs().max(p[1].abs());
            let lateral = p[0].abs().min(p[1].abs());
            if seam_distance < 1. && lateral > DOOR_HALF {
                continue;
            }
            // Fix the actual edge row to the agreed crossing instead of
            // allowing differing room density, turns or plaza widths to
            // change the road's join between neighbouring chunks.
            let class = if seam_distance < TILE {
                let (edge, lateral) = if p[0].abs() > p[1].abs() {
                    (usize::from(p[0] < 0.), p[1])
                } else {
                    (2 + usize::from(p[1] < 0.), p[0])
                };
                if mouths[edge].is_some_and(|center| {
                    (lateral - center).abs() < 0.95 && shared_gate_tile(ground, edge, lateral)
                }) {
                    2
                } else {
                    0
                }
            } else if road.landings.iter().any(|l| distance(p, l.bank) < 0.93) {
                4
            } else if plaza && distance(p, road.plaza) < 2.25 {
                3
            } else {
                segment_class
            };
            if tiles[tile] {
                road.tiles[tile] = class;
            }
        }
        road
    }

    pub fn covers(&self, p: [f32; 2]) -> bool {
        if p.into_iter().any(|v| !(-HALF..HALF).contains(&v)) {
            return false;
        }
        let col = ((p[0] + HALF) / TILE) as usize;
        let row = ((p[1] + HALF) / TILE) as usize;
        self.tiles[row * TILES + col] != 0
    }
}

fn append(
    network: &mut [bool],
    segments: &mut Vec<([f32; 2], [f32; 2], f32)>,
    path: &[usize],
    width: f32,
) {
    for &node in path {
        network[node] = true;
    }
    if let [node] = path {
        let p = point(*node);
        segments.push((p, p, width));
    }
    for pair in path.windows(2) {
        segments.push((point(pair[0]), point(pair[1]), width));
    }
}

fn route(
    start: usize,
    network: &[bool],
    samples: &[Option<Sample>],
    links: &[Links],
) -> Option<Vec<usize>> {
    let mut best = vec![UNREACHABLE; samples.len()];
    let mut came = vec![usize::MAX; samples.len()];
    let mut queue = BinaryHeap::new();
    best[start] = 0;
    queue.push(Reverse((0u32, start)));
    while let Some(Reverse((cost, node))) = queue.pop() {
        if cost != best[node] {
            continue;
        }
        if network[node] {
            let mut path = vec![node];
            while *path.last()? != start {
                path.push(came[*path.last()?]);
            }
            path.reverse();
            return Some(path);
        }
        let here = samples[node]?;
        for (direction, (dx, dz)) in DIRECTIONS.into_iter().enumerate() {
            if links[node].valid & (1 << direction) == 0 {
                continue;
            }
            let next = adjacent(node, direction).expect("surveyed edge");
            let there = samples[next]?;
            let step = if dx != 0 && dz != 0 { 141 } else { 100 };
            let ascent = ((there.height - here.height).abs() * 80.) as u32;
            let flooded = if links[node].tidal & (1 << direction) != 0 {
                166
            } else {
                0
            };
            let price = cost + step + there.cost + ascent + flooded;
            if price < best[next] {
                best[next] = price;
                came[next] = node;
                queue.push(Reverse((price, next)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{pit_room, Obstacle, DEFAULT_SEED};

    fn settlement(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
    ) -> (Vec<Recipe>, RoadNetwork) {
        let sites = Sites::new(ctx, layout, terrain);
        let recipes = settlement_recipes(ctx, layout, terrain);
        let roads = RoadNetwork::for_room(layout, terrain, &recipes, &sites);
        (recipes, roads)
    }

    #[test]
    fn a_far_room_knows_its_trees_without_a_survey() {
        let mut found = 0;
        for (x, y) in (-7..7).flat_map(|x| [(x, -5), (x, 0), (x, 6)]) {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let recipes = settlement_recipes(&ctx, &layout, &crate::mobpit::terrain(&ctx));
            let real: Vec<_> = (0..recipes.len())
                .filter(|&i| recipes[i] == Recipe::Tree)
                .collect();
            assert_eq!(trees(&ctx, &layout), real, "{x}.{y}");
            found += real.len();
        }
        assert!(found > 50);
    }

    fn layout() -> PitRoomLayout {
        let mut layout = pit_room(&PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        });
        layout.obstacles.clear();
        layout.ramps.clear();
        layout.platforms.clear();
        layout.holes.clear();
        layout
    }

    fn ground(height: impl Fn(f32, f32) -> f32) -> RoomTerrain {
        let n = (TILES + 9) as u16;
        let heights = (0..usize::from(n) * usize::from(n))
            .map(|i| {
                height(
                    -HALF - 2. + (i % usize::from(n)) as f32 * TILE,
                    -HALF - 2. + (i / usize::from(n)) as f32 * TILE,
                )
            })
            .collect();
        RoomTerrain {
            min_x: -HALF - 2.,
            min_y: -HALF - 2.,
            cell: TILE,
            nx: n,
            ny: n,
            heights,
        }
    }

    #[test]
    fn swept_links_do_not_skip_narrow_wet_strips_or_collision_corners() {
        let mut layout = layout();
        let field = ground(|x, _| if (x - 0.5).abs() < 0.01 { -0.60 } else { -0.40 });
        let tiles = paving_tiles(&layout, &[], &field);
        let survey = WalkSurvey {
            layout: &layout,
            exclusions: &[],
            ground: &field,
            tiles: &tiles,
        };
        let a = [0., 0.];
        let b = [1., 0.];
        for p in [a, b] {
            let (h, slope) = field.surface(p[0], p[1]).unwrap();
            assert!(h >= DRY_PATH && slope[0].hypot(slope[1]) <= 0.69);
        }
        assert!(!survey.segment(a, b));
        let from = grid_node(a);
        let to = grid_node(b);
        let mut samples = vec![None; GRID * GRID];
        let sample = Sample {
            height: -0.4,
            cost: 0,
        };
        samples[from] = Some(sample);
        samples[to] = Some(sample);
        let links = survey.links(&samples);
        let mut network = vec![false; samples.len()];
        network[to] = true;
        assert!(route(from, &network, &samples, &links).is_none());
        // The capsule passes near a small pillar between two clear node
        // centres. The swept circle, rather than just its ends, rejects it.
        layout.obstacles.push(Obstacle {
            x: 0.5,
            y: 0.65,
            r: 0.20,
            look: 0,
        });
        let dry = ground(|_, _| 0.2);
        let tiles = paving_tiles(&layout, &[], &dry);
        let survey = WalkSurvey {
            layout: &layout,
            exclusions: &[],
            ground: &dry,
            tiles: &tiles,
        };
        assert!(clear(&layout, &[], a, WALK_CLEARANCE) && clear(&layout, &[], b, WALK_CLEARANCE));
        assert!(!survey.clear_segment(a, b, WALK_CLEARANCE));
    }

    fn connected_tiles(road: &RoadNetwork, at: [f32; 2]) -> Vec<bool> {
        let col = ((at[0] + HALF) / TILE).floor() as usize;
        let row = ((at[1] + HALF) / TILE).floor() as usize;
        let start = row * TILES + col;
        assert_ne!(road.tiles[start], 0);
        let mut seen = vec![false; road.tiles.len()];
        let mut queue = vec![start];
        seen[start] = true;
        while let Some(i) = queue.pop() {
            let (x, z) = ((i % TILES) as i32, (i / TILES) as i32);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (x, z) = (x + dx, z + dz);
                if x < 0 || z < 0 || x >= TILES as i32 || z >= TILES as i32 {
                    continue;
                }
                let j = z as usize * TILES + x as usize;
                if !seen[j] && road.tiles[j] != 0 {
                    seen[j] = true;
                    queue.push(j);
                }
            }
        }
        seen
    }

    #[test]
    fn occupied_bank_paths_connect_real_garden_access_and_navigable_water() {
        let mut layout = layout();
        layout.obstacles.push(Obstacle {
            x: -11.,
            y: -5.,
            r: 1.8,
            look: 4,
        });
        let garden = ([-14., 7.], [-9., 10.]);
        let field = ground(|x, _| (0.25 - 0.52 * (x - 5.).max(0.)).max(-1.5));
        let road = RoadNetwork::plan(
            &layout,
            &field,
            &[Recipe::House],
            Some(garden),
            None,
            None,
            std::iter::empty(),
        );
        assert!(road.approaches[0].is_some());
        assert_eq!(road.landings.len(), 1);
        let landing = road.landings[0];
        assert!(field.surface(landing.bank[0], landing.bank[1]).unwrap().0 >= HIGH_WATER);
        assert!(
            field.surface(landing.water[0], landing.water[1]).unwrap().0
                <= BASIN.level() - EMBARK_DEPTH
        );
        assert!(road.tiles.contains(&4));
        let reached = connected_tiles(&road, landing.bank);
        let house_connected = reached
            .iter()
            .enumerate()
            .any(|(i, &r)| r && distance(tile_center(i), [-11., -5.]) < 3.4);
        let garden_connected = reached.iter().enumerate().any(|(i, &r)| {
            let p = tile_center(i);
            let d = (garden.0[0] - p[0])
                .max(p[0] - garden.1[0])
                .max(0.)
                .hypot((garden.0[1] - p[1]).max(p[1] - garden.1[1]).max(0.));
            r && d > 0. && d < 1.25
        });
        assert!(house_connected && garden_connected);
        assert!(road.tiles.iter().enumerate().all(|(i, &class)| class == 0
            || !Exclusion::Rect {
                min: garden.0,
                max: garden.1
            }
            .contains(tile_center(i), 0.35)));
        assert!(road.tiles.iter().enumerate().all(|(i, &class)| class == 0
            || field
                .surface(tile_center(i)[0], tile_center(i)[1])
                .unwrap()
                .0
                >= DRY_TILE));
    }

    #[test]
    fn surveyed_coastal_homes_receive_reachable_bank_landings() {
        use crate::mobpit::terrain;
        let mut found = 0;
        for (x, y) in [(-14, 15), (11, 8), (21, -21), (20, -20), (6, 8), (6, 9)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let terrain = terrain(&ctx);
            let start = std::time::Instant::now();
            let (_, road) = settlement(&ctx, &layout, &terrain);
            eprintln!(
                "pit.{x}.{y}: {:?} plan, landings {:?}",
                start.elapsed(),
                road.landings
            );
            for l in &road.landings {
                assert!(road.covers(l.bank));
                assert!(
                    terrain.surface(l.water[0], l.water[1]).unwrap().0
                        <= BASIN.level() - EMBARK_DEPTH
                );
                found += 1;
            }
        }
        assert!(
            found > 0,
            "a real water-edge settlement must have a usable landing"
        );
    }

    #[test]
    fn bounded_rasterization_matches_the_full_room_segment_mask() {
        let segments = [
            ([-HALF, 0.], [-HALF + 1., 1.], 0.95),
            ([8.2, 11.0], [7.1, 12.1], 0.65),
            ([-3.0, -5.2], [-2.0, -5.2], 1.13),
            ([0., HALF - 0.25], [0.7, HALF - 1.2], 0.88),
            ([-8.1, -19.7], [-9.1, -18.7], 0.72),
        ];
        let classes = segment_classes(&segments);
        for (tile, &class) in classes.iter().enumerate() {
            let p = tile_center(tile);
            let seam_distance = HALF - p[0].abs().max(p[1].abs());
            let expected =
                segments
                    .iter()
                    .filter_map(|&(a, b, width)| {
                        let width = if seam_distance < 1.5 { 0.95 } else { width };
                        (distance_segment_squared(p, a, b) < width * width)
                            .then_some(if width >= 0.9 { 2 } else { 1 })
                    })
                    .max()
                    .unwrap_or(0);
            assert_eq!(class, expected, "tile {p:?}");
        }
    }

    #[test]
    fn village_paths_feed_a_shared_street_and_plaza() {
        let mut layout = layout();
        for (x, y) in [(-8., 7.), (8., 7.), (5., -8.), (-6., -8.)] {
            layout.obstacles.push(Obstacle {
                x,
                y,
                r: 1.2,
                look: 0,
            });
        }
        let road = RoadNetwork::plan(
            &layout,
            &ground(|_, _| 0.3),
            &[Recipe::House, Recipe::Market, Recipe::House, Recipe::Altar],
            None,
            None,
            None,
            std::iter::empty(),
        );
        assert!(road.approaches[..3].iter().all(Option::is_some));
        assert!(road.approaches[3].is_none());
        for class in 1..=3 {
            assert!(road.tiles.contains(&class));
        }
        let start = road.tiles.iter().position(|&v| v != 0).unwrap();
        let mut visited = vec![false; road.tiles.len()];
        let mut queue = vec![start];
        visited[start] = true;
        while let Some(tile) = queue.pop() {
            let (x, y) = ((tile % TILES) as i32, (tile / TILES) as i32);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= TILES as i32 || ny >= TILES as i32 {
                    continue;
                }
                let next = ny as usize * TILES + nx as usize;
                if road.tiles[next] != 0 && !visited[next] {
                    visited[next] = true;
                    queue.push(next);
                }
            }
        }
        assert!(road
            .tiles
            .iter()
            .zip(visited)
            .all(|(&v, seen)| v == 0 || seen));
    }

    #[test]
    fn neighboring_signed_rooms_agree_on_dry_gate_pavement() {
        use crate::mobpit::{pit_room, terrain};
        let mut wet = 0;
        let mut paved = 0;
        for (x, z) in [(-3, -1), (-11, -12), (22, -16), (-4, 1), (-1, 0), (0, -1)] {
            let a = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y: z,
            };
            let bed_a = terrain(&a);
            let road_a = settlement(&a, &pit_room(&a), &bed_a).1;
            for (dx, dz) in [(1, 0), (0, 1)] {
                let b = PitRoomContext {
                    x: x + dx,
                    y: z + dz,
                    ..a
                };
                let bed_b = terrain(&b);
                let road_b = settlement(&b, &pit_room(&b), &bed_b).1;
                for i in 0..TILES {
                    let lateral = -HALF + (i as f32 + 0.5) * TILE;
                    let (p, q) = if dx == 1 {
                        ([HALF - 0.25, lateral], [-HALF + 0.25, lateral])
                    } else {
                        ([lateral, HALF - 0.25], [lateral, -HALF + 0.25])
                    };
                    if lateral.abs() < DOOR_HALF {
                        let edge = if dx == 1 {
                            [HALF, lateral]
                        } else {
                            [lateral, HALF]
                        };
                        if bed_a
                            .surface(edge[0], edge[1])
                            .is_some_and(|(h, _)| h < BASIN.level())
                        {
                            wet += 1;
                            assert!(!road_a.covers(p) && !road_b.covers(q));
                        }
                        if road_a.covers(p) {
                            paved += 1;
                        }
                    }
                    assert_eq!(
                        road_a.covers(p),
                        road_b.covers(q),
                        "seam ({x},{z}) to ({},{}), lateral {lateral}",
                        b.x,
                        b.y
                    );
                }
            }
        }
        assert!(
            wet > 0 && paved > 0,
            "sample both wet and paved gate seams: wet={wet} paved={paved}"
        );
    }
}
