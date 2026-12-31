//! Mature settlement trees keep their original root and woody framework.
//! Individual foliage sprays are retained in stable seed order as scars heal.
use crate::habitat::CoverScars;
use distributed_game_world::{
    architecture::{
        blend,
        trees::{Plant, COLUMNS, SHEET},
        Mesh, Placement, Point, Surface,
    },
    botany::Season,
};

/// The point that the leaves around each vertex turn away from, which gives a
/// crown its billows in the sun: between the foot of the spray, where the others
/// of its tuft begin too, and the middle of the crown. First its height and how
/// much of the crown lies above the vertex, then its place in the room.
pub(crate) fn crown_charts(mesh: &Mesh) -> [Vec<f32>; 2] {
    let mut charts = [(); 2].map(|()| vec![0.; 2 * mesh.materials.len()]);
    let at = |i: usize| [0, 1, 2].map(|k| mesh.positions[3 * i + k]);
    for tree in &mesh.placements {
        let leaves = || {
            let all = tree.vertices.clone();
            all.filter(|&i| mesh.materials[i] == Surface::Foliage)
        };
        let (low, high) = leaves().fold((f32::MAX, f32::MIN), |(low, high), i| {
            (low.min(at(i)[1]), high.max(at(i)[1]))
        });
        let middle = [tree.center[0], 0.5 * (low + high), tree.center[1]];
        let mut root = middle;
        for (n, i) in leaves().enumerate() {
            if n % SHEET == 0 {
                root = blend(at(i + COLUMNS / 2), middle, 0.3);
            }
            let over = (high - at(i)[1]) / (high - low).max(0.1);
            charts[0][2 * i..2 * i + 2].copy_from_slice(&[root[1], over]);
            charts[1][2 * i..2 * i + 2].copy_from_slice(&[root[0], root[2]]);
        }
    }
    charts
}

/// Snow lies in pads on the boughs of these.
fn holds(tree: &Placement) -> bool {
    matches!(tree.plant, Some(Plant::Pine | Plant::Spruce))
}

pub(crate) struct TreeCoverModel {
    source: Mesh,
    ranks: Vec<f32>,
    uprooted: Vec<bool>,
}

/// A software adapter draws each spray twice, once from the sun. Join
/// the two tips to the foot along the central fold. Preserve the original
/// vertex order for seasonal colour, snow, UVs and deterministic shedding.
/// Ferns need the extra rows to keep their arch, and ivy to wrap around bark.
pub(crate) fn simplify_crowns(mesh: &mut Mesh) {
    let mut sheet = vec![None; mesh.materials.len()];
    for tree in &mesh.placements {
        if matches!(tree.plant, Some(Plant::Fern | Plant::Ivy)) {
            continue;
        }
        let leaves = tree
            .vertices
            .clone()
            .filter(|&i| mesh.materials[i] == Surface::Foliage);
        let mut start = 0;
        for (k, i) in leaves.enumerate() {
            if k % SHEET == 0 {
                start = i;
            }
            sheet[i] = Some(start as u32);
        }
    }
    let mut light = Vec::with_capacity(mesh.indices.len());
    let mut last = None;
    for face in mesh.indices.as_chunks::<3>().0 {
        let Some(start) = sheet[face[0] as usize] else {
            light.extend_from_slice(face);
            continue;
        };
        // Each sheet is a contiguous run of faces in trees::sheet.
        if last == Some(start) {
            continue;
        }
        last = Some(start);
        for j in 0..COLUMNS - 1 {
            let a = start + j as u32;
            let b = a + (SHEET - COLUMNS) as u32;
            light.extend([a, a + 1, b + 1, a, b + 1, b]);
        }
    }
    mesh.indices = light;
}

