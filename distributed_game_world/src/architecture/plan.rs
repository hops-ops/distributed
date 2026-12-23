use super::{objects, structures, Mesh, Palette, Point, Random, Region};
use crate::variation;

/// Existing reserved site, before the visual grammar is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Column,
    Boulder,
    Tree,
    Crystal,
    /// A dwelling-sized, authoritative foundation already surveyed by the caller.
    Foundation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectSite {
    pub center: [f32; 2],
    pub radius: f32,
    pub kind: ObjectKind,
}

/// A survey of the existing collision site. Elevation is measured in world
/// metres, slope in rise/run, access distances in metres, and dry_fraction
/// describes the portion of the foundation above the local water table.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiteSurvey {
    pub elevation: f32,
    pub slope: f32,
    pub water_distance: f32,
    pub gate_distance: f32,
    pub dry_fraction: f32,
    /// Dry, usable ground just outside the site, where its approach lands.
    pub access_fraction: f32,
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
    House,
    Market,
    Colonnade,
    Guildhall,
}

impl Recipe {
    /// Emit a single asset in local coordinates. Hearths are returned as
    /// sockets in the mesh; flames and lighting belong to the renderer.
    pub fn emit(self, mesh: &mut Mesh, origin: Point, radius: f32, region: Region, seed: u32) {
        self.emit_facing(mesh, origin, radius, region, seed, None);
    }

    pub fn building(self) -> bool {
        matches!(
            self,
            Self::Pagoda
                | Self::Watchtower
                | Self::Sunspire
                | Self::Pavilion
                | Self::RuinedArch
                | Self::House
                | Self::Market
                | Self::Colonnade
                | Self::Guildhall
        )
    }

