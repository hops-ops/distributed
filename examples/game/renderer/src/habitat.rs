//! Mob Pit supplies climate and playable-space masks. Geometry stays in room
//! coordinates and inherits the same floating origin as the collision floor.
mod fields;
pub(crate) mod focus;
mod fringe;
mod garden;
pub(crate) mod grass;
pub(crate) mod seabed;
#[cfg(target_arch = "wasm32")]
pub(crate) use fields::{profile as field_profile, FieldPlan};
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use garden::append_garden;
#[cfg(target_arch = "wasm32")]
pub(crate) use garden::{
    append_garden, append_garden_structure, append_hedges, garden_plot_name, garden_seed_name,
};

use crate::hydrology::water_depth;
pub(crate) use distributed_game_world::botany::Mesh as Cover;
use distributed_game_world::{
    botany::{self, Biome, Placement, Recipe, Root, SiteSample, Species},
    ecology::woodland::{Scar, CELLS},
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{
        living::GardenSite, PitRoomContext, PitRoomLayout, RoomTerrain, DOOR_HALF, ROOM_SIZE,
    },
};

use game_sim::mobpit::{
    meadow::climate as site,
    upland::{upland, Rock},
};

/// How far the leaves of a plant reach to each side (m).
pub(crate) fn breadth(root: &Root) -> f32 {
    if root.undergrowth {
        0.28
    } else {
        (root.height * 0.56).clamp(0.24, 0.65)
    }
}

/// Keep one support point per visible root for Babylon. The plant
/// generator appends a contiguous group of vertices and triangles for
/// each root, including every branch and any split UV vertices.
pub(crate) fn rooted_cover(
    roots: &[Root],
    detail: botany::Detail,
) -> (Cover, crate::architecture::Footings) {
    let mut bounds = Vec::new();
    let mut vertices = 0;
    let mesh = Cover::grow_detail_with_wind(roots, detail, |root, wind| {
        vertices += wind.len() / 2;
        let [x, _, y] = root.position;
        bounds.push((vertices as u32, [x, y]));
    });
    let mut supports = crate::architecture::Footings::default();
    let mut end = 0;
    for (limit, at) in bounds {
        let start = end;
        while mesh.indices.get(end).is_some_and(|&i| i < limit) {
            end += 3;
        }
        if end > start {
            supports.point(start..end, at);
        }
    }
    debug_assert_eq!(end, mesh.indices.len());
    (mesh, supports)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn ground_colors(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    positions: &[f32],
) -> Vec<f32> {
    let coast = game_sim::mobpit::drainage::coast(ctx.seed, (ctx.x, ctx.y));
    coastal_samples(ctx, layout, positions, &coast)
        .flat_map(|(color, _, _)| color)
        .collect()
}

/// Whether so many walk at a place that no grass grows there: in the yard of a
/// castle, where some is left at the foot of the walls, and in its towers.
#[cfg(target_arch = "wasm32")]
pub(crate) fn trodden(ctx: &PitRoomContext) -> impl Fn([f32; 2]) -> bool + '_ {
    use distributed_game_world::masonry::Building::Castle;
    let building = game_sim::mobpit::ruin::building(ctx.seed, (ctx.x, ctx.y));
    let castle = building.filter(|it| it.what == Castle);
    let yard = castle.map(|site| site.area());
    // Of all that it covers, only the walls around the yard are so wide.
    let covers = castle.into_iter().flat_map(|site| site.covers());
    let towers: Vec<_> = covers.filter(|[a, b]| b[1] - a[1] < 10.).collect();
    move |[x, y]| {
        let within = |[from, to]: [[f32; 2]; 2]| {
            (x - from[0]).min(to[0] - x).min(y - from[1]).min(to[1] - y)
        };
        yard.is_some_and(|area| within(area) > 4.4 + 7. * (site(ctx, x, y).patch - 0.5).max(0.))
            || towers.iter().any(|&tower| within(tower) > 0.9)
    }
}

/// Dry linear pigment of dune sand.
const DUNE: [f32; 3] = [0.73, 0.56, 0.38];
/// And that of a lawn, which hides the soil.
const LAWN: [f32; 3] = [0.21, 0.32, 0.085];

/// The terrain outlives the nearby blade pages. Bake the same straw and
/// shade traits while the coastal survey already has the site's climate,
/// with the share of dune sand last.
pub(crate) fn coastal_samples<'a>(
    ctx: &'a PitRoomContext,
    layout: &'a PitRoomLayout,
    positions: &'a [f32],
    coast: &'a distributed_game_world::water::coast::Coast,
) -> impl Iterator<Item = ([f32; 3], [f32; 2], f32)> + 'a {
    let lawn = game_sim::mobpit::ruin::building(ctx.seed, (ctx.x, ctx.y))
        .and_then(game_sim::mobpit::meadow::lawn);
    let upland = upland(ctx.seed, (ctx.x, ctx.y));
    let footings: Vec<_> = layout
        .obstacles
        .iter()
        .map(|o| {
            (
                o,
                game_sim::mobpit::drainage::foundation_apron(ctx.seed, (ctx.x, ctx.y), [o.x, o.y]),
            )
        })
        .collect();
    positions
        .as_chunks::<3>()
        .0
        .iter()
        .copied()
        .map(move |[x, h, y]| {
            // Bake the contact shade into the same sample as the soil. Taper
            // it at the tile cut so both owners still agree on every seam.
            let depth = water_depth(h);
            let exposure = if (-0.85..=0.19).contains(&depth) {
                coast.exposure([x, y])
            } else {
                0.
            };
            let mut shade = 0_f32;
            let mut apron = 0_f32;
            let mut scour = 0_f32;
            for &(o, profile) in &footings {
                let offset = [x - o.x, y - o.y];
                let delta = offset[0].powi(2) + offset[1].powi(2);
                let reach = o.r + if exposure > 0. { 3.8 } else { 1.1 };
                if delta < reach * reach {
                    let distance = delta.sqrt();
                    shade = shade.max((o.r + 1.1 - distance).clamp(0., 1.));
                    let fringe = ((reach - distance) / 2.).clamp(0., 1.);
                    apron = apron.max(fringe);
                    if exposure > 0. {
                        let rim = distance - o.r - 1.;
                        let bank = profile.clearance(offset, distance, o.r + 1., 1.);
                        scour = scour.max(((bank - rim) / rim.max(0.35)).clamp(0., 1.) * fringe);
                    }
                }
            }
            let edge = (HALF - x.abs().max(y.abs())).clamp(0., 1.);
            let wet = (1. + depth / 0.1).clamp(0., 1.);
            let environment = site(ctx, x, y);
            let mut color = coast.pigment([x, y], -depth, environment);
            // Irregular deposits of mineral silt and wind-exposed turf on
            // wet foundations. Bare sandy lanes still show through between
            // bands of vegetation; the material fades at room boundaries.
            if apron > 0. && exposure > 0. {
                let band =
                    ((depth + 0.85) / 0.32).clamp(0., 1.) * ((0.19 - depth) / 0.19).clamp(0., 1.);
                let patch = ((environment.patch - 0.33) / 0.40).clamp(0., 1.);
                let patch = patch * patch * (3. - 2. * patch);
                let shade =
                    (0.08 + 0.60 * patch + 0.45 * scour).min(0.85) * apron * edge * exposure * band;
                let mineral = match layout.biome {
                    0 => [0.31, 0.32, 0.29],
                    1 => [0.43, 0.31, 0.19],
                    2 => [0.20, 0.29, 0.15],
                    _ => [0.25, 0.34, 0.18],
                };
                color = std::array::from_fn(|i| color[i] + (mineral[i] - color[i]) * shade);
            }
            let color = color.map(|v| v * (1. - 0.48 * shade * shade * edge) * (1. - 0.32 * wet));
            let dune = game_sim::mobpit::wonders::sand(ctx, [x, y], -depth);
            let color: [f32; 3] = std::array::from_fn(|i| color[i] + (DUNE[i] - color[i]) * dune);
            // Dust and splinters of the rock fill the gaps in what has rolled down.
            let rubble = upland.rubble(x, y);
            let dust = match upland.rock(x, y) {
                Rock::Granite => [0.40, 0.33, 0.27],
                Rock::Sandstone => [0.50, 0.30, 0.19],
                Rock::Slate => [0.25, 0.205, 0.17],
                Rock::Basalt => [0.22, 0.18, 0.15],
            };
            let color: [f32; 3] =
                std::array::from_fn(|i| color[i] + (dust[i] - color[i]) * 0.9 * rubble);
            // Clearance, salt and grade only affect blade count and length.
            let stand = distributed_game_world::grass::Stand::survey(environment, [0.; 2], 1., 0.);
            let p = [x, y];
            if lawn.is_some_and(|[min, max]| (0..2).all(|k| min[k] < p[k] && p[k] < max[k])) {
                return (LAWN, [0.4 * stand.straw, stand.shade], 0.);
            }
            // No grass shades the soil there. The channel carries the rubble, over one.
            let shade = if rubble > 0. {
                1. + rubble
            } else {
                stand.shade
            };
            (color, [stand.straw, shade], dune)
        })
}