impl TreeCoverModel {
    pub(crate) fn new(source: Mesh) -> Self {
        let mut ranks = vec![0.; source.materials.len()];
        // Keep the vertices of a whole spray together when shedding foliage.
        for tree in &source.placements {
            let key = distributed_game_world::variation(
                tree.center[0].to_bits() ^ tree.center[1].to_bits().rotate_left(13),
            );
            let mut first = tree.vertices.start;
            for i in tree.vertices.clone() {
                if source.materials[i] != Surface::Foliage {
                    first = i + 1;
                } else {
                    let spray = first + (i - first) / SHEET * SHEET - tree.vertices.start;
                    ranks[i] = game_sim::grid::unit(distributed_game_world::variation(
                        key ^ spray as u32 ^ 0x7c591,
                    ));
                }
            }
        }
        let uprooted = vec![false; source.placements.len()];
        Self {
            source,
            ranks,
            uprooted,
        }
    }

    /// A fern has a root and no solid trunk. Keep the original geometry
    /// for an authoritative reset, and omit all its triangles until then.
    pub(crate) fn excavate(&mut self, cuts: &game_sim::mobpit::earth::Excavation) {
        for (tree, gone) in self.source.placements.iter().zip(&mut self.uprooted) {
            *gone = tree.radius == 0. && cuts.disturbed(tree.center[0], tree.center[1]);
        }
    }

    pub(crate) fn empty(&self) -> bool {
        self.source.indices.is_empty()
    }

    /// Each tree follows the scar at its own permanent root. An unrelated
    /// burning patch never invalidates the tree geometry.
    pub(crate) fn revision(&self, scars: &CoverScars) -> Vec<u8> {
        self.source
            .placements
            .iter()
            .zip(&self.uprooted)
            .map(|(tree, &gone)| {
                if gone {
                    u8::MAX
                } else {
                    (scars.at(tree.center).char * 7.).round() as u8
                }
            })
            .collect()
    }

    pub(crate) fn matches_revision(&self, scars: &CoverScars, revision: &[u8]) -> bool {
        self.source.placements.len() == revision.len()
            && self
                .source
                .placements
                .iter()
                .zip(revision)
                .zip(&self.uprooted)
                .all(|((tree, &grade), &gone)| {
                    if gone {
                        grade == u8::MAX
                    } else {
                        (scars.at(tree.center).char * 7.).round() as u8 == grade
                    }
                })
    }

    /// How many trees could drop snow, burnt or not.
    pub(crate) fn conifers(&self) -> usize {
        self.source.placements.iter().filter(|t| holds(t)).count()
    }

    /// A bough of one of them, unless that tree is burnt: where it begins and ends, and
    /// how high the foot of the tree is.
    pub(crate) fn bough(&self, revision: &[u8], key: u32) -> Option<([Point; 2], f32)> {
        let trees = self.source.placements.iter().zip(revision);
        let trees: Vec<_> = trees.filter(|(tree, _)| holds(tree)).collect();
        let (tree, &grade) = trees.get((key & 0xff) as usize % trees.len().max(1))?;
        let leaves = tree.vertices.clone();
        let leaves: Vec<_> = leaves
            .filter(|&i| self.source.materials[i] == Surface::Foliage)
            .collect();
        let (sprays, _) = leaves.as_chunks::<SHEET>();
        // The low ones are the longest, and hold the most.
        let low = game_sim::grid::unit(key).powi(2);
        let spray = sprays.get((low * sprays.len() as f32) as usize)?;
        let at = |i: usize| [0, 1, 2].map(|k| self.source.positions[3 * spray[i] + k]);
        let ends = [at(COLUMNS / 2), at(SHEET - COLUMNS + COLUMNS / 2)];
        (grade == 0).then_some((ends, tree.elevation))
    }

