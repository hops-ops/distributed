//! Mob Pit supplies climate and playable-space masks. Geometry stays in room
//! coordinates and inherits the same floating origin as the collision floor.
mod garden;
#[cfg(target_arch = "wasm32")]
pub(crate) use garden::{append_garden, append_garden_structure, garden_plot_name};

use crate::hydrology::water_depth;
pub(crate) use distributed_game_world::botany::Mesh as Cover;
use distributed_game_world::{
    botany::{self, Biome, Placement, Recipe, Root, SiteSample, Species},
    ecology::woodland::{Scar, CELLS},
    Site,
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{
        living::GardenSite, PitRoomContext, PitRoomLayout, RoomTerrain, DOOR_HALF, ROOM_SIZE,
    },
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
    let coast = game_sim::mobpit::drainage::coast(ctx.seed, (ctx.x, ctx.y));
    coastal_soil(ctx, layout, positions, &coast)
}

pub(crate) fn coastal_soil(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    positions: &[f32],
    coast: &distributed_game_world::water::coast::Coast,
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
            coast
                .pigment([x, y], -water_depth(h), site(ctx, x, y))
                .map(|v| v * (1. - 0.48 * shade * shade * edge) * (1. - 0.32 * wet))
        })
        .collect()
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
    let biome = preset.and_then(botany::habitat).unwrap_or(Biome::Auto);
    let occupied =
        |x, z| reserved(layout, x, z) || garden.is_some_and(|g| garden_reserved(g, x, z));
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
pub(crate) struct CoverScars([u8; CELLS]);

impl Default for CoverScars {
    fn default() -> Self {
        Self([b'0'; CELLS])
    }
}

impl CoverScars {
    pub(crate) fn from_woodland(symbols: &str) -> Self {
        let mut scars = Self::default();
        for (i, symbol) in symbols.bytes().take(CELLS).enumerate() {
            let scar = Scar::decode(symbol);
            scars.0[i] = if scar.heat > 0.18 {
                // The canopy remains scorched while the flames fluctuate.
                Scar { char: 1., heat: 1. }.encode()
            } else {
                Scar {
                    char: scar.char,
                    heat: 0.,
                }
                .encode()
            };
        }
        scars
    }

