//! Mature settlement trees keep their original root and woody framework.
//! Individual foliage sprays are retained in stable seed order as scars heal.
use crate::habitat::CoverScars;
use distributed_game_world::architecture::{Mesh, Surface};

pub(crate) struct TreeCoverModel {
    source: Mesh,
    ranks: Vec<f32>,
}

impl TreeCoverModel {
    pub(crate) fn new(source: Mesh) -> Self {
        let mut ranks = vec![0.; source.materials.len()];
        // The tree recipes emit each spray as a consecutive range of leaf
        // vertices. Keep the whole spray together when shedding foliage.
        for tree in &source.placements {
            let key = distributed_game_world::variation(
                tree.center[0].to_bits() ^ tree.center[1].to_bits().rotate_left(13),
            );
            let mut rank = 0.;
            let mut foliage = false;
            for i in tree.vertices.clone() {
                let leaf = source.materials[i] == Surface::Foliage;
                if leaf && !foliage {
                    rank = game_sim::grid::unit(distributed_game_world::variation(
                        key ^ (i - tree.vertices.start) as u32 ^ 0x7c591,
                    ));
                }
                if leaf {
                    ranks[i] = rank;
                }
                foliage = leaf;
            }
        }
        Self { source, ranks }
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
            .map(|tree| (scars.at(tree.center).char * 7.).round() as u8)
            .collect()
    }

    pub(crate) fn matches_revision(&self, scars: &CoverScars, revision: &[u8]) -> bool {
        self.source.placements.len() == revision.len()
            && self
                .source
                .placements
                .iter()
                .zip(revision)
                .all(|(tree, &grade)| (scars.at(tree.center).char * 7.).round() as u8 == grade)
    }

    pub(crate) fn mesh(&self, revision: &[u8]) -> Mesh {
        let mut colors = self.source.colors.clone();
        let mut visible = vec![true; self.source.materials.len()];
        for (tree, &grade) in self.source.placements.iter().zip(revision) {
            if grade == 0 {
                continue;
            }
            let char = f32::from(grade.min(7)) / 7.;
            let foliage = (1. - char).powf(1.16);
            let soot = char.powf(0.85) * 0.90;
            for i in tree.vertices.clone() {
                if self.source.materials[i] == Surface::Foliage {
                    visible[i] = self.ranks[i] < foliage;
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
    use distributed_game_world::architecture::{Recipe, Region};
    use game_sim::mobpit::{pit_room, terrain, PitRoomContext, DEFAULT_SEED};

    #[test]
    fn seeded_trees_retain_real_wood_shadow_and_regrow_complete_sprays() {
        for region in [
            Region::Highlands,
            Region::Forest,
            Region::Meadow,
            Region::Steppe,
        ] {
            let mut source = Mesh::default();
            Recipe::Tree.emit(&mut source, [-10., 0.6, -10.], 0.7, region, 7);
            Recipe::Tree.emit(&mut source, [10., 0.6, 10.], 0.7, region, 8);
            let model = TreeCoverModel::new(source);
            assert!(!model.empty());
            let healthy = model.mesh(&[0, 0]);
            let hot = model.mesh(&[7, 0]);
            let recovering = model.mesh(&[3, 0]);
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
            let after = healthy.placements[1].vertices.start * 3;
            assert_eq!(hot.colors[after..], healthy.colors[after..]);
            let mut symbols = [b'0'; 100];
            symbols[22] = b'_';
            let state = CoverScars::from_woodland(std::str::from_utf8(&symbols).unwrap());
            assert_eq!(model.revision(&state), [7, 0]);
            assert!(model.matches_revision(&state, &[7, 0]));
            assert!(!model.matches_revision(&state, &[0, 0]));
            symbols[22] = b'0';
            symbols[44] = b'_';
            let unrelated = CoverScars::from_woodland(std::str::from_utf8(&symbols).unwrap());
            assert_eq!(model.revision(&unrelated), [0, 0]);
        }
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
        assert_eq!(
            original.indices.len(),
            masonry.indices.len() + trees.indices.len()
        );
        let centers = |mesh: &Mesh| mesh.placements.iter().map(|p| p.center).collect::<Vec<_>>();
        let mut combined = centers(&masonry);
        combined.extend(centers(&trees));
        for center in centers(&original) {
            assert!(combined.contains(&center));
        }
        let model = TreeCoverModel::new(trees);
        let start = std::time::Instant::now();
        let healthy = model.mesh(&model.revision(&CoverScars::default()));
        let burnt = model.mesh(&model.revision(&CoverScars::from_woodland(&"_".repeat(100))));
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
