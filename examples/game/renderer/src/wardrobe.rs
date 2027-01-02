//! Vesper's rendering choices. Hidden layers stay equipped in the shared
//! Kit. This module only chooses geometry, pigment and proportions.
use game_sim::vesper::*;

/// As red as the two skins of a ColorChecker are for their lightness: 1.5 to 2.1 times as
/// much as green, in linear light. Green is 1.4 to 1.7 times blue, between those and the
/// Monk scale.
const SKINS: [u32; 8] = [
    0xf8d2b6, 0xe0b496, 0xc4987a, 0xab8167, 0x8a644e, 0x6b4b3b, 0x4f362a, 0x392720,
];
/// The complexions that the vertex colors of Kael and Lyra hold.
const BAKED: [u32; 2] = [0xb87c5a, 0xce956d];
const HAIR_COLORS: [u32; 8] = [
    0x161519, 0x35241d, 0x633e29, 0x8d432c, 0xae7750, 0xd7b584, 0xbab6b0, 0x592e42,
];
/// As the light on the white of an eye would show them. No iris is as colourful as its name.
const IRIS: [u32; 8] = [
    0x4e3628, 0x704e36, 0x8c7048, 0x88835f, 0x70837a, 0x74838f, 0x8e9292, 0x77717f,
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

/// The dye each coat comes in, worn until the player picks another. Denim is
/// indigo.
const SHELL_BASE: [u32; 8] = {
    let mut dyes = [SHELL_COLORS[0]; 8];
    dyes[4] = 0x354f6b;
    dyes
};
const LEG_BASE: [u32; 7] = [
    ACCENT[0], ACCENT[0], ACCENT[0], 0x29282e, 0x68644b, 0x545762, ACCENT[0],
];
pub const STATURE: [f64; 2] = [1.82, 1.70];

fn height_scale(setting: u32) -> f64 {
    1. + (f64::from(setting) - 3.) * 0.022
}

pub fn catalog() -> String {
    let heights = STATURE.map(|h| {
        (0..=HEIGHT.mask)
            .map(|n| (h * height_scale(n) * 100.).round() as u32)
            .collect::<Vec<_>>()
    });
    let collection: serde_json::Value =
        serde_json::from_str(include_str!("../vesper/collection.json")).expect("Vesper catalog");
    serde_json::json!({
        "version":2, "heightCm":heights,"legBases":LEG_BASE, "shellBases":SHELL_BASE, "features": FEATURES, "slots": SLOTS, "everyday": EVERYDAY,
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
    /// Wear the finer of the two drapes of a T-shirt (vesper/tee.mjs), as in the creator.
    pub fine: bool,
}

/// What hangs on its own, and was draped twice.
const TEE: &str = "Crew neck T-shirt";

/// Named after the independently fitted parts in the portable GLBs.
/// The numeric material selectors are shared with avatar/surface.wgsl.
pub fn surface(name: &str) -> f32 {
    match name {
        "Face" => 1.,
        "Eyes" => 2.,
        "Mouth" => 16.,
        "Toes" => 3.,
        "Groom_12_Cuffs" => 13.,
        _ if name.starts_with("Body_") => 3.,
        _ if name.starts_with("Groom_") || name == "Roots" => 4.,
        "Windswept" | "Side_part" | "Braided_knot" | "Mohawk" | "Ponytail" => 4.,
        _ if name.starts_with("Flyaways_") => 5.,
        "Beard" | "Brow_strands" | "Brows" | "Lash" => 6.,
        _ if name.starts_with("Hairline_") => 7.,
        _ if name.starts_with(TEE) => 8.,
        _ if name.ends_with("_Knit") => 8.,
        "Tucked_jeans" | "Ankle_jeans" => 9.,
        _ if name.starts_with("Jeans") => 9.,
        "coat_4_Shell_Textile" => 9.,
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
        let top = match (coat, kit.get(SHIRT), FRAME.read(self.look)) {
            (5, _, _) => 1,
            // The men's base tank is full length, so use the fitted
            // sleeveless lining under an open jacket or vest.
            (2..=6, 0, 0) => 2,
            (_, shirt, _) => shirt,
        };
        let tee = !ranger && top != 0;
        let mid = matches!(feet, 3 | 5 | 7);
        let short = tee && !matches!(top, 2 | 3);
        let cap = short && coat == 6;
        let cut = kit.haircut(self.look);
        // Its print lies on the folds of one of the drapes.
        if (name.starts_with(TEE) || name.contains("_Front_")) && name.contains("fine") != self.fine
        {
            return false;
        }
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
                    }
                    // A long sleeve covers the arm down to its cuff. A T-shirt
                    // hangs loose, and the arm must not come through when it
                    // is raised. Over a sports top an open jacket shows the
                    // belly.
                    | match coat {
                        2..=5 => 32 | if tee { 128 } else { 0 },
                        6 if top == 3 => 32 | 128,
                        0 | 6 if short => 128,
                        _ => 0,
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
            "Braided" => matches!(cut, 1 | 4),
            "Side" => cut == 2,
            "Ponytail" => cut == 4,
            "Mohawk" => cut == 5,
            "Boxers" => !ranger && legs == 0,
            "Sports" => !ranger && top == 0,
            _ if name.starts_with(TEE) => tee && !matches!(top, 2 | 3) && coat == 0,
            "Thermal" => top == 3 && coat == 6,
            "shirt" if name.ends_with("_Knit") => coat == 0 && id == Some(top),
            "Liner" => tee && coat >= 2 && coat != 5,
            "VestSleeve" => cap,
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
                    // Under a jacket the collars of a thermal and of a polo lie closer.
                    || (matches!(id, Some(3 | 4))
                        && !name.contains("_Front")
                        && name.contains("_Light_") != (coat == 0))
                    || ((2..=5).contains(&coat) && name.contains("_Sleeve")) =>
            {
                false
            }
            "waist" | "neck" if key == "waist" || id == Some(2) => {
                name.contains("_Light_") == (coat == 0)
                    && id == Some(kit.get(if key == "waist" { WAIST } else { NECK }))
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
            BAKED[FRAME.read(self.look) as usize],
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
            // In its own dye a photographed shell also keeps its own hues.
            _ if name.contains("_Shell_") && self.kit.get(SHELL) == 0 => {
                (SHELL_BASE[self.kit.get(COAT) as usize], 0x888888, 8.)
            }
            _ if name.contains("_Shell_") => {
                (SHELL_COLORS[self.kit.get(SHELL) as usize], 0x888888, 0.)
            }
            _ if name.contains("_Top_") || name.ends_with("_Knit") => {
                (color(DYE, COTTON), COTTON[0], 0.)
            }
            _ if name.starts_with("Trousers") || name.contains("_Bottom_") => {
                let base = LEG_BASE[self.kit.get(LEGS) as usize];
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
            _ if name.starts_with(TEE) => (color(DYE, COTTON), COTTON[0], 0.),
            "Tunic_Textile" | "Sports_top" => (color(DYE, COTTON), COTTON[0], 3.),
            "Boxers" if self.kit.flight() => (0x498aaf, 0x293a54, 4.),
            // Photographed jeans keep their own hues too, in their own dye.
            _ if surface(name) == 9. && TRIM.read(self.look) == 0 => (ACCENT[0], ACCENT[0], 8.),
            _ if surface(name) == 9. => (color(TRIM, ACCENT), ACCENT[0], 0.),
            "Training_shorts" | "Boxers" => (color(TRIM, ACCENT), ACCENT[0], 0.),
            _ => return [1., 1., 1., 0.],
        };
        let ratio =
            |shift: u32| ((target >> shift) & 255) as f32 / ((source >> shift) & 255) as f32;
        if name.starts_with("Liner_") && !self.kit.has(SHIRT) {
            let tank = |shift: u32| {
                let base =
                    ((0x2c3742_u32 >> shift) & 255) as f32 / ((COTTON[0] >> shift) & 255) as f32;
                base * (0.26 + 0.74 * ratio(shift))
            };
            return [tank(16), tank(8), tank(0), 0.];
        }
        [ratio(16), ratio(8), ratio(0), treatment]
    }

    /// Shared parent transform keeps the armature, sockets and every layer
    /// coincident. Collision and reach remain the same for every player.
    pub fn scale(self) -> [f64; 3] {
        let height = height_scale(HEIGHT.read(self.look));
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

    fn models() -> impl Iterator<Item = (&'static str, Value, Outfit)> {
        [("kael", starter("Kael")), ("lyra", starter("Lyra"))]
            .into_iter()
            .map(|(name, look)| {
                (
                    name,
                    model(name),
                    Outfit {
                        look,
                        kit: Kit(EVERYDAY),
                        physique: 0,
                        stowed: false,
                        close: true,
                        fine: false,
                    },
                )
            })
    }

    fn parts(doc: &Value) -> impl Iterator<Item = (usize, &str)> {
        doc["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, node)| node["mesh"].is_number())
            .map(|(i, node)| (i, node["name"].as_str().unwrap()))
    }

    #[test]
    fn every_portable_scene_and_piece_matches_the_game() {
        let catalog: Value = serde_json::from_str(&catalog()).unwrap();
        assert_eq!(catalog["version"], 2);
        assert_eq!(catalog["collection"]["hair"].as_array().unwrap().len(), 16);
        assert_eq!(catalog["physique"].as_array().unwrap().len(), 8);
        for field in SLOTS {
            let items = catalog["collection"]["items"][field.key]
                .as_array()
                .unwrap();
            if field.key == "shell" {
                assert_eq!(
                    catalog["colors"]["shell"].as_array().unwrap().len(),
                    field.ranks.len()
                );
            } else {
                assert_eq!(items.len(), 1 + field.ranks.len(), "{}", field.key);
            }
        }
        for (name, doc, outfit) in models() {
            let mut seen = std::collections::HashSet::new();
            for (i, scene) in doc["scenes"].as_array().unwrap().iter().enumerate() {
                let label = scene["name"].as_str().unwrap();
                let fitting = &scene["extras"]["fitting"];
                let cut = fitting["hair"].as_u64().unwrap() as u32;
                let mut gear = HAIR_BANK.set(0, cut / 8);
                for (key, item) in fitting["gear"].as_object().unwrap() {
                    let slot = SLOTS.iter().find(|field| field.key == key).unwrap();
                    gear = slot.set(gear, item.as_u64().unwrap() as u32);
                }
                let look = BEARD.set(
                    HAIR.set(outfit.look, cut % 8),
                    u32::from(fitting["beard"].as_bool().unwrap()),
                );
                assert!(allowed(look, gear, u16::MAX), "{name} {label}");
                if i == 0 {
                    assert_eq!((look, gear), (outfit.look, EVERYDAY));
                }
                let selected = Outfit {
                    look,
                    kit: Kit(gear),
                    fine: fitting["fine"] == true,
                    ..outfit
                };
                let inside = scene["nodes"].as_array().unwrap();
                for (node, part) in parts(&doc) {
                    let visible = selected.visible(part);
                    assert_eq!(
                        inside.contains(&Value::from(node)),
                        visible,
                        "{name} {label} {part}"
                    );
                    if visible {
                        seen.insert(node);
                    }
                    assert!(selected.pigment(part).iter().all(|x| x.is_finite()));
                    if (8.0..=14.0).contains(&outfit.fabric(part))
                        && !part.starts_with("glasses_")
                        && part != "Groom_12_Cuffs"
                    {
                        assert!(outfit.wear_slot(part).is_some(), "{part}");
                    }
                }
            }
            assert_eq!(seen.len(), parts(&doc).count(), "{name} unreachable mesh");
        }
    }

    #[test]
    fn denim_comes_in_indigo_and_takes_any_other_dye() {
        let wearing = |coat, shell| {
            let outfit = Outfit {
                look: starter("Kael"),
                kit: Kit(SHELL.set(COAT.set(EVERYDAY, coat), shell)),
                physique: 0,
                stowed: false,
                close: true,
                fine: true,
            };
            outfit.pigment(&format!("coat_{coat}_Shell_Textile"))
        };
        let [r, _, b, own] = wearing(4, 0);
        assert!(b > r && own == 8.);
        assert_eq!(wearing(4, 1), wearing(5, 1));
        assert_eq!(wearing(4, 1)[3], 0.);
        assert_ne!(wearing(5, 0), wearing(4, 0));
    }

    #[test]
    fn every_layer_and_boot_combination_keeps_coverage() {
        let mut gears = vec![0];
        for slot in [SHIRT, COAT, LEGS, FEET] {
            gears = gears
                .into_iter()
                .flat_map(|gear| (0..slot.ranks.len()).map(move |i| slot.set(gear, i as u32)))
                .collect();
        }
        for (name, doc, outfit) in models() {
            let parts = parts(&doc)
                .map(|(_, p)| p)
                .collect::<std::collections::HashSet<_>>();
            for &gear in &gears {
                let kit = Kit(gear);
                let fitted = Outfit { kit, ..outfit };
                let has = |part: &str| parts.contains(part) && fitted.visible(part);
                let exactly_one = |options: &[&str]| {
                    assert_eq!(
                        options.iter().filter(|p| has(p)).count(),
                        1,
                        "{name} {gear:x} {options:?}"
                    )
                };
                exactly_one(&["Body_0", "Underlayer_0"]);
                let portrait = Outfit {
                    fine: true,
                    ..fitted
                };
                assert_eq!(
                    portrait.visible("Crew neck T-shirt fine"),
                    fitted.visible(TEE)
                );
                assert!(!portrait.visible(TEE) && !fitted.visible("Crew neck T-shirt fine"));
                if (2..=6).contains(&kit.get(COAT)) && kit.get(COAT) != 5 && !kit.has(SHIRT) {
                    assert_eq!(has("Sports_top"), name == "lyra");
                    assert_eq!(has("Liner_Top_Textile"), name == "kael");
                }
                if kit.get(COAT) == 1 {
                    assert!(has("Underlayer_0") && has("Tunic_Textile"));
                } else if kit.get(COAT) == 5 {
                    assert!(has("coat_5_Shell_Textile"));
                } else {
                    exactly_one(&[
                        "Sports_top",
                        "Crew neck T-shirt",
                        "shirt_2_Knit",
                        "shirt_3_Knit",
                        "Liner_Top_Textile",
                    ]);
                }
                // The arm is missing under a sleeve, and only there.
                let sleeve = [
                    "Crew neck T-shirt",
                    "VestSleeve_Top_Textile",
                    "Thermal_Knit",
                ]
                .iter()
                .any(|s| has(s))
                    || (1..=5).contains(&kit.get(COAT));
                assert_eq!(fitted.visible("Body_160"), !sleeve, "{name} {gear:x}");
                // No jacket hides the belly under a sports top.
                let bare = has("Sports_top");
                assert_eq!(fitted.visible("Body_129"), bare, "{name} {gear:x}");
                assert_eq!(
                    fitted.visible("Body_128"),
                    bare || !sleeve,
                    "{name} {gear:x}"
                );
                if kit.get(COAT) != 1 || kit.get(LEGS) != 0 {
                    exactly_one(&[
                        "Boxers",
                        "Training_shorts",
                        "Tucked_jeans",
                        "Ankle_jeans",
                        "Jeans · indigo",
                        "Trousers_tucked_Leather",
                        "Trousers_ankle_Leather",
                        "Trousers_Leather",
                    ]);
                }
                for (shirt, collar) in [(3, "shirt_3_Top"), (4, "shirt_4")] {
                    let shown = [
                        format!("{collar}_Light_Textile"),
                        format!("{collar}_Textile"),
                    ]
                    .map(|part| has(&part));
                    let coat = kit.get(COAT);
                    let worn = kit.get(SHIRT) == shirt && !matches!(coat, 1 | 5);
                    assert_eq!(shown, [worn && coat == 0, worn && coat != 0]);
                }
                assert_eq!(has("Toes"), kit.get(COAT) != 1 && !kit.has(FEET));
                assert_eq!(has("Scarf_Drape"), kit.get(NECK) == 1);
                assert_eq!(
                    has("Tucked_jeans") || has("Trousers_tucked_Leather"),
                    (2..=5).contains(&kit.get(LEGS)) && matches!(kit.get(FEET), 2 | 6)
                );
            }
            for slot in [SWORD, SHIELD] {
                for id in 1..slot.ranks.len() as u32 {
                    let fitted = Outfit {
                        kit: Kit(slot.set(0, id)),
                        ..outfit
                    };
                    let stowed = Outfit {
                        stowed: true,
                        ..fitted
                    };
                    let prefix = match (slot.key, id) {
                        ("sword", 1) => "Blade_".to_owned(),
                        ("shield", 1) => "Shield_".to_owned(),
                        _ => format!("{}_{id}_", slot.key),
                    };
                    assert!(parts
                        .iter()
                        .any(|p| p.starts_with(&prefix) && fitted.visible(p)));
                    assert!(!parts
                        .iter()
                        .any(|p| p.starts_with(&prefix) && stowed.visible(p)));
                }
            }
        }
    }

    #[test]
    fn all_haircuts_keep_their_own_closeup_and_distance_variants() {
        for (name, doc, outfit) in models() {
            let look = outfit.look;
            let names = parts(&doc).map(|(_, n)| n).collect::<Vec<_>>();
            assert_eq!(outfit.scale(), [1., 1., 1.], "{name}");
            for cut in 0..16 {
                let o = Outfit {
                    look: HAIR.set(look, cut % 8),
                    kit: Kit(HAIR_BANK.set(EVERYDAY, cut / 8)),
                    ..outfit
                };
                let far = Outfit { close: false, ..o };
                let locks = match cut {
                    0 => "Windswept".into(),
                    1 => "Braided_knot".into(),
                    2 => "Side_part".into(),
                    3 => String::new(),
                    4 => "Ponytail".into(),
                    5 => "Mohawk".into(),
                    _ => format!("Groom_{cut}"),
                };
                if cut != 3 {
                    assert!(names.contains(&locks.as_str()) && far.visible(&locks));
                    assert!(names.contains(&format!("Flyaways_{cut}").as_str()));
                }
                assert_eq!(far.visible("Roots"), cut >= 6);
                for part in &names {
                    if part.starts_with("Flyaways_") {
                        assert!(!far.visible(part));
                        assert_eq!(
                            o.visible(part),
                            *part == format!("Flyaways_{cut}")
                                || (cut == 4 && *part == "Flyaways_1")
                        );
                    }
                }
            }
            let baked = BAKED[FRAME.read(look) as usize];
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
