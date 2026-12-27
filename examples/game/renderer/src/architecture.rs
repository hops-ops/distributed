//! Seeded, room-local sun temple remains. The stonework stays inside the
//! collision footprints and trees spread their branches above head height.
use crate::wall_layout::{wall_pieces, WallPiece};
#[cfg(test)]
use distributed_game_world::architecture::Region;
use distributed_game_world::architecture::{
    add, blend, gateway, portal_ring, rock_cut, tint,
    trees::{self, Plant},
    BuildingStyle, Color, FireBowl, Mesh as Architecture, Palette, PavedDeck, Point, Random,
    Recipe, Surface, BRONZE, DEEP_TEAL, GOLD, TEAL,
};
#[cfg(any(test, target_arch = "wasm32"))]
use game_sim::mobpit::DWELLING_FOUNDATION_LOOK;
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{
        drainage::{offshore_room, BASIN},
        portal::{portal, temple, Portal, OPENING, SPRING},
        roads::{region, settlement_recipes},
        temple::UNLISTED_LOOK,
        upland::upland,
        Obstacle, PitRoomContext, PitRoomLayout, Platform, Ramp, RoomTerrain, DOOR_HALF,
        WALL_HEIGHT, WALL_THICKNESS,
    },
};
use std::f32::consts::FRAC_PI_2;

mod boundary;
pub(crate) mod cavity;
pub(crate) mod city;
mod coastal;
mod grotto;
pub(crate) mod halls;
#[cfg(any(target_arch = "wasm32", test))]
mod homes;
mod roads;
mod scree;
pub(crate) mod stones;
pub(crate) mod strata;
use roads::Dressing;
#[cfg(target_arch = "wasm32")]
pub(crate) use roads::Footings;
#[cfg(target_arch = "wasm32")]
pub(crate) use scree::fragments;
pub(crate) mod tree_cover;
pub(crate) mod windows;
// Mirror the thirteen environment surface IDs for a reference building.
// Only its stone pulls from the chosen PBR pack. Other materials keep the
// measured roof, window and trim pigments during a regional recolour.
const AUTHORED_MASONRY: u8 = 13;
const PAVEMENT: u8 = 32;
const GROWTH: u8 = 64;
#[cfg(target_arch = "wasm32")]
pub(crate) use homes::HomeSearch;
pub(crate) use roads::RoadNetwork;

pub(crate) fn natural_wall(ctx: &PitRoomContext, piece: &WallPiece) -> bool {
    boundary::span(ctx, piece).is_some_and(|span| span.treatment == boundary::Treatment::Rock)
}

/// Map a wall-local (length, height, depth) frame to room coordinates.
/// Both orientations are rotations, so triangle winding is preserved.
struct WallFrame {
    origin: Point,
    along_x: bool,
    length: f32,
    depth: f32,
}

impl WallFrame {
    fn new(piece: &WallPiece) -> Self {
        let along_x = piece.width >= piece.depth;
        Self {
            origin: [piece.x as f32, 0., piece.y as f32],
            along_x,
            length: piece.width.max(piece.depth) as f32,
            depth: piece.width.min(piece.depth) as f32,
        }
    }

    fn point(&self, p: Point) -> Point {
        add(
            self.origin,
            if self.along_x { p } else { [-p[2], p[1], p[0]] },
        )
    }

    // A long stone block with clipped corners and bevels on its upper edges.
    // The bottom is embedded in the bed joint, so its underside is omitted.
    fn block(&self, mesh: &mut Architecture, center: Point, size: Point, color: Color, bevel: f32) {
        let ring = |inset: f32, y: f32| {
            let x = size[0] * 0.5 - inset;
            let z = size[2] * 0.5 - inset;
            let k = bevel.min(x * 0.45).min(z * 0.45);
            [
                [x, y, z - k],
                [x - k, y, z],
                [-x + k, y, z],
                [-x, y, z - k],
                [-x, y, -z + k],
                [-x + k, y, -z],
                [x - k, y, -z],
                [x, y, -z + k],
            ]
            .map(|p| self.point(add(p, center)))
        };
        let base = ring(0., 0.);
        let shoulder = ring(0., size[1] - bevel);
        let upper = ring(bevel, size[1]);
        mesh.join(&base, &shoulder, color);
        mesh.join(&shoulder, &upper, tint(color, 1.15));
        mesh.top(&upper, tint(color, 1.08));
    }

    fn wall(&self, mesh: &mut Architecture, palette: &Palette, rng: &mut Random) {
        let d = self.depth;
        let len = self.length;
        let stone = palette.stone;
        // The surveyed ground can taper under the outside edge of a wall.
        // Sink the footing to the water table, preserving the top course.
        self.block(
            mesh,
            [0., BASIN.level(), 0.],
            [len, 0.18 - BASIN.level(), d],
            tint(stone, 0.75),
            0.012,
        );
        self.block(
            mesh,
            [0., 0.17, 0.],
            [len - 0.01, 1.24, d - 0.065],
            tint(stone, 0.42),
            0.01,
        );
        for row in 0..3 {
            let count = (len / 1.95).ceil() as usize + row % 2;
            let mut left = -len * 0.5;
            for i in 0..count {
                let right = if i + 1 == count {
                    len * 0.5
                } else {
                    -len * 0.5 + len * (i + 1) as f32 / count as f32 + rng.range(-0.16, 0.16)
                };
                let color = tint(stone, rng.range(0.73, 1.12));
                self.block(
                    mesh,
                    [(left + right) / 2., 0.20 + row as f32 * 0.315, 0.],
                    [right - left - 0.025, 0.293, d - 0.025],
                    color,
                    0.018,
                );
                left = right;
            }
        }
        mesh.with_surface(Surface::Metal, |mesh| {
            self.block(mesh, [0., 1.145, 0.], [len, 0.041, d - 0.02], BRONZE, 0.006);
        });
        mesh.with_surface(Surface::Roof, |mesh| {
            self.block(
                mesh,
                [0., 1.186, 0.],
                [len - 0.008, 0.15, d - 0.031],
                DEEP_TEAL,
                0.008,
            )
        });
        mesh.with_surface(Surface::Metal, |mesh| {
            self.block(mesh, [0., 1.336, 0.], [len, 0.042, d - 0.015], GOLD, 0.005);
        });
        self.block(
            mesh,
            [0., 1.378, 0.],
            [len, WALL_HEIGHT - 1.378, d],
            stone,
            0.025,
        );

        // Inlaid diamond-and-chevron frieze on both faces. It lies outside
        // the recessed turquoise course but within the cornice's footprint.
        let n = (len / 0.69).floor() as usize;
        for i in 0..n {
            let x = len * ((i as f32 + 0.5) / n as f32 - 0.5);
            for side in [-1., 1.] {
                let z = side * (d * 0.5 - 0.006);
                let face = if i % 3 == 0 { GOLD } else { TEAL };
                let diamond = [
                    [x - 0.11, 1.261, z],
                    [x, 1.207, z],
                    [x + 0.11, 1.261, z],
                    [x, 1.315, z],
                ];
                mesh.face_as(
                    &diamond.map(|p| self.point(p)),
                    face,
                    if i % 3 == 0 {
                        Surface::Metal
                    } else {
                        Surface::Roof
                    },
                );
                let chevron = [
                    [x + 0.19, 1.216, z],
                    [x + 0.27, 1.261, z],
                    [x + 0.19, 1.305, z],
                    [x + 0.23, 1.261, z],
                ];
                mesh.face_as(
                    &chevron.map(|p| self.point(p)),
                    tint(GOLD, 0.76),
                    Surface::Metal,
                );
            }
        }
        for _ in 0..(len / 3.5).ceil() as usize {
            let x = rng.range(-len * 0.45, len * 0.45);
            // A spread of moss on the cap, trailing small leaves over the edge.
            let span = rng.range(0.27, 0.68).min(len * 0.25);
            for _ in 0..5 {
                let a = (x + rng.range(-span, span)).clamp(-len * 0.5 + 0.04, len * 0.5 - 0.26);
                let b = a + rng.range(0.09, 0.18);
                mesh.face_as(
                    &[
                        [a, WALL_HEIGHT + 0.002, -d * 0.22],
                        [a + 0.07, WALL_HEIGHT + 0.003, d * 0.15],
                        [b, WALL_HEIGHT + 0.002, d * 0.24],
                        [b + 0.04, WALL_HEIGHT + 0.002, -d * 0.12],
                    ]
                    .map(|p| self.point(p)),
                    tint(palette.moss, rng.range(0.72, 1.12)),
                    Surface::Foliage,
                );
            }
            for side in [-1., 1.] {
                let z = side * (d * 0.5 - 0.002);
                let steps = 3 + (rng.sample() * 5.) as usize;
                for j in 0..steps {
                    let y = 1.48 - j as f32 * 0.14;
                    let x = x + (j as f32 * 1.6).sin() * 0.10;
                    let color = tint(palette.moss, rng.range(0.72, 1.18));
                    for sign in [-1., 1.] {
                        mesh.face_as(
                            &[
                                [x, y + 0.05, z],
                                [x + sign * 0.14, y + 0.015, z],
                                [x + sign * 0.15, y - 0.12, z],
                                [x + sign * 0.045, y - 0.07, z],
                            ]
                            .map(|p| self.point(p)),
                            color,
                            Surface::Foliage,
                        );
                    }
                }
            }
        }
    }

