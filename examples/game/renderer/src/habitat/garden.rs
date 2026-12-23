//! Cultivated plots are placed on the same surveyed pad as the authority's
//! harvest targets. Timber edging, furrows and supports follow the floor.
use super::{apply_damage, Cover, CoverScars};
use crate::hydrology::water_depth;
use distributed_game_world::{
    architecture::{Mesh as Architecture, Surface},
    botany::{
        self, Detail, Harvest, HedgeShape, Organ, PlantTexture, Root, Season, Species, SupportPath,
    },
};
use game_sim::mobpit::{living::GardenSite, RoomTerrain};

const BED_HALF_LENGTH: f32 = 0.72;
const BED_HALF_WIDTH: f32 = 1.05;
const BED_RISE: f32 = 0.08;

fn plot_species(site: &GardenSite, index: usize) -> Species {
    use Species::*;
    // A garden always has a storage crop, a fruiting crop and a leaf or head
    // crop. The site key selects species and permutes their order.
    const ROOTS: [Species; 10] = [
        Carrot,
        Beetroot,
        Potato,
        Leek,
        GardenRadish,
        Onion,
        Garlic,
        Parsnip,
        Turnip,
        FodderBeet,
    ];
    const FRUIT: [Species; 10] = [
        Tomato, BellPepper, Strawberry, Cucumber, Raspberry, Bean, Pumpkin, Blueberry, Gooseberry,
        Fig,
    ];
    const GREENS: [Species; 12] = [
        Cabbage,
        RedCabbage,
        Savoy,
        Cauliflower,
        Kohlrabi,
        BrusselsSprouts,
        Chard,
        Lettuce,
        Kale,
        Asparagus,
        Parsley,
        Endive,
    ];
    let kind = (index + site.seed as usize % 3) % 3;
    let key = botany::cell_seed(site.seed, index as i32, 0x29b);
    let options: &[Species] = match kind {
        0 => &ROOTS,
        1 => &FRUIT,
        _ => &GREENS,
    };
    options[key as usize % options.len()]
}

pub(crate) fn garden_plot_name(site: &GardenSite, index: usize) -> &'static str {
    plot_species(site, index).info().label
}

fn bed_along(index: usize) -> f32 {
    (index as f32 - 1.) * 1.6
}

fn ground(site: &GardenSite, terrain: &RoomTerrain, along: f32, across: f32) -> Option<[f32; 3]> {
    let [x, z] = site.point(along, across);
    let (h, _) = terrain.surface(x, z)?;
    (water_depth(h) <= 0.).then_some([x, h, z])
}

fn raised(p: [f32; 3], h: f32) -> [f32; 3] {
    [p[0], p[1] + h, p[2]]
}

fn hash(key: u32) -> f32 {
    (distributed_game_world::variation(key) >> 8) as f32 / 16_777_216.
}

fn crop_grid(species: Species) -> (usize, usize) {
    let pitch = species.info().pitch;
    let n = (1.30 / pitch).round().clamp(1., 5.) as usize;
    let m = (1.90 / pitch).round().clamp(1., 6.) as usize;
    (n, m)
}

fn trained(species: Species) -> bool {
    matches!(species, Species::Tomato | Species::Bean | Species::Cucumber)
}

fn crop_state(root: &mut Root, progress: f32, season: Season) {
    let progress = progress.clamp(0., 1.);
    root.state.season = season;
    root.state.cultivated = true;
    root.state.fruit = progress;
    root.state.maturity = 0.18 + 0.66 * progress;
    root.state.growth = match root.species.info().harvest {
        Harvest::Pick => 0.84 + 0.16 * progress,
        Harvest::None => 1.,
        _ => 0.14 + 0.86 * progress,
    };
    // Cultivation uses a little irrigation and chosen seeds. The plan's
    // exact identity remains fixed when a crop passes through a harvest.
    root.vigor = 0.86;
    root.exposure = 0.76;
}

