//! Mob Pit supplies climate and playable-space masks. Geometry stays in room
//! coordinates and inherits the same floating origin as the collision floor.
use crate::hydrology::water_depth;
pub(crate) use distributed_game_world::botany::Mesh as Cover;
use distributed_game_world::{
    botany::{self, Biome, Placement, Recipe, Root, SiteSample, Species},
    Site,
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{PitRoomContext, PitRoomLayout, RoomTerrain, DOOR_HALF, ROOM_SIZE},
};

// Each 40 m room corresponds to one 32 m cell of the simulation's climate grid.
fn site(ctx: &PitRoomContext, x: f32, y: f32) -> Site {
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

pub(crate) fn ground_colors(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    positions: &[f32],
) -> Vec<f32> {
    positions
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[x, h, y]| {
            // Bake the contact shade into the same sample as the soil. Taper
            // it at the tile cut so both owners still agree on every seam.
            let mut shade = 0_f32;
            for o in &layout.obstacles {
                let delta = (x - o.x).powi(2) + (y - o.y).powi(2);
                let reach = o.r + 1.1;
                if delta < reach * reach {
                    shade = shade.max((reach - delta.sqrt()).min(1.));
                }
            }
            let edge = (HALF - x.abs().max(y.abs())).clamp(0., 1.);
            let wet = (1. + (water_depth(h)) / 0.1).clamp(0., 1.);
            site(ctx, x, y)
                .soil()
                .map(|v| v * (1. - 0.48 * shade * shade * edge) * (1. - 0.32 * wet))
        })
        .collect()
}

fn reserved(pit: &PitRoomLayout, x: f32, y: f32) -> bool {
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

pub(crate) fn plants(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Vec<Root> {
    plants_in(ctx, layout, terrain, None)
}

pub(crate) fn plants_in(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    preset: Option<&str>,
) -> Vec<Root> {
    let biome = preset.and_then(botany::habitat).unwrap_or(Biome::Auto);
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
            if reserved(layout, x, y) {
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
                elevation: environment.elevation,
                moisture: environment.moisture,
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
            root.height = root.height.clamp(0.17, ceiling);
        }
    }

    // A finer independent lattice puts ankle-high undergrowth between
    // flowering plants and at damp banks. Site-coherent openings follow
    // the same playable paths and obstacle margins as the main stand.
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
            if reserved(layout, x, z) {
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
            let density =
                (0.28 + 0.38 * environment.patch + 0.29 * bank) * (1. - environment.wear).powi(2);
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
                let species = if bank > 0.3 && role < 0.16 {
                    Species::HartsTongue
                } else if environment.moisture > 0.6 && role > 0.28 && role < 0.33 {
                    Species::WoodFern
                } else if role < 0.4 {
                    Species::Lawn
                } else if role < 0.7 {
                    Species::Painterly
                } else {
                    Species::Meadow
                };
                let mut root = Root::new(species, position, id);
                root.height = 0.19 + 0.20 * chance(0x7c) + 0.08 * bank;
                root.slope = slope.map(|v| v.clamp(-0.7, 0.7));
                root.state.maturity = 0.29 + 0.18 * chance(0x31);
                root
            };
            root.undergrowth = true;
            root.vigor = 0.42 + 0.5 * environment.patch;
            root.water_depth = depth;
            stand.push(root);
        }
    }
    stand
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn adjacent_tiles_have_identical_ground_at_shared_edges() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let east = PitRoomContext { x: 0, ..ctx };
        let north = PitRoomContext { y: -1, ..ctx };
        let origin = pit_room(&ctx);
        let right = pit_room(&east);
        let above = pit_room(&north);
        for j in 0..=80 {
            let v = j as f32 * 0.5 - HALF;
            assert_eq!(
                ground_colors(&ctx, &origin, &[HALF, 0., v]),
                ground_colors(&east, &right, &[-HALF, 0., v])
            );
            assert_eq!(
                ground_colors(&ctx, &origin, &[v, 0., HALF]),
                ground_colors(&north, &above, &[v, 0., -HALF])
            );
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
            cost[0] / 5 < 17_000 && cost[1] / 5 < 55_000 && cost[2] / 5 < 100_000,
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
