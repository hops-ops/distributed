//! Meadow conditions shared by the grass renderer and the authoritative fuel bed.
use super::{
    drainage::BASIN,
    living::Sites,
    roads::{RoadNetwork, TILE},
    ruin, stepping_stones, village, PitRoomContext, PitRoomLayout, Platform, RoomTerrain,
    DOOR_HALF, ROOM_SIZE, WALL_THICKNESS,
};
use crate::{arena::HALF, grid};
use distributed_game_world::{grass::Stand, masonry::Building, water::coast::Coast, Site};

// Each 40 m room corresponds to one 32 m cell of the simulation's climate grid.
pub fn climate(ctx: &PitRoomContext, x: f32, y: f32) -> Site {
    let cell = (ctx.x, ctx.y);
    let axis = |p| (p + HALF) * (grid::CELL / ROOM_SIZE);
    let local = (axis(x), axis(y));
    let trail = x.abs().min(y.abs());
    let edge = x.abs().max(y.abs());
    let junction = ((edge - HALF + 5.) / 5.).clamp(0., 1.);
    let width = 0.6 + junction * (DOOR_HALF - 0.6);
    let patch = 0.56 * grid::noise(ctx.seed, 148, cell, local, 8)
        + 0.31 * grid::noise(ctx.seed, 149, cell, local, 4)
        + 0.13 * grid::noise(ctx.seed, 151, cell, local, 1);
    Site {
        elevation: grid::height(ctx.seed, cell, local),
        moisture: grid::moisture(ctx.seed, cell, local),
        patch,
        wear: (width + 0.8 - trail + (0.5 - patch) * 0.9).clamp(0., 1.),
    }
}

/// Project the room climate into the same root traits used by the grass shader.
pub fn stand(
    ctx: &PitRoomContext,
    [x, y]: [f32; 2],
    slope: [f32; 2],
    height: f32,
    clearance: f32,
    coast: &Coast,
) -> Stand {
    let dry = -BASIN.depth_above(height);
    if super::city::block(ctx.seed, (ctx.x, ctx.y)).is_some()
        || height <= -100.
        || dry <= -0.1
        || clearance <= 0.
    {
        return Stand::default();
    }
    let mut climate = climate(ctx, x, y);
    // Neither a salty strand nor a loose dune holds turf.
    let salt = coast
        .sand([x, y], dry, climate.patch)
        .max(super::wonders::sand(ctx, [x, y], dry));
    // Vary the width of the traffic axes on the continuous climate grid.
    let fray = grid::noise(
        ctx.seed,
        157,
        (ctx.x, ctx.y),
        (
            (x + HALF) * grid::CELL / ROOM_SIZE,
            (y + HALF) * grid::CELL / ROOM_SIZE,
        ),
        2,
    );
    climate.wear = (climate.wear + (fray - 0.5) * 0.89).clamp(0., 1.);
    // It thins out on the way up to bare rock and to the snow.
    let steep = super::ease((slope[0].hypot(slope[1]) - 0.8) / 0.35);
    let high = super::ease((height - 36.) / 9.);
    // In an old wood it grows in glades, and thin between them.
    let canopy = super::wonders::canopy(ctx, [x, y]);
    let glade = super::ease((climate.patch - 0.52) / 0.14);
    // Little finds hold between broken rock.
    let rubble = super::upland::upland(ctx.seed, (ctx.x, ctx.y)).rubble(x, y);
    let turf = clearance
        * (1. - steep)
        * (1. - high)
        * (1. - 0.93 * canopy * (1. - glade))
        * (1. - 0.95 * rubble);
    let mut stand = Stand::survey(climate, slope, turf, salt);
    stand.shade = stand.shade.max(0.8 * canopy);
    stand
}