fn crops(
    site: &GardenSite,
    terrain: &RoomTerrain,
    index: usize,
    progress: f32,
    season: Season,
) -> Vec<Root> {
    let species = plot_species(site, index);
    let (mut n, mut m) = crop_grid(species);
    if trained(species) {
        n = 1;
        m = 3;
    }
    let mut out = Vec::with_capacity(n * m);
    for i in 0..n {
        for j in 0..m {
            let key = botany::cell_seed(site.seed ^ 0x1259 ^ index as u32, i as i32, j as i32);
            let u = ((i as f32 + 0.5) / n as f32 - 0.5) * 1.30;
            let v = ((j as f32 + 0.5) / m as f32 - 0.5) * 1.90;
            let (u, v) = if trained(species) {
                (0.13, (j as f32 - 1.) * 0.90)
            } else {
                (u, v)
            };
            let along = bed_along(index) + u + (hash(key ^ 14) - 0.5) * 0.055;
            let across = v + (hash(key ^ 61) - 0.5) * 0.055;
            let Some(p) = ground(site, terrain, along, across) else {
                continue;
            };
            let mut root = Root::new(species, raised(p, BED_RISE), key);
            root.height *= 0.87 + 0.20 * hash(key ^ 311);
            root.height = root.height.min(if trained(species) { 1.37 } else { 1.12 });
            if trained(species) {
                root.yaw = if site.east_west { 1.57 } else { 0. };
            }
            crop_state(&mut root, progress, season);
            out.push(root);
        }
    }
    out
}

/// Vegetables trained around the real stake. The basal crown and every
/// leaf cluster share a continuous stem guide next to the timber rail.
fn trellised_crop(root: &Root, site: &GardenSite, detail: Detail) -> Cover {
    let height = if root.species == Species::Bean {
        1.48
    } else {
        1.22
    };
    let lean = if site.east_west { [1., 0.] } else { [0., 1.] };
    let along = if site.east_west { [0., 1.] } else { [-1., 0.] };
    let stem_top = (height - BED_RISE) * (0.84 + 0.12 * root.state.growth);
    let mut points = vec![root.position];
    for (i, t) in [0.22, 0.45, 0.67, 0.85, 1.].into_iter().enumerate() {
        let curl = if i % 2 == 0 { 0.025 } else { -0.025 };
        points.push([
            root.position[0] + lean[0] * 0.08 + along[0] * curl,
            root.position[1] + stem_top * t,
            root.position[2] + lean[1] * 0.08 + along[1] * curl,
        ]);
    }
    let level = if detail >= Detail::Near {
        Detail::Near
    } else {
        Detail::Far
    };
    botany::trellis_crop_mesh(root, &SupportPath { points }, level)
}

fn soil_face(mesh: &mut Cover, points: [[f32; 3]; 4], color: [f32; 3]) {
    let start = mesh.positions.len() as u32 / 3;
    for (i, p) in points.into_iter().enumerate() {
        mesh.positions.extend(p);
        mesh.colors.extend(color);
        mesh.wind.extend([0., 0.]);
        mesh.organs.push(Organ::Tissue);
        mesh.maps.push(PlantTexture::Surface);
        mesh.texcoords
            .extend([[0., 0.], [1., 0.], [1., 1.], [0., 1.]][i]);
    }
    mesh.indices
        .extend([start, start + 1, start + 2, start, start + 2, start + 3]);
}