    // A low-cost coursed block. Most stones meet at a shallow joint, so
    // four side quads and a cap are sufficient without repeated bevels.
    fn rural_block(&self, mesh: &mut Architecture, center: Point, size: Point, color: Color) {
        let ring = |y| {
            let [x, _, z] = size.map(|v| v * 0.5);
            [[x, y, z], [-x, y, z], [-x, y, -z], [x, y, -z]].map(|p| self.point(add(p, center)))
        };
        let lower = ring(0.);
        let upper = ring(size[1]);
        mesh.join(&lower, &upper, color);
        mesh.top(&upper, tint(color, 1.06));
    }

    /// Dry-set courses and large coping stones weather together, while
    /// their shallow joints stay close to the attachable wall face.
    fn rural(&self, mesh: &mut Architecture, palette: &Palette, rng: &mut Random) {
        let len = self.length;
        let d = self.depth;
        let stone = blend(palette.rock, palette.stone, 0.66);
        let bedding_base = 1.42;
        self.block(
            mesh,
            [0., BASIN.level(), 0.],
            [len, 0.17 - BASIN.level(), d],
            tint(stone, 0.69),
            0.012,
        );
        self.block(
            mesh,
            [0., 0.16, 0.],
            [len, bedding_base - 0.16, d - 0.045],
            tint(stone, 0.57),
            0.01,
        );
        let mut y = 0.17;
        let courses = [0.30, 0.23, 0.33, 0.25, 0.13];
        for (row, course) in courses.into_iter().enumerate() {
            let count = (len / rng.range(0.85, 1.45)).ceil() as usize + row % 2;
            let step = len / count as f32;
            let mut left = -len * 0.5;
            for i in 0..count {
                let right = if i + 1 == count {
                    len * 0.5
                } else {
                    -len * 0.5 + step * (i + 1) as f32 + rng.range(-0.18, 0.18) * step
                };
                let color = blend(
                    tint(stone, rng.range(0.76, 1.13)),
                    palette.moss,
                    rng.range(0., 0.09),
                );
                self.rural_block(
                    mesh,
                    [(left + right) * 0.5, y, 0.],
                    [
                        right - left - 0.012,
                        course - 0.012,
                        d - rng.range(0.005, 0.021),
                    ],
                    color,
                );
                left = right;
            }
            y += course;
        }
        // Set the bedding above the courses and below the coping tops.
        // The dark mortar shows through the joints between the stones.
        self.block(
            mesh,
            [0., bedding_base, 0.],
            [len, WALL_HEIGHT - 0.02 - bedding_base, d - 0.018],
            tint(stone, 0.70),
            0.006,
        );
        let count = (len / 1.1).ceil() as usize;
        let step = len / count as f32;
        for i in 0..count {
            let along = (i as f32 + 0.5) * step - len * 0.5;
            self.block(
                mesh,
                [along, 1.40, 0.],
                [step - 0.008, WALL_HEIGHT - 1.40, d],
                blend(
                    tint(stone, rng.range(0.86, 1.14)),
                    palette.moss,
                    rng.range(0.02, 0.16),
                ),
                0.012,
            );
        }
    }

    fn post(&self, mesh: &mut Architecture, palette: &Palette) {
        let d = self.depth;
        let stone = palette.stone;
        self.block(
            mesh,
            [0., BASIN.level(), 0.],
            [d, 0.26 - BASIN.level(), d],
            tint(stone, 0.72),
            0.016,
        );
        self.block(
            mesh,
            [0., 0.26, 0.],
            [d - 0.03, 1.02, d - 0.03],
            stone,
            0.02,
        );
        mesh.with_surface(Surface::Metal, |mesh| {
            self.block(mesh, [0., 1.28, 0.], [d, 0.07, d], GOLD, 0.01);
        });
        mesh.with_surface(Surface::Roof, |mesh| {
            self.block(mesh, [0., 1.35, 0.], [d - 0.01, 0.13, d - 0.01], TEAL, 0.01);
        });
        self.block(mesh, [0., 1.48, 0.], [d, 0.12, d], stone, 0.02);
    }
}

fn height(terrain: &RoomTerrain, x: f32, z: f32) -> f32 {
    terrain.surface(x, z).map_or(0., |(h, _)| h)
}