// A cut cell contributes no faces. Use the same diagonal and winding as
// the index buffer. Divide both cross products by the common cell spacing
// to preserve area weights without a redundant factor.
fn faces(terrain: &RoomTerrain, start: usize, nx: usize) -> Option<[[f32; 3]; 2]> {
    let [a, b, c, d] = [start, start + 1, start + nx, start + nx + 1].map(|k| terrain.heights[k]);
    if [a, b, c, d].iter().any(|&h| h < -100.) {
        return None;
    }
    Some([[a - b, terrain.cell, b - d], [c - d, terrain.cell, a - c]])
}

fn contribute(normal: &mut [f32; 3], face: [f32; 3]) {
    for k in 0..3 {
        normal[k] += face[k];
    }
}

fn unit(normal: [f32; 3]) -> [f32; 3] {
    let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
    if length > 0.0 {
        normal.map(|v| v / length)
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Average the same upward triangle faces on both sides of the room edge.
/// Every visible vertex has a sample apron in the authoritative bed. Include
/// the apron faces in the normal even though the neighboring room draws them.
pub fn vertex_normal(terrain: &RoomTerrain, row: usize, col: usize) -> [f32; 3] {
    let nx = usize::from(terrain.nx);
    let ny = usize::from(terrain.ny);
    let mut normal = [0.0f32; 3];
    for j in row.saturating_sub(1)..=row.min(ny - 2) {
        for i in col.saturating_sub(1)..=col.min(nx - 2) {
            let Some([upper, lower]) = faces(terrain, j * nx + i, nx) else {
                continue;
            };
            let corner = (row - j) * 2 + col - i;
            if corner != 2 {
                contribute(&mut normal, upper);
            }
            if corner != 1 {
                contribute(&mut normal, lower);
            }
        }
    }
    unit(normal)
}

/// Calculate the normals of an entire heightfield, including its apron.
/// Visiting each cell once in row order adds the faces in exactly the
/// order used by [`vertex_normal`] at each incident vertex.
pub fn vertex_normals(terrain: &RoomTerrain) -> Vec<[f32; 3]> {
    let nx = usize::from(terrain.nx);
    let ny = usize::from(terrain.ny);
    if nx < 2 || ny < 2 || terrain.heights.len() < nx * ny {
        return Vec::new();
    }
    let mut normals = vec![[0.; 3]; nx * ny];
    for row in 0..ny - 1 {
        let start = row * nx;
        let (top, bottom) = normals[start..].split_at_mut(nx);
        for col in 0..nx - 1 {
            let Some([upper, lower]) = faces(terrain, start + col, nx) else {
                continue;
            };
            contribute(&mut top[col], upper);
            contribute(&mut top[col], lower);
            contribute(&mut top[col + 1], upper);
            contribute(&mut bottom[col], lower);
            contribute(&mut bottom[col + 1], upper);
            contribute(&mut bottom[col + 1], lower);
        }
    }
    for n in &mut normals {
        *n = unit(*n);
    }
    normals
}

/// Footing rectangle relative to the owner of a room wall.
pub struct WallPiece {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub depth: f64,
}

/// Perpendicular walls stop at the inner edges of the shared corner posts.
pub fn wall_pieces(open: u8) -> Vec<WallPiece> {
    let thickness = WALL_THICKNESS as f64;
    let segment = (HALF - DOOR_HALF) as f64 - thickness;
    let off = DOOR_HALF as f64 + segment / 2.0;
    let out = HALF as f64 + thickness / 2.0;
    let mut pieces = Vec::with_capacity(12);
    for side in [-1.0, 1.0] {
        let open_h = open & (if side > 0.0 { 4 } else { 8 }) != 0;
        let open_v = open & (if side > 0.0 { 1 } else { 2 }) != 0;
        for along in [-1.0, 1.0] {
            if !open_h {
                pieces.push(WallPiece {
                    x: along * off,
                    y: side * out,
                    width: segment,
                    depth: thickness,
                });
            }
            if !open_v {
                pieces.push(WallPiece {
                    x: side * out,
                    y: along * off,
                    width: thickness,
                    depth: segment,
                });
            }
            pieces.push(WallPiece {
                x: side * out,
                y: along * out,
                width: thickness,
                depth: thickness,
            });
        }
    }
    pieces
}

/// Length of the blades of a lawn (m).
pub const LAWN: f32 = 0.06;
/// How far around the fence it is mown as well (m).
const MOWN: f32 = 1.2;

/// Lowest and highest x and y of the lawn around a house.
pub fn lawn(site: super::ruin::Site) -> Option<[[f32; 2]; 2]> {
    let [min, max] = site.area();
    let mown = [min.map(|v| v - MOWN), max.map(|v| v + MOWN)];
    matches!(site.what, Building::House(_)).then_some(mown)
}

const MARGIN: f32 = 0.36;
const FEATHER: f32 = 0.48;
const REACH: f32 = MARGIN + FEATHER;
// A circular footing or a field need not align to the paving grid.
// Reserve at least one sample diagonal so every contributing corner
// is bare for a root inside the footprint.
const EXTRA: f32 = TILE * std::f32::consts::SQRT_2 - MARGIN;

fn feather(distance: f32) -> f32 {
    let t = ((distance - MARGIN) / FEATHER).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy)]
enum Footprint {
    Circle { center: [f32; 2], radius: f32 },
    Rect { min: [f32; 2], max: [f32; 2] },
}

impl Footprint {
    fn rect(center: [f32; 2], half: [f32; 2]) -> Self {
        Self::Rect {
            min: [center[0] - half[0], center[1] - half[1]],
            max: [center[0] + half[0], center[1] + half[1]],
        }
    }

    fn distance(self, p: [f32; 2]) -> f32 {
        match self {
            Self::Circle { center, radius } => (p[0] - center[0]).hypot(p[1] - center[1]) - radius,
            Self::Rect { min, max } => {
                let dx = (min[0] - p[0]).max(p[0] - max[0]).max(0.);
                let dz = (min[1] - p[1]).max(p[1] - max[1]).max(0.);
                dx.hypot(dz)
            }
        }
    }
}

/// Static grass clearances around gameplay structures and the shared roads.
pub struct Clearings<'a> {
    paving: &'a RoadNetwork,
    footprints: Vec<Footprint>,
    building: Vec<Footprint>,
    /// It grows right up to these, and up to steps and podiums.
    walls: Vec<Footprint>,
    /// What is mown.
    pub lawn: Option<[[f32; 2]; 2]>,
}