fn inspection_sample(
    mesh: &mut Cover,
    site: &GardenSite,
    terrain: &RoomTerrain,
    mut root: Root,
    index: usize,
    progress: f32,
) {
    let across = if (if site.east_west {
        site.center[1]
    } else {
        -site.center[0]
    }) > 0.
    {
        -1.39
    } else {
        1.39
    };
    let along = bed_along(index);
    let Some(p) = ground(site, terrain, along, across) else {
        return;
    };
    root.position = raised(p, 0.57);
    root.height = root.height.clamp(0.35, 0.75);
    root.state.underground = true;
    root.state.fruit = progress;
    root.state.growth = 0.25 + 0.75 * progress;
    // The lift exposes the storage organ against an actual stratified soil
    // section, with the forward half removed. A section to either side of
    // the open face remains visible from multiple camera bearings.
    let sample = |u, v, h| {
        let [x, z] = site.point(along + u, across + v);
        [x, p[1] + h, z]
    };
    let back = -across.signum() * 0.20;
    for (low, high, hex) in [
        (0.02, 0.15, 0x826039),
        (0.15, 0.30, 0x60452b),
        (0.30, 0.46, 0x523921),
        (0.46, 0.55, 0x473523),
    ] {
        let c = botany::pigment(hex).map(f32::sqrt);
        soil_face(
            mesh,
            [
                sample(-0.29, back, low),
                sample(0.29, back, low),
                sample(0.29, back, high),
                sample(-0.29, back, high),
            ],
            c,
        );
        for u in [-0.29, 0.29] {
            soil_face(
                mesh,
                [
                    sample(u, back, low),
                    sample(u, 0., low),
                    sample(u, 0., high),
                    sample(u, back, high),
                ],
                c.map(|v| v * 0.88),
            );
        }
    }
    soil_face(
        mesh,
        [
            sample(-0.29, back, 0.55),
            sample(0.29, back, 0.55),
            sample(0.29, 0., 0.55),
            sample(-0.29, 0., 0.55),
        ],
        botany::pigment(0x54412d).map(f32::sqrt),
    );
    mesh.append(botany::get_plant_data(&root, Detail::Macro));
}

#[expect(
    clippy::too_many_arguments,
    reason = "surveyed crop plots and current inspection/woodland state"
)]
pub(crate) fn append_garden(
    mesh: &mut Cover,
    site: &GardenSite,
    terrain: &RoomTerrain,
    detail: Detail,
    season: Season,
    maturity: [f32; 3],
    cutaway: bool,
    scars: &CoverScars,
) {
    for (index, progress) in maturity.into_iter().enumerate() {
        let mut roots = crops(site, terrain, index, progress, season);
        // Harvest authority also samples the centre of each plot, so the
        // full row visibly recovers together with the interaction prompt.
        let scar = scars.at(site.plot(index));
        let recovery = (1. - scar.char * 1.35).max(0.);
        for root in &mut roots {
            apply_damage(root, recovery, scar);
        }
        for (i, root) in roots.iter().enumerate() {
            let level = match detail {
                Detail::Stand | Detail::Far => Detail::Stand,
                Detail::Mid => Detail::Far,
                Detail::Near => {
                    if i == 0 || roots.len() <= 4 {
                        Detail::Near
                    } else {
                        Detail::Mid
                    }
                }
                Detail::Macro => Detail::Macro,
            };
            if trained(root.species) && detail >= Detail::Mid {
                mesh.append(trellised_crop(root, site, detail));
            } else {
                mesh.append(botany::get_plant_data(root, level));
            }
        }
        if cutaway
            && detail >= Detail::Mid
            && plot_species(site, index).info().harvest == Harvest::Lift
        {
            if let Some(root) = roots.first() {
                inspection_sample(mesh, site, terrain, *root, index, root.state.fruit);
            }
        }
    }
    // A short clipped pair or a mixed herb border marks the outer bed edge.
    // Leave a gap between the segments for access from both ends and sides.
    if detail < Detail::Mid {
        return;
    }
    let a = if site.seed & 1 == 0 { -1.46 } else { 1.46 };
    if site.seed.is_multiple_of(3) {
        let species = if site.seed & 2 == 0 {
            Species::BoxHedge
        } else {
            Species::YewHedge
        };
        for offset in [-1.6, 1.6] {
            let scar = scars.at(site.point(offset, a));
            let growth = (1. - scar.char * 1.2).max(0.);
            if growth <= 0.01 {
                continue;
            }
            let points = [offset - 0.58, offset, offset + 0.58]
                .into_iter()
                .filter_map(|along| ground(site, terrain, along, a))
                .collect::<Vec<_>>();
            if points.len() == 3 {
                mesh.append(botany::hedge_mesh(
                    species,
                    &SupportPath { points },
                    0.37 * growth,
                    0.32 * growth,
                    HedgeShape::Round,
                    site.seed,
                    Detail::Mid,
                ));
            }
        }
    } else {
        for i in 0..12 {
            let along = -2.35 + i as f32 * 0.42;
            if i == 5 || i == 6 {
                continue;
            }
            let Some(p) = ground(site, terrain, along, a) else {
                continue;
            };
            let key = botany::cell_seed(site.seed ^ 0x182, i, 0);
            let species = [
                Species::Calendula,
                Species::Lavender,
                Species::Dahlia,
                Species::Chives,
            ][key as usize % 4];
            let mut root = Root::new(species, p, key);
            root.height = root.height.min(0.48);
            root.state.season = season;
            let scar = scars.at([p[0], p[2]]);
            apply_damage(&mut root, (1. - scar.char * 1.35).max(0.), scar);
            mesh.append(botany::get_plant_data(
                &root,
                if detail == Detail::Near {
                    Detail::Mid
                } else {
                    Detail::Far
                },
            ));
        }
    }
}