/// Every trench is snapped to the same lattice as the terrain triangles.
/// Read the lattice itself because a cell on the missing side has no surface.
pub(crate) fn line_trenches(
    mesh: &mut Architecture,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Vec<std::ops::Range<usize>> {
    let palette = Palette::for_region(region(layout.biome));
    let mut volcanic = Vec::new();
    for (i, h) in layout.holes.iter().enumerate() {
        let mut rim = Vec::new();
        let corners = [(h.x0, h.y0), (h.x1, h.y0), (h.x1, h.y1), (h.x0, h.y1)];
        for (side, &(x, z)) in corners.iter().enumerate() {
            let (end_x, end_z) = corners[(side + 1) % 4];
            let dx = end_x - x;
            let dz = end_z - z;
            let steps = (dx.abs().max(dz.abs()) / terrain.cell).round() as usize;
            let (step_x, step_z) = (dx / steps as f32, dz / steps as f32);
            for k in 0..steps {
                let x = x + k as f32 * step_x;
                let z = z + k as f32 * step_z;
                let col = ((x - terrain.min_x) / terrain.cell).round() as usize;
                let row = ((z - terrain.min_y) / terrain.cell).round() as usize;
                let height = terrain.heights[row * usize::from(terrain.nx) + col];
                rim.push([x, height, z]);
            }
        }
        let seed = grid::mix(ctx.seed, 7230 + i as u32, ctx.x, ctx.y);
        let first = mesh.materials.len();
        rock_cut(mesh, &rim, -4., &palette, seed);
        if crate::fissure::active(ctx, layout, i) {
            volcanic.push(first..mesh.materials.len());
        }
    }
    volcanic
}

fn ramp_deck(ramp: &Ramp) -> PavedDeck {
    let (dx, dz) = (ramp.x1 - ramp.x0, ramp.y1 - ramp.y0);
    let (origin, length, width) = match ramp.uphill {
        0 => ([ramp.x0, ramp.y0], dx, dz),
        1 => ([ramp.x1, ramp.y1], dx, dz),
        2 => ([ramp.x1, ramp.y0], dz, dx),
        _ => ([ramp.x0, ramp.y1], dz, dx),
    };
    PavedDeck {
        origin,
        length,
        width,
        direction: ramp.uphill,
        bottom: 0.,
        low: 0.,
        high: ramp.height,
    }
}

fn platform_deck(platform: &Platform) -> PavedDeck {
    PavedDeck {
        origin: [platform.x0, platform.y0],
        length: platform.x1 - platform.x0,
        width: platform.y1 - platform.y0,
        direction: 0,
        bottom: if platform.height > 0. { 0. } else { -4. },
        low: platform.height,
        high: platform.height,
    }
}

/// The same edge is keyed by the lower coordinate from both room owners.
/// Each owner's arch occupies only its half of the existing wall thickness.
fn gateway_site(ctx: &PitRoomContext, edge: u8) -> Option<(Point, f32, u8, boundary::GateKind)> {
    boundary::gate(ctx, edge)
}

pub(crate) fn build(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Architecture {
    let sites = game_sim::mobpit::living::Sites::new(ctx, layout, terrain);
    let plan = settlement_plan(ctx, layout, terrain, &sites, false);
    assemble(ctx, layout, terrain, &plan, None, None, |_, _| {}).0
}

/// Keep both halves of an arch in the lower owner's stone, even when the
/// wall behind each jamb belongs to a different region.
#[cfg(test)]
pub(crate) fn build_finished(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> (Architecture, Vec<u8>) {
    build_styled(ctx, layout, terrain, None)
}

#[cfg(test)]
pub(crate) fn build_styled(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    style: Option<&BuildingStyle>,
) -> (Architecture, Vec<u8>) {
    let sites = game_sim::mobpit::living::Sites::new(ctx, layout, terrain);
    let plan = settlement_plan(ctx, layout, terrain, &sites, style.is_some());
    let (mesh, tags, ..) = finish_parts(ctx, layout, terrain, &plan, style, None);
    (mesh, tags)
}

/// Separate the renewable crowns from the permanent built surfaces while
/// retaining the same settlement survey, site keys and collision footprints.
#[cfg(test)]
pub(crate) fn build_living(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    style: Option<&BuildingStyle>,
) -> (Architecture, Vec<u8>, Architecture) {
    let sites = game_sim::mobpit::living::Sites::new(ctx, layout, terrain);
    let plan = settlement_plan(ctx, layout, terrain, &sites, style.is_some());
    build_living_with_plan(ctx, layout, terrain, &plan, style)
}

/// Reuse the same surveyed recipes and pavement mask for architecture and
/// vegetation. Terrain and gameplay allocation are immutable for a chunk.
#[cfg(test)]
pub(crate) fn build_living_with_plan(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    plan: &SettlementPlan,
    style: Option<&BuildingStyle>,
) -> (Architecture, Vec<u8>, Architecture) {
    let (mesh, tags, trees, ..) = build_stonework(ctx, layout, terrain, plan, style);
    (mesh, tags, trees)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn build_stonework(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    plan: &SettlementPlan,
    style: Option<&BuildingStyle>,
) -> (Architecture, Vec<u8>, Architecture, Dressing, city::Works) {
    let mut trees = Architecture::default();
    let (mesh, tags, dressing, works) =
        finish_parts(ctx, layout, terrain, plan, style, Some(&mut trees));
    (mesh, tags, trees, dressing, works)
}

fn finish_parts(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    plan: &SettlementPlan,
    style: Option<&BuildingStyle>,
    trees: Option<&mut Architecture>,
) -> (Architecture, Vec<u8>, Dressing, city::Works) {
    let mut overrides = Vec::new();
    let (mesh, dressing, works) =
        assemble(ctx, layout, terrain, plan, style, trees, |range, stone| {
            if stone != layout.biome {
                overrides.push((range, stone));
            }
        });
    let mut tags = finish_codes(&mesh, layout.biome, &[]);
    for (range, stone) in overrides {
        for code in &mut tags[range] {
            if stone >= city::BAYS {
                *code = stone;
            } else if stone >= AUTHORED_MASONRY {
                *code += AUTHORED_MASONRY;
            } else if *code < 4 {
                *code = stone.min(3);
            }
        }
    }
    if layout.city.is_empty() && game_sim::mobpit::wonders::living_stone(ctx) {
        // Bare stone only: the regional masonry and the boulders.
        for code in tags.iter_mut().filter(|code| **code <= 4) {
            *code |= GROWTH;
        }
    }
    (mesh, tags, dressing, works)
}

pub(crate) struct SettlementPlan {
    pub(crate) city: city::State,
    pub(crate) cuts: game_sim::mobpit::earth::Excavation,
    recipes: Vec<Recipe>,
    pub(crate) roads: RoadNetwork,
    pub(crate) authored: bool,
    preview_roads: bool,
}

impl SettlementPlan {
    /// Fuel can reuse the canonical routes directly. An authored preview
    /// can still show an approach to a building promoted from a solid site.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn canonical_roads(&self) -> Option<&RoadNetwork> {
        (!self.preview_roads).then_some(&self.roads)
    }

    /// Use the final recipes, including a house adapted to a dry secondary
    /// site. The original obstacle kind alone cannot identify these houses.
    pub(crate) fn homes<'a>(
        &'a self,
        layout: &'a PitRoomLayout,
    ) -> impl Iterator<Item = [f32; 2]> + 'a {
        recipe_homes(&self.recipes, layout)
    }
}

fn recipe_homes<'a>(
    recipes: &'a [Recipe],
    layout: &'a PitRoomLayout,
) -> impl Iterator<Item = [f32; 2]> + 'a {
    recipes
        .iter()
        .zip(&layout.obstacles)
        .filter(|(recipe, _)| **recipe == Recipe::House)
        .map(|(_, obstacle)| [obstacle.x, obstacle.y])
}

pub(crate) fn settlement_plan(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    living: &game_sim::mobpit::living::Sites,
    authored_style: bool,
) -> SettlementPlan {
    let mut recipes = settlement_recipes(ctx, layout, terrain, false);
    let mut roads = RoadNetwork::for_room(layout, terrain, &recipes, living);
    let mut preview_roads = false;
    if authored_style && !recipes.contains(&Recipe::House) {
        let preview = settlement_recipes(ctx, layout, terrain, true);
        // A restyled building can keep its existing doorstep and approach.
        // A facade promoted from an isolated solid site still needs the
        // preview's own direct approach to the rest of the settlement.
        preview_roads = recipes
            .iter()
            .zip(&preview)
            .zip(roads.approaches())
            .any(|((base, preview), approach)| base != preview && approach.is_none());
        if preview_roads {
            roads = RoadNetwork::for_room(layout, terrain, &preview, living);
        }
        recipes = preview;
    }
    SettlementPlan {
        city: city::State::default(),
        cuts: Default::default(),
        recipes,
        roads,
        authored: authored_style,
        preview_roads,
    }
}

