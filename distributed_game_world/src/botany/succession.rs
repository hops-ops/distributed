//! Ecological growth cohorts for undisturbed and recovering woodland. Every
//! candidate retains its original crown, seed and site mask as the guild
//! changes, so streaming or patch thinning cannot move neighboring plants.
use super::{ramp, unit, Root, Species, SURFACES};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Succession {
    /// Local woodland cohort age on the normalized juvenile-to-old scale.
    pub age: f32,
    pub moisture: f32,
    /// Residual scar fraction and active fire heat, both normalized.
    pub char: f32,
    pub heat: f32,
}

#[derive(Clone, Copy)]
enum Guild {
    Pioneer,
    Young,
    Mature,
}

fn choose(members: &[Species], key: u32) -> Species {
    members[key as usize % members.len()]
}

fn species(guild: Guild, ground_cover: bool, moisture: f32, key: u32) -> Species {
    use Species::*;
    let members: &[Species] = match (guild, ground_cover, moisture > 0.57) {
        (Guild::Pioneer, true, _) => &[Lawn, Painterly, Meadow, Plantain, Stonecrop, WhiteClover],
        (Guild::Pioneer, false, true) => &[
            Meadow,
            Plantain,
            WhiteClover,
            Dandelion,
            Fiddlehead,
            WallFern,
            Painterly,
        ],
        (Guild::Pioneer, false, false) => &[
            Hay, Painterly, Plantain, Dandelion, Yarrow, WildCarrot, Poppy,
        ],
        (Guild::Young, true, true) => &[
            Painterly,
            WallFern,
            Fiddlehead,
            HartsTongue,
            WhiteClover,
            WoodFern,
        ],
        (Guild::Young, true, false) => &[Lawn, Meadow, WhiteClover, Plantain, Stonecrop, RedClover],
        (Guild::Young, false, true) => &[
            Bramble, Nettle, Fiddlehead, WoodFern, RedClover, Yarrow, Butterbur, Bracken,
        ],
        (Guild::Young, false, false) => &[
            Meadow, RedClover, Chicory, Nettle, WildCarrot, Yarrow, Bramble, Hay,
        ],
        (Guild::Mature, true, true) => &[
            WallFern,
            HartsTongue,
            WoodFern,
            Fiddlehead,
            Stonecrop,
            Painterly,
        ],
        (Guild::Mature, true, false) => &[Painterly, Plantain, Stonecrop, WallFern, WoodFern, Lawn],
        (Guild::Mature, false, true) => &[
            OstrichFern,
            WoodFern,
            Bracken,
            RoyalFern,
            HartsTongue,
            Butterbur,
            WildGarlic,
            WoodAnemone,
        ],
        (Guild::Mature, false, false) => &[
            WoodFern,
            Bracken,
            HartsTongue,
            Nettle,
            Yarrow,
            Bramble,
            Painterly,
            WoodAnemone,
        ],
    };
    choose(members, key)
}

