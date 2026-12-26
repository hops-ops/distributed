//! Vesper's rendering choices. Hidden layers stay equipped in the shared
//! Kit. This module only chooses geometry, pigment and proportions.
use game_sim::vesper::*;

const SKINS: [u32; 8] = [
    0xf4d3b9, 0xe7b28e, 0xce956d, 0xb87c5a, 0x985e42, 0x774631, 0x593222, 0x40241d,
];
const HAIR_COLORS: [u32; 8] = [
    0x161519, 0x35241d, 0x633e29, 0x8d432c, 0xae7750, 0xd7b584, 0xbab6b0, 0x592e42,
];
const IRIS: [u32; 8] = [
    0x503426, 0x935c32, 0xbf9146, 0x69875a, 0x538b85, 0x527c9b, 0x8e97a2, 0x6a577e,
];
const COTTON: [u32; 8] = [
    0xe1dfd3, 0x233447, 0x923f41, 0x306657, 0xb27a41, 0x6481aa, 0x313033, 0x664770,
];
const ACCENT: [u32; 8] = [
    0x394d68, 0x2e2d33, 0x725746, 0x455e46, 0x65547b, 0x326b70, 0x8f5150, 0x74849c,
];

const SHELL_COLORS: [u32; 8] = [
    0x292930, 0x44618a, 0x9b3332, 0x2c5952, 0xb7814e, 0x594271, 0xded8c7, 0x693827,
];