#[cfg(test)]
fn settlement(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    authored_style: bool,
) -> (Vec<Recipe>, RoadNetwork) {
    let sites = game_sim::mobpit::living::Sites::new(ctx, layout, terrain);
    let plan = settlement_plan(ctx, layout, terrain, &sites, authored_style);
    (plan.recipes, plan.roads)
}

fn assemble(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    plan: &SettlementPlan,
    style: Option<&BuildingStyle>,
    mut trees: Option<&mut Architecture>,
    mut record_finish: impl FnMut(std::ops::Range<usize>, u8),
) -> (Architecture, Dressing, city::Works) {
    debug_assert_eq!(plan.authored, style.is_some());
    let mut mesh = Architecture::default();
    let mut rng = Random::new(grid::mix(ctx.seed, 7219, ctx.x, ctx.y));
    let palette = Palette::for_region(region(layout.biome));
    let upland = upland(ctx.seed, (ctx.x, ctx.y));
    if let Some(p) = portal(ctx.seed, (ctx.x, ctx.y)) {
        let sill = Portal::sill(ctx.seed, (ctx.x, ctx.y));
        portal_ring(
            &mut mesh,
            [p.x, sill, p.y],
            OPENING,
            SPRING,
            region(layout.biome),
        );
    }
    if temple((ctx.x, ctx.y)) {
        return (mesh, Dressing::default(), city::Works::default());
    }
    // The rock around a cave stands where its walls would.
    let mut pieces = wall_pieces(layout.open);
    // A crag swallows the post at its corner.
    pieces.retain(|p| {
        let (x, y) = (p.x as f32, p.y as f32);
        let buried = p.width.max(p.depth) < 1. && upland.crag(x, y) > 0.4;
        upland.cave().is_none() && upland.cave_at(x, y).is_none() && !buried
    });
    let gates = [1u8, 2, 4, 8].map(|edge| {
        if layout.open & edge == 0 {
            gateway_site(ctx, edge)
        } else {
            None
        }
    });
    for piece in &pieces {
        if plan.city.skyline() {
            // Keep the perimeter and its gate gaps, skip individual stones.
            let first = mesh.materials.len();
            let frame = WallFrame::new(piece);
            frame.block(
                &mut mesh,
                [0., 0., 0.],
                [frame.length, 1.47, frame.depth],
                palette.stone,
                0.04,
            );
            record_finish(first..mesh.materials.len(), layout.biome);
            continue;
        }
        let Some(span) = boundary::span(ctx, piece) else {
            boundary::post(ctx, piece, &mut mesh, &mut record_finish);
            continue;
        };
        let frame = WallFrame::new(piece);
        let stone = Palette::for_region(region(span.biome));
        let first = mesh.materials.len();
        let rng = &mut Random::new(span.seed);
        match span.treatment {
            boundary::Treatment::Rock => {
                let edge = if frame.along_x {
                    if piece.y > 0. {
                        2
                    } else {
                        3
                    }
                } else if piece.x > 0. {
                    0
                } else {
                    1
                };
                coastal::emit(piece, span, gates[edge], &mut mesh, &mut record_finish);
                continue;
            }
            boundary::Treatment::Rural => frame.rural(&mut mesh, &stone, rng),
            boundary::Treatment::Civic => frame.wall(&mut mesh, &stone, rng),
        }
        record_finish(first..mesh.materials.len(), span.biome);
    }
    // Walls are built from the datum, stand on the ground they cross and end
    // inside the crags.
    if !upland.level() {
        for [x, y, z] in mesh.positions.as_chunks_mut::<3>().0 {
            *y += upland.at(*x, *z) - (1.4 * upland.crag(*x, *z)).min(3.);
        }
    }
    if layout.pattern == game_sim::mobpit::city::CITY {
        let works = city::build(&mut mesh, ctx, &plan.city, &plan.cuts, record_finish);
        return (mesh, Dressing::default(), works);
    }
    let visual_region = region(layout.biome);
    let seed = grid::mix(ctx.seed, 7219, ctx.x, ctx.y);
    let wood = game_sim::mobpit::wonders::wood(ctx.seed, (ctx.x, ctx.y));
    let roads = &plan.roads;
    let mut dressing = roads::pave(plan, &mut mesh, terrain, &palette, seed);
    for (i, (o, recipe)) in layout
        .obstacles
        .iter()
        .zip(plan.recipes.iter().copied())
        .enumerate()
    {
        // Dripstone and crystals of a cave are drawn with its walls.
        if o.look == UNLISTED_LOOK || o.look != 0 && upland.cave().is_some() {
            continue;
        }
        let origin = [o.x, height(terrain, o.x, o.y), o.y];
        let key = grid::hash32(seed ^ (i as u32).wrapping_mul(0x9e37_79b9));
        let facing = roads.approaches()[i];
        if recipe == Recipe::Tree {
            if let Some(trees) = trees.as_deref_mut() {
                let plant = if wood {
                    Plant::Ancient
                } else {
                    Plant::of(visual_region, &mut Random::new(key))
                };
                trees::tree(trees, plant, origin, o.r, key);
                continue;
            }
        }
        if let Some(style) = style.filter(|_| recipe == Recipe::House) {
            let first = mesh.materials.len();
            style.emit(&mut mesh, origin, o.r, facing.unwrap_or(0.), key);
            record_finish(
                first..mesh.materials.len(),
                AUTHORED_MASONRY + layout.biome.min(3),
            );
        } else {
            recipe.emit_facing(&mut mesh, origin, o.r, visual_region, key, facing);
        }
    }
    scree::scatter(
        &mut mesh,
        ctx,
        layout,
        terrain,
        &upland,
        plan,
        &mut dressing.footings,
    );
    if let Some(trees) = trees.filter(|_| wood) {
        ferns(trees, ctx, layout, terrain, plan);
    }
    strata::columns(&mut mesh, ctx, &upland, palette.rock);
    if let Some(cave) = upland.cave() {
        grotto::build(&mut mesh, cave, &palette, seed);
    }
    if let Some(i) =
        game_sim::mobpit::wonders::crystal_hollow(ctx, layout).filter(|_| upland.cave().is_none())
    {
        grow_crystals(
            &mut mesh,
            layout,
            terrain,
            roads,
            &layout.obstacles[i],
            seed,
        );
    }
    for (center, angle, biome, kind) in gates.into_iter().flatten() {
        let first = mesh.materials.len();
        let center = add(center, [0., upland.at(center[0], center[2]), 0.]);
        match kind {
            boundary::GateKind::Arch => gateway(
                &mut mesh,
                center,
                angle,
                DOOR_HALF,
                WALL_THICKNESS,
                region(biome),
            ),
            boundary::GateKind::Lintel => boundary::lintel(&mut mesh, center, angle, biome),
        }
        record_finish(first..mesh.materials.len(), biome);
    }
    for platform in &layout.platforms {
        platform_deck(platform).pave(&mut mesh, palette.stone, &mut rng);
    }
    for ramp in &layout.ramps {
        let stone = if ramp.walkable() {
            palette.stone
        } else {
            blend(palette.stone, [0.83, 0.40, 0.20], 0.50)
        };
        ramp_deck(ramp).pave(&mut mesh, stone, &mut rng);
    }
    // A small corner shoal may be the only solid surface in open sea.
    // Preserve it for collision without erecting a chain of burning hearths.
    if offshore_room(ctx.seed, (ctx.x, ctx.y)) {
        return (mesh, dressing, city::Works::default());
    }
    // The rare layout with fewer than two obstacles still has corner posts.
    // These small wall-top dishes are outside the traversal area.
    for p in pieces.iter().filter(|p| p.width.max(p.depth) < 1.) {
        if mesh.hearths.len() >= 2 {
            break;
        }
        let (x, z) = (p.x as f32, p.y as f32);
        let origin = [x, upland.at(x, z) + WALL_HEIGHT, z];
        mesh.with_surface(Surface::Metal, |mesh| {
            mesh.lathe(
                origin,
                &[
                    (0., 0.10, BRONZE),
                    (0.05, 0.17, GOLD),
                    (0.10, 0.18, GOLD),
                    (0.10, 0.14, BRONZE),
                    (0.035, 0.07, [0.17, 0.075, 0.03]),
                ],
                8,
                0.,
                0.,
            )
        });
        mesh.hearths.push(FireBowl {
            origin: add(origin, [0., 0.064, 0.]),
            radius: 0.14,
        });
    }
    (mesh, dressing, city::Works::default())
}