    pub(crate) fn pristine(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn at(&self, position: [f32; 2]) -> Scar {
        Scar::decode(self.0[Scar::index(game_sim::mobpit::living::uv(position))])
    }
}

/// Thin ash patches rest on the same sampled collision bed as the
/// dead crowns. Root placement already omits gardens and paving, and the
/// sheet follows the dry bed through the full period of soil recovery.
pub(crate) fn append_ash(
    mesh: &mut Cover,
    placements: &[Root],
    terrain: &RoomTerrain,
    scars: &CoverScars,
) {
    use botany::{Organ, PlantTexture};
    if scars.pristine() {
        return;
    }
    const SIDE: usize = 80;
    const STEP: f32 = 0.5;
    let mut burn = [0_u8; SIDE * SIDE];
    for root in placements
        .iter()
        .filter(|r| r.pebble.is_none() && !r.species.info().aquatic())
    {
        let [x, _, z] = root.position;
        let scar = scars.at([x, z]);
        if scar.char <= 0.01 {
            continue;
        }
        let chance = grid::unit(root.seed ^ 0x93b7);
        if chance > scar.char * 0.90 {
            continue;
        }
        let ix = ((x + HALF) / STEP).floor() as i32;
        let iz = ((z + HALF) / STEP).floor() as i32;
        let range = if root.undergrowth { 0 } else { 1 };
        for j in iz - range..=iz + range {
            for i in ix - range..=ix + range {
                if i < 0 || j < 0 || i >= SIDE as i32 || j >= SIDE as i32 {
                    continue;
                }
                let px = -HALF + (i as f32 + 0.5) * STEP;
                let pz = -HALF + (j as f32 + 0.5) * STEP;
                if (px - x).hypot(pz - z) > 0.48 {
                    continue;
                }
                let grade = (scars.at([px, pz]).char * 7.).round() as u8;
                let idx = j as usize * SIDE + i as usize;
                burn[idx] = burn[idx].max(grade);
            }
        }
    }
    for (cell, grade) in burn.into_iter().enumerate().filter(|(_, grade)| *grade > 0) {
        let rand = |salt| grid::unit(distributed_game_world::variation(cell as u32 ^ salt));
        let x = -HALF + (cell % SIDE) as f32 * STEP + 0.25 + (rand(41) - 0.5) * 0.16;
        let z = -HALF + (cell / SIDE) as f32 * STEP + 0.25 + (rand(82) - 0.5) * 0.16;
        let height = 0.012 + rand(962) * 0.006;
        let sample = |x, z| {
            terrain
                .surface(x, z)
                .filter(|(h, _)| water_depth(*h) <= 0.)
                .map(|(h, _)| [x, h + height, z])
        };
        let Some(center) = sample(x, z) else { continue };
        let char = f32::from(grade) / 7.;
        let radius = (0.28 + 0.16 * rand(113)) * (0.58 + 0.42 * char);
        const SIDES: usize = 8;
        let mut rim = [([0.; 3], [0.; 2]); SIDES];
        let mut dry = true;
        for (i, edge) in rim.iter_mut().enumerate() {
            let a =
                rand(9) * std::f32::consts::TAU + i as f32 * std::f32::consts::TAU / SIDES as f32;
            let r = radius * (0.78 + 0.35 * rand(318 + i as u32 * 709));
            let (s, c) = a.sin_cos();
            let Some(position) = sample(x + r * c, z + r * s) else {
                dry = false;
                break;
            };
            *edge = (position, [0.5 + c * 0.5, 0.5 + s * 0.5]);
        }
        if !dry {
            continue;
        }
        let tone = 0.09 + 0.05 * rand(371);
        let color = [tone, tone * 0.80, tone * 0.57].map(|v| v + 0.065 * (1. - char));
        let rim_color = [
            color[0] * 1.45 + 0.06,
            color[1] * 1.38 + 0.035,
            color[2] * 1.35 + 0.01,
        ];
        let first = mesh.positions.len() as u32 / 3;
        for (position, uv, c) in std::iter::once((center, [0.5, 0.5], color)).chain(
            rim.into_iter()
                .map(|(position, uv)| (position, uv, rim_color)),
        ) {
            mesh.positions.extend(position);
            mesh.colors.extend(c);
            mesh.wind.extend([0., 0.]);
            mesh.organs.push(Organ::Tissue);
            mesh.maps.push(PlantTexture::Surface);
            mesh.texcoords.extend(uv);
        }
        for i in 0..SIDES as u32 {
            mesh.indices
                .extend([first, first + 1 + (i + 1) % SIDES as u32, first + 1 + i]);
        }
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
    if root.pebble.is_some() || root.species.info().aquatic() {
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
    apply_damage(root, (1. - scar.char * 1.35).max(0.), scar.char);
}

/// Sample damage onto the original seeded stand before building cover.
pub(crate) fn apply_damage(root: &mut Root, regrowth: f32, char: f32) {
    if root.pebble.is_some() || root.species.info().aquatic() {
        return;
    }
    // A cultivated plot that has passed the authority's scar threshold
    // can have a full harvest even while its leaves and bark are recovering.
    // Keep those edible organs visible, along with the remaining soot.
    let ready = root.state.cultivated
        && root.state.fruit >= 1.
        && !(Scar { char, heat: 0. }).harvest_blocked();
    let maturity = root.state.maturity;
    root.state.recover(regrowth, char);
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
        apply_damage(&mut root, 0.32, 0.94);
        assert_eq!(seed, root.seed);
        assert!(root.state.growth < 0.4 && root.state.char > 0.4);
    }

    #[test]
    fn winter_orchard_keeps_harvestable_figs_without_summer_leaves() {
        use botany::{Detail, Organ, Season};
        let ctx = PitRoomContext { seed: DEFAULT_SEED, x: 3, y: 4 };
        let ground = terrain(&ctx);
        let mut ripe = bearing_tree(&ctx, &ground, [0., 0.]);
        ripe.state.season = Season::Winter;
        let winter = botany::get_plant_data(&ripe, Detail::Near);
        assert!(winter.organs.contains(&Organ::Fruit));
        assert!(!winter.organs.contains(&Organ::Leaf));
        let mut recovering = ripe;
        apply_damage(&mut recovering, 1. - (2. / 7.) * 1.35, 2. / 7.);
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
        for root in roots
            .iter()
            .filter(|r| r.pebble.is_none() && !r.species.info().aquatic())
        {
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
        let mut ash = Cover::default();
        append_ash(&mut ash, &roots, &ground, &CoverScars::default());
        assert_eq!(ash.triangle_count(), 0);
        let mut symbols = [b'0'; CELLS];
        symbols[cell] = b'_';
        let scar = CoverScars::from_woodland(std::str::from_utf8(&symbols).unwrap());
        append_ash(&mut ash, &roots, &ground, &scar);
        assert!(ash.triangle_count() > 0 && ash.triangle_count() <= 512);
        for &[x, y, z] in ash.positions.as_chunks::<3>().0 {
            let (bed, _) = ground.surface(x, z).unwrap();
            assert!((0.011..=0.019).contains(&(y - bed)));
            assert!(water_depth(bed) <= 0.);
        }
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