/// Resolve a fresh woodland root to its current guild and organ state. Call
/// after a forest-specific placement has been surveyed and before meshing.
/// Returns false for inert stones, aquatic plants and the cultivated tree.
pub fn forest_succession(root: &mut Root, state: Succession) -> bool {
    if root.pebble.is_some()
        || root.strand.is_some()
        || root.species.info().aquatic()
        || root.state.cultivated
        || (root.species == Species::Fig && root.height > 2.)
    {
        return false;
    }
    let char = state.char.clamp(0., 1.);
    let heat = state.heat.clamp(0., 1.);
    let recovery = 1. - char;
    // Placement vigor already incorporates the fixed soil moisture and
    // patch suitability. A rain pulse nourishes this rooted community; it
    // does not replace dry-site species with a new wet-site guild.
    let habitat_moisture = root.vigor.clamp(0., 1.);
    let moisture = (state.moisture.clamp(0., 1.) * 0.57 + habitat_moisture * 0.43).clamp(0., 1.);
    let cohort = (unit(root.seed ^ 0x31981) - 0.5) * 0.27;
    // Recolonisation advances toward the original seeded age. A nearly
    // healed stand and a pristine stand share this endpoint, so losing the
    // last quantized scar never sends a mature crown back to its pioneers.
    let age = (state.age + cohort).clamp(0., 1.) * recovery;
    let rank = unit(root.seed ^ 0x85402);
    root.state.wetness = moisture;
    root.state.char = char;
    root.state.drought = root.state.drought.max((0.37 - moisture).clamp(0., 0.37));

    // Burning and newly denuded sites have only a few scorched stems. The
    // other persistent candidates become silent until they can germinate.
    if heat > 0.18 || recovery < 0.15 {
        root.surface = None;
        if !root.undergrowth && rank < 0.26 {
            root.species = Species::DryStems;
            root.variant = (root.seed % u32::from(root.species.info().variants)) as u8;
            root.height = 0.31 + 0.29 * unit(root.seed ^ 278);
            root.state.growth = 0.38;
            root.state.maturity = 0.98;
            root.state.fruit = 0.;
        } else {
            root.state.growth = 0.;
            root.state.cut_height = 0.;
            root.state.fruit = 0.;
        }
        return true;
    }
    let guild = if age < 0.35 {
        Guild::Pioneer
    } else if age < 0.68 {
        Guild::Young
    } else {
        Guild::Mature
    };

    // Old canopy shade thins competing groundcover. At damp sites some of
    // those crowns return as moss settlements, with no new root positions.
    let thinning = ramp(0.75, 1., age) * if root.undergrowth { 0.54 } else { 0.16 };
    let open_moss = root.undergrowth && habitat_moisture > 0.51 && rank < 0.13 && age < 0.41;
    let shaded_moss = root.undergrowth && habitat_moisture > 0.54 && rank < thinning * 0.40;
    if root.surface.is_some() || open_moss || shaded_moss {
        let prior = root.surface;
        let profile = prior.map_or((root.seed % 3) as u8, |s| s.0);
        let radius = prior.map_or(0.12 + 0.13 * unit(root.seed ^ 923), |s| s.1);
        root.species = Species::Stonecrop;
        root.variant = (root.seed % u32::from(Species::Stonecrop.info().variants)) as u8;
        root.surface = Some((profile, radius));
        root.height = SURFACES[usize::from(profile)].height;
        root.state.growth = (0.62 + 0.38 * age) * ramp(0.12, 0.45, recovery);
        root.vigor = 0.44 + 0.55 * moisture;
        return true;
    }
    if rank < thinning {
        root.state.growth = 0.;
        root.state.cut_height = 0.;
        root.state.fruit = 0.;
        return true;
    }

    // Seeded guild transitions alter anatomy and height without disturbing
    // the identity, yaw, slope or survey coordinate of the original root.
    root.species = species(
        guild,
        root.undergrowth,
        habitat_moisture,
        root.seed ^ 0x7135,
    );
    let info = root.species.info();
    root.variant = (root.seed % u32::from(info.variants)) as u8;
    let variation = 0.82 + 0.36 * unit(root.seed ^ 0x765f);
    let height = info.height * variation * (0.78 + 0.34 * moisture);
    root.height = if root.undergrowth {
        (height * 0.75).clamp(0.045, 0.44)
    } else {
        (height * 1.18).clamp((info.height * 0.52).clamp(0.04, 0.18), 1.12)
    };
    root.state.maturity =
        (0.25 + 0.62 * age + 0.16 * (unit(root.seed ^ 0x43f1) - 0.5)).clamp(0., 1.);
    // A common recovery curve prevents the transition from one guild to
    // the next from shrinking the fraction of living tissue. The final
    // value is exactly that of the undamaged cohort.
    let growth = (0.68 + 0.32 * age) * ramp(0.12, 0.94, recovery);
    root.state.growth *= growth;
    root.state.fruit *= ramp(0.30, 0.77, root.state.maturity);
    root.state.cut_height = info.cut_height.min(root.height * 0.1);
    root.state.char = char * (1. - growth * 0.84);
    root.vigor = (0.45 + 0.43 * moisture + 0.12 * variation).clamp(0., 1.);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::botany::{get_plant_data, Detail};
    use std::collections::HashSet;

    fn stand(age: f32, char: f32, heat: f32) -> Vec<Root> {
        (0..128)
            .map(|i| {
                let mut root = Root::new(Species::Meadow, [i as f32, 0., 0.], i * 717 + 23);
                root.undergrowth = i % 2 == 0;
                root.slope = [0.14, -0.09];
                let identity = (root.position, root.seed, root.yaw, root.slope);
                assert!(forest_succession(
                    &mut root,
                    Succession {
                        age,
                        moisture: 0.7,
                        char,
                        heat
                    }
                ));
                assert_eq!(identity, (root.position, root.seed, root.yaw, root.slope));
                root
            })
            .collect()
    }

    #[test]
    fn burn_pioneers_scrub_and_mature_understory_share_original_crowns() {
        let burn = stand(0.8, 0.97, 0.65);
        let pioneers = stand(0.8, 0.72, 0.);
        let young = stand(0.8, 0.45, 0.);
        let mature = stand(0.8, 0.08, 0.);
        for stand in [&burn, &pioneers, &young, &mature] {
            assert!(stand
                .iter()
                .all(|r| r.state.growth.is_finite() && r.height.is_finite()));
        }
        let living = |roots: &[Root]| {
            roots
                .iter()
                .filter(|r| get_plant_data(r, Detail::Far).triangle_count() > 0)
                .count()
        };
        assert!(living(&burn) < living(&pioneers));
        assert!(pioneers.iter().any(|r| r.surface.is_some()));
        assert!(young.iter().any(|r| matches!(
            r.species,
            Species::Bramble | Species::Nettle | Species::Fiddlehead
        )));
        assert!(mature.iter().any(|r| matches!(
            r.species,
            Species::OstrichFern | Species::RoyalFern | Species::Butterbur
        )));
        let guilds = |v: &[Root]| v.iter().map(|r| r.species).collect::<HashSet<_>>();
        assert_ne!(guilds(&pioneers), guilds(&young));
        assert_ne!(guilds(&young), guilds(&mature));
        assert_eq!(mature, stand(0.8, 0.08, 0.));
    }

    #[test]
    fn healing_advances_toward_the_same_seeded_cohort_under_changing_weather() {
        for age in [0.38, 0.62, 0.92] {
            let states: Vec<_> = (0..=5)
                .rev()
                .map(|char| stand(age, char as f32 / 7., 0.))
                .collect();
            for pair in states.windows(2) {
                let mut compared = 0;
                for (before, after) in pair[0].iter().zip(&pair[1]) {
                    // Shaded mature undergrowth can naturally thin, and
                    // pioneer moss can give way to an established crown.
                    if before.state.growth == 0.
                        || after.state.growth == 0.
                        || before.surface.is_some()
                        || after.surface.is_some()
                    {
                        continue;
                    }
                    assert!(after.state.growth + 0.001 >= before.state.growth);
                    assert!(after.state.maturity + 0.001 >= before.state.maturity);
                    compared += 1;
                }
                assert!(compared > 40);
            }
            assert_eq!(states.last().unwrap(), &stand(age, 0., 0.));
        }
        let original = Root::new(Species::Meadow, [0.; 3], 917);
        let [mut dry, mut wet] = [original; 2];
        for (root, moisture) in [(&mut dry, 0.15), (&mut wet, 0.95)] {
            assert!(forest_succession(
                root,
                Succession {
                    age: 0.8,
                    char: 1. / 7.,
                    heat: 0.,
                    moisture
                }
            ));
        }
        assert_eq!(dry.species, wet.species);
        assert_eq!(dry.state.maturity, wet.state.maturity);
        assert!(dry.state.wetness < wet.state.wetness);
        assert!(dry.vigor < wet.vigor);
    }

    #[test]
    fn old_forest_thins_ground_cover_without_altering_aquatics_or_tree() {
        let younger = stand(0.71, 0., 0.);
        let old = stand(1., 0., 0.);
        let cover = |v: &[Root]| {
            v.iter()
                .filter(|r| r.undergrowth && r.state.growth > 0.001)
                .count()
        };
        assert!(cover(&old) < cover(&younger));
        let mut crop = Root::new(Species::Tomato, [0.; 3], 7);
        crop.state.cultivated = true;
        for mut root in [
            crop,
            Root::new(Species::WhiteWaterLily, [0.; 3], 7),
            Root::shale([0.; 3], 0.15, 7).unwrap(),
            Root {
                height: 3.2,
                ..Root::new(Species::Fig, [0.; 3], 7)
            },
        ] {
            let original = root;
            assert!(!forest_succession(
                &mut root,
                Succession {
                    age: 0.5,
                    moisture: 0.7,
                    char: 0.8,
                    heat: 0.2
                }
            ));
            assert_eq!(original, root);
        }
    }
}