/// Outcrops spread over the floor of a crystal hollow. Tall ones keep to the
/// solid footing of the first crystal; the rest are low enough to step over.
fn grow_crystals(
    mesh: &mut Architecture,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    roads: &RoadNetwork,
    heart: &Obstacle,
    seed: u32,
) {
    use distributed_game_world::architecture::outcrop;
    let at = |x: f32, y: f32| [x, height(terrain, x, y), y];
    for i in 0..3 {
        let (s, c) = (i as f32 * 2.1 + 0.4).sin_cos();
        let origin = at(heart.x + 0.72 * c, heart.y + 0.72 * s);
        outcrop(mesh, origin, 4.6 - 0.9 * i as f32, seed ^ i);
    }
    for i in 0..90u32 {
        let key = grid::mix(seed, 15543, i as i32, 0);
        // The golden angle spreads them evenly, thinning toward the walls.
        let (s, c) = (i as f32 * 2.399_963).sin_cos();
        let r = 1.9 + 1.55 * (i as f32).sqrt() + grid::unit(key);
        let (x, y) = (heart.x + r * c, heart.y + r * s);
        if crate::habitat::reserved(layout, x, y)
            || roads.covers([x, y])
            || terrain
                .surface(x, y)
                .is_none_or(|(_, slope)| slope[0].hypot(slope[1]) > 0.3)
        {
            continue;
        }
        let size = 0.22 + 0.5 * grid::unit(grid::hash32(key)) * (1. - r / 26.);
        outcrop(mesh, at(x, y), size, key);
    }
}

/// Layer codes used by masonry.wgsl. The four regional stones lead the
/// array, then a separate material for each craft. Both cuts use basalt.
/// The extra two codes identify which walls should pick up heat from below.
/// Authored building masonry receives 13..16, preserving its regional
/// substrate while a concept-only PBR finish is active.
/// Pavement carries an independent flag on its stone or glaze layer, and so
/// does bare stone in a room where it is alive.
pub(crate) fn finish_codes(
    mesh: &Architecture,
    biome: u8,
    hot_faces: &[std::ops::Range<usize>],
) -> Vec<u8> {
    let mut codes: Vec<u8> = mesh
        .materials
        .iter()
        .map(|surface| match surface {
            Surface::Masonry => biome.min(3),
            Surface::Rock => 4,
            Surface::Timber => 5,
            Surface::Roof => 6,
            Surface::Metal => 7,
            Surface::Foliage => 8,
            Surface::Fabric => 9,
            Surface::Crystal => 10,
            Surface::Cut => 11,
            Surface::Paving => PAVEMENT | biome.min(3),
            Surface::PavingInlay => PAVEMENT | 6,
        })
        .collect();
    for vertices in hot_faces {
        codes[vertices.clone()].fill(12);
    }
    codes
}

pub(crate) use crate::facade_uv::facade_uv;

