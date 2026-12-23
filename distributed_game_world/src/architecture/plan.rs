use super::{objects, structures, Mesh, Palette, Point, Random, Region};
use crate::variation;

/// Existing reserved site, before the visual grammar is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Column,
    Boulder,
    Tree,
    Crystal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectSite {
    pub center: [f32; 2],
    pub radius: f32,
    pub kind: ObjectKind,
}

/// Object recipes share one palette and compatible foundation dimensions.
/// Architecture above the collision height is decorative skyline geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipe {
    Column,
    Boulder,
    Tree,
    Crystal,
    Altar,
    Pagoda,
    Watchtower,
    Sunspire,
    Pavilion,
    RuinedArch,
}

impl Recipe {
    /// Emit a single asset in local coordinates. Hearths are returned as
    /// sockets in the mesh; flames and lighting belong to the renderer.
    pub fn emit(self, mesh: &mut Mesh, origin: Point, radius: f32, region: Region, seed: u32) {
        if !radius.is_finite() || radius <= 0.0 || !origin.iter().all(|v| v.is_finite()) {
            return;
        }
        let start = mesh.positions.len() / 3;
        let palette = Palette::for_region(region);
        let mut rng = Random::new(seed);
        match self {
            Self::Column => objects::column(mesh, origin, radius, &palette, &mut rng),
            Self::Boulder => objects::rock(mesh, origin, radius, &palette, &mut rng),
            Self::Tree => {
                objects::tree_for_region(mesh, origin, radius, region, &palette, &mut rng)
            }
            Self::Crystal => objects::crystal(mesh, origin, radius, &palette, &mut rng),
            Self::Altar => objects::altar(mesh, origin, radius, &palette),
            Self::Pagoda | Self::Watchtower | Self::Sunspire | Self::Pavilion => {
                structures::temple(mesh, origin, radius, region, self, &palette, &mut rng)
            }
            Self::RuinedArch => structures::ruin(mesh, origin, radius, &palette, &mut rng),
        }
        mesh.placements.push(super::Placement {
            vertices: start..mesh.positions.len() / 3,
            center: [origin[0], origin[2]],
            radius,
        });
    }
}

fn distance(a: ObjectSite, b: ObjectSite) -> f32 {
    (a.center[0] - b.center[0]).hypot(a.center[1] - b.center[1])
}

fn noise(seed: u32, index: usize) -> f32 {
    (variation(seed ^ (index as u32).wrapping_mul(0x9e37_79b9)) >> 8) as f32 / 16_777_216.
}

/// Seed a landmark and a few nearby related buildings from existing sites.
/// Every result still owns exactly one input footprint. Crystal sites are
/// retained, and enough ordinary sites remain for fire altars and cover.
pub fn plan(seed: u32, region: Region, sites: &[ObjectSite]) -> Vec<Recipe> {
    let mut recipes: Vec<_> = sites
        .iter()
        .map(|site| match site.kind {
            ObjectKind::Column => Recipe::Column,
            ObjectKind::Boulder => Recipe::Boulder,
            ObjectKind::Tree => Recipe::Tree,
            ObjectKind::Crystal => Recipe::Crystal,
        })
        .collect();
    let mut candidates: Vec<_> = sites
        .iter()
        .enumerate()
        .filter_map(|(i, site)| {
            let near = site.center[0].hypot(site.center[1]);
            let eligible = site.kind != ObjectKind::Crystal
                && site.kind != ObjectKind::Tree
                && site.radius >= 0.78;
            let score =
                site.radius.min(2.0) * 2.4 - (near - 10.).abs() * 0.20 + noise(seed, i) * 0.8;
            eligible.then_some((i, score))
        })
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
    // In a dense sacred grove, a compact timber shrine occasionally marks
    // the forest's edge. Keep the other trees to establish a canopy.
    if candidates.is_empty() && sites.len() >= 9 && noise(seed, 87) > 0.35 {
        if let Some((i, _)) = sites
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == ObjectKind::Tree && s.radius >= 0.65)
            .max_by(|(a, _), (b, _)| noise(seed, *a).total_cmp(&noise(seed, *b)))
        {
            candidates.push((i, 0.));
        }
    }
    if sites.len() >= 3 {
        if let Some(&(main, _)) = candidates.first() {
            recipes[main] = if sites[main].radius < 1.02 {
                Recipe::Pavilion
            } else {
                match region {
                    Region::Highlands => Recipe::Watchtower,
                    Region::Steppe => Recipe::Sunspire,
                    Region::Forest | Region::Meadow => Recipe::Pagoda,
                }
            };
            // Nearby satellite structures are visually related to the landmark.
            let mut satellites: Vec<_> = candidates
                .iter()
                .skip(1)
                .copied()
                .filter_map(|(i, score)| {
                    let d = distance(sites[main], sites[i]);
                    (d <= 15.).then_some((i, score - d * 0.17))
                })
                .collect();
            satellites.sort_by(|a, b| b.1.total_cmp(&a.1));
            let count = if sites.len() >= 15 {
                3
            } else if sites.len() >= 7 {
                2
            } else {
                0
            };
            for (j, (i, _)) in satellites.into_iter().take(count).enumerate() {
                recipes[i] = if j == 1 || (j == 0 && noise(seed, 99) > 0.65) {
                    Recipe::RuinedArch
                } else {
                    Recipe::Pavilion
                };
            }
        }
    }
    let mut altars: Vec<_> = sites
        .iter()
        .enumerate()
        .filter_map(|(i, site)| {
            matches!(recipes[i], Recipe::Column | Recipe::Boulder | Recipe::Tree).then_some((
                i,
                site.center[0].hypot(site.center[1]) - site.radius * 1.8 + noise(seed ^ 3, i) * 5.,
            ))
        })
        .collect();
    altars.sort_by(|a, b| a.1.total_cmp(&b.1));
    let count = if sites.len() >= 12 {
        4
    } else if sites.len() >= 7 {
        3
    } else {
        2
    };
    let mut chosen = Vec::new();
    for (i, _) in altars.iter().copied() {
        if chosen
            .iter()
            .all(|&j: &usize| distance(sites[i], sites[j]) >= 5.)
        {
            chosen.push(i);
            if chosen.len() == count {
                break;
            }
        }
    }
    for (i, _) in altars {
        if chosen.len() >= 2 {
            break;
        }
        if !chosen.contains(&i) {
            chosen.push(i);
        }
    }
    for i in chosen {
        recipes[i] = Recipe::Altar;
    }
    recipes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settlements_are_seeded_and_respect_existing_sites() {
        let sites: Vec<_> = (0..16)
            .map(|i| ObjectSite {
                center: [(i % 4) as f32 * 4. - 8., (i / 4) as f32 * 4. - 8.],
                radius: 1.4,
                kind: if i == 2 {
                    ObjectKind::Crystal
                } else {
                    ObjectKind::Column
                },
            })
            .collect();
        for (region, landmark) in [
            (Region::Highlands, Recipe::Watchtower),
            (Region::Steppe, Recipe::Sunspire),
            (Region::Forest, Recipe::Pagoda),
            (Region::Meadow, Recipe::Pagoda),
        ] {
            let recipes = plan(17, region, &sites);
            assert_eq!(recipes, plan(17, region, &sites));
            assert_eq!(recipes.len(), sites.len());
            assert_eq!(recipes[2], Recipe::Crystal);
            assert!(recipes.contains(&landmark));
            assert!(recipes.contains(&Recipe::Pavilion));
            assert!(recipes.contains(&Recipe::Column));
            assert_eq!(recipes.iter().filter(|&&r| r == Recipe::Altar).count(), 4);
        }
    }
}