pub(crate) fn append_garden_structure(
    mesh: &mut Architecture,
    site: &GardenSite,
    terrain: &RoomTerrain,
    detail: Detail,
) {
    let wood = [0.30, 0.18, 0.085];
    let soil = [0.135, 0.087, 0.048];
    for index in 0..3 {
        let along = bed_along(index);
        // Fine sampled panels lie immediately above the authoritative floor.
        // Their height varies across a bed instead of flattening the island.
        let steps = if detail >= Detail::Mid { 5 } else { 3 };
        for i in 0..steps {
            for j in 0..steps * 2 {
                let u0 = along - BED_HALF_LENGTH + 2. * BED_HALF_LENGTH * i as f32 / steps as f32;
                let u1 =
                    along - BED_HALF_LENGTH + 2. * BED_HALF_LENGTH * (i + 1) as f32 / steps as f32;
                let v0 = -BED_HALF_WIDTH + BED_HALF_WIDTH * j as f32 / steps as f32;
                let v1 = -BED_HALF_WIDTH + BED_HALF_WIDTH * (j + 1) as f32 / steps as f32;
                let corners = [(u0, v0), (u0, v1), (u1, v1), (u1, v0)]
                    .map(|(u, v)| ground(site, terrain, u, v).map(|p| raised(p, BED_RISE - 0.013)));
                if let [Some(a), Some(b), Some(c), Some(d)] = corners {
                    let color = soil.map(|v| {
                        v * (0.88 + 0.22 * hash(botany::cell_seed(site.seed ^ index as u32, i, j)))
                    });
                    mesh.face_as(&[a, b, c], color, Surface::Cut);
                    mesh.face_as(&[a, c, d], color, Surface::Cut);
                }
            }
        }
        // Beds are low enough for free passage. Split logs follow the
        // sampled slope at their joints, with pegged corners.
        let edges = [
            [
                (along - BED_HALF_LENGTH, -BED_HALF_WIDTH),
                (along - BED_HALF_LENGTH, BED_HALF_WIDTH),
            ],
            [
                (along + BED_HALF_LENGTH, -BED_HALF_WIDTH),
                (along + BED_HALF_LENGTH, BED_HALF_WIDTH),
            ],
            [
                (along - BED_HALF_LENGTH, -BED_HALF_WIDTH),
                (along + BED_HALF_LENGTH, -BED_HALF_WIDTH),
            ],
            [
                (along - BED_HALF_LENGTH, BED_HALF_WIDTH),
                (along + BED_HALF_LENGTH, BED_HALF_WIDTH),
            ],
        ];
        for [(u, v), (p, q)] in edges {
            for k in 0..5 {
                let t = k as f32 / 5.;
                let s = (k + 1) as f32 / 5.;
                if let (Some(a), Some(b)) = (
                    ground(site, terrain, u + (p - u) * t, v + (q - v) * t),
                    ground(site, terrain, u + (p - u) * s, v + (q - v) * s),
                ) {
                    mesh.limb_as(
                        raised(a, 0.055),
                        raised(b, 0.055),
                        [0.053, 0.048],
                        wood,
                        5,
                        Surface::Timber,
                    );
                }
            }
        }
        // Shallow sowing ridges, aligned with the actual crown positions.
        let species = plot_species(site, index);
        let (n, _) = crop_grid(species);
        for i in 0..n {
            let u = along + ((i as f32 + 0.5) / n as f32 - 0.5) * 1.3;
            for j in 0..6 {
                let v = -0.97 + j as f32 * 1.94 / 6.;
                let q = v + 1.94 / 6.;
                if let (Some(a), Some(b)) =
                    (ground(site, terrain, u, v), ground(site, terrain, u, q))
                {
                    mesh.limb_as(
                        raised(a, BED_RISE - 0.024),
                        raised(b, BED_RISE - 0.024),
                        [0.039, 0.039],
                        soil.map(|v| v * 1.35),
                        4,
                        Surface::Cut,
                    );
                }
            }
        }
        if trained(species) {
            // Three thin uprights flank the plant row, supporting the stem
            // without putting a fence across a traversable passage.
            let u = along + 0.22;
            let height = if species == Species::Bean { 1.48 } else { 1.22 };
            let span = [-0.90, 0., 0.90];
            for &v in &span {
                let Some(p) = ground(site, terrain, u, v) else {
                    continue;
                };
                mesh.limb_as(
                    p,
                    raised(p, height),
                    [0.034, 0.022],
                    wood,
                    5,
                    Surface::Timber,
                );
            }
            for pair in span.windows(2) {
                let (Some(a), Some(b)) = (
                    ground(site, terrain, u, pair[0]),
                    ground(site, terrain, u, pair[1]),
                ) else {
                    continue;
                };
                for t in [0.32, 0.62, 0.99] {
                    mesh.limb_as(
                        raised(a, height * t),
                        raised(b, height * t),
                        [0.014, 0.014],
                        wood.map(|v| v * 1.2),
                        4,
                        Surface::Timber,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn ready_cucumbers_survive_sparse_leaf_recovery_on_the_shared_canes() {
        use distributed_game_world::ecology::woodland::Scar;
        let terrain = RoomTerrain {
            min_x: -20.,
            min_y: -20.,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![0.; 81 * 81],
        };
        let site = GardenSite {
            center: [7., -8.],
            east_west: true,
            seed: 39000,
        };
        let plot = 1;
        assert_eq!(plot_species(&site, plot), Species::Cucumber);
        let scar = Scar {
            char: 2. / 7.,
            heat: 0.,
        };
        assert!(!scar.harvest_blocked());
        let mut roots = crops(&site, &terrain, plot, 1., Season::Winter);
        assert_eq!(
            roots.iter().map(|r| r.seed).collect::<Vec<_>>(),
            [994578516, 2702224312, 4123342143]
        );
        for root in &mut roots {
            apply_damage(root, 1. - scar.char * 1.35, scar);
            assert!(root.state.growth < 0.62);
            let ready = trellised_crop(root, &site, Detail::Near);
            assert!(ready.organs.contains(&Organ::Fruit));
            root.state.fruit = 0.;
            let picked = trellised_crop(root, &site, Detail::Near);
            assert!(!picked.organs.contains(&Organ::Fruit));
            assert!(picked.organs.contains(&Organ::Stem));
        }
    }

    #[test]
    fn diverse_plots_keep_crowns_stable_through_harvest_and_show_storage_cutaways() {
        let terrain = RoomTerrain {
            min_x: -20.,
            min_y: -20.,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![0.; 81 * 81],
        };
        let mut names = BTreeSet::new();
        let mut trellises = 0;
        for seed in 1_u32..32 {
            let site = GardenSite {
                center: [7., -8.],
                east_west: seed.is_multiple_of(2),
                seed,
            };
            for i in 0..3 {
                let ripe = crops(&site, &terrain, i, 1., Season::Summer);
                let picked = crops(&site, &terrain, i, 0., Season::Summer);
                let winter = crops(&site, &terrain, i, 1., Season::Winter);
                let winter_picked = crops(&site, &terrain, i, 0., Season::Winter);
                assert_eq!(winter.len(), ripe.len());
                let cover = |root: &Root| {
                    if trained(root.species) {
                        trellised_crop(root, &site, Detail::Near)
                    } else {
                        botany::get_plant_data(root, Detail::Near)
                    }
                };
                for (root, picked) in winter.iter().zip(&winter_picked) {
                    assert_eq!(root.state.season, Season::Winter);
                    assert!(root.state.cultivated);
                    assert!(
                        cover(root).triangle_count() > 0,
                        "winter crop {:?}",
                        root.species
                    );
                    if root.species.info().harvest == Harvest::Pick {
                        assert!(
                            cover(root).organs.contains(&Organ::Fruit),
                            "winter produce {:?}",
                            root.species
                        );
                        assert!(!cover(picked).organs.contains(&Organ::Fruit));
                        let mut recovering = *root;
                        apply_damage(
                            &mut recovering,
                            1. - (2. / 7.) * 1.35,
                            distributed_game_world::ecology::woodland::Scar {
                                char: 2. / 7.,
                                heat: 0.,
                            },
                        );
                        assert_eq!(recovering.state.fruit, 1.);
                        assert!(
                            cover(&recovering).organs.contains(&Organ::Fruit),
                            "recovering produce {:?}",
                            root.species
                        );
                    }
                }
                names.insert(garden_plot_name(&site, i));
                assert!(!ripe.is_empty());
                assert_eq!(ripe.len(), picked.len());
                for (a, b) in ripe.iter().zip(&picked) {
                    assert_eq!(a.position, b.position);
                    assert_eq!(a.seed, b.seed);
                    assert!(site.contains(a.position[0], a.position[2]));
                    assert_eq!(a.position[1], BED_RISE);
                    assert_eq!(b.state.fruit, 0.);
                    if trained(a.species) {
                        trellises += 1;
                        let cover = trellised_crop(a, &site, Detail::Near);
                        let positions = cover.positions.as_chunks::<3>().0;
                        assert!(positions
                            .iter()
                            .any(|p| (p[1] - a.position[1]).abs() < 0.01));
                        assert!(positions.iter().any(|p| p[1] > a.position[1] + 0.9));
                        assert!(cover.triangle_count() <= 1450);
                    }
                }
            }
            let mut cover = Cover::default();
            let mut inspection = Cover::default();
            append_garden(
                &mut cover,
                &site,
                &terrain,
                Detail::Near,
                Season::Summer,
                [1.; 3],
                false,
                &CoverScars::default(),
            );
            append_garden(
                &mut inspection,
                &site,
                &terrain,
                Detail::Near,
                Season::Summer,
                [1.; 3],
                true,
                &CoverScars::default(),
            );
            let mut charred = Cover::default();
            append_garden(
                &mut charred,
                &site,
                &terrain,
                Detail::Near,
                Season::Summer,
                [1.; 3],
                false,
                &CoverScars::from_woodland(&"_".repeat(100)),
            );
            assert!(charred.triangle_count() < cover.triangle_count());
            assert!(!charred.organs.contains(&Organ::Fruit));
            assert!(
                cover.triangle_count() < 14_000,
                "seed {seed}: {}",
                cover.triangle_count()
            );
            assert!(inspection.triangle_count() > cover.triangle_count());
            assert!(inspection
                .organs
                .iter()
                .any(|&o| matches!(o, Organ::Root | Organ::Tuber)));
            assert_eq!(inspection.maps.len(), inspection.positions.len() / 3);
            assert!(inspection.positions.iter().all(|v| v.is_finite()));
            assert!(inspection.normals().iter().all(|v| v.is_finite()));
            let mut architecture = Architecture::default();
            append_garden_structure(&mut architecture, &site, &terrain, Detail::Near);
            assert!(!architecture.indices.is_empty());
            assert!(architecture
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| site.contains(p[0], p[2])));
        }
        assert!(names.len() > 22);
        assert!(trellises > 0);
    }
}