    pub(crate) fn mesh(&self, revision: &[u8], season: Season) -> Mesh {
        let mut colors = self.source.colors.clone();
        let mut visible = vec![true; self.source.materials.len()];
        for (tree, &grade) in self.source.placements.iter().zip(revision) {
            if grade == u8::MAX {
                visible[tree.vertices.clone()].fill(false);
                continue;
            }
            let seasonal = tree.plant.is_some_and(|plant| !plant.evergreen())
                && !matches!(season, Season::Summer | Season::Peak);
            if grade == 0 && !seasonal {
                continue;
            }
            let retained = match (seasonal, season) {
                (true, Season::Spring) => 0.81,
                (true, Season::Autumn) => 0.86,
                (true, Season::Winter) => 0.0,
                _ => 1.0,
            };
            let gold = if tree.plant == Some(Plant::Birch) {
                0.80
            } else {
                0.46
            };
            let char = f32::from(grade.min(7)) / 7.;
            let foliage = retained * (1. - char).powf(1.16);
            let soot = char.powf(0.85) * 0.90;
            // The heat of a fire turns leaves to rust, a spray at a time.
            let green = foliage * (1. - 1.6 * char);
            for i in tree.vertices.clone() {
                if self.source.materials[i] == Surface::Foliage {
                    let rank = self.ranks[i];
                    visible[i] = rank < foliage;
                    if seasonal && visible[i] {
                        let pigment = &mut colors[i * 3..i * 3 + 3];
                        let [r, g, b] = [pigment[0], pigment[1], pigment[2]];
                        // Autumn runs from ochre to russet, a spray at a time.
                        // Birches turn yellow only.
                        let tone = match season {
                            Season::Autumn => [
                                (g * 1.08 + r * 0.25).min(1.),
                                g * (gold + (0.96 - gold) * rank),
                                b * 0.62,
                            ],
                            Season::Spring => [r * 0.92 + 0.14 * g, (g * 1.05).min(1.), b * 0.80],
                            _ => [r, g, b],
                        };
                        pigment.copy_from_slice(&tone);
                    }
                    if char > 0. && rank >= green {
                        let light = colors[i * 3 + 1];
                        colors[i * 3..i * 3 + 3]
                            .copy_from_slice(&[0.92, 0.52, 0.28].map(|v| v * light));
                    }
                    continue;
                }
                for (v, dark) in colors[i * 3..i * 3 + 3]
                    .iter_mut()
                    .zip([0.072, 0.049, 0.034])
                {
                    *v = *v * (1. - soot) + dark * soot;
                }
            }
        }
        let indices = self
            .source
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|face| visible[face[0] as usize])
            .flatten()
            .copied()
            .collect();
        Mesh {
            positions: self.source.positions.clone(),
            colors,
            materials: self.source.materials.clone(),
            indices,
            placements: self.source.placements.clone(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::build_living;
    use distributed_game_world::architecture::{
        trees::{fern, tree, Plant},
        Random, Region,
    };
    use game_sim::mobpit::{pit_room, terrain, PitRoomContext, DEFAULT_SEED};

    #[test]
    fn spatial_order_preserves_each_tree_through_damage_and_regrowth() {
        use crate::habitat::focus::spatial_faces;
        let ctx = PitRoomContext {
            seed: 0x0b1d5eed,
            x: 4,
            y: 0,
        };
        let (_, _, trees) = build_living(&ctx, &pit_room(&ctx), &terrain(&ctx), None);
        let roots = trees.placements.len();
        assert!(roots > 8);
        let model = TreeCoverModel::new(trees);
        for (season, grade) in [
            (Season::Summer, 0),
            (Season::Autumn, 4),
            (Season::Winter, 2),
            (Season::Summer, u8::MAX),
        ] {
            let mut mesh = model.mesh(&vec![grade; roots], season);
            for compact in [false, true] {
                if compact {
                    simplify_crowns(&mut mesh);
                }
                let sites = mesh.placements.iter().map(|t| (t.vertices.end, t.center));
                let ordered = spatial_faces(mesh.indices.clone(), sites);
                let per_tree = |faces: &[u32]| {
                    let mut buckets = vec![Vec::new(); roots];
                    for face in faces.as_chunks::<3>().0 {
                        let owner = mesh
                            .placements
                            .partition_point(|t| t.vertices.end <= face[0] as usize);
                        assert!(face
                            .iter()
                            .all(|&i| mesh.placements[owner].vertices.contains(&(i as usize))));
                        buckets[owner].push(*face);
                    }
                    buckets
                };
                assert_eq!(ordered.len(), mesh.indices.len());
                assert_eq!(per_tree(&ordered), per_tree(&mesh.indices));
            }
        }
    }

    #[test]
    fn compact_crowns_keep_each_spray_and_every_timber_fern_and_ivy_face() {
        let mut trees = (0..60)
            .find_map(|seed| {
                let mut trees = Mesh::default();
                tree(&mut trees, Plant::Ancient, [0., 0., 0.], 1.1, seed);
                trees
                    .placements
                    .iter()
                    .any(|p| p.plant == Some(Plant::Ivy))
                    .then_some(trees)
            })
            .expect("an old tree with ivy");
        tree(&mut trees, Plant::Oak, [-10., 2., 1.], 0.8, 36);
        let fern_index = trees.placements.len();
        fern(&mut trees, [3., 1., 1.], 0.9, 32);
        tree(&mut trees, Plant::Spruce, [8., 3., -4.], 0.8, 37);
        let fern = trees.placements[fern_index].vertices.clone();
        let curved: Vec<_> = trees
            .placements
            .iter()
            .filter(|p| matches!(p.plant, Some(Plant::Fern | Plant::Ivy)))
            .map(|p| p.vertices.clone())
            .collect();
        let unchanged = |m: &Mesh| {
            m.indices
                .as_chunks::<3>()
                .0
                .iter()
                .copied()
                .filter(|f| {
                    let i = f[0] as usize;
                    m.materials[i] != Surface::Foliage || curved.iter().any(|p| p.contains(&i))
                })
                .collect::<Vec<_>>()
        };
        let healthy = vec![0; trees.placements.len()];
        let model = TreeCoverModel::new(trees);
        let mut fresh = model.mesh(&healthy, Season::Summer);
        let fixed = unchanged(&fresh);
        let full = fresh.indices.len();
        let charts = distributed_game_world::architecture::trees::spray_uv(&fresh);
        simplify_crowns(&mut fresh);
        assert_eq!(fixed, unchanged(&fresh));
        let faces = fresh.indices.len() / 3;
        let sprays = (full / 3 - fixed.len()) / 12;
        assert!(sprays > 100);
        assert_eq!(faces - fixed.len(), sprays * 4);
        assert_eq!(
            charts,
            distributed_game_world::architecture::trees::spray_uv(&fresh)
        );
        // Rain and future scar transitions still have the full original triangles.
        assert_eq!(model.mesh(&healthy, Season::Summer).indices.len(), full);
        let mut scars = vec![7; healthy.len()];
        scars[fern_index] = u8::MAX;
        let mut burnt = model.mesh(&scars, Season::Summer);
        let full_burnt = burnt.indices.clone();
        simplify_crowns(&mut burnt);
        assert_eq!(burnt.indices, full_burnt);
        assert!(burnt.indices.len() < fresh.indices.len());
        assert!(burnt.indices.iter().all(|&i| !fern.contains(&(i as usize))));
        for face in fresh.indices.as_chunks::<3>().0 {
            let key = |i: u32| (charts[2 * i as usize] / 8.).round();
            if fresh.materials[face[0] as usize] == Surface::Foliage {
                assert_eq!(key(face[0]), key(face[1]));
                assert_eq!(key(face[0]), key(face[2]));
            }
        }
    }

    #[test]
    fn blasting_a_fern_keeps_the_nearby_tree_and_all_its_sprays() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        let z = room.terrain().surface(7., 0.).unwrap().0;
        let mut source = Mesh::default();
        tree(&mut source, Plant::Oak, [-10., 0., 1.], 0.8, 36);
        let permanent = source.indices.clone();
        fern(&mut source, [7., z, 0.], 0.9, 5);
        let mut model = TreeCoverModel::new(source);
        let scars = CoverScars::default();
        let healthy = model.revision(&scars);
        assert!(model.mesh(&healthy, Season::Summer).indices.len() > permanent.len());
        assert!(room.excavate([7., 0., z]));
        model.excavate(room.cuts());
        assert!(!model.matches_revision(&scars, &healthy));
        assert_eq!(
            model.mesh(&model.revision(&scars), Season::Summer).indices,
            permanent
        );
        model.excavate(&Default::default());
        assert!(model.matches_revision(&scars, &healthy));
    }

    #[test]
    fn a_living_conifer_offers_all_its_boughs_and_no_other_tree_does() {
        let mut source = Mesh::default();
        tree(&mut source, Plant::Oak, [-10., 2., 1.], 0.8, 36);
        tree(&mut source, Plant::Spruce, [8., 3., -4.], 0.8, 37);
        let model = TreeCoverModel::new(source);
        assert_eq!(model.conifers(), 1);
        let mut found = Vec::new();
        for key in 0..400_u32 {
            let ([foot, end], ground) = model.bough(&[0, 0], key << 23).unwrap();
            assert!((ground - 3.).abs() < 0.5, "{ground}");
            let out = |p: Point| (p[0] - 8.).hypot(p[2] + 4.);
            assert!(out(foot) < 1.5 && out(end) < 7. && foot[1] > ground + 1.9);
            let far = (0..3).map(|k| (end[k] - foot[k]).powi(2)).sum::<f32>();
            assert!(far.sqrt() > 0.1 && far.sqrt() < 6., "{foot:?} {end:?}");
            found.push(end.map(f32::to_bits));
        }
        found.sort();
        found.dedup();
        assert!(found.len() > 60, "{} boughs", found.len());
        assert!(model.bough(&[0, 3], 5).is_none(), "it is burnt");
        assert!(TreeCoverModel::new(Mesh::default()).bough(&[], 5).is_none());
    }

    #[test]
    fn seeded_trees_retain_real_wood_shadow_and_regrow_complete_sprays() {
        for region in [
            Region::Highlands,
            Region::Forest,
            Region::Meadow,
            Region::Steppe,
        ] {
            let mut source = Mesh::default();
            for (site, seed) in [([-10., 0.6, -10.], 7), ([10., 0.6, 10.], 8)] {
                let plant = Plant::of(region, &mut Random::new(seed));
                tree(&mut source, plant, site, 0.7, seed);
            }
            let model = TreeCoverModel::new(source);
            assert!(!model.empty());
            // The first tree is burnt so badly, with the ivy on it if there is any.
            let burnt = |grade| -> Vec<u8> {
                let all = model.source.placements.iter();
                all.map(|p| if p.center[0] < 0. { grade } else { 0 })
                    .collect()
            };
            let healthy = model.mesh(&burnt(0), Season::Summer);
            let hot = model.mesh(&burnt(7), Season::Summer);
            let recovering = model.mesh(&burnt(3), Season::Summer);
            assert_eq!(hot.positions, healthy.positions);
            let first = healthy.placements[0].vertices.clone();
            assert!(healthy.indices.len() > recovering.indices.len());
            assert!(recovering.indices.len() > hot.indices.len());
            for &[a, b, c] in hot.indices.as_chunks::<3>().0 {
                if first.contains(&(a as usize)) {
                    assert!([a, b, c]
                        .into_iter()
                        .all(|i| hot.materials[i as usize] == Surface::Timber));
                }
            }
            let wood = |mesh: &Mesh| {
                mesh.indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|face| {
                        first.contains(&(face[0] as usize))
                            && mesh.materials[face[0] as usize] == Surface::Timber
                    })
                    .count()
            };
            assert_eq!(wood(&healthy), wood(&hot));
            // Some leaves are still as they were, and the others rust, none of them black.
            let leaves = first
                .clone()
                .filter(|&i| healthy.materials[i] == Surface::Foliage)
                .filter(|&i| recovering.indices.contains(&(i as u32)));
            let (green, rust): (Vec<_>, Vec<_>) = leaves
                .map(|i| 3 * i..3 * i + 3)
                .partition(|rgb| recovering.colors[rgb.clone()] == healthy.colors[rgb.clone()]);
            assert!(!green.is_empty() && !rust.is_empty());
            for rgb in rust {
                let [r, g, b] = recovering.colors[rgb.clone()] else {
                    unreachable!()
                };
                assert!(r > 1.5 * g && g > 1.5 * b && r > 0.8 * healthy.colors[rgb][1]);
            }
            let other = healthy.placements.iter().find(|p| p.center[0] > 0.);
            let after = other.unwrap().vertices.start * 3;
            assert_eq!(hot.colors[after..], healthy.colors[after..]);
            let mut symbols = [b'0'; 100];
            symbols[22] = b'_';
            let state = CoverScars::from_woodland(std::str::from_utf8(&symbols).unwrap());
            assert_eq!(model.revision(&state), burnt(7));
            assert!(model.matches_revision(&state, &burnt(7)));
            assert!(!model.matches_revision(&state, &burnt(0)));
            symbols[22] = b'0';
            symbols[44] = b'_';
            let unrelated = CoverScars::from_woodland(std::str::from_utf8(&symbols).unwrap());
            assert_eq!(model.revision(&unrelated), burnt(0));
        }
    }