    /// Face entrances toward an actual approach. The angle rotates the
    /// local +Z facade about the vertical axis.
    pub fn emit_facing(
        self,
        mesh: &mut Mesh,
        origin: Point,
        radius: f32,
        region: Region,
        seed: u32,
        facing: Option<f32>,
    ) {
        if !radius.is_finite() || radius <= 0.0 || !origin.iter().all(|v| v.is_finite()) {
            return;
        }
        let start = mesh.positions.len() / 3;
        let palette = Palette::for_region(region);
        let mut rng = Random::new(seed);
        let mut crown = None;
        match self {
            Self::Column => objects::column(mesh, origin, radius, &palette, &mut rng),
            Self::Boulder => objects::rock(mesh, origin, radius, &palette, &mut rng),
            Self::Tree => {
                crown = Some(objects::tree_for_region(
                    mesh, origin, radius, region, &palette, &mut rng,
                ));
            }
            Self::Crystal => objects::crystal(mesh, origin, radius, &palette, &mut rng),
            Self::Altar => objects::altar(mesh, origin, radius, &palette),
            Self::Pagoda | Self::Watchtower | Self::Sunspire | Self::Pavilion => {
                structures::temple(mesh, origin, radius, region, self, &mut rng, facing)
            }
            Self::RuinedArch => structures::ruin(mesh, origin, radius, &palette, &mut rng),
            Self::House | Self::Market | Self::Guildhall | Self::Colonnade => {
                structures::civil(mesh, origin, radius, region, self, &mut rng, facing)
            }
        }
        mesh.placements.push(super::Placement {
            vertices: start..mesh.positions.len() / 3,
            center: [origin[0], origin[2]],
            radius,
            elevation: origin[1],
            crown,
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
    plan_surveyed(seed, region, sites, &[])
}

fn plan_surveyed(
    seed: u32,
    region: Region,
    sites: &[ObjectSite],
    surveys: &[SiteSurvey],
) -> Vec<Recipe> {
    let mut recipes: Vec<_> = sites
        .iter()
        .map(|site| match site.kind {
            ObjectKind::Column => Recipe::Column,
            ObjectKind::Boulder => Recipe::Boulder,
            ObjectKind::Tree => Recipe::Tree,
            ObjectKind::Crystal => Recipe::Crystal,
            ObjectKind::Foundation => Recipe::House,
        })
        .collect();
    let mut candidates: Vec<_> = sites
        .iter()
        .enumerate()
        .filter_map(|(i, site)| {
            let near = site.center[0].hypot(site.center[1]);
            let survey = surveys.get(i);
            let eligible = survey.is_none_or(|s| s.dry_fraction >= 0.40)
                && matches!(site.kind, ObjectKind::Column | ObjectKind::Boulder)
                && site.radius >= 0.78;
            let score =
                site.radius.min(2.0) * 2.4 - (near - 10.).abs() * 0.20 + noise(seed, i) * 0.8;
            let terrain_score = survey.map_or(0., |s| {
                let outlook = if region == Region::Highlands {
                    s.elevation * 0.65
                } else {
                    0.
                };
                outlook + s.dry_fraction * 2.0
                    - s.slope * 2.4
                    - s.gate_distance * 0.025
                    - (s.water_distance - 4.).abs().min(16.) * 0.07
            });
            eligible.then_some((i, score + terrain_score))
        })
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
    // In a dense sacred grove, a compact timber shrine occasionally marks
    // the forest's edge. Keep the other trees to establish a canopy.
    if candidates.is_empty() && sites.len() >= 9 && noise(seed, 87) > 0.35 {
        if let Some((i, _)) = sites
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                s.kind == ObjectKind::Tree
                    && s.radius >= 0.65
                    && surveys
                        .get(*i)
                        .is_none_or(|survey| survey.dry_fraction > 0.65)
            })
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

/// Develop suitable sites into a group of houses, a market and occasionally
/// a civic hall. Existing natural cover, altars and crystal outcrops remain.
/// Wet terraces and exposed high slopes get sparse or ruined architecture.
/// Each result occupies the corresponding site's original collision circle.
pub fn plan_settlement(
    seed: u32,
    region: Region,
    sites: &[ObjectSite],
    surveys: &[SiteSurvey],
) -> Vec<Recipe> {
    if sites.len() != surveys.len() {
        return plan(seed, region, sites);
    }
    let mut recipes = plan_surveyed(seed, region, sites, surveys);
    let dry_ratio = surveys
        .iter()
        .filter(|s| s.dry_fraction >= 0.89 && s.access_fraction >= 0.5)
        .count() as f32
        / surveys.len().max(1) as f32;
    let homes = recipes.iter().filter(|&&r| r == Recipe::House).count();
    let civil_sites = |i: usize| {
        let survey = surveys[i];
        let site = sites[i];
        matches!(site.kind, ObjectKind::Column | ObjectKind::Boulder)
            && site.radius >= 1.00
            && survey.slope <= 0.42
            && survey.dry_fraction >= 0.89
            && survey.access_fraction >= 0.625
            && matches!(
                recipes[i],
                Recipe::Column | Recipe::Boulder | Recipe::Pavilion
            )
    };
    let focal = recipes.iter().position(|recipe| {
        matches!(
            recipe,
            Recipe::Pagoda | Recipe::Watchtower | Recipe::Sunspire | Recipe::Pavilion
        )
    });
    let eligible = (0..sites.len())
        .filter(|&i| civil_sites(i))
        .filter(|&i| Some(i) != focal)
        .collect::<Vec<_>>();
    let mut suitable = eligible
        .iter()
        .copied()
        .map(|i| {
            let survey = surveys[i];
            let cluster = recipes
                .iter()
                .enumerate()
                .filter(|(_, r)| **r == Recipe::House)
                .map(|(j, _)| distance(sites[i], sites[j]))
                .min_by(f32::total_cmp)
                .or_else(|| focal.map(|j| distance(sites[i], sites[j])))
                .unwrap_or(0.);
            let neighbors = eligible
                .iter()
                .filter(|&&j| j != i)
                .map(|&j| (1. - distance(sites[i], sites[j]) / 14.).max(0.))
                .sum::<f32>();
            let score = sites[i].radius.min(3.5) * 1.3 + (1. - survey.slope) * 2.2
                - (survey.water_distance - 4.).abs().min(16.) * 0.07
                - survey.gate_distance * 0.08
                + survey.access_fraction * 1.35
                - cluster * 0.13
                + neighbors * 0.9
                + noise(seed ^ 73, i) * 0.6;
            (i, score)
        })
        .collect::<Vec<_>>();
    suitable.sort_by(|a, b| b.1.total_cmp(&a.1));

    // Homes are already allocated at a believable size. Modest existing
    // circles host open market stalls or sheltered colonnades instead of
    // shrinking a dwelling to fit them. A few large ordinary boulders can
    // support civic halls while the natural cover and main temple remain.
    let stall_limit = match region {
        Region::Meadow | Region::Steppe => 3,
        _ => 2,
    }
    .min(homes + 1);
    let mut stalls = 0;
    let mut hall = false;
    for (i, _) in suitable {
        let radius = sites[i].radius;
        if radius >= 2.25 && !hall {
            recipes[i] = Recipe::Guildhall;
            hall = true;
        } else if radius >= 2.25 {
            recipes[i] = Recipe::House;
        } else if dry_ratio >= 0.45 && stalls < stall_limit {
            recipes[i] = if stalls == 1 && radius >= 1.45 {
                Recipe::Colonnade
            } else {
                Recipe::Market
            };
            stalls += 1;
        }
    }
    for (i, recipe) in recipes.iter_mut().enumerate() {
        if *recipe == Recipe::Pavilion
            && Some(i) != focal
            && (surveys[i].dry_fraction < 0.78 || surveys[i].access_fraction < 0.4)
        {
            *recipe = Recipe::RuinedArch;
        }
    }
    recipes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settlement_growth_favors_dry_accessible_sites() {
        let sites = (0..20)
            .map(|i| ObjectSite {
                center: [(i % 5) as f32 * 4. - 8., (i / 5) as f32 * 5. - 7.5],
                radius: if i == 18 { 2.5 } else { 1.4 },
                kind: if i == 19 {
                    ObjectKind::Crystal
                } else {
                    ObjectKind::Column
                },
            })
            .collect::<Vec<_>>();
        let dry = SiteSurvey {
            elevation: 0.8,
            slope: 0.08,
            water_distance: 4.,
            gate_distance: 12.,
            dry_fraction: 1.,
            access_fraction: 1.,
        };
        let wet = SiteSurvey {
            dry_fraction: 0.20,
            access_fraction: 0.15,
            ..dry
        };
        let mut surveys = vec![dry; sites.len()];
        surveys[..8].fill(wet);
        let recipes = plan_settlement(17, Region::Meadow, &sites, &surveys);
        assert_eq!(
            recipes,
            plan_settlement(17, Region::Meadow, &sites, &surveys)
        );
        assert_eq!(recipes[19], Recipe::Crystal);
        assert!(recipes[..8].iter().all(|r| !r.building()));
        assert!(recipes[8..]
            .iter()
            .any(|r| matches!(r, Recipe::House | Recipe::Guildhall | Recipe::Market)));
        assert!(recipes.iter().filter(|&&r| r == Recipe::Altar).count() >= 2);
        let all_wet = plan_settlement(17, Region::Meadow, &sites, &vec![wet; sites.len()]);
        assert!(all_wet.iter().all(|r| !r.building()));
    }

    #[test]
    fn dry_groves_reserve_real_dwellings_and_keep_the_canopy() {
        let mut sites = (0..24)
            .map(|i| ObjectSite {
                center: [(i % 6) as f32 * 4. - 10., (i / 6) as f32 * 4. - 6.],
                radius: 0.79,
                kind: ObjectKind::Tree,
            })
            .collect::<Vec<_>>();
        let dry = SiteSurvey {
            elevation: 0.2,
            slope: 0.12,
            water_distance: 5.,
            gate_distance: 10.,
            dry_fraction: 1.,
            access_fraction: 1.,
        };
        let unallocated = plan_settlement(19, Region::Forest, &sites, &vec![dry; sites.len()]);
        assert!(!unallocated.contains(&Recipe::House));
        for i in [0, 9, 22] {
            sites[i].kind = ObjectKind::Foundation;
            sites[i].radius = 2.55;
        }
        let recipes = plan_settlement(19, Region::Forest, &sites, &vec![dry; sites.len()]);
        assert_eq!(recipes.iter().filter(|&&r| r == Recipe::House).count(), 3);
        assert!(recipes.iter().filter(|&&r| r == Recipe::Tree).count() >= 15);
        for i in [0, 9, 22] {
            assert_eq!(recipes[i], Recipe::House);
        }
    }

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
