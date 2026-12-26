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

pub fn catalog() -> String {
    serde_json::json!({
        "version":1, "features": FEATURES, "slots": SLOTS, "everyday": EVERYDAY,
        "starters":[starter("Kael"), starter("Lyra")],
        "colors": { "skin": SKINS, "hairColor": HAIR_COLORS, "eyes": IRIS, "dye": COTTON, "trim": ACCENT }
    }).to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Outfit {
    pub look: u32,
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
        "Windswept" | "Side_part" | "Braided_knot" | "Mohawk" | "Ponytail" => 4.,
        _ if name.starts_with("Flyaways_") => 5.,
        "Beard" | "Brow_strands" | "Brows" | "Beard_strands" => 6.,
        _ if name.starts_with("Hairline_") => 7.,
        "Crew neck T-shirt" => 8.,
        "Tucked_jeans" => 9.,
        _ if name.starts_with("Jeans") => 9.,
        "Scarf_Textile" => 10.,
        "Scarf_Drape" => 14.,
        "Tunic_Textile" | "Sports_top" | "Boxers" | "Training_shorts" => 11.,
        _ if name.starts_with("Underlayer_") => 15.,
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
            "Crew" | "Sports" | "Tunic" => Some(TOP),
            "Jeans" | "Tucked" | "Training" | "Boxers" => Some(BOTTOM),
            "Sneakers" | "Greaves" | "Boots" => Some(SHOES),
            "Scarf" => Some(COWL),
            "Belt" => Some(BELT),
            "Pauldron" | "Harness" => Some(HARNESS),
            "Vambraces" => Some(BRACERS),
            "Blade" if !self.kit.has(SHIELD) => Some(HANDS),
            "Shield" => Some(HANDS),
            _ => None,
        }
    }

    pub fn visible(self, name: &str) -> bool {
        let kit = self.kit;
        let coat = kit.has(COAT);
        let legs = kit.get(LEGS);
        let feet = kit.get(FEET);
        let tee = kit.has(SHIRT) && !coat;
        let cut = HAIR.read(self.look);
        // Each bit on a region identifies a fitted garment that can
        // occlude every vertex of every triangle in that part.
        if let Some((prefix @ ("Body" | "Underlayer"), mask)) = name.split_once('_') {
            let hidden =
                u8::from(tee) | [0, 2, 4][legs.min(2) as usize] | [0, 8, 16][feet.min(2) as usize];
            return (prefix == "Underlayer") == coat
                && mask.parse::<u8>().is_ok_and(|bits| bits & hidden == 0);
        }
        match name {
            "Face" | "Eyes" | "Mouth" | "Brows" => true,
            "Lash" | "Brow_strands" => self.close,
            "Flyaways_0" => self.close && cut == 0,
            "Flyaways_1" => self.close && matches!(cut, 1 | 4),
            "Flyaways_2" => self.close && cut == 2,
            "Flyaways_4" => self.close && cut == 4,
            "Flyaways_5" => self.close && cut == 5,
            "Toes" => !coat && feet == 0,
            "Beard" => self.close && BEARD.read(self.look) == 1,
            "Windswept" | "Hairline_0" => cut == 0,
            "Braided_knot" | "Hairline_1" | "Plait_cuff" => matches!(cut, 1 | 4),
            "Side_part" | "Hairline_2" => cut == 2,
            "Ponytail" => cut == 4,
            "Mohawk" => cut == 5,
            "Boxers" => !coat && legs == 0,
            "Sports_top" => !coat && !tee,
            "Crew neck T-shirt" => tee,
            "Training_shorts" => legs == 1,
            "Tucked_jeans" => legs == 2 && feet == 2,
            _ if name.starts_with("Jeans") => legs == 2 && feet != 2,
            _ if name.starts_with("Sneakers") => feet == 1,
            _ => match name.split_once('_').map(|v| v.0) {
                Some("Blade") => kit.has(SWORD) && !self.stowed,
                Some("Shield") => kit.has(SHIELD) && !self.stowed,
                Some("Tunic") => coat,
                Some("Greaves" | "Boots") => feet == 2,
                Some("Scarf") => kit.has(NECK),
                Some("Vambraces") => kit.has(ARMS),
                Some("Belt") => kit.has(WAIST),
                Some("Pauldron" | "Harness") => kit.has(SHOULDERS),
                _ => false,
            },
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
            "Crew neck T-shirt" => (color(DYE, COTTON), COTTON[0], 0.),
            "Tunic_Textile" | "Sports_top" => (color(DYE, COTTON), COTTON[0], 3.),
            "Boxers" if self.kit.flight() => (0x498aaf, 0x293a54, 4.),
            "Training_shorts" | "Tucked_jeans" | "Boxers" => (color(TRIM, ACCENT), ACCENT[0], 0.),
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
                if (8.0..=14.0).contains(&surface(part)) {
                    assert!(outfit.wear_slot(part).is_some(), "{part}");
                }
                names.push(part);
            }
            for gear in 0..8192 {
                if !allowed(look, gear, MAX_RANK) {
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
                        || has("Jeans · indigo")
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
                kit: Kit(NECK.set(EVERYDAY.into(), 1) as u16),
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