    #[test]
    fn winter_strips_deciduous_sprays_but_keeps_pines_and_grounded_stems() {
        let mut source = Mesh::default();
        tree(&mut source, Plant::Elm, [-10., 1.5, 1.], 0.8, 36);
        tree(&mut source, Plant::Pine, [10., 0.4, 2.], 0.7, 7);
        let [crown, axis] = crown_charts(&source);
        for tree in &source.placements {
            for i in tree.vertices.clone() {
                if source.materials[i] == Surface::Foliage {
                    let [x, y, z] = [axis[2 * i], crown[2 * i], axis[2 * i + 1]];
                    assert!(y > tree.elevation + 1.9 && (0. ..=1.).contains(&crown[2 * i + 1]));
                    assert!((x - tree.center[0]).hypot(z - tree.center[1]) < 4.);
                }
            }
        }
        let trees = TreeCoverModel::new(source);
        let summer = trees.mesh(&[0, 0], Season::Summer);
        let winter = trees.mesh(&[0, 0], Season::Winter);
        let autumn = trees.mesh(&[0, 0], Season::Autumn);
        let burned = trees.mesh(&[7, 0], Season::Spring);
        let first = summer.placements[0].vertices.clone();
        let leaf_count = |m: &Mesh, first_tree: bool| {
            m.indices
                .iter()
                .filter(|&&id| {
                    first.contains(&(id as usize)) == first_tree
                        && m.materials[id as usize] == Surface::Foliage
                })
                .count()
        };
        assert_eq!(leaf_count(&winter, true), 0);
        assert_eq!(leaf_count(&burned, true), 0);
        assert!(leaf_count(&summer, false) > 0);
        assert_eq!(leaf_count(&winter, false), leaf_count(&summer, false));
        assert!(leaf_count(&autumn, true) > 0);
        assert_ne!(autumn.colors, summer.colors);
        assert_eq!(winter.positions, summer.positions);
        let restored = trees.mesh(&[0, 0], Season::Summer);
        assert_eq!(restored.colors, summer.colors);
        assert_eq!(restored.indices, summer.indices);
    }

