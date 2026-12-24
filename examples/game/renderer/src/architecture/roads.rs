//! Surveyed pedestrian routes. Routing follows the existing terrain lattice
//! and respects dry banks, cover, stairs, trenches and the doorway clearance.
use super::*;
use distributed_game_world::{architecture::Recipe, ecology::MAX_RISE};
use game_sim::{
    arena::PLAYER_RADIUS,
    mobpit::living::{EMBARK_DEPTH, SKIFF_CLEARANCE_RADIUS},
};
use std::{cmp::Reverse, collections::BinaryHeap};

mod paving;
pub(crate) use paving::Dressing;

const STEP: f32 = 1.;
const GRID: usize = (2. * HALF / STEP) as usize + 1;
const TILE: f32 = 0.5;
const TILES: usize = (2. * HALF / TILE) as usize;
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

fn tile_center(tile: usize) -> [f32; 2] {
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
pub(crate) struct RoadNetwork {
    tiles: Vec<u8>,
    pub(crate) approaches: Vec<Option<f32>>,
    plaza: [f32; 2],
    landings: Vec<Landing>,
}

impl RoadNetwork {
    pub(crate) fn plan(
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
        let mut road = Self {
            tiles: vec![0; TILES * TILES],
            approaches: vec![None; recipes.len()],
            plaza: [0.; 2],
            landings: Vec::new(),
        };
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
        for (i, (o, recipe)) in layout.obstacles.iter().zip(recipes).enumerate() {
            if !recipe.building() {
                continue;
            }
            let center = [o.x, o.y];
            let mut candidates = samples
                .iter()
                .enumerate()
                .filter(|(_, s)| s.is_some())
                .filter_map(|(node, _)| {
                    let p = point(node);
                    let d = distance(p, center);
                    if d < o.r + 0.4 || d > o.r + 1.65 {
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

    pub(crate) fn covers(&self, p: [f32; 2]) -> bool {
        if p[0] < -HALF || p[0] >= HALF || p[1] < -HALF || p[1] >= HALF {
            return false;
        }
        let col = ((p[0] + HALF) / TILE) as usize;
        let row = ((p[1] + HALF) / TILE) as usize;
        self.tiles[row * TILES + col] != 0
    }

    pub(crate) fn pave(
        &self,
        mesh: &mut Architecture,
        ground: &RoomTerrain,
        palette: &Palette,
        seed: u32,
    ) -> Dressing {
        paving::emit(self, mesh, ground, palette, seed)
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
    use game_sim::mobpit::{pit_room, Obstacle, DEFAULT_SEED};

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
        use game_sim::mobpit::terrain;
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
            let (_, road) = super::super::settlement(&ctx, &layout, &terrain, false);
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
    fn paths_exclude_spring_ledge_collision_shapes() {
        let field = ground(|_, _| 0.3);
        let ledges = [([0., 0.], 2.2, 2.8), ([3.7, 3.], 1.1, 2.0)];
        let road = RoadNetwork::plan(&layout(), &field, &[], None, None, None, ledges);
        let mut mesh = Architecture::default();
        road.pave(&mut mesh, &field, &Palette::for_region(Region::Meadow), 9);
        assert!(!mesh.indices.is_empty());
        for &[x, _, z] in mesh.positions.as_chunks::<3>().0 {
            assert!(ledges
                .iter()
                .all(|&(center, radius, _)| distance([x, z], center) >= radius));
        }
    }

    #[test]
    fn surveyed_roads_connect_gate_lanes_and_avoid_reserved_ground() {
        let mut layout = layout();
        layout.obstacles.push(Obstacle {
            x: 5.,
            y: -4.,
            r: 1.4,
            look: 0,
        });
        layout.ramps.push(Ramp {
            x0: -7.,
            x1: -4.,
            y0: -1.5,
            y1: 1.5,
            height: 1.5,
            uphill: 0,
            degrees: 26,
        });
        let field = ground(|x, z| 1. + x * 0.025 - z * 0.01);
        let garden = ([-2., 6.], [2., 9.]);
        let road = RoadNetwork::plan(
            &layout,
            &field,
            &[Recipe::House],
            Some(garden),
            None,
            None,
            std::iter::empty(),
        );
        for point in [[-19.75, 0.25], [19.75, 0.25], [0.25, -19.75], [0.25, 19.75]] {
            assert!(road.covers(point), "missing gate approach at {point:?}");
        }
        assert!(road.approaches[0].is_some());
        let mut mesh = Architecture::default();
        road.pave(&mut mesh, &field, &Palette::for_region(Region::Meadow), 78);
        assert!(!mesh.indices.is_empty());
        for &[x, y, z] in mesh.positions.as_chunks::<3>().0 {
            let rise = y - field.surface(x, z).unwrap().0;
            assert!(
                (rise + 0.010).abs() < 1e-4 || (0.020..=0.10).contains(&rise),
                "only the foot should be embedded, got {rise}"
            );
            assert!(distance([x, z], [5., -4.]) >= 1.4);
            assert!(!((-7. ..=-4.).contains(&x) && (-1.5..=1.5).contains(&z)));
            assert!(
                !(x >= garden.0[0] && x <= garden.1[0] && z >= garden.0[1] && z <= garden.1[1])
            );
        }
        // Another owner with a different room layout retains the same
        // central gate pavement pattern on its shared terrain edge.
        let other = RoadNetwork::plan(
            &super::tests::layout(),
            &field,
            &[],
            None,
            None,
            None,
            std::iter::empty(),
        );
        for i in 0..TILES {
            let z = -HALF + (i as f32 + 0.5) * TILE;
            assert_eq!(road.covers([19.75, z]), other.covers([-19.75, z]));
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
        use game_sim::mobpit::{pit_room, terrain};
        let mut wet = 0;
        let mut paved = 0;
        for (x, z) in [(-3, -1), (-11, -12), (22, -16), (-4, 1), (-1, 0), (0, -1)] {
            let a = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y: z,
            };
            let bed_a = terrain(&a);
            let road_a = super::super::settlement(&a, &pit_room(&a), &bed_a, false).1;
            for (dx, dz) in [(1, 0), (0, 1)] {
                let b = PitRoomContext {
                    x: x + dx,
                    y: z + dz,
                    ..a
                };
                let bed_b = terrain(&b);
                let road_b = super::super::settlement(&b, &pit_room(&b), &bed_b, false).1;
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

    #[test]
    fn paving_stops_at_water_and_leaves_independent_bank_approaches() {
        let field = ground(|x, _| if x.abs() < 1.8 { -1.1 } else { 0.1 });
        let road = RoadNetwork::plan(&layout(), &field, &[], None, None, None, std::iter::empty());
        assert!(road.covers([-19.75, 0.25]));
        assert!(road.covers([19.75, 0.25]));
        let mut mesh = Architecture::default();
        road.pave(&mut mesh, &field, &Palette::for_region(Region::Meadow), 11);
        assert!(!mesh.positions.is_empty());
        assert!(mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| p[1] >= BASIN.level() + 0.025));
    }

    fn irregular_paving_fixture() -> (RoadNetwork, RoomTerrain) {
        let mut road = RoadNetwork {
            tiles: vec![0; TILES * TILES],
            approaches: Vec::new(),
            plaza: [0.; 2],
            landings: Vec::new(),
        };
        for row in 37..43 {
            for col in 34..46 {
                if (col, row) != (40, 39) {
                    road.tiles[row * TILES + col] = 2;
                }
            }
        }
        (road, ground(|_, _| 0.))
    }

    fn dress_paving(
        road: &RoadNetwork,
        field: &RoomTerrain,
        seed: u32,
    ) -> (Architecture, Vec<[f32; 2]>) {
        let mut mesh = Architecture::default();
        let dressing = road.pave(&mut mesh, field, &Palette::for_region(Region::Meadow), seed);
        let mut uv = vec![f32::NAN; mesh.materials.len() * 2];
        dressing.project(&mut uv);
        (mesh, uv.as_chunks::<2>().0.to_vec())
    }

    #[test]
    fn paving_preserves_the_surveyed_footprint_and_a_bounded_mesh() {
        let (road, field) = irregular_paving_fixture();
        let hole = tile_center(39 * TILES + 40);
        let low = tile_center(37 * TILES + 34).map(|v| v - TILE * 0.5);
        let high = tile_center(42 * TILES + 45).map(|v| v + TILE * 0.5);
        let occupied = road.tiles.iter().filter(|&&tile| tile != 0).count();

        for seed in [21, 42, 137] {
            let (mesh, uv) = dress_paving(&road, &field, seed);
            let positions = mesh.positions.as_chunks::<3>().0;
            let triangles = mesh.indices.as_chunks::<3>().0;
            assert!(positions.iter().flatten().all(|v| v.is_finite()));
            assert!(uv.iter().flatten().all(|v| v.is_finite()));
            assert!(
                triangles.len() <= occupied * 36,
                "seed {seed}: too many triangles"
            );
            let mut crown_area = 0.;
            assert!(uv.iter().all(|v| (0.0..=1.0).contains(&v[0])));
            // Every triangle is part of a stone. An exposed backing quad would
            // cover the sand at a bank and the live soil further inland.

            for &triangle in triangles {
                let indices = triangle.map(|i| i as usize);
                let [a, b, c] = indices.map(|i| positions[i]);
                let winding = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
                assert!(
                    winding > 0.,
                    "seed {seed}: inverted or empty triangle {triangle:?}"
                );
                let triangle = [a, b, c].map(|[x, _, z]| [x, z]);
                for [x, z] in triangle {
                    assert!((low[0] - 1e-5..=high[0] + 1e-5).contains(&x));
                    assert!((low[1] - 1e-5..=high[1] + 1e-5).contains(&z));
                }

                // Separating axes detect overlap with the entire missing tile,
                // including triangles whose centroids lie outside it.
                let separated = |[x, z]: [f32; 2]| {
                    let radius = (x.abs() + z.abs()) * (TILE * 0.5 - 1e-5);
                    let project = |p: [f32; 2]| (p[0] - hole[0]) * x + (p[1] - hole[1]) * z;
                    triangle.iter().all(|&p| project(p) >= radius)
                        || triangle.iter().all(|&p| project(p) <= -radius)
                };
                assert!(
                    separated([1., 0.])
                        || separated([0., 1.])
                        || (0..3).any(|i| {
                            let [x, z] = triangle[i];
                            let [u, v] = triangle[(i + 1) % 3];
                            separated([z - v, u - x])
                        }),
                    "seed {seed}: paving entered the excluded tile"
                );

                let center = [(a[0] + b[0] + c[0]) / 3., (a[2] + b[2] + c[2]) / 3.];
                assert!(road.covers(center));
                if uv[indices[0]][0] == 0. {
                    assert!(indices.iter().all(|&i| positions[i][1] > 0.020));
                    crown_area += winding * 0.5;
                } else {
                    assert!(indices.iter().any(|&i| positions[i][1] < 0.0));
                    assert!(indices.iter().any(|&i| positions[i][1] > 0.020));
                }
            }
            let cover = crown_area / (occupied as f32 * TILE * TILE);
            assert!(
                (0.72..0.95).contains(&cover),
                "irregular fitted stones, got {cover}"
            );
        }
    }

    #[test]
    fn paving_projects_each_slab_and_varies_the_seeded_silhouettes() {
        let (road, field) = irregular_paving_fixture();
        let (mesh, uv) = dress_paving(&road, &field, 21);
        let (repeat, repeat_uv) = dress_paving(&road, &field, 21);
        assert_eq!(mesh.positions, repeat.positions);
        assert_eq!(mesh.indices, repeat.indices);
        assert_eq!(mesh.colors, repeat.colors);
        assert_eq!(uv, repeat_uv);

        let mut profiles = Vec::new();
        for (mesh, uv) in [(mesh, uv), dress_paving(&road, &field, 42)] {
            let positions = mesh.positions.as_chunks::<3>().0;
            let starts: Vec<_> = uv
                .iter()
                .enumerate()
                .filter_map(|(i, &[edge, _])| (edge == 0.).then_some(i))
                .collect();
            assert!(starts.len() > 20);
            assert_eq!(starts[0], 0);
            let mut wedges = vec![Vec::<[[f32; 2]; 2]>::new(); starts.len()];
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = [a, b, c].map(|i| i as usize);
                let slab = starts.partition_point(|&start| start <= a) - 1;
                let start = starts[slab];
                let end = starts.get(slab + 1).copied().unwrap_or(uv.len());
                assert!((start..end).contains(&b) && (start..end).contains(&c));
                assert_eq!(uv[b][0], 1.);
                assert_eq!(uv[c][0], 1.);
                if a == start {
                    wedges[slab].push([b, c].map(|i| [positions[i][0], positions[i][2]]));
                }
            }

            let mut angles = [0_u32; 12];
            let mut spans = (f32::INFINITY, 0_f32);
            let mut elongated = [false; 2];
            let mut broken = 0;
            for (slab, (&start, edges)) in starts.iter().zip(wedges).enumerate() {
                let end = starts.get(slab + 1).copied().unwrap_or(uv.len());
                let salt = uv[start][1];
                assert!((0. ..=1.).contains(&salt));
                assert!(uv[start + 1..end].iter().all(|&p| p == [1., salt]));
                assert!(edges.len() >= 3, "apex {start} is missing its crown fan");
                let mut min = [f32::INFINITY; 2];
                let mut max = [f32::NEG_INFINITY; 2];
                let mut oblique = 0;
                for [[x, z], [u, v]] in edges {
                    for (axis, [a, b]) in [[x, u], [z, v]].into_iter().enumerate() {
                        min[axis] = min[axis].min(a).min(b);
                        max[axis] = max[axis].max(a).max(b);
                    }
                    let [dx, dz] = [u - x, v - z];
                    let angle = dz.atan2(dx).rem_euclid(std::f32::consts::PI);
                    let bin = ((angle * 12. / std::f32::consts::PI) as usize).min(11);
                    angles[bin] += 1;
                    oblique += usize::from(dx.abs().min(dz.abs()) > 0.04);
                }
                let [width, length] = [max[0] - min[0], max[1] - min[1]];
                let span = width.max(length);
                spans = (spans.0.min(span), spans.1.max(span));
                elongated[0] |= width > 1.25 * length;
                elongated[1] |= length > 1.25 * width;
                broken += usize::from(oblique >= 2);
            }
            assert!(spans.1 > 0.60 && spans.0 < spans.1 * 0.66);
            assert_eq!(elongated, [true, true]);
            assert!(broken > starts.len() / 3, "too many grid-aligned crowns");
            profiles.push(angles);
        }
        let [a, b] = [profiles[0], profiles[1]];
        let [total_a, total_b] = [a.iter().sum::<u32>(), b.iter().sum::<u32>()];
        assert!(
            a.into_iter()
                .zip(b)
                .any(|(a, b)| a * total_b != b * total_a),
            "changing the seed did not change the distribution of edge directions"
        );
    }

    #[test]
    fn stone_shoulders_and_crown_follow_a_sharp_terrain_fold() {
        let mut road = RoadNetwork {
            tiles: vec![0; TILES * TILES],
            approaches: Vec::new(),
            plaza: [0.; 2],
            landings: Vec::new(),
        };
        road.tiles[(TILES / 2) * (TILES + 1)] = 2;
        let field = ground(|x, z| if x >= 0.5 && z >= 0.5 { 0.27 } else { 0. });
        let palette = Palette::for_region(Region::Meadow);
        for seed in 0..64 {
            let mut mesh = Architecture::default();
            let dressing = road.pave(&mut mesh, &field, &palette, seed);
            let mut uv = vec![0.; mesh.materials.len() * 2];
            dressing.project(&mut uv);
            let positions = mesh.positions.as_chunks::<3>().0;
            for &triangle in mesh.indices.as_chunks::<3>().0 {
                let points = triangle.map(|v| positions[v as usize]);
                let [a, b, c] = points;
                let winding = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
                assert!(winding > 0., "a folded tile must keep a positive winding");
                let [x, y, z] = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.);
                let relief = y - field.surface(x, z).unwrap().0;
                let minimum = if uv[triangle[0] as usize * 2] == 0. {
                    0.020
                } else {
                    -0.0101
                };
                assert!((minimum..0.10).contains(&relief), "invalid relief {relief}");
            }
        }
    }

    #[test]
    fn paving_tags_inlays_without_covering_the_ground() {
        let mut road = RoadNetwork {
            tiles: vec![0; TILES * TILES],
            approaches: Vec::new(),
            plaza: [0.; 2],
            landings: Vec::new(),
        };
        let tile = (TILES / 2) * (TILES + 1) + 2;
        road.tiles[tile] = 3;
        let field = ground(|_, _| 0.);
        let mut mesh = Architecture::default();
        road.pave(&mut mesh, &field, &Palette::for_region(Region::Meadow), 21);
        let tags = super::super::finish_codes(&mesh, 3, &[]);
        let paving_flag = super::super::PAVEMENT;
        let positions = mesh.positions.as_chunks::<3>().0;
        assert!(positions.iter().any(|p| p[1] > 0.05));
        assert!(mesh.materials.contains(&Surface::PavingInlay));
        assert!(mesh.materials.iter().all(|&s| s == Surface::PavingInlay));
        assert!(tags.iter().all(|&tag| tag == paving_flag | 6));
    }
}