impl<'a> Clearings<'a> {
    /// `village` has what is built of pieces on the plot of each obstacle.
    pub fn new(
        layout: &PitRoomLayout,
        village: &[Option<ruin::Site>],
        paving: &'a RoadNetwork,
        sites: &Sites,
    ) -> Self {
        // This footprint also contains the buttress roots and the plinths
        // below hearths.
        let mut footprints: Vec<_> = layout
            .obstacles
            .iter()
            .enumerate()
            .filter(|&(i, _)| !matches!(village.get(i), Some(Some(_))))
            .map(|(_, o)| Footprint::Circle {
                center: [o.x, o.y],
                radius: o.r,
            })
            .collect();

        // What crosses a trench is paved, the bank with it.
        let platform = |p: &Platform| Footprint::Rect {
            min: [p.x0, p.y0],
            max: [p.x1, p.y1],
        };
        footprints.extend(stepping_stones(&layout.platforms).map(platform));
        let walls = wall_pieces(layout.open).into_iter().map(|wall| {
            Footprint::rect(
                [wall.x as f32, wall.y as f32],
                [wall.width as f32 * 0.5, wall.depth as f32 * 0.5],
            )
        });
        let steps = village::steps(layout).map(|site| {
            let [min, max] = site.area();
            Footprint::Rect { min, max }
        });

        if let Some(garden) = sites.garden {
            // The working pad includes its borders and cultivated samples.
            footprints.push(Footprint::rect(
                garden.center,
                if garden.east_west {
                    [2.6, 1.8]
                } else {
                    [1.8, 2.6]
                },
            ));
        }

        // The smithy's radial masonry foundation extends beyond its smaller
        // physics cylinder. The living tree has a similarly wider root base.
        for (center, radius) in [(sites.smithy, 1.22), (sites.tree, 0.49)] {
            if let Some(center) = center {
                footprints.push(Footprint::Circle { center, radius });
            }
        }
        footprints.extend(
            sites
                .ledge()
                .map(|(center, radius, _)| Footprint::Circle { center, radius }),
        );

        // It grows up to the walls.
        let all = village.iter().chain([&sites.ruin]).flatten();
        let covers = all.flat_map(|site| site.covers());
        let building = covers.map(|[min, max]| Footprint::Rect {
            min: min.map(|v| v + MARGIN + EXTRA),
            max: max.map(|v| v - MARGIN - EXTRA),
        });

        Self {
            paving,
            footprints,
            building: building.collect(),
            walls: walls.chain(steps).collect(),
            lawn: sites.ruin.and_then(lawn),
        }
    }