    #[test]
    fn living_mesh_separates_tree_recipes_from_masonry_without_changing_sites() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -17,
            y: 8,
        };
        let layout = pit_room(&ctx);
        let terrain = terrain(&ctx);
        let (masonry, _, trees) = build_living(&ctx, &layout, &terrain, None);
        let original = crate::architecture::build(&ctx, &layout, &terrain);
        assert!(!trees.indices.is_empty());
        assert!(trees
            .materials
            .iter()
            .all(|s| matches!(s, Surface::Timber | Surface::Foliage)));
        let centers = |mesh: &Mesh| mesh.placements.iter().map(|p| p.center).collect::<Vec<_>>();
        let mut combined = centers(&masonry);
        combined.extend(centers(&trees));
        for center in centers(&original) {
            assert!(combined.contains(&center));
        }
        let model = TreeCoverModel::new(trees);
        let start = std::time::Instant::now();
        let healthy = model.mesh(&model.revision(&CoverScars::default()), Season::Summer);
        let burnt = model.mesh(
            &model.revision(&CoverScars::from_woodland(&"_".repeat(100))),
            Season::Summer,
        );
        assert!(burnt.indices.len() < healthy.indices.len());
        eprintln!(
            "{} trees, two crown states {:?}, healthy/burnt faces {}/{}",
            healthy.placements.len(),
            start.elapsed(),
            healthy.indices.len() / 3,
            burnt.indices.len() / 3
        );
    }
}