// The authority reserves the cultivated pad itself. Keep the surrounding
// crowns clear of its timber edges, low hedges, and inspection samples.
fn garden_reserved(garden: GardenSite, x: f32, z: f32) -> bool {
    let [dx, dz] = [(x - garden.center[0]).abs(), (z - garden.center[1]).abs()];
    let (along, across) = if garden.east_west { (dx, dz) } else { (dz, dx) };
    along <= 2.6 + 0.60 && across <= 1.8 + 0.60
}

pub(crate) fn reserved(pit: &PitRoomLayout, x: f32, y: f32) -> bool {
    let edge = x.abs().max(y.abs());
    if edge > HALF - 0.9
        || (edge > HALF - 4. && x.abs().min(y.abs()) < DOOR_HALF + 0.45)
        || (x * x + y * y < 3.)
    {
        return true;
    }
    let inside = |x0: f32, y0: f32, x1: f32, y1: f32| {
        x >= x0 - 0.5 && x <= x1 + 0.5 && y >= y0 - 0.5 && y <= y1 + 0.5
    };
    pit.holes.iter().any(|h| inside(h.x0, h.y0, h.x1, h.y1))
        || pit.ramps.iter().any(|r| inside(r.x0, r.y0, r.x1, r.y1))
        || pit.platforms.iter().any(|p| inside(p.x0, p.y0, p.x1, p.y1))
        || pit
            .obstacles
            .iter()
            .any(|o| (x - o.x).powi(2) + (y - o.y).powi(2) < (o.r + 0.40).powi(2))
}