    /// Whether something other than a building takes up the square of paving
    /// around a place. The ground beside it is worn.
    pub fn taken(&self, p: [f32; 2]) -> bool {
        self.on_wall(p) || self.footprints.iter().any(|f| f.distance(p) < 0.5 * TILE)
    }

    fn on_wall(&self, p: [f32; 2]) -> bool {
        self.walls.iter().any(|w| w.distance(p) <= 0.)
    }

    /// What is left of a stand where someone keeps it short.
    pub fn mow(&self, p: [f32; 2], stand: Stand) -> Stand {
        match self.lawn {
            Some([min, max]) if (0..2).all(|k| min[k] < p[k] && p[k] < max[k]) => Stand {
                length: stand.length.min(LAWN),
                straw: 0.4 * stand.straw,
                ..stand
            },
            _ => stand,
        }
    }

    pub fn cover(&self, p: [f32; 2], field_contains: impl Fn(f32) -> bool) -> f32 {
        // Nobody treads or grazes at the foot of a wall.
        if self.paving.covers(p) || self.on_wall(p) {
            return 0.;
        }
        let mut distance = REACH;
        for footprint in self.footprints.iter().chain(&self.building) {
            distance = distance.min(footprint.distance(p) - EXTRA);
            if distance <= MARGIN {
                return 0.;
            }
        }

        // The field owns its private parcel rectangles. Its margin query
        // is monotone, so locate the edge only if it is in feather range.
        if field_contains(MARGIN + EXTRA) {
            return 0.;
        }
        if field_contains(distance + EXTRA) {
            let (mut lo, mut hi) = (MARGIN, distance);
            for _ in 0..5 {
                let mid = (lo + hi) * 0.5;
                if field_contains(mid + EXTRA) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            distance = lo;
        }
        feather(distance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batched_normals_match_point_queries_on_the_apron_and_around_holes() {
        let mut bed = RoomTerrain {
            min_x: -6.,
            min_y: -2.,
            cell: 0.5,
            nx: 25,
            ny: 9,
            heights: (0..225).map(|i| (i as f32 * 0.643).sin()).collect(),
        };
        for hole in [0, 94, 137, 224] {
            bed.heights[hole] = -1000.;
        }
        let batch = vertex_normals(&bed);
        assert_eq!(batch.len(), bed.heights.len());
        for (i, normal) in batch.iter().enumerate() {
            let expected = vertex_normal(&bed, i / 25, i % 25);
            assert_eq!(
                normal.map(f32::to_bits),
                expected.map(f32::to_bits),
                "vertex {i}"
            );
        }
    }

    #[test]
    fn footing_feather_preserves_the_turf_outside_its_edge() {
        let disk = Footprint::Circle {
            center: [2., 2.],
            radius: 1.,
        };
        assert_eq!(feather(disk.distance([3.2, 2.])), 0.);
        assert_eq!(feather(disk.distance([4., 2.])), 1.);
        let pad = Footprint::rect([2., 2.], [2., 1.]);
        assert_eq!(feather(pad.distance([4.2, 2.])), 0.);
        assert_eq!(feather(pad.distance([5., 2.])), 1.);
    }
}
