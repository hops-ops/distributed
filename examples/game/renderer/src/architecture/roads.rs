//! Surveyed pedestrian routes. Routing follows the existing terrain lattice
//! and respects dry banks, cover, stairs, trenches and the doorway clearance.
use super::*;
use distributed_game_world::architecture::Recipe;
use std::{cmp::Reverse, collections::BinaryHeap};

const STEP: f32 = 1.;
const GRID: usize = (2. * HALF / STEP) as usize + 1;
const TILE: f32 = 0.5;
const TILES: usize = (2. * HALF / TILE) as usize;
const UNREACHABLE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Sample {
    height: f32,
    cost: u32,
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
        let samples = (0..GRID * GRID)
            .map(|node| {
                let p = point(node);
                let (height, slope) = ground.surface(p[0], p[1])?;
                if height < BASIN.level() + 0.07
                    || slope[0].hypot(slope[1]) > 0.69
                    || !clear(layout, &excluded, p, 0.43)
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
                    cost: ((grade * grade * 85.) + 12. * (0.2 - height).max(0.)) as u32,
                })
            })
            .collect::<Vec<_>>();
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
                    if samples[next].is_none() {
                        break;
                    }
                    approach.push(next);
                }
                let inner = *approach.last().expect("gate mouth");
                if let Some(path) = route(inner, &network, &samples) {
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
                .find_map(|&(node, _)| route(node, &network, &samples));
            if let Some(path) = path {
                let approach = point(path[0]);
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
                    .map(|axis| center[axis] + (approach[axis] - center[axis]) * (o.r + 0.44) / d);
                segments.push((approach, landing, width));
            }
        }
        // The workshop also receives a pedestrian approach around its
        // reserved footprint. Garden beds and sample trees retain their soil.
        if let Some(center) = smithy {
            if let Some(node) = nearest(center, 3.8) {
                if let Some(path) = route(node, &network, &samples) {
                    append(&mut network, &mut segments, &path, 0.72);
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
            } else if plaza && distance(p, road.plaza) < 2.25 {
                3
            } else {
                segment_class
            };
            if class == 0 || !clear(layout, &excluded, p, TILE * 0.71) {
                continue;
            }
            // Every tile corner is on an actual triangle above the water.
            // Gaps at interrupted banks intentionally expose the substrate.
            let dry = [-1., 1.].into_iter().all(|x| {
                [-1., 1.].into_iter().all(|z| {
                    ground
                        .surface(p[0] + x * TILE * 0.5, p[1] + z * TILE * 0.5)
                        .is_some_and(|(h, _)| h >= BASIN.level() + 0.025)
                })
            });
            road.tiles[tile] = if dry { class } else { 0 };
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
    ) {
        for (tile, &class) in self.tiles.iter().enumerate() {
            if class == 0 {
                continue;
            }
            let p = tile_center(tile);
            let edge = [[TILE, 0.], [-TILE, 0.], [0., TILE], [0., -TILE]]
                .iter()
                .any(|v| !self.covers([p[0] + v[0], p[1] + v[1]]));
            let ring = distance(p, self.plaza);
            let key = grid::hash32(seed ^ (tile as u32).wrapping_mul(0x9e37_79b9));
            // Subdued gravel and flagstone paths are subordinate to the
            // broader stone street. Only the civic square has glazed inlay.
            let accent = class == 3 && (ring > 1.0 && ring < 1.48);
            let color = if accent {
                blend(palette.stone, DEEP_TEAL, 0.42)
            } else if class == 1 {
                tint(
                    blend(palette.stone, palette.rock, 0.46),
                    0.84 + grid::unit(key) * 0.30,
                )
            } else {
                tint(
                    palette.stone,
                    if edge { 0.69 } else { 0.88 } + grid::unit(key) * 0.23,
                )
            };
            let r = if edge { TILE * 0.45 } else { TILE * 0.478 };
            let at = |x, z| {
                let (x, z) = (p[0] + r * x, p[1] + r * z);
                [x, height(ground, x, z) + 0.022, z]
            };
            let [a, b, c, d] = [at(-1., -1.), at(1., -1.), at(-1., 1.), at(1., 1.)];
            // Same southwest/northeast diagonal as RoomTerrain.
            let surface = if accent {
                Surface::Roof
            } else {
                Surface::Masonry
            };
            mesh.face_as(&[a, d, b], color, surface);
            mesh.face_as(&[a, c, d], color, surface);
        }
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
    for pair in path.windows(2) {
        segments.push((point(pair[0]), point(pair[1]), width));
    }
}

fn route(start: usize, network: &[bool], samples: &[Option<Sample>]) -> Option<Vec<usize>> {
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
        let (x, z) = ((node % GRID) as i32, (node / GRID) as i32);
        for dx in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let (nx, nz) = (x + dx, z + dz);
                if nx < 0 || nz < 0 || nx >= GRID as i32 || nz >= GRID as i32 {
                    continue;
                }
                let next = nz as usize * GRID + nx as usize;
                let Some(there) = samples[next] else {
                    continue;
                };
                let diagonal = dx != 0 && dz != 0;
                if diagonal
                    && (samples[z as usize * GRID + nx as usize].is_none()
                        || samples[nz as usize * GRID + x as usize].is_none())
                {
                    continue;
                }
                let step = if diagonal { 141 } else { 100 };
                let ascent = ((there.height - here.height).abs() * 80.) as u32;
                let price = cost + step + there.cost + ascent;
                if price < best[next] {
                    best[next] = price;
                    came[next] = node;
                    queue.push(Reverse((price, next)));
                }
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
            assert!((y - field.surface(x, z).unwrap().0 - 0.022).abs() < 1e-5);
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
}