pub fn catalog() -> String {
    let collection: serde_json::Value =
        serde_json::from_str(include_str!("../vesper/collection.json")).expect("Vesper catalog");
    serde_json::json!({
        "version":2, "features": FEATURES, "slots": SLOTS, "everyday": EVERYDAY,
        "hairBank": HAIR_BANK, "physique":PHYSIQUE, "collection": collection,
        "starters":[starter("Kael"), starter("Lyra")],
        "colors": { "skin": SKINS, "hairColor": HAIR_COLORS, "eyes": IRIS, "dye": COTTON, "trim": ACCENT, "shell": SHELL_COLORS }
    }).to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Outfit {
    pub look: u32,
    pub physique: u32,
    pub kit: Kit,
    pub stowed: bool,
    pub close: bool,
}

/// Named after the independently fitted parts in the portable GLBs.
/// The numeric material selectors are shared with avatar/surface.wgsl.
pub fn surface(name: &str) -> f32 {
    match name {
        "Face" => 1.,
        "Eyes" => 2.,
        "Toes" => 3.,
        _ if name.starts_with("Body_") => 3.,
        _ if name.starts_with("Groom_") || name == "Roots" => 4.,
        "Windswept" | "Side_part" | "Braided_knot" | "Mohawk" | "Ponytail" => 4.,
        _ if name.starts_with("Flyaways_") => 5.,
        "Beard" | "Brow_strands" | "Brows" | "Beard_strands" => 6.,
        _ if name.starts_with("Hairline_") => 7.,
        "Crew neck T-shirt" => 8.,
        _ if name.ends_with("_Knit") => 8.,
        "Tucked_jeans" | "Ankle_jeans" => 9.,
        _ if name.starts_with("Jeans") => 9.,
        "Scarf_Textile" => 10.,
        "Scarf_Drape" => 14.,
        "Tunic_Textile" | "Sports_top" | "Boxers" | "Training_shorts" => 11.,
        _ if name.starts_with("Underlayer_") => 15.,
        _ if name.ends_with("_Textile") => 11.,
        _ if name.ends_with("_Leather") || name.starts_with("Sneakers") => 12.,
        _ if name.ends_with("_Steel") || name.ends_with("_Metal") || name.ends_with("_Bronze") => {
            13.
        }
        _ => 0.,
    }
}

impl Outfit {
    /// The peer word contains only fitted pieces, grouped by attachment.
    /// The weapon hand reports wear on the shield first when both are held.
    pub fn wear_slot(self, name: &str) -> Option<usize> {
        use game_sim::vesper::condition::*;
        match name.split(['_', ' ']).next()? {
            "Thermal" | "Liner" | "VestSleeve" | "shirt" | "coat" | "Crew" | "Sports" | "Tunic" => {
                Some(TOP)
            }
            "Ankle" | "legs" | "Trousers" | "Jeans" | "Tucked" | "Training" | "Boxers" => {
                Some(BOTTOM)
            }
            "feet" | "Sneakers" | "Greaves" | "Boots" => Some(SHOES),
            "neck" | "Scarf" => Some(COWL),
            "waist" | "Belt" => Some(BELT),
            "shoulders" | "Pauldron" | "Harness" => Some(HARNESS),
            "arms" | "Vambraces" => Some(BRACERS),
            "sword" | "Blade" if !self.kit.has(SHIELD) => Some(HANDS),
            "shield" | "Shield" => Some(HANDS),
            _ => None,
        }
    }

    pub fn visible(self, name: &str) -> bool {
        let kit = self.kit;
        let coat = kit.get(COAT);
        let ranger = coat == 1;
        let legs = kit.get(LEGS);
        let feet = kit.get(FEET);
        let tall = matches!(feet, 2 | 6);
        // The pullover has a built-in neck liner. The other jackets
        // expose the player's own upper layer inside their lapels.
        let top = if coat == 5 { 1 } else { kit.get(SHIRT) };
        let tee = !ranger && top != 0;
        let mid = matches!(feet, 3 | 5 | 7);
        let cut = kit.haircut(self.look);
        let mut parts = name.split('_');
        let key = parts.next().unwrap_or_default();
        let id = parts.next().and_then(|s| s.parse::<u32>().ok());
        match key {
            "Body" | "Underlayer" => {
                let hidden = u32::from(!ranger && top != 0)
                    | match legs {
                        0 => 0,
                        1 | 6 => 2,
                        _ => 4,
                    }
                    | match feet {
                        0 => 0,
                        2 | 6 => 16,
                        _ => 8,
                    };
                (key == "Underlayer") == ranger && id.is_some_and(|mask| mask & hidden == 0)
            }
            "Face" | "Eyes" | "Mouth" | "Brows" => true,
            "Lash" | "Brow" => self.close,
            "Flyaways" | "Hairline" | "Groom" => {
                (key != "Flyaways" || self.close)
                    && (id == Some(cut) || (cut == 4 && id == Some(1)))
            }
            "Roots" => cut >= 6,
            "Toes" => !ranger && feet == 0,
            "Beard" => self.close && BEARD.read(self.look) == 1,
            "Windswept" => cut == 0,
            "Braided" | "Plait" => matches!(cut, 1 | 4),
            "Side" => cut == 2,
            "Ponytail" => cut == 4,
            "Mohawk" => cut == 5,
            "Boxers" => !ranger && legs == 0,
            "Sports" => !ranger && top == 0,
            "Crew neck T-shirt" => tee && !matches!(top, 2 | 3) && coat == 0,
            "Thermal" => top == 3 && coat == 6,
            "shirt" if name.ends_with("_Knit") => coat == 0 && id == Some(top),
            "Liner" => tee && coat >= 2 && coat != 5,
            "VestSleeve" => tee && !matches!(top, 2 | 3) && coat == 6,
            "Training" => matches!(legs, 1 | 6),
            "Tucked" => legs == 2 && tall,
            "Trousers" => {
                (3..=5).contains(&legs)
                    && name.contains("_tucked") == tall
                    && name.contains("_ankle") == mid
            }
            _ if name.starts_with("Jeans") => legs == 2 && !tall && !mid,
            "Ankle" => legs == 2 && mid,
            _ if name.starts_with("Sneakers") => feet == 1,
            "Blade" => kit.get(SWORD) == 1 && !self.stowed,
            "Shield" => kit.get(SHIELD) == 1 && !self.stowed,
            "Tunic" => ranger,
            "Greaves" | "Boots" => feet == 2,
            "Scarf" => kit.get(NECK) == 1,
            "Vambraces" => kit.get(ARMS) == 1,
            "Belt" => kit.get(WAIST) == 1,
            "Pauldron" | "Harness" => kit.get(SHOULDERS) == 1,
            "sword" | "shield" if self.stowed => false,
            "shirt"
                if ranger
                    || coat == 5
                    || (coat != 0 && name.contains("_Front"))
                    || ((2..=5).contains(&coat) && name.contains("_Sleeve")) =>
            {
                false
            }
            "legs" if (tall || mid) && name.contains("_Hem") => false,
            _ => id.is_some_and(|index| {
                index > 0 && SLOTS.iter().any(|s| s.key == key && kit.get(*s) == index)
            }),
        }
    }

    pub fn fabric(self, name: &str) -> f32 {
        if name.starts_with("Trousers") {
            if self.kit.get(LEGS) == 3 {
                12.
            } else {
                9.
            }
        } else {
            surface(name)
        }
    }

    /// The GLBs bake complexion into the vertex colors. Change the diffuse
    /// material in linear space so the skin keeps its light reflections.
    pub fn skin(self) -> (u32, u32) {
        (
            SKINS[SKIN.read(self.look) as usize],
            SKINS[3 - FRAME.read(self.look) as usize],
        )
    }

    /// Last component selects the pigment treatment in shade.wgsl.
    pub fn pigment(self, name: &str) -> [f32; 4] {
        let color = |field: Field, values: [u32; 8]| values[field.read(self.look) as usize];
        let (target, source, treatment) = match name {
            "Face" if BEARD.read(self.look) != 0 => (color(HAIR_COLOR, HAIR_COLORS), 0xffffff, 6.),
            "Face" => (color(HAIR_COLOR, HAIR_COLORS), 0xffffff, 7.),
            "Eyes" => (color(EYES, IRIS), IRIS[3], 1.),
            "Brows" | "Brow_strands" => (color(HAIR_COLOR, HAIR_COLORS), 0xffffff, 5.),
            _ if (4.0..=7.0).contains(&surface(name)) => {
                (color(HAIR_COLOR, HAIR_COLORS), 0xffffff, 2.)
            }
            _ if name.contains("_Shell_") => {
                (SHELL_COLORS[self.kit.get(SHELL) as usize], 0x888888, 0.)
            }
            _ if name.contains("_Top_") || name.ends_with("_Knit") => {
                (color(DYE, COTTON), COTTON[0], 0.)
            }
            _ if name.starts_with("Trousers") || name.contains("_Bottom_") => {
                let base = match self.kit.get(LEGS) {
                    3 => 0x29282e,
                    4 => 0x68644b,
                    5 => 0x545762,
                    _ => ACCENT[0],
                };
                (
                    if TRIM.read(self.look) == 0 {
                        base
                    } else {
                        color(TRIM, ACCENT)
                    },
                    0x888888,
                    0.,
                )
            }
            "Crew neck T-shirt" => (color(DYE, COTTON), COTTON[0], 0.),
            "Tunic_Textile" | "Sports_top" => (color(DYE, COTTON), COTTON[0], 3.),
            "Boxers" if self.kit.flight() => (0x498aaf, 0x293a54, 4.),
            "Training_shorts" | "Tucked_jeans" | "Ankle_jeans" | "Boxers" => {
                (color(TRIM, ACCENT), ACCENT[0], 0.)
            }
            _ if name.starts_with("Jeans") => (color(TRIM, ACCENT), ACCENT[0], 0.),
            _ => return [1., 1., 1., 0.],
        };
        let ratio =
            |shift: u32| ((target >> shift) & 255) as f32 / ((source >> shift) & 255) as f32;
        [ratio(16), ratio(8), ratio(0), treatment]
    }

    /// Shared parent transform keeps the armature, sockets and every layer
    /// coincident. Collision and reach remain the same for every player.
    pub fn scale(self) -> [f64; 3] {
        let height = 1. + self.amount(HEIGHT) * 0.088;
        let build = self.amount(BUILD);
        [1. + 0.154 * build, height, 1. + 0.13 * build]
    }

    pub fn amount(self, feature: Field) -> f64 {
        (f64::from(feature.read(self.look)) - 3.) * 0.25
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn model(name: &str) -> Value {
        let data = std::fs::read(format!("vesper/{name}.glb")).unwrap();
        let size = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        serde_json::from_slice(&data[20..20 + size]).unwrap()
    }

    #[test]
    fn portable_defaults_and_all_wardrobe_combinations_keep_coverage() {
        let _: Value = serde_json::from_str(&catalog()).unwrap();
        for (name, look) in [("kael", starter("Kael")), ("lyra", starter("Lyra"))] {
            let doc = model(name);
            let nodes = doc["nodes"].as_array().unwrap();
            let initial = doc["scenes"][0]["nodes"].as_array().unwrap();
            let outfit = Outfit {
                look,
                kit: Kit(EVERYDAY),
                physique: 0,
                stowed: false,
                close: true,
            };
            let mut names = Vec::new();
            for (i, node) in nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n["mesh"].is_number())
            {
                let part = node["name"].as_str().unwrap();
                assert_eq!(
                    initial.contains(&Value::from(i)),
                    outfit.visible(part),
                    "{name}: {part}"
                );
                assert!(outfit.pigment(part).iter().all(|x| x.is_finite()));
                assert!(outfit.fabric(part).is_finite());
                if (8.0..=14.0).contains(&surface(part)) {
                    // Eyewear is cosmetic. Its metal and lenses share the
                    // material shader, but have no condition on the peer.
                    assert_eq!(
                        outfit.wear_slot(part).is_some(),
                        !part.starts_with("glasses_"),
                        "{part}"
                    );
                }
                names.push(part);
            }
            // The original 13-bit kit sweep below cannot reach these
            // extended choices. Check each against the actual draw nodes.
            for field in [SWORD, SHIELD, NECK, WAIST, SHOULDERS, ARMS, GLASSES] {
                let first = if field.key == GLASSES.key { 1 } else { 2 };
                for choice in first..field.ranks.len() {
                    let fitted = Outfit {
                        kit: Kit(field.set(EVERYDAY, choice as u32)),
                        ..outfit
                    };
                    let prefix = format!("{}_{choice}_", field.key);
                    assert!(
                        names
                            .iter()
                            .any(|part| part.starts_with(&prefix) && fitted.visible(part)),
                        "{name} has no visible {prefix} mesh"
                    );
                }
            }
            for gear in 0..8192 {
                if !allowed(look, gear, u16::MAX) {
                    continue;
                }
                let kit = Kit(gear);
                let fitted = Outfit { kit, ..outfit };
                let has = |part| names.contains(&part) && fitted.visible(part);
                assert!(
                    has("Sports_top")
                        || has("Crew neck T-shirt")
                        || (has("Underlayer_0") && has("Tunic_Textile"))
                );
                assert!(
                    has("Boxers")
                        || has("Underlayer_0")
                        || has("Training_shorts")
                        || has("Tucked_jeans")
                        || has("Ankle_jeans")
                        || has("Jeans · indigo")
                        || names
                            .iter()
                            .any(|part| part.starts_with("Trousers_") && fitted.visible(part))
                );
                assert_ne!(has("Body_0"), has("Underlayer_0"));
                assert_eq!(has("Blade_Metal"), kit.has(SWORD));
                assert_eq!(has("Shield_Metal"), kit.has(SHIELD));
                assert!(!Outfit {
                    stowed: true,
                    ..fitted
                }
                .visible("Blade_Metal"));
            }
            assert_eq!(outfit.scale(), [1., 1., 1.]);
            for (cut, locks) in [
                "Windswept",
                "Braided_knot",
                "Side_part",
                "",
                "Ponytail",
                "Mohawk",
            ]
            .iter()
            .enumerate()
            {
                let o = Outfit {
                    look: HAIR.set(look, cut as u32),
                    ..outfit
                };
                assert!(locks.is_empty() || (names.contains(locks) && o.visible(locks)));
                let far = Outfit { close: false, ..o };
                for name in &names {
                    if name.starts_with("Flyaways_") {
                        assert!(!far.visible(name));
                        assert_eq!(
                            o.visible(name),
                            *name == format!("Flyaways_{cut}")
                                || (cut == 4 && *name == "Flyaways_1")
                        );
                    }
                }
            }
            assert!(names.contains(&"Scarf_Drape"));
            assert!(!outfit.visible("Scarf_Drape"));
            assert!(Outfit {
                kit: Kit(NECK.set(EVERYDAY, 1)),
                ..outfit
            }
            .visible("Scarf_Drape"));
            let (target, baked) = outfit.skin();
            assert_eq!(target, baked, "{name} has a neutral default complexion");
            for (index, &swatch) in SKINS.iter().enumerate() {
                let toned = Outfit {
                    look: SKIN.set(look, index as u32),
                    ..outfit
                };
                assert_eq!(toned.skin(), (swatch, baked));
                assert_eq!(toned.pigment("Eyes"), outfit.pigment("Eyes"));
            }
        }
    }
}