/// Ferns stand in drifts under the crowns, off the paths and out of the water.
fn ferns(
    mesh: &mut Architecture,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    plan: &SettlementPlan,
) {
    let key = grid::mix(ctx.seed, 17581, ctx.x, ctx.y);
    for i in 0..900u32 {
        let id = grid::hash32(key ^ i.wrapping_mul(0x9e37_79b9));
        let roll = |k: u32| grid::unit(grid::hash32(id ^ k));
        let [x, y] = [1, 2].map(|k| (roll(k) - 0.5) * (2. * HALF - 1.6));
        let drift = game_sim::mobpit::meadow::climate(ctx, x, y).patch;
        if roll(3) > 1.9 * (0.62 - drift)
            || crate::habitat::reserved(layout, x, y)
            || plan.roads.covers([x, y])
        {
            continue;
        }
        if let Some((ground, _)) = terrain.surface(x, y) {
            if crate::hydrology::water_depth(ground) < -0.12 {
                trees::fern(mesh, [x, ground, y], 0.7 + 0.6 * roll(4), id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn wonders_change_only_the_stone_they_name() {
        use game_sim::mobpit::wonders;
        let tags = |x, y| {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let (mesh, tags) = build_finished(&ctx, &layout, &terrain(&ctx));
            (ctx, layout, mesh, tags)
        };
        // Growth marks bare stone and nothing else.
        let (ctx, _, _, alive) = tags(0, 6);
        assert!(wonders::living_stone(&ctx));
        assert!(alive.iter().any(|tag| tag & GROWTH != 0));
        assert!(alive
            .iter()
            .all(|tag| (tag & GROWTH != 0) == (tag & !GROWTH <= 4)));
        // Crystals keep off the solid sites, the roads and the doorways.
        let (ctx, layout, mesh, bare) = tags(4, -4);
        assert!(!wonders::living_stone(&ctx) && bare.iter().all(|tag| tag & GROWTH == 0));
        let heart = &layout.obstacles[wonders::crystal_hollow(&ctx, &layout).unwrap()];
        let far = mesh
            .materials
            .iter()
            .zip(mesh.positions.as_chunks::<3>().0)
            .filter(|(m, p)| {
                **m == Surface::Crystal && (p[0] - heart.x).hypot(p[2] - heart.y) > heart.r + 1.
            });
        assert!(far.count() > 500);
    }

    #[test]
    fn hot_rock_and_regional_finishes_keep_their_own_faces() {
        let mut seen = [false; 13];
        for (x, y) in [
            (22, -16),
            (0, -6),
            (1, 4),
            (6, -3),
            (-4, 1),
            (3, -4),
            (-8, -2),
            (-6, 0),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let mut mesh = build(&ctx, &layout, &ground);
            let start = mesh.materials.len();
            let hot = line_trenches(&mut mesh, &ctx, &layout, &ground);
            assert_eq!(
                hot.len(),
                (0..layout.holes.len())
                    .filter(|&i| crate::fissure::active(&ctx, &layout, i))
                    .count()
            );
            let tags = finish_codes(&mesh, layout.biome, &hot);
            assert_eq!(tags.len() * 3, mesh.positions.len());
            for (i, (&surface, &code)) in mesh.materials.iter().zip(&tags).enumerate() {
                assert_eq!(
                    code & PAVEMENT != 0,
                    matches!(surface, Surface::Paving | Surface::PavingInlay)
                );
                let tag = code & !PAVEMENT;
                seen[usize::from(tag)] = true;
                assert_eq!(tag >= 11, i >= start);
                assert_eq!(tag == 12, hot.iter().any(|v| v.contains(&i)));
                assert_eq!(
                    tag == layout.biome,
                    matches!(surface, Surface::Masonry | Surface::Paving)
                );
            }
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let code = |n: u32| tags[n as usize];
                assert_eq!([code(a), code(b)], [code(c); 2]);
            }
        }
        for role in [0, 1, 2, 3, 5, 6, 7, 8, 11, 12] {
            assert!(seen[role], "Missing surface {role}");
        }
    }

    #[test]
    fn trench_lips_follow_the_actual_grid_including_on_hills() {
        let mut raised = false;
        for (x, y) in [
            (22, -16),
            (-3, -1),
            (0, 0),
            (-5, -2),
            (5, 5),
            (-4, 3),
            (7, -2),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let mut cut = Architecture::default();
            line_trenches(&mut cut, &ctx, &layout, &ground);
            let points = cut.positions.as_chunks::<3>().0;
            assert_eq!(points.is_empty(), layout.holes.is_empty());
            assert!(cut.indices.len() / 3 <= 2800 * layout.holes.len());
            for hole in &layout.holes {
                let visible = crate::terrain_mesh::visible_terrain(&ground);
                for &[u, h, v] in visible.positions.as_chunks::<3>().0 {
                    if !hole.contains(u, v)
                        || (u != hole.x0 && u != hole.x1 && v != hole.y0 && v != hole.y1)
                    {
                        continue;
                    }
                    assert!(
                        points.contains(&[u, h, v]),
                        "missing rim at {x}, {y}: {u} {h} {v}"
                    );
                    raised |= h > 0.1;
                }
            }
        }
        assert!(raised, "include a trench with an elevated lip");
    }

    #[test]
    fn architecture_is_seeded_finite_and_bounded() {
        for (x, y) in [
            (-3, -1),
            (-1, -2),
            (0, 0),
            (3, 4),
            (1, 1),
            (-5, 2),
            (6, 9),
            (-11, -12),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let mesh = build(&ctx, &layout, &ground);
            let repeated = build(&ctx, &layout, &ground);
            assert_eq!(mesh.positions, repeated.positions);
            assert_eq!(mesh.indices, repeated.indices);
            assert_eq!(mesh.colors, repeated.colors);
            assert_eq!(mesh.hearths, repeated.hearths);
            assert!(mesh.positions.len() <= 225_000);
            assert!(mesh.indices.len() <= 145_000);
            assert_eq!(mesh.positions.len(), mesh.colors.len());
            let uv = facade_uv(&mesh);
            assert_eq!(uv.len() * 3, mesh.positions.len() * 2);
            assert!(uv.iter().all(|p| p.is_finite()));
            assert!(uv.iter().any(|p| p.abs() > 2.));
            assert!(mesh.positions.iter().all(|p| p.is_finite()));
            assert!(mesh.colors.iter().all(|p| (0.0..=1.0).contains(p)));
            assert!(mesh
                .indices
                .iter()
                .all(|i| (*i as usize) < mesh.positions.len() / 3));
            if offshore_room(ctx.seed, (x, y)) {
                assert!(mesh.hearths.is_empty());
            } else {
                assert!((2..=4).contains(&mesh.hearths.len()));
            }
        }
    }

    #[test]
    fn neighbourhood_architecture_has_a_fixed_geometry_budget() {
        let mut triangles = 0;
        for y in -4..=0 {
            for x in -3..=1 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let mesh = build(&ctx, &pit_room(&ctx), &terrain(&ctx));
                assert!(mesh.positions.len() <= 225_000);
                assert!(mesh.indices.len() <= 145_000);
                triangles += mesh.indices.len() / 3;
            }
        }
        assert!(triangles <= 820_000);
    }

    #[test]
    fn adjoining_rooms_agree_on_gateway_placement_and_style() {
        for (x, y) in [(-2, -3), (0, 0), (7, 3), (i32::MAX, i32::MIN)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let east = PitRoomContext {
                x: x.wrapping_add(1),
                ..ctx
            };
            let north = PitRoomContext {
                y: y.wrapping_add(1),
                ..ctx
            };
            assert_eq!(
                gateway_site(&ctx, 1).map(|(_, angle, region, kind)| (angle, region, kind)),
                gateway_site(&east, 2).map(|(_, angle, region, kind)| (angle, region, kind))
            );
            assert_eq!(
                gateway_site(&ctx, 4).map(|(_, angle, region, kind)| (angle, region, kind)),
                gateway_site(&north, 8).map(|(_, angle, region, kind)| (angle, region, kind))
            );
        }
    }

    #[test]
    fn a_shared_gateway_uses_its_owners_stone_and_keeps_the_metal_trim() {
        let mut ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let (center, angle, owner, _) = (0..50)
            .find_map(|x| {
                ctx.x = x;
                gateway_site(&ctx, 2).filter(|(_, _, _, kind)| *kind == boundary::GateKind::Arch)
            })
            .expect("west gate");
        let mut layout = pit_room(&ctx);
        layout.open = 1 | 4 | 8;
        layout.biome = (owner + 1) % 4;
        let (mesh, tags) = build_finished(&ctx, &layout, &terrain(&ctx));
        let mut standalone = Architecture::default();
        gateway(
            &mut standalone,
            center,
            angle,
            DOOR_HALF,
            WALL_THICKNESS,
            region(owner),
        );
        let expected = standalone
            .materials
            .iter()
            .filter(|&&m| m == Surface::Masonry)
            .count();
        assert!(expected > 0);
        assert!(tags.iter().filter(|&&v| v == owner).count() >= expected);
        assert!(tags.contains(&layout.biome));
        for (&code, &surface) in tags.iter().zip(&mesh.materials) {
            assert_eq!(code == 7, surface == Surface::Metal);
        }
    }

    #[test]
    fn paved_ramps_and_platforms_preserve_the_collision_surface() {
        let check = |deck: PavedDeck, bounds: [f32; 4], plane: &dyn Fn(f32, f32) -> f32| {
            let mut mesh = Architecture::default();
            deck.pave(
                &mut mesh,
                Palette::for_region(Region::Meadow).stone,
                &mut Random::new(19),
            );
            let points = mesh.positions.as_chunks::<3>().0;
            for &[x, y, z] in points {
                assert!(x >= bounds[0] - 1e-5 && x <= bounds[1] + 1e-5);
                assert!(z >= bounds[2] - 1e-5 && z <= bounds[3] + 1e-5);
                assert!(y >= deck.bottom - 1e-5 && y <= plane(x, z) + 1e-5);
            }
            let area: f32 = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|ids| {
                    let [a, b, c] = ids.map(|i| points[i as usize]);
                    if [a, b, c]
                        .iter()
                        .all(|p| (p[1] - plane(p[0], p[2])).abs() < 1e-5)
                    {
                        ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])).abs() * 0.5
                    } else {
                        0.
                    }
                })
                .sum();
            assert!((area - deck.length * deck.width).abs() < 1e-4);
        };
        let bounds = [-3., 2., 4., 7.];
        for uphill in 0..4 {
            let ramp = Ramp {
                x0: bounds[0],
                x1: bounds[1],
                y0: bounds[2],
                y1: bounds[3],
                height: 1.7,
                uphill,
                degrees: 30,
            };
            check(ramp_deck(&ramp), bounds, &|x, z| {
                ramp.height
                    * match uphill {
                        0 => (x + 3.) / 5.,
                        1 => (2. - x) / 5.,
                        2 => (z - 4.) / 3.,
                        _ => (7. - z) / 3.,
                    }
            });
        }
        for height in [0., 1.3] {
            let platform = Platform {
                x0: bounds[0],
                x1: bounds[1],
                y0: bounds[2],
                y1: bounds[3],
                height,
            };
            check(platform_deck(&platform), bounds, &|_, _| height);
        }
    }

    #[test]
    fn concept_material_preserves_the_authored_roles_and_only_replaces_masonry() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -3,
            y: -1,
        };
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        let style = BuildingStyle::regional(region(layout.biome), 1.45, &mut Random::new(17));
        let (mesh, tags) = build_styled(&ctx, &layout, &ground, Some(&style));
        let tag = AUTHORED_MASONRY + layout.biome;
        assert!(tags.contains(&tag));
        assert!(tags.contains(&layout.biome));
        let original = finish_codes(&mesh, layout.biome, &[]);
        assert!(tags.contains(&(AUTHORED_MASONRY + 10)), "window glass");
        assert!(tags.contains(&(AUTHORED_MASONRY + 5)), "timber");
        for (i, &code) in tags.iter().enumerate() {
            if code & PAVEMENT == 0 && code >= AUTHORED_MASONRY {
                assert_eq!(code - AUTHORED_MASONRY, original[i]);
                assert_eq!(code == tag, mesh.materials[i] == Surface::Masonry);
                assert!(mesh
                    .placements
                    .iter()
                    .any(|placement| placement.vertices.contains(&i)));
            }
        }
    }

    #[test]
    fn a_cached_settlement_matches_independent_architecture_and_plant_paving() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -18,
            y: 10,
        };
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        let sites = game_sim::mobpit::living::Sites::new(&ctx, &layout, &ground);
        for authored in [false, true] {
            let plan = settlement_plan(&ctx, &layout, &ground, &sites, authored);
            let (recipes, roads) = settlement(&ctx, &layout, &ground, authored);
            assert_eq!(plan.recipes, recipes);
            let homes: Vec<_> = plan.homes(&layout).collect();
            assert!(!homes.is_empty());
            for (recipe, obstacle) in recipes.iter().zip(&layout.obstacles) {
                assert_eq!(
                    homes.contains(&[obstacle.x, obstacle.y]),
                    *recipe == Recipe::House
                );
            }
            assert_eq!(plan.roads.approaches(), roads.approaches());
            for y in -40..40 {
                for x in -40..40 {
                    let p = [x as f32 * 0.5 + 0.25, y as f32 * 0.5 + 0.25];
                    assert_eq!(plan.roads.covers(p), roads.covers(p));
                }
            }
            let style = authored
                .then(|| BuildingStyle::regional(region(layout.biome), 2.4, &mut Random::new(7)));
            let (a, tags_a, trees_a) =
                build_living_with_plan(&ctx, &layout, &ground, &plan, style.as_ref());
            let (b, tags_b, trees_b) = build_living(&ctx, &layout, &ground, style.as_ref());
            assert_eq!(a.positions, b.positions);
            assert_eq!(a.indices, b.indices);
            assert_eq!(tags_a, tags_b);
            assert_eq!(trees_a.positions, trees_b.positions);
        }
    }

    #[test]
    fn image_evidence_reconstructs_actual_home_geometry_and_reset() {
        use crate::concept::{parse_metadata, synthesize_concept};
        let (w, h) = (220, 180);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let mut color = if y >= 160 {
                    [103, 117, 82]
                } else {
                    [156, 185, 205]
                };
                if (70..150).contains(&x) {
                    if y as f32 >= 8. + (x as f32 - 110.).abs() / 40. * 67. && y < 75 {
                        color = [47, 69, 85];
                    }
                    if (75..160).contains(&y) {
                        color = [197, 174, 138];
                        if (77..83).contains(&x) || (137..143).contains(&x) {
                            color = [98, 77, 53];
                        }
                        for a in [94, 122] {
                            for b in [91, 126] {
                                if (a..a + 12).contains(&x) && (b..b + 20).contains(&y) {
                                    color = [56, 43, 30];
                                }
                            }
                        }
                    }
                }
                rgb.extend(color);
            }
        }
        let generated = synthesize_concept(w as u32, h as u32, &rgb, "auto", 16).unwrap();
        let style = parse_metadata(&generated.metadata()).unwrap().style;
        assert_eq!(
            style.roof,
            distributed_game_world::architecture::RoofForm::Spire
        );
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 7,
            y: 3,
        };
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        let (base, tags, trees) = build_living(&ctx, &layout, &ground, None);
        let (authored, authored_tags, authored_trees) =
            build_living(&ctx, &layout, &ground, Some(&style));
        let (_, roads) = settlement(&ctx, &layout, &ground, true);
        let seed = grid::mix(ctx.seed, 7219, ctx.x, ctx.y);
        for (i, o) in layout
            .obstacles
            .iter()
            .enumerate()
            .filter(|(_, o)| o.look == DWELLING_FOUNDATION_LOOK)
        {
            let mut expected = Architecture::default();
            let key = grid::hash32(seed ^ (i as u32).wrapping_mul(0x9e37_79b9));
            let origin = [o.x, height(&ground, o.x, o.y), o.y];
            style.emit(
                &mut expected,
                origin,
                o.r,
                roads.approaches()[i].unwrap_or(0.),
                key,
            );
            let find = |mesh: &Architecture| {
                mesh.placements
                    .iter()
                    .find(|p| p.center == [o.x, o.y])
                    .unwrap()
                    .vertices
                    .clone()
            };
            let old = find(&base);
            let new = find(&authored);
            assert_eq!(
                &authored.positions[new.start * 3..new.end * 3],
                &expected.positions
            );
            assert_eq!(
                &authored.colors[new.start * 3..new.end * 3],
                &expected.colors
            );
            assert_eq!(&authored.materials[new.clone()], &expected.materials);
            assert!(authored_tags[new.clone()].contains(&(AUTHORED_MASONRY + layout.biome)));
            let peak = |mesh: &Architecture, r: std::ops::Range<usize>| {
                mesh.positions[r.start * 3..r.end * 3]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|p| p[1])
                    .fold(0., f32::max)
            };
            assert!(peak(&authored, new) > peak(&base, old) + 1.5);
        }
        assert_eq!(trees.positions, authored_trees.positions);
        // Even while the reference changes building and street meshes,
        // exterior boundaries and their surface roles retain their world key.
        let perimeter = |mesh: &Architecture| {
            mesh.positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(mesh.colors.as_chunks::<3>().0)
                .zip(&mesh.materials)
                .filter_map(|((&p, &c), &m)| {
                    (p[0].abs() > HALF + 0.003 || p[2].abs() > HALF + 0.003).then_some((p, c, m))
                })
                .collect::<Vec<_>>()
        };
        assert!(!perimeter(&base).is_empty());
        assert_eq!(perimeter(&base), perimeter(&authored));
        let (reset, reset_tags, reset_trees) = build_living(&ctx, &layout, &ground, None);
        assert_eq!(base.positions, reset.positions);
        assert_eq!(base.colors, reset.colors);
        assert_eq!(tags, reset_tags);
        assert_eq!(trees.positions, reset_trees.positions);
    }

    #[test]
    fn surveyed_rooms_develop_a_varied_settlement_and_authored_facades() {
        let mut civil = [false; 4];
        let mut authored = 0;
        for y in -4..=0 {
            for x in -3..=1 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let layout = pit_room(&ctx);
                let ground = terrain(&ctx);
                let (recipes, _) = settlement(&ctx, &layout, &ground, false);
                for recipe in recipes {
                    match recipe {
                        Recipe::House => civil[0] = true,
                        Recipe::Market => civil[1] = true,
                        Recipe::Guildhall => civil[2] = true,
                        Recipe::Colonnade => civil[3] = true,
                        _ => {}
                    }
                }
                let (custom, _) = settlement(&ctx, &layout, &ground, true);
                if custom.contains(&Recipe::House) {
                    authored += 1;
                }
            }
        }
        assert!(
            civil[0] && civil[1],
            "Missing ordinary homes or market buildings: {civil:?}"
        );
        assert!(
            civil[2] || civil[3],
            "Missing larger civic architecture: {civil:?}"
        );
        assert!(
            authored >= 18,
            "Only {authored} sampled rooms support supplied facades"
        );
    }

    #[test]
    fn concept_previews_use_existing_clear_solid_sites_and_preserve_trees() {
        let mut promoted = 0;
        let mut trees = 0;
        let mut kept_routes = 0;
        let mut preview_routes = 0;
        for y in -4..=0 {
            for x in -3..=1 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let layout = pit_room(&ctx);
                let ground = terrain(&ctx);
                let (regional, original_roads) = settlement(&ctx, &layout, &ground, false);
                let sites = game_sim::mobpit::living::Sites::new(&ctx, &layout, &ground);
                let plan = settlement_plan(&ctx, &layout, &ground, &sites, true);
                let roads = &plan.roads;
                let authored = &plan.recipes;
                let mut changes = 0;
                for (i, obstacle) in layout.obstacles.iter().enumerate() {
                    if obstacle.look == 2 {
                        trees += 1;
                        assert_eq!(regional[i], authored[i]);
                    }
                    if regional[i] == authored[i] {
                        continue;
                    }
                    changes += 1;
                    promoted += 1;
                    if original_roads.approaches()[i].is_some() {
                        assert!(plan.canonical_roads().is_some());
                        assert_eq!(roads.tiles(), original_roads.tiles());
                        kept_routes += 1;
                    } else {
                        assert!(plan.canonical_roads().is_none());
                        assert!(roads.approaches()[i].is_some());
                        preview_routes += 1;
                    }
                    assert_eq!(authored[i], Recipe::House);
                    assert!(matches!(obstacle.look, 0 | 1));
                    assert!(!matches!(regional[i], Recipe::Altar | Recipe::Crystal));
                    assert!(obstacle.r >= 0.8);
                    let mut style = BuildingStyle::regional(
                        region(layout.biome),
                        obstacle.r,
                        &mut Random::new(99),
                    );
                    style.height = 8.;
                    style.frontage = 2.4;
                    style.columns = 6;
                    let origin = [
                        obstacle.x,
                        height(&ground, obstacle.x, obstacle.y),
                        obstacle.y,
                    ];
                    let mut mesh = Architecture::default();
                    style.emit(
                        &mut mesh,
                        origin,
                        obstacle.r,
                        roads.approaches()[i].unwrap_or(0.),
                        99,
                    );
                    assert_eq!(mesh.placements[0].center, [obstacle.x, obstacle.y]);
                    assert_eq!(mesh.placements[0].radius, obstacle.r);
                    assert!(mesh
                        .positions
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .filter(|p| p[1] <= origin[1] + game_sim::mobpit::OBSTACLE_HEIGHT)
                        .all(
                            |p| (p[0] - obstacle.x).hypot(p[2] - obstacle.y) <= obstacle.r + 0.015
                        ));
                }
                assert!(changes <= usize::from(!regional.contains(&Recipe::House)));
            }
        }
        assert!(kept_routes > 0 && preview_routes > 0);
        assert!(promoted > 0 && trees > 0);
    }

    #[test]
    fn dry_forest_clearings_and_meadow_towns_have_connected_homes() {
        for (x, y, homes, trees) in [(-17, 10, 2, 10), (7, 3, 2, 10), (-18, 10, 2, 0)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let (recipes, roads) = settlement(&ctx, &layout, &ground, false);
            let mut inhabited = 0;
            for (i, o) in layout.obstacles.iter().enumerate() {
                if o.look == DWELLING_FOUNDATION_LOOK {
                    assert_eq!(recipes[i], Recipe::House);
                    assert!(o.r >= 2.25);
                    if roads.approaches()[i].is_some() {
                        inhabited += 1;
                    }
                }
                if recipes[i] == Recipe::House {
                    assert!(o.r >= 2.25);
                }
            }
            assert!(inhabited >= homes, "{x},{y}: {recipes:?}");
            assert!(recipes.iter().filter(|r| **r == Recipe::Tree).count() >= trees);
            assert_eq!(recipes.len(), layout.obstacles.len());
        }
    }

    #[test]
    fn rural_wall_faces_have_disjoint_interiors() {
        fn separates(first: [[f32; 2]; 3], second: [[f32; 2]; 3]) -> bool {
            (0..3).any(|i| {
                let [x, z] = first[i];
                let [end_x, end_z] = first[(i + 1) % 3];
                let side = |[px, pz]: [f32; 2]| (end_x - x) * (pz - z) - (end_z - z) * (px - x);
                let inside = side(first[(i + 2) % 3]).signum();
                second.iter().all(|&point| inside * side(point) <= 1e-5)
            })
        }

        let palette = Palette::for_region(Region::Forest);
        for piece in wall_pieces(0).iter().filter(|p| p.width.max(p.depth) > 1.) {
            let mut mesh = Architecture::default();
            WallFrame::new(piece).rural(&mut mesh, &palette, &mut Random::new(19));
            let positions = mesh.positions.as_chunks::<3>().0;
            assert!(
                positions.iter().any(|p| (p[1] - WALL_HEIGHT).abs() < 1e-5),
                "coping must reach the collision height"
            );
            for axis in 0..3 {
                let planes: Vec<_> = mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|tri| tri.map(|i| positions[i as usize]))
                    .filter_map(|tri| {
                        let plane = tri[0][axis];
                        tri.iter()
                            .all(|p| (p[axis] - plane).abs() < 1e-5)
                            .then(|| (plane, tri.map(|p| [p[(axis + 1) % 3], p[(axis + 2) % 3]])))
                    })
                    .collect();
                for (i, &(plane_a, a)) in planes.iter().enumerate() {
                    for &(plane_b, b) in &planes[i + 1..] {
                        assert!(
                            (plane_a - plane_b).abs() >= 1e-5 || separates(a, b) || separates(b, a),
                            "wall faces overlap on axis {axis} at {plane_a}: {a:?} and {b:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn stone_wall_stays_within_the_collision_footprint() {
        let palette = Palette::for_region(Region::Meadow);
        for piece in wall_pieces(0) {
            let frame = WallFrame::new(&piece);
            let mut mesh = Architecture::default();
            if frame.length > 1. {
                frame.wall(&mut mesh, &palette, &mut Random::new(19));
            } else {
                frame.post(&mut mesh, &palette);
            }
            assert!(
                mesh.positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .any(|p| p[1] <= BASIN.level()),
                "foot course must meet the bank under the outer face"
            );
            for p in mesh.positions.as_chunks::<3>().0 {
                assert!(
                    (p[0] - piece.x as f32).abs() <= piece.width as f32 / 2. + 0.001,
                    "{p:?}"
                );
                assert!(
                    (p[2] - piece.y as f32).abs() <= piece.depth as f32 / 2. + 0.001,
                    "{p:?}"
                );
                assert!(p[1] <= WALL_HEIGHT + 0.004);
            }
        }
    }
}