#[cfg(test)]
pub(crate) fn plants(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Vec<Root> {
    plants_in(ctx, layout, terrain, None)
}

#[cfg(test)]
pub(crate) fn plants_in(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    preset: Option<&str>,
) -> Vec<Root> {
    let garden = game_sim::mobpit::living::garden(ctx, layout, terrain);
    plants_with_garden(ctx, layout, terrain, preset, garden)
}

pub(crate) fn plants_with_garden(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    preset: Option<&str>,
    garden: Option<game_sim::mobpit::living::GardenSite>,
) -> Vec<Root> {
    if layout.pattern == game_sim::mobpit::city::CITY || layout.pattern == game_sim::mobpit::CAVERN
    {
        return Vec::new();
    }
    let biome = preset.and_then(botany::habitat).unwrap_or(Biome::Auto);
    // Nothing roots on a cliff.
    let cliff = |x, z| {
        terrain
            .surface(x, z)
            .is_some_and(|(_, slope)| slope[0].hypot(slope[1]) > 1.)
    };
    let occupied = |x, z| {
        reserved(layout, x, z) || cliff(x, z) || garden.is_some_and(|g| garden_reserved(g, x, z))
    };
    let mut stand = botany::scatter(
        Placement {
            seed: ctx.seed,
            tile: [ctx.x, ctx.y],
            extent: ROOM_SIZE,
            strata: 52,
            scale: 1.52,
        },
        biome,
        |x, y| {
            if occupied(x, y) {
                return None;
            }
            let (ground, slope) = terrain.surface(x, y)?;
            let depth = water_depth(ground);
            let environment = site(ctx, x, y);
            let climate = game_sim::mobpit::drainage::survey(ctx.seed, (ctx.x, ctx.y), x, y);
            // Preserve the original playable paths even for the named garden
            // previews. The same water surface determines both aquatic roots
            // and shore color.
            Some(SiteSample {
                ground,
                // Alpine turf takes over from woodland on the way up.
                elevation: environment.elevation.max(ground / 9.),
                moisture: environment.moisture
                    - 0.3 * game_sim::mobpit::wonders::sand(ctx, [x, y], -depth),
                disturbance: environment.wear,
                patch: environment.patch,
                density: 1.,
                depth,
                sea: climate.sea,
                flow: climate.flow,
                slope,
            })
        },
    );
    // Strap ferns and spring flowers take the ground under the crowns, a kind
    // to every few metres. The tall ferns are drawn with the trees.
    let wood = game_sim::mobpit::wonders::wood(ctx.seed, (ctx.x, ctx.y));
    if wood {
        use Species::*;
        const FLOOR: [Species; 4] = [HartsTongue, WoodAnemone, WildGarlic, WoodAnemone];
        for root in stand.iter_mut().filter(|r| r.water_depth < -0.2) {
            let [x, _, z] = root.position;
            let band = site(ctx, x, z).patch * 3.1 + 0.3 * grid::unit(root.seed ^ 0x3b);
            let mut plant = Root::new(
                FLOOR[(band.rem_euclid(1.) * FLOOR.len() as f32) as usize],
                root.position,
                root.seed,
            );
            plant.height *= 1.1 + 0.5 * grid::unit(root.seed ^ 0x91);
            plant.vigor = 0.85;
            plant.exposure = 0.6;
            plant.water_depth = root.water_depth;
            plant.slope = root.slope;
            plant.state.maturity = root.state.maturity;
            *root = plant;
        }
    }
    // Reserve enough water for a floating organ at the lowest live stage.
    // A pad on an intermittently dry bank cannot remain afloat.
    stand.retain(|root| !root.species.info().floating() || root.water_depth >= 0.06);
    // Butterbur wants a stream bank: it would cover a whole meadow. Its broad
    // leaves cannot lie on a slope.
    stand.retain(|root| {
        root.species != Species::Butterbur
            || root.water_depth > -0.35 && root.slope[0].hypot(root.slope[1]) < 0.3
    });
    for root in &mut stand {
        let info = root.species.info();
        if info.floating() {
            root.height = match root.species {
                Species::WhiteWaterLily | Species::YellowPondLily => 0.35,
                Species::Duckweed => 0.09,
                Species::Frogbit | Species::WaterCrowfoot => 0.21,
                _ => 0.26,
            } * (0.83 + 0.29 * grid::unit(root.seed));
        } else if !info.submerged() {
            let ceiling = match info.recipe {
                Recipe::Grass | Recipe::Rosette => 0.74,
                Recipe::Fruit | Recipe::Rose | Recipe::Vine | Recipe::Hedge => 0.96,
                Recipe::Reed | Recipe::Cattail => 1.32,
                Recipe::Fern | Recipe::StrapFern => 1.1,
                Recipe::Wheat
                | Recipe::Barley
                | Recipe::Oats
                | Recipe::Maize
                | Recipe::Sunflower => 1.35,
                _ => 0.93,
            };
            root.height = root
                .height
                .clamp((info.height * 0.52).clamp(0.04, 0.17), ceiling);
        }
    }

    // The fine layer adds coherent gaps and local understory in natural
    // fields. Cultivated row profiles already describe their planting and
    // lane widths, and aquatic presets reserve the water for their members.
    let fine_members = match biome {
        Biome::Auto => None,
        Biome::Preset(profile) => {
            if profile.water || !profile.rows.is_empty() {
                return stand;
            }
            let low: Vec<_> = profile
                .members
                .iter()
                .copied()
                .filter(|(species, _)| {
                    let info = species.info();
                    !info.aquatic()
                        && matches!(
                            info.recipe,
                            Recipe::Grass
                                | Recipe::Rosette
                                | Recipe::StrapFern
                                | Recipe::Fern
                                | Recipe::Dandelion
                                | Recipe::Clove
                        )
                })
                .collect();
            if low.is_empty() {
                return stand;
            }
            Some(low)
        }
    };
    let fine_weight = fine_members
        .as_ref()
        .map_or(0., |members| members.iter().map(|(_, w)| *w).sum());
    const UNDER: i32 = 84;
    let step = ROOM_SIZE / UNDER as f32;
    for j in 0..UNDER {
        for i in 0..UNDER {
            let id = botany::cell_seed(
                ctx.seed ^ 0xa448f,
                ctx.x.wrapping_mul(UNDER).wrapping_add(i),
                ctx.y.wrapping_mul(UNDER).wrapping_add(j),
            );
            let chance = |salt| grid::unit(distributed_game_world::variation(id ^ salt));
            let x = -HALF + step * (i as f32 + 0.13 + 0.74 * chance(0x13));
            let z = -HALF + step * (j as f32 + 0.13 + 0.74 * chance(0x48));
            if occupied(x, z) {
                continue;
            }
            let Some((h, slope)) = terrain.surface(x, z) else {
                continue;
            };
            let depth = water_depth(h);
            if depth > 0. {
                continue;
            }
            let environment = site(ctx, x, z);
            let bank = ((depth + 0.3) / 0.3).clamp(0., 1.);
            let sand = game_sim::mobpit::wonders::sand(ctx, [x, z], -depth);
            let density = if fine_members.is_some() {
                0.28 + 0.38 * environment.patch + 0.29 * bank
            } else {
                let regional = match layout.biome {
                    0 => 0.78,
                    1 => 0.83,
                    2 => 0.94,
                    _ => 1.,
                };
                (0.24 + 0.35 * environment.patch + 0.25 * bank) * regional
            } * (1. - environment.wear).powi(2);
            // Each small colony shares a seed-stable, metre-scale patch of
            // cover. Bare gaps and overlapping crowns emerge without more
            // candidates or a different room-wide density budget.
            let scale = grid::CELL / ROOM_SIZE;
            let clump = grid::noise(
                ctx.seed,
                0xc76a,
                (ctx.x, ctx.y),
                ((x + HALF) * scale, (z + HALF) * scale),
                2,
            );
            let density = density * (0.34 + 1.32 * clump);
            if chance(0x77) > density {
                continue;
            }
            let position = [x, h, z];
            let role = chance(0x581);
            let mut root = if bank > 0.35 && role < 0.04 {
                let mut root = Root::shale(position, 0.075 + 0.085 * chance(0x22), id).unwrap();
                root.slope = slope;
                root
            } else if bank > 0.35 && role < 0.08 {
                let mut root =
                    Root::surface_cover((id % 3) as u8, position, 0.15 + 0.13 * chance(0x5c), id)
                        .unwrap();
                root.slope = slope;
                root
            } else {
                let species = if let Some(members) = &fine_members {
                    let mut pick = role * fine_weight;
                    members
                        .iter()
                        .find(|(_, weight)| {
                            pick -= *weight;
                            pick < 0.
                        })
                        .unwrap_or(&members[members.len() - 1])
                        .0
                } else {
                    use Species::*;
                    let guild: &[Species] = if sand > 0.2 {
                        // What stands on sand has dried where it grew.
                        &[Hay, Stonecrop, Hay, WildCarrot, Hay, Mullein]
                    } else if bank > 0.3 && environment.moisture > 0.5 {
                        &[
                            HartsTongue,
                            WallFern,
                            Fiddlehead,
                            Plantain,
                            Meadow,
                            WhiteClover,
                        ]
                    } else {
                        match if wood { 2 } else { layout.biome } {
                            0 => &[Painterly, Stonecrop, Plantain, Yarrow, WhiteClover, Lawn],
                            1 => &[Painterly, Hay, Plantain, Stonecrop, WildCarrot, Yarrow],
                            2 => &[
                                WoodFern,
                                WallFern,
                                Fiddlehead,
                                HartsTongue,
                                WhiteClover,
                                Painterly,
                            ],
                            _ => &[Meadow, Lawn, WhiteClover, RedClover, Plantain, Dandelion],
                        }
                    };
                    // Most neighbors share a broad patch, with a little
                    // independent botanical variation at its edges.
                    let band = (environment.patch * 2.3 + role * 0.37).rem_euclid(1.);
                    guild[(band * guild.len() as f32) as usize]
                };
                let mut root = Root::new(species, position, id);
                // Preserve the species' actual proportions. A clover mat,
                // low lawn and plantain cannot all be the height of a fern.
                let scale = 0.57 + 0.43 * chance(0x7c) + 0.12 * bank;
                root.height = (root.height * scale).clamp(0.045, 0.47);
                root.slope = slope.map(|v| v.clamp(-0.7, 0.7));
                root.state.maturity = 0.29 + 0.18 * chance(0x31);
                root
            };
            root.undergrowth = true;
            root.vigor = (0.32 + 0.52 * environment.moisture + 0.27 * environment.patch
                - 0.4 * sand)
                .clamp(0., 1.);
            root.water_depth = depth;
            stand.push(root);
        }
    }
    // Sand keeps no water: what grows there has dried, some of it more.
    for root in &mut stand {
        let [x, _, z] = root.position;
        let sand = game_sim::mobpit::wonders::sand(ctx, [x, z], -root.water_depth);
        root.state.drought = sand * (0.55 + 0.45 * grid::unit(root.seed ^ 0x5d));
    }
    if matches!(biome, Biome::Auto) {
        fringe::append(&mut stand, ctx, layout, terrain, occupied);
    }
    stand
}

/// Floating vertices share the ordinary cover batch. The integer portion
/// of their wind phase identifies the signed room in the shore atlas, and
/// its fractional portion retains each crown's original animation phase.
pub(crate) fn grow_cover(
    roots: &[Root],
    detail: botany::Detail,
    ctx: &PitRoomContext,
) -> (Cover, focus::Catalogue) {
    let mut catalogue = focus::Catalogue::room(ctx);
    let slot = ctx.x.rem_euclid(32) + ctx.y.rem_euclid(32) * 32;
    let mesh = Cover::grow_detail_with_wind(roots, detail, |root, wind| {
        catalogue.record(root, wind.len() / 2, detail == botany::Detail::Near);
        if !root.species.info().floating() {
            return;
        }
        for pair in wind.as_chunks_mut::<2>().0 {
            pair[0] = slot as f32 + (pair[0] / std::f32::consts::TAU).rem_euclid(1.).min(0.9998);
            pair[1] = -8. - pair[1].abs();
        }
    });
    (mesh, catalogue)
}

/// Authority-owned orchard tree, with a tall clear bole and broad fruiting
/// canopy. The site identity survives fruit collection and fire recovery.
pub(crate) fn bearing_tree(ctx: &PitRoomContext, terrain: &RoomTerrain, site: [f32; 2]) -> Root {
    let seed = grid::mix(ctx.seed, 14005, ctx.x, ctx.y);
    let (ground, _) = terrain.surface(site[0], site[1]).unwrap_or((0., [0.; 2]));
    let mut tree = Root::new(Species::Fig, [site[0], ground, site[1]], seed);
    tree.height = 3.20 + 0.30 * grid::unit(seed);
    tree.vigor = 0.89;
    tree.exposure = 0.74;
    tree.state.maturity = 0.82;
    tree.state.cultivated = true;
    tree
}

/// The forest cohort and authoritative fire scar select an ecological guild
/// without relocating the original plant crown. Cultivated and aquatic
/// roots continue through their own harvest and growth rules.
pub(crate) fn apply_succession(
    root: &mut Root,
    age: f32,
    humidity: f32,
    char: f32,
    heat: f32,
) -> bool {
    botany::forest_succession(
        root,
        botany::Succession {
            age,
            moisture: humidity,
            char,
            heat,
        },
    )
}

/// The foliage geometry only needs a distinction between an active crown
/// fire and a cooling scar. Every heat step remains in the authoritative
/// woodland stream for flame and smoke rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CoverScars([[u8; 16]; CELLS]);

impl Default for CoverScars {
    fn default() -> Self {
        Self([[b'0'; 16]; CELLS])
    }
}

impl CoverScars {
    pub(crate) fn from_woodland(symbols: &str) -> Self {
        let mut scars = Self::default();
        for (i, symbol) in symbols.bytes().take(CELLS).enumerate() {
            let scar = Scar::decode(symbol);
            scars.0[i].fill(if scar.heat > 0.18 {
                // The canopy remains scorched while the flames fluctuate.
                Scar { char: 1., heat: 1. }.encode()
            } else {
                Scar {
                    char: scar.char,
                    heat: 0.,
                }
                .encode()
            });
        }
        scars
    }

    fn harvest_roots(sites: game_sim::mobpit::living::Sites) -> impl Iterator<Item = [f32; 2]> {
        sites.tree.into_iter().chain(
            sites
                .garden
                .into_iter()
                .flat_map(|g| (0..3).map(move |i| g.plot(i))),
        )
    }

    pub(crate) fn harvest_changed(
        &self,
        next: &Self,
        sites: game_sim::mobpit::living::Sites,
    ) -> bool {
        Self::harvest_roots(sites)
            .any(|p| self.at(p).harvest_blocked() != next.at(p).harvest_blocked())
    }

    /// Cultivated sites use the exact published harvest gate. Its last
    /// residual heat band matters even when ordinary foliage can skip it.
    /// Do not invalidate every distant crown for this small heat change.
    pub(crate) fn with_harvest_sites(
        mut self,
        symbols: &str,
        sites: game_sim::mobpit::living::Sites,
    ) -> Self {
        for p in Self::harvest_roots(sites) {
            let uv = game_sim::mobpit::living::uv(p);
            let scar = Scar::at(symbols, uv);
            if scar.heat <= 0.18 && scar.harvest_blocked() && scar.char <= 0.30 {
                self.0[Scar::index(uv)][Scar::site(uv)] = scar.encode();
            }
        }
        self
    }

    /// Gas at a neighbor's feet cannot erase a whole tree crown. Rich
    /// observations override the coarse legacy projection per root.
    pub(crate) fn with_fire(
        mut self,
        view: Option<&distributed_game_world::ecology::woodland::FireView>,
    ) -> Self {
        if let Some(view) = view {
            for p in &view.patches {
                for (out, s) in self.0[p.index as usize].iter_mut().zip(&p.sites) {
                    let heat = if s.release > 0.18 {
                        1.
                    } else if s.release > 0.1 {
                        1. / 7.
                    } else {
                        0.
                    };
                    // Preserve the harvest boundary across the lower-precision mesh cache.
                    let char = if s.char > 0.30 {
                        s.char.max(3. / 7.)
                    } else {
                        s.char
                    };
                    *out = Scar { heat, char }.encode();
                }
            }
        }
        self
    }

    #[cfg(test)]
    pub(crate) fn pristine(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn at(&self, position: [f32; 2]) -> Scar {
        let uv = game_sim::mobpit::living::uv(position);
        Scar::decode(self.0[Scar::index(uv)][Scar::site(uv)])
    }
}

pub(crate) fn apply_ecology(
    root: &mut Root,
    season: botany::Season,
    forest: bool,
    age: f32,
    humidity: f32,
    scar: Scar,
) {
    root.state.season = season;
    if forest && apply_succession(root, age, humidity, scar.char, scar.heat) {
        return;
    }
    if root.pebble.is_some()
        || root.strand == Some(botany::Strand::Driftwood)
        || root.species.info().aquatic()
    {
        return;
    }
    let variation = grid::unit(root.seed);
    let maturity = (age + 0.33 * variation - 0.12).clamp(0.14, 1.);
    root.state.maturity = (root.state.maturity * 0.35 + maturity * 0.65).clamp(0., 1.);
    root.state.growth *= if root.undergrowth {
        1.05 - maturity * 0.20
    } else {
        0.68 + maturity * 0.36
    };
    root.state.wetness = humidity;

    // Dry meadows and steppe retain their own burnt stalks. The established
    // fruit tree keeps its woody framework, while its crown sheds foliage.
    if scar.char >= 6. / 7.
        && !root.undergrowth
        && root.strand.is_none()
        && root.surface.is_none()
        && !(root.species == Species::Fig && root.height > 2.)
        && grid::unit(root.seed ^ 0x861a) < 0.24
    {
        root.species = Species::DryStems;
        root.variant = (root.seed % u32::from(root.species.info().variants)) as u8;
        root.height = 0.28 + 0.25 * variation;
        root.state.growth = 0.4;
        root.state.maturity = 1.;
        root.state.fruit = 0.;
        root.state.char = scar.char;
        return;
    }
    apply_damage(root, (1. - scar.char * 1.35).max(0.), scar);
}

/// Most tufts and rosettes of a meadow have died back to the ground in winter. Pebbles,
/// driftwood and what covers a stone are roots as well, and stay.
pub(crate) fn withered(root: &Root) -> bool {
    root.state.season == botany::Season::Winter
        && !root.state.cultivated
        && root.pebble.is_none()
        && root.strand != Some(botany::Strand::Driftwood)
        && root.surface.is_none()
        && matches!(
            root.species.info().recipe,
            Recipe::Grass | Recipe::Straw | Recipe::Rosette | Recipe::StrapFern
        )
        && grid::unit(root.seed ^ 0x5e1d) < 0.65
}

/// Sample damage onto the original seeded stand before building cover.
pub(crate) fn apply_damage(root: &mut Root, regrowth: f32, scar: Scar) {
    if root.pebble.is_some()
        || root.strand == Some(botany::Strand::Driftwood)
        || root.species.info().aquatic()
    {
        return;
    }
    // A cultivated plot that has passed the authority's scar threshold
    // can have a full harvest even while its leaves and bark are recovering.
    // Keep those edible organs visible, along with the remaining soot.
    let ready = root.state.cultivated && root.state.fruit >= 1. && !scar.harvest_blocked();
    let maturity = root.state.maturity;
    // A faint ember can still make a plot unavailable. Retain the visible
    // cane and foliage, but keep the produce from appearing fully ripe.
    let regrowth = if root.state.cultivated && scar.heat > 0.1 {
        regrowth.min(0.82)
    } else {
        regrowth
    };
    root.state.recover(regrowth, scar.char);
    if ready {
        root.state.fruit = 1.;
        root.state.maturity = maturity;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn removing_unsupported_runs_matches_regrowing_every_surviving_plant() {
        use botany::Detail;
        use game_sim::mobpit::RoomMovement;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 4,
            y: 0,
        };
        let mut room = RoomMovement::new(ctx);
        let mut stand = plants(&ctx, &pit_room(&ctx), &room.terrain());
        // Include a whole tree at the impact site, even on the far LOD.
        stand.push(Root::new(Species::Fig, [-0.5, 0., 4.5], 17));
        assert!(room.excavate_radius([-0.5, 4.5, 0.], 5.2));
        let kept: Vec<_> = stand
            .iter()
            .filter(|p| !room.cuts().disturbed(p.position[0], p.position[2]))
            .cloned()
            .collect();
        for detail in [Detail::Mid, Detail::Far] {
            let (original, mut supports) = rooted_cover(&stand, detail);
            let lost = supports.lost_ranges(room.cuts()).unwrap();
            assert!(supports.lost_ranges(room.cuts()).is_none());
            assert_eq!(
                supports.lost_ranges(&Default::default()).unwrap(),
                Vec::<u32>::new()
            );
            let mut retained = original.indices.clone();
            for &[a, b] in lost.as_chunks::<2>().0.iter().rev() {
                retained.drain(a as usize..b as usize);
            }
            let rebuilt = Cover::grow_detail(&kept, detail);
            assert!(retained.len() < original.indices.len());
            assert_eq!(retained.len(), rebuilt.indices.len());
            for (&i, &j) in retained.iter().zip(&rebuilt.indices) {
                let (i, j) = (i as usize * 3, j as usize * 3);
                assert_eq!(original.positions[i..i + 3], rebuilt.positions[j..j + 3]);
                assert_eq!(original.colors[i..i + 3], rebuilt.colors[j..j + 3]);
            }
        }
    }

    #[test]
    fn a_meadow_dies_back_in_winter_and_a_bed_does_not() {
        use botany::Season;
        let left = |species, season, cultivated| {
            let stand = (0..400).map(|seed| {
                let mut root = Root::new(species, [0.; 3], grid::hash32(seed));
                root.state.season = season;
                root.state.cultivated = cultivated;
                root
            });
            stand.filter(|root| !withered(root)).count()
        };
        let meadow = left(Species::Meadow, Season::Winter, false);
        assert!((100..180).contains(&meadow), "{meadow}");
        // So does what grows along the coast.
        let mut hay = Root::new(Species::Hay, [0.; 3], 0);
        hay.state.season = Season::Winter;
        hay.strand = Some(botany::Strand::Fringe);
        let coast = (0..400).filter(|&seed| {
            hay.seed = grid::hash32(seed);
            !withered(&hay)
        });
        let coast = coast.count();
        assert!((100..180).contains(&coast), "{coast}");
        assert_eq!(left(Species::Meadow, Season::Autumn, false), 400);
        assert_eq!(left(Species::Meadow, Season::Winter, true), 400);
        assert_eq!(left(Species::ShrubRose, Season::Winter, false), 400);
    }

    #[test]
    fn stones_and_driftwood_lie_there_in_winter_too() {
        for seed in (0..400).map(grid::hash32) {
            let lying = [
                Root::shale([0.; 3], 0.1, seed),
                Root::driftwood([0.; 3], 1., seed),
                Root::surface_cover(0, [0.; 3], 0.2, seed),
            ];
            for mut root in lying.map(Option::unwrap) {
                root.state.season = botany::Season::Winter;
                assert!(!withered(&root), "{root:?}");
            }
        }
    }

    #[test]
    fn a_burning_verge_leaves_the_neighbouring_trunk_and_harvest_intact() {
        use distributed_game_world::ecology::woodland::{FirePatch, FireView};
        let verge = [0.5, 0.5];
        let root = [1.5, 0.5];
        let mut coarse = [b'0'; CELLS];
        coarse[55] = Scar {
            heat: 1.,
            char: 0.5,
        }
        .encode();
        let common = CoverScars::from_woodland(std::str::from_utf8(&coarse).unwrap());
        let mut patch = FirePatch {
            index: 55,
            reached: 1,
            ..Default::default()
        };
        patch.sites[0].release = 0.82;
        patch.sites[0].char = 0.23;
        let mut view = FireView::default();
        view.patches.push(patch);
        let cover = common.with_fire(Some(&view));
        assert!(cover.at(verge).heat > 0.18);
        assert_eq!(cover.at(root), Scar::default());
        view.patches[0].sites[0].release = 0.;
        view.patches[0].sites[0].char = 0.31;
        let cooling = common.with_fire(Some(&view));
        assert!(cooling.at(verge).harvest_blocked());
        assert!(!cooling.at(root).harvest_blocked());
    }

    #[test]
    fn cover_revision_tracks_burn_and_recovery_without_following_flame_flicker() {
        let packet = |heat, char| {
            let mut cells = [b'0'; CELLS];
            cells[55] = Scar { heat, char }.encode();
            String::from_utf8(cells.to_vec()).unwrap()
        };
        let states = [
            (0., 0.),
            (1. / 7., 0.),
            (2. / 7., 0.),
            (3. / 7., 1. / 7.),
            (4. / 7., 2. / 7.),
            (7. / 7., 4. / 7.),
            (3. / 7., 6. / 7.),
            (1. / 7., 6. / 7.),
            (0., 6. / 7.),
            (0., 4. / 7.),
            (0., 2. / 7.),
            (0., 0.),
        ];
        let packets: Vec<_> = states
            .into_iter()
            .map(|(heat, char)| packet(heat, char))
            .collect();
        let scars: Vec<_> = packets
            .iter()
            .map(|p| CoverScars::from_woodland(p))
            .collect();
        let exact_updates = packets.windows(2).filter(|p| p[0] != p[1]).count();
        let cover_updates = scars.windows(2).filter(|p| p[0] != p[1]).count();
        assert_eq!(exact_updates, 11);
        assert_eq!(cover_updates, 5);
        assert_eq!(scars[0], CoverScars::default());
        assert_eq!(scars[2], scars[6]);
        assert_eq!(scars[7], scars[8]);
        assert_eq!(scars[11], CoverScars::default());
        // The hot cell lies at +2m on both axes; its western neighbor
        // stays pristine. No chart-space or render-space sign change.
        assert_eq!(scars[3].at([2., 2.]), Scar { heat: 1., char: 1. });
        assert_eq!(scars[3].at([-2., 2.]), Scar::default());
    }

    #[test]
    fn cultivated_scar_keeps_the_exact_residual_heat_gate_without_unrelated_rebuilds() {
        use game_sim::mobpit::living::Sites;
        let tree = [8., -3.];
        let places = Sites {
            tree: Some(tree),
            ..Sites::default()
        };
        let scar = Scar {
            char: 0.,
            heat: 1. / 7.,
        };
        let mut packet = [b'0'; CELLS];
        packet[Scar::index(game_sim::mobpit::living::uv(tree))] = scar.encode();
        let symbols = std::str::from_utf8(&packet).unwrap();
        let common = CoverScars::from_woodland(symbols);
        assert!(common.pristine());
        let cultivation = common.with_harvest_sites(symbols, places);
        assert_eq!(cultivation.at(tree), scar);
        assert!(common.harvest_changed(&cultivation, places));
        assert!(!common.harvest_changed(&cultivation, Sites::default()));
        let mut ripe = Root::new(Species::Fig, [tree[0], 0., tree[1]], 4595);
        ripe.state.cultivated = true;
        ripe.state.maturity = 0.85;
        ripe.height = 3.4;
        let mut hot = ripe;
        apply_damage(&mut hot, 1., cultivation.at(tree));
        assert!(hot.state.fruit < 1.);
        assert!(hot.state.growth < ripe.state.growth);
        let mut recovering = ripe;
        let cooled = Scar {
            char: 2. / 7.,
            heat: 0.,
        };
        apply_damage(&mut recovering, 1. - cooled.char * 1.35, cooled);
        assert_eq!(recovering.state.fruit, 1.);
        assert!(recovering.state.growth < 0.62);
        let canopy = botany::get_plant_data(&recovering, botany::Detail::Stand);
        assert!(canopy.organs.contains(&botany::Organ::Fruit));
        recovering.state.fruit = 0.;
        let cleared = botany::get_plant_data(&recovering, botany::Detail::Stand);
        assert!(!cleared.organs.contains(&botany::Organ::Fruit));
    }

    #[test]
    fn active_orchard_keeps_wood_and_recovers_at_the_same_crown() {
        use botany::{Detail, Organ, Season};
        let mut base = Root::new(Species::Fig, [8., 0.5, -3.], 879);
        base.height = 3.4;
        base.state.maturity = 0.83;
        let mut hot = base;
        let mut recovering = base;
        let mut healthy = base;
        for (root, scar) in [
            (&mut hot, Scar { heat: 1., char: 1. }),
            (
                &mut recovering,
                Scar {
                    heat: 0.,
                    char: 2. / 7.,
                },
            ),
            (&mut healthy, Scar::default()),
        ] {
            apply_ecology(root, Season::Summer, true, 0.8, 0.625, scar);
            assert_eq!(root.position, base.position);
            assert_eq!(root.seed, base.seed);
            assert_eq!(root.height, base.height);
        }
        let meshes =
            [hot, recovering, healthy].map(|root| botany::get_plant_data(&root, Detail::Near));
        let [hot, recovering, healthy] = meshes;
        assert!(hot.organs.iter().all(|organ| *organ == Organ::Stem));
        assert!(hot.triangle_count() < recovering.triangle_count());
        assert!(recovering.triangle_count() < healthy.triangle_count());
        assert!(hot.positions.as_chunks::<3>().0.iter().any(|p| p[1] > 3.0));
        assert_eq!(
            hot.positions[..36],
            healthy.positions[..36],
            "the first trunk rings remain anchored"
        );
        assert!(
            hot.colors.iter().sum::<f32>() / (hot.colors.len() as f32)
                < healthy.colors.iter().sum::<f32>() / healthy.colors.len() as f32
        );
    }

    #[test]
    fn authority_orchard_tree_is_seeded_and_recovers_in_place() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 3,
            y: 4,
        };
        let ground = terrain(&ctx);
        let mut root = bearing_tree(&ctx, &ground, [0., 0.]);
        assert_eq!(root.position[1], ground.surface(0., 0.).unwrap().0);
        assert_eq!(root, bearing_tree(&ctx, &ground, [0., 0.]));
        let seed = root.seed;
        apply_damage(
            &mut root,
            0.32,
            Scar {
                char: 0.94,
                heat: 0.,
            },
        );
        assert_eq!(seed, root.seed);
        assert!(root.state.growth < 0.4 && root.state.char > 0.4);
    }

    #[test]
    fn winter_orchard_keeps_harvestable_figs_without_summer_leaves() {
        use botany::{Detail, Organ, Season};
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 3,
            y: 4,
        };
        let ground = terrain(&ctx);
        let mut ripe = bearing_tree(&ctx, &ground, [0., 0.]);
        ripe.state.season = Season::Winter;
        let winter = botany::get_plant_data(&ripe, Detail::Near);
        assert!(winter.organs.contains(&Organ::Fruit));
        assert!(!winter.organs.contains(&Organ::Leaf));
        let mut recovering = ripe;
        apply_damage(
            &mut recovering,
            1. - (2. / 7.) * 1.35,
            Scar {
                char: 2. / 7.,
                heat: 0.,
            },
        );
        let recovering = botany::get_plant_data(&recovering, Detail::Near);
        assert!(recovering.organs.contains(&Organ::Fruit));
        assert!(!recovering.organs.contains(&Organ::Leaf));
        ripe.state.fruit = 0.;
        let picked = botany::get_plant_data(&ripe, Detail::Near);
        assert!(!picked.organs.contains(&Organ::Fruit));
        assert!(picked.organs.contains(&Organ::Stem));
        ripe.state.fruit = 1.;
        ripe.state.cultivated = false;
        let wild = botany::get_plant_data(&ripe, Detail::Near);
        assert!(!wild.organs.contains(&Organ::Fruit));
    }

    #[test]
    fn forest_succession_keeps_room_masks_and_a_practical_cover_budget() {
        use distributed_game_world::botany::Detail;
        let mut rooms = 0;
        let mut total = [0; 2];
        for (x, y) in [
            (0, 0),
            (-1, 0),
            (0, 1),
            (1, 0),
            (-1, 2),
            (-2, 2),
            (-2, 0),
            (-2, 1),
            (3, 4),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            if layout.biome != 2 {
                continue;
            }
            let ground = terrain(&ctx);
            let base = plants(&ctx, &layout, &ground);
            for (i, age) in [0.42, 0.91].into_iter().enumerate() {
                let mut cohort = base.clone();
                for root in &mut cohort {
                    apply_succession(root, age, 0.74, 0., 0.);
                }
                for (before, after) in base.iter().zip(&cohort) {
                    assert_eq!(before.position, after.position);
                    assert_eq!(before.seed, after.seed);
                    assert!(!reserved(&layout, after.position[0], after.position[2]));
                }
                let cover = Cover::grow_detail(&cohort, Detail::Near);
                assert!(cover.positions.iter().all(|v| v.is_finite()));
                total[i] += cover.triangle_count();
            }
            rooms += 1;
        }
        assert!(rooms > 0);
        assert!(total.iter().all(|n| n / rooms < 115_000), "{total:?}");
    }

    #[test]
    fn local_fire_changes_only_its_seeded_crowns_on_a_real_room() {
        use botany::{Detail, Season};
        use std::time::Instant;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        let start = Instant::now();
        let roots = plants(&ctx, &layout, &ground);
        let scatter_time = start.elapsed();
        let index = |root: &Root| {
            Scar::index(game_sim::mobpit::living::uv([
                root.position[0],
                root.position[2],
            ]))
        };
        let mut counts = [0; CELLS];
        for root in roots.iter().filter(|r| {
            r.pebble.is_none()
                && r.strand != Some(botany::Strand::Driftwood)
                && !r.species.info().aquatic()
        }) {
            counts[index(root)] += 1;
        }
        let cell = counts.iter().enumerate().max_by_key(|(_, n)| *n).unwrap().0;
        assert!(counts[cell] > 0);
        let start = Instant::now();
        let forest = layout.biome == 2;
        let mut before = roots.clone();
        let mut during = roots.clone();
        for (a, b) in before.iter_mut().zip(&mut during) {
            let scar = if index(a) == cell {
                Scar { char: 1., heat: 1. }
            } else {
                Scar::default()
            };
            apply_ecology(a, Season::Summer, forest, 0.7, 0.625, Scar::default());
            apply_ecology(b, Season::Summer, forest, 0.7, 0.625, scar);
            assert_eq!(a.position, b.position);
            assert_eq!(a.seed, b.seed);
            if scar.heat == 0. {
                assert_eq!(a, b);
            }
        }
        let update_time = start.elapsed();
        let start = Instant::now();
        let healthy_mesh = Cover::grow_detail(&before, Detail::Near);
        let mesh_time = start.elapsed();
        let burned_mesh = Cover::grow_detail(&during, Detail::Near);
        assert!(burned_mesh.triangle_count() < healthy_mesh.triangle_count());
        if let Some(garden) = game_sim::mobpit::living::garden(&ctx, &layout, &ground) {
            assert!(roots.iter().all(|root| !garden_reserved(
                garden,
                root.position[0],
                root.position[2]
            )));
        }
        eprintln!("{} roots, placement {scatter_time:?}, two state passes {update_time:?}, near mesh {mesh_time:?}, healthy/burnt triangles {}/{}",
            roots.len(), healthy_mesh.triangle_count(), burned_mesh.triangle_count());
    }

    #[test]
    fn adjacent_tiles_have_identical_ground_at_shared_edges() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let east = PitRoomContext { x: 0, ..ctx };
        let north = PitRoomContext { y: -1, ..ctx };
        let sample = |ctx: PitRoomContext| {
            let layout = pit_room(&ctx);
            let coast = game_sim::mobpit::drainage::coast(ctx.seed, (ctx.x, ctx.y));
            move |point: [f32; 3]| {
                coastal_samples(&ctx, &layout, &point, &coast)
                    .next()
                    .unwrap()
            }
        };
        let [origin, right, above] = [ctx, east, north].map(sample);
        for j in 0..=80 {
            let v = j as f32 * 0.5 - HALF;
            assert_eq!(origin([HALF, 0., v]), right([-HALF, 0., v]));
            assert_eq!(origin([v, 0., HALF]), above([v, 0., -HALF]));
        }
    }

    #[test]
    fn named_bed_lanes_and_water_presets_keep_their_planting_identity() {
        use botany::Detail;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        for preset in ["rootBed", "vegetables", "fruitGarden", "reef"] {
            let stand = plants_in(&ctx, &layout, &ground, Some(preset));
            assert!(stand.iter().all(|r| !r.undergrowth), "{preset}");
            assert!(Cover::grow_detail(&stand, Detail::Mid).triangle_count() < 60_000);
        }
        let cottage = plants_in(&ctx, &layout, &ground, Some("cottage"));
        let Biome::Preset(cottage_profile) = botany::habitat("cottage").unwrap() else {
            unreachable!()
        };
        assert!(cottage
            .iter()
            .filter(|r| r.undergrowth && r.pebble.is_none() && r.surface.is_none())
            .all(|r| cottage_profile
                .members
                .iter()
                .any(|(species, _)| *species == r.species)));
    }

    #[test]
    fn what_stands_on_sand_is_of_dry_country_and_has_dried() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 3,
            y: 4,
        };
        let stand = plants_with_garden(&ctx, &pit_room(&ctx), &level(), None, None);
        let sand = |r: &&Root| {
            let [x, y, z] = r.position;
            game_sim::mobpit::wonders::sand(&ctx, [x, z], -water_depth(y)) > 0.9
        };
        let on_sand: Vec<_> = stand
            .iter()
            .filter(|r| r.undergrowth && r.pebble.is_none() && r.surface.is_none())
            .filter(sand)
            .collect();
        assert!(on_sand.len() > 100, "{}", on_sand.len());
        for root in on_sand {
            assert!(
                matches!(
                    root.species,
                    Species::Hay | Species::Stonecrop | Species::WildCarrot | Species::Mullein
                ),
                "{:?}",
                root.species
            );
            assert!(root.state.drought > 0.45);
        }
    }

    fn level() -> RoomTerrain {
        RoomTerrain {
            min_x: -20.,
            min_y: -20.,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![0.4; 81 * 81],
        }
    }

    #[test]
    fn automatic_fine_guilds_follow_the_regional_climate() {
        // A room without sand, on which other plants stand.
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let mut layout = pit_room(&ctx);
        let ground = level();
        for [x, y] in [[0., 0.], [-19., -19.], [19., -19.], [-19., 19.], [19., 19.]] {
            assert_eq!(game_sim::mobpit::wonders::sand(&ctx, [x, y], 2.), 0.);
        }
        let guilds = [
            Species::Stonecrop,
            Species::Hay,
            Species::WoodFern,
            Species::RedClover,
        ];
        let mut populations = Vec::new();
        for (region, representative) in guilds.into_iter().enumerate() {
            layout.biome = region as u8;
            let stand = plants_with_garden(&ctx, &layout, &ground, None, None);
            let fine: Vec<_> = stand.iter().filter(|r| r.undergrowth).collect();
            assert!(
                fine.iter().any(|r| r.species == representative),
                "region {region}"
            );
            assert!(fine.iter().all(|r| r.height <= 0.48));
            assert!(fine
                .iter()
                .all(|r| !reserved(&layout, r.position[0], r.position[2])));
            populations.push(
                fine.iter()
                    .map(|r| r.species)
                    .collect::<std::collections::HashSet<_>>(),
            );
        }
        assert!(populations.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn fine_cover_keeps_small_species_and_forms_metrescale_colonies() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -12,
            y: 18,
        };
        let mut layout = pit_room(&ctx);
        layout.biome = 3;
        let ground = RoomTerrain {
            min_x: -20.,
            min_y: -20.,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![0.4; 81 * 81],
        };
        let roots = plants_with_garden(&ctx, &layout, &ground, None, None);
        let fine: std::collections::HashSet<_> = roots
            .iter()
            .filter(|root| root.undergrowth && root.strand.is_none())
            .map(|root| root.seed)
            .collect();
        let mut lawn = 0;
        for root in roots
            .iter()
            .filter(|r| r.undergrowth && r.surface.is_none() && r.pebble.is_none())
        {
            if matches!(
                root.species,
                Species::Lawn | Species::WhiteClover | Species::Plantain
            ) {
                assert!(root.height < 0.14);
                lawn += 1;
            }
        }
        assert!(lawn > 30);
        let mut bins = [[0; 2]; 2];
        let scale = grid::CELL / ROOM_SIZE;
        let under = 84;
        let step = ROOM_SIZE / under as f32;
        for j in 0..under {
            for i in 0..under {
                let key = botany::cell_seed(
                    ctx.seed ^ 0xa448f,
                    ctx.x.wrapping_mul(under).wrapping_add(i),
                    ctx.y.wrapping_mul(under).wrapping_add(j),
                );
                let chance = |salt| grid::unit(distributed_game_world::variation(key ^ salt));
                let x = -HALF + step * (i as f32 + 0.13 + 0.74 * chance(0x13));
                let z = -HALF + step * (j as f32 + 0.13 + 0.74 * chance(0x48));
                if reserved(&layout, x, z) {
                    continue;
                }
                let patch = grid::noise(
                    ctx.seed,
                    0xc76a,
                    (ctx.x, ctx.y),
                    ((x + HALF) * scale, (z + HALF) * scale),
                    2,
                );
                let bin = if patch < 0.25 {
                    0
                } else if patch > 0.75 {
                    1
                } else {
                    continue;
                };
                bins[bin][0] += 1;
                bins[bin][1] += usize::from(fine.contains(&key));
            }
        }
        let occupancy = bins.map(|[all, live]| live as f32 / all as f32);
        assert!(bins.iter().all(|b| b[0] > 40));
        assert!(occupancy[1] > 1.55 * occupancy[0], "{occupancy:?}");
    }

    #[test]
    fn floating_chart_moves_only_pads_using_signed_room_coordinates() {
        use botany::Detail;
        let roots = [
            Root::new(Species::WhiteWaterLily, [2., -0.449, -3.], 449),
            Root::new(Species::Lawn, [1., 0., 2.], 78),
            Root::new(Species::Pondweed, [4., -0.8, -2.], 31),
        ];
        // Use one explicitly floating and one terrestrial specimen; other
        // aquatic catalog entries retain whichever mobility their profile owns.
        for (x, y) in [(-1, 0), (0, -1), (999_999, -999_999)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let field = distributed_game_world::ecology::WaterField([-0.45, -0.26, -0.31, -0.20]);
            for root in roots {
                let baseline = Cover::grow_detail(&[root], Detail::Macro);
                let (charted, _) = grow_cover(&[root], Detail::Macro, &ctx);
                assert_eq!(baseline.positions, charted.positions);
                assert_eq!(baseline.indices, charted.indices);
                for (&[px, _, pz], uv) in charted
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(charted.wind.as_chunks::<2>().0)
                {
                    if root.species.info().floating() {
                        assert!(uv[1] <= -8.);
                        let slot = uv[0].floor() as i32;
                        assert_eq!(slot, x.rem_euclid(32) + y.rem_euclid(32) * 32);
                        let chart = [
                            (slot % 32) as f32 + (px + HALF) / ROOM_SIZE,
                            (slot / 32) as f32 + (pz + HALF) / ROOM_SIZE,
                        ];
                        let elevation = field.at(chart.map(f32::fract));
                        assert!(
                            (elevation - field.at(game_sim::mobpit::living::uv([px, pz]))).abs()
                                < 0.000001
                        );
                    } else {
                        assert!(uv[1] > -8.);
                    }
                }
                if !root.species.info().floating() {
                    assert_eq!(charted.wind, baseline.wind);
                }
            }
        }
    }

    #[test]
    fn cottage_banks_have_grounded_small_undergrowth_with_a_bounded_cost() {
        use distributed_game_world::botany::Detail;
        let mut counts = [0; 3];
        let mut cost = [0; 3];
        for (x, y) in [(3, 4), (-3, -1), (0, 0), (-1, -2), (1, 3)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let stand = plants_in(&ctx, &layout, &ground, Some("cottage"));
            assert_eq!(stand, plants_in(&ctx, &layout, &ground, Some("cottage")));
            for root in stand.iter().filter(|r| r.undergrowth) {
                let [x, h, z] = root.position;
                assert!(!reserved(&layout, x, z));
                assert_eq!(h, ground.surface(x, z).unwrap().0);
                assert!(root.water_depth <= 0. && root.height <= 0.50);
                counts[0] += 1;
                counts[1] += usize::from(root.pebble.is_some());
                counts[2] += usize::from(root.surface.is_some());
            }
            for (i, detail) in [Detail::Far, Detail::Mid, Detail::Near]
                .into_iter()
                .enumerate()
            {
                cost[i] += Cover::grow_detail(&stand, detail).triangle_count();
            }
        }
        assert!(counts[0] > 2400 && counts[1] > 0 && counts[2] > 0);
        assert!(
            cost[0] / 5 < 17_000 && cost[1] / 5 < 55_000 && cost[2] / 5 < 105_000,
            "{cost:?}"
        );
    }

    #[test]
    fn cover_is_bounded_and_rooted_across_the_four_reference_rooms() {
        use distributed_game_world::botany::{Detail, Recipe};
        let mut triangles = 0;
        let mut aquatic = 0;
        let mut flowers = 0;
        for (x, y) in [(3, 4), (-3, -1), (0, 0), (-1, -2)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let stand = plants(&ctx, &layout, &ground);
            assert!(!stand.is_empty() && stand.len() <= 52 * 52 + 84 * 84);
            assert_eq!(stand, plants(&ctx, &layout, &ground));
            for p in &stand {
                let [x, h, z] = p.position;
                let (bed, slope) = ground.surface(x, z).unwrap();
                let depth = water_depth(bed);
                let info = p.species.info();
                if !info.aquatic() && !p.undergrowth {
                    assert_eq!(p.slope, slope);
                }
                assert!(!reserved(&layout, x, z));
                if depth > 0. {
                    assert!(info.aquatic());
                    aquatic += 1;
                }
                if info.floating() {
                    assert!(h >= bed + depth.max(0.));
                } else {
                    assert_eq!(h, bed);
                }
                if matches!(
                    info.recipe,
                    Recipe::Poppy | Recipe::Daisy | Recipe::Cornflower | Recipe::Clove
                ) {
                    flowers += 1;
                }
            }
            let cover = Cover::grow_detail(&stand, Detail::Mid);
            triangles += cover.triangle_count();
            assert_eq!(cover.positions.len(), cover.colors.len());
            assert_eq!(cover.positions.len() / 3, cover.wind.len() / 2);
            assert!(cover.positions.iter().all(|v| v.is_finite()));
            assert!(cover.colors.iter().all(|v| v.is_finite()));
            assert!(cover
                .indices
                .iter()
                .all(|i| (*i as usize) < cover.positions.len() / 3));
            assert!(
                Cover::grow_detail(&stand, Detail::Far).triangle_count() < cover.triangle_count()
            );
        }
        assert!(triangles / 4 <= 60_000);
        assert!(aquatic > 0 && flowers > 0);
    }
}
