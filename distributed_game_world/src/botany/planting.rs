//! Stable placement, ecological masks, bed plans and field cultivation.
//! The cell hash follows WeedsJS seed.js; all masks act after cell identity.
use super::{ramp, unit, BiomeInfo, Root, Species, BIOMES};

pub fn cell_seed(seed: u32, x: i32, z: i32) -> u32 {
    let mut h = (seed ^ x as u32).wrapping_mul(0x9e3779b1);
    h = (h ^ (h >> 16) ^ z as u32).wrapping_mul(0x85ebca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2ae35);
    h ^ (h >> 16)
}
mod garden {
    use super::{cell_seed, Species};
    use Species::*;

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

    /// A stable, one-based choice catalog for the shared three-plot garden.
    /// The existing automatically seeded fruit group can still select Fig.
    pub fn garden_seed_species(seed: u8) -> Option<Species> {
        let index = usize::from(seed.checked_sub(1)?);
        ROOTS
            .into_iter()
            .chain(FRUIT[..9].iter().copied())
            .chain(GREENS)
            .nth(index)
    }

    /// The original survey mixes storage crops, fruit and leafy greens.
    pub fn seeded_garden_species(site_seed: u32, index: usize) -> Species {
        let kind = (index + site_seed as usize % 3) % 3;
        let key = cell_seed(site_seed, index as i32, 0x29b);
        let options: &[Species] = match kind {
            0 => &ROOTS,
            1 => &FRUIT,
            _ => &GREENS,
        };
        options[key as usize % options.len()]
    }
}
pub use garden::{garden_seed_species, seeded_garden_species};

fn noise(seed: u32, x: f32, z: f32) -> f32 {
    let i = x.floor() as i32;
    let j = z.floor() as i32;
    let u = ramp(0., 1., x.fract().rem_euclid(1.));
    let v = ramp(0., 1., z.fract().rem_euclid(1.));
    let h = |dx: i32, dz: i32| {
        (cell_seed(seed, i.wrapping_add(dx), j.wrapping_add(dz)) >> 8) as f32 / 16_777_216.
    };
    let a = h(0, 0) + (h(1, 0) - h(0, 0)) * u;
    let b = h(0, 1) + (h(1, 1) - h(0, 1)) * u;
    a + (b - a) * v
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiteSample {
    pub ground: f32,
    pub elevation: f32,
    pub moisture: f32,
    pub disturbance: f32,
    pub patch: f32,
    pub density: f32,
    /// Signed depth over the rendered bed, in metres.
    pub depth: f32,
    pub sea: f32,
    pub flow: f32,
    pub slope: [f32; 2],
}
impl Default for SiteSample {
    fn default() -> Self {
        Self {
            ground: 0.,
            elevation: 0.4,
            moisture: 0.5,
            disturbance: 0.08,
            patch: 0.65,
            density: 1.,
            depth: -1.,
            sea: 0.,
            flow: 0.,
            slope: [0.; 2],
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub seed: u32,
    pub tile: [i32; 2],
    pub extent: f32,
    pub strata: u16,
    /// Larger than one gives a painterly style while retaining actual species
    /// proportions; one uses the source species' metre measurements.
    pub scale: f32,
}
impl Default for Placement {
    fn default() -> Self {
        Self {
            seed: 713,
            tile: [0; 2],
            extent: 18.,
            strata: 40,
            scale: 1.,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Biome {
    Auto,
    Preset(&'static BiomeInfo),
}
pub fn habitat(id: &str) -> Option<Biome> {
    if id == "auto" {
        Some(Biome::Auto)
    } else {
        BIOMES.iter().find(|b| b.id == id).map(Biome::Preset)
    }
}
pub fn habitats() -> impl Iterator<Item = &'static str> {
    BIOMES.iter().map(|b| b.id)
}
fn by_id(id: &str) -> &'static BiomeInfo {
    BIOMES
        .iter()
        .find(|b| b.id == id)
        .expect("known catalog biome")
}
#[derive(Clone, Copy, Debug)]
pub struct HabitatSample {
    pub species: Species,
    pub density: f32,
    pub scale: f32,
    pub maturity: f32,
}
fn choose(members: &[(Species, f32)], r: f32) -> Species {
    let sum = members.iter().map(|(_, w)| *w).sum::<f32>();
    let mut choice = r * sum;
    for (s, w) in members {
        if choice < *w {
            return *s;
        }
        choice -= *w;
    }
    members.last().map_or(Species::Meadow, |m| m.0)
}
fn select_water(site: SiteSample, seed: u32, preferred: Option<&BiomeInfo>) -> Species {
    let wet = site.sea > 0.16;
    // Adjacent roots share colony colors, interrupted by finer individual
    // accents. This keeps clear sand tongues between layered reef forms.
    let colony = (site.patch * 2.71 + site.moisture * 0.83 + site.flow * 0.19).rem_euclid(1.);
    let roll = (colony * 0.88 + unit(seed ^ 0xabc) * 0.12).rem_euclid(1.);
    if let Some(b) = preferred {
        if b.water {
            return choose(b.members, roll);
        }
        if b.id == "pond" || b.id == "backwater" {
            return choose(
                &[
                    (Species::WhiteWaterLily, 3.),
                    (Species::YellowPondLily, 3.),
                    (Species::Frogbit, 1.),
                    (Species::WaterCrowfoot, 2.),
                    (Species::Duckweed, 1.),
                ],
                roll,
            );
        }
    }
    if wet {
        let id = if site.patch > 0.68 {
            "coralGarden"
        } else if site.patch > 0.46 {
            "reef"
        } else {
            "lagoon"
        };
        choose(by_id(id).members, roll)
    } else if site.depth < 0.16 && unit(seed ^ 0x416) < ramp(0.35, 0.78, site.patch) * 0.65 {
        // Emergent stalks occur at the shallows, leaving the deeper water
        // to floating leaves. They root in the bed through the surface.
        choose(
            &[
                (Species::Cattail, 2.),
                (Species::Sedge, 2.),
                (Species::Rush, 1.),
                (Species::YellowIris, 1.5),
                (Species::Arrowhead, 2.),
            ],
            roll,
        )
    } else if site.flow > 0.66 {
        choose(
            &[
                (Species::Pondweed, 4.),
                (Species::WaterCrowfoot, 2.),
                (Species::Frogbit, 1.),
            ],
            roll,
        )
    } else {
        choose(
            &[
                (Species::WhiteWaterLily, 3.),
                (Species::YellowPondLily, 2.),
                (Species::WaterCrowfoot, 2.),
                (Species::Duckweed, 1.),
                (Species::Frogbit, 1.),
                (Species::Pondweed, 2.),
            ],
            roll,
        )
    }
}
impl Biome {
    /// Select a species with site-coherent bloom bands and independent cell
    /// variation. The water gate precedes any biome override.
    pub fn sample(self, site: SiteSample, x: f32, z: f32, key: u32) -> Option<HabitatSample> {
        let preset = match self {
            Self::Auto => None,
            Self::Preset(b) => Some(b),
        };
        if !site.ground.is_finite() || !site.depth.is_finite() || site.density <= 0. {
            return None;
        }
        let roll = unit(key ^ 0x13ca);
        let vigor = ramp(0.13, 0.76, site.patch);
        let wet = site.depth > 0.;
        let margin = site.depth >= -0.075 && site.depth <= 0.;
        let (species, maturity, weight, scale) = if wet {
            let species = select_water(site, key, preset);
            if !species.info().aquatic() {
                return None;
            }
            let density =
                ramp(0.01, 0.16, site.depth) * (0.18 + 0.70 * vigor) * (1. - 0.30 * site.flow);
            (species, 0.46, density, 0.85 + 0.22 * vigor)
        } else if margin
            && (preset.is_none()
                || preset.is_some_and(|b| {
                    b.water || b.id == "wetland" || b.id == "pond" || b.id == "backwater"
                })
                || unit(key ^ 0xe07) < 0.47)
        {
            let species = choose(
                &[
                    (Species::Reeds, 3.),
                    (Species::Cattail, 2.),
                    (Species::Sedge, 2.),
                    (Species::Rush, 1.),
                    (Species::YellowIris, 2.),
                    (Species::MarshMarigold, 1.),
                    (Species::FloweringRush, 1.),
                    (Species::PurpleLoosestrife, 1.),
                ],
                roll,
            );
            (species, 0.48, 0.53 + 0.27 * vigor, 0.66 + 0.27 * vigor)
        } else if let Some(b) = preset.filter(|b| !b.water) {
            let (species, row_mask) = if !b.rows.is_empty() {
                // Repeat the three bed sections over a larger host terrain.
                let row = (z / b.pitch).round() as i32;
                let names = b.rows[row.rem_euclid(b.rows.len() as i32) as usize];
                let u = (x / b.length + 0.5).rem_euclid(1.);
                let selected = names[(u * names.len() as f32).floor() as usize];
                let lane = (z / b.pitch - row as f32).abs();
                (selected, 1. - ramp(0.19, 0.43, lane))
            } else {
                (choose(b.members, roll), 1.)
            };
            if species.info().submerged() || species.info().floating() {
                return None;
            }
            (
                species,
                b.maturity,
                row_mask * (0.22 + 0.75 * vigor),
                0.7 + 0.35 * vigor,
            )
        } else {
            // Broad bioclimatic regions blend via the site rather than a room
            // index. Mountain pasture, woodland and dry field edges all use
            // distinct real forms, and share flowering islands.
            let flower = ramp(0.36, 0.71, site.patch);
            let woodland = site.moisture > 0.62;
            let arid = site.moisture < 0.37;
            let alpine = site.elevation > 0.685;
            let bloom_choice = unit(key ^ 0x6912);
            let species = if woodland && !alpine {
                if roll < 0.34 * flower {
                    choose(
                        &[
                            (Species::OstrichFern, 3.),
                            (Species::RoyalFern, 1.),
                            (Species::Bracken, 2.),
                            (Species::WoodFern, 4.),
                        ],
                        bloom_choice,
                    )
                } else if roll < 0.51 {
                    choose(
                        &[
                            (Species::Butterbur, 3.),
                            (Species::HartsTongue, 3.),
                            (Species::Fiddlehead, 1.),
                            (Species::GiantHorsetail, 1.),
                        ],
                        bloom_choice,
                    )
                } else if roll < 0.65 {
                    choose(
                        &[
                            (Species::WoodAnemone, 2.),
                            (Species::WildGarlic, 2.),
                            (Species::Yarrow, 2.),
                            (Species::RedClover, 3.),
                        ],
                        bloom_choice,
                    )
                } else {
                    Species::Painterly
                }
            } else if roll < 0.38 * flower {
                // Adjacent swathes are predominately one flower type; a
                // small independent accent mix avoids a hard field boundary.
                let color_band = (site.patch * 2.71 + 0.07).rem_euclid(1.);
                if alpine {
                    choose(
                        &[
                            (Species::WoodAnemone, 2.),
                            (Species::OxeyeDaisy, 3.),
                            (Species::GrapeHyacinth, 2.),
                            (Species::Yarrow, 1.),
                        ],
                        color_band,
                    )
                } else if arid {
                    choose(
                        &[
                            (Species::Poppy, 3.),
                            (Species::Mullein, 3.),
                            (Species::Chicory, 3.),
                            (Species::WildCarrot, 2.),
                        ],
                        color_band + bloom_choice * 0.07,
                    )
                } else {
                    choose(
                        &[
                            (Species::Poppy, 2.),
                            (Species::Cornflower, 3.),
                            (Species::OxeyeDaisy, 3.),
                            (Species::RedClover, 2.),
                            (Species::BrownKnapweed, 1.),
                            (Species::GreatBurnet, 1.),
                        ],
                        (color_band + bloom_choice * 0.13).rem_euclid(1.),
                    )
                }
            } else if roll > if arid { 0.55 } else { 0.89 } {
                Species::Hay
            } else if alpine || arid {
                Species::Painterly
            } else {
                Species::Meadow
            };
            let density = (0.13 + 0.86 * vigor)
                * (if arid { 0.83 } else { 1. })
                * (if alpine { 0.87 } else { 1. });
            (
                species,
                if arid { 0.61 } else { 0.47 },
                density,
                0.75 + 0.38 * vigor,
            )
        };
        let density =
            (weight * site.density.clamp(0., 1.) * (1. - site.disturbance.clamp(0., 1.)).powi(2))
                .clamp(0., 1.);
        Some(HabitatSample {
            species,
            density,
            scale,
            maturity,
        })
    }
}
/// Generate one independently keyed candidate per cell. Terrain/exclusion
/// callbacks are evaluated after the jitter, so neighbouring roots are stable
/// even when a mask, harvest, or streaming view changes.
pub fn scatter(
    placement: Placement,
    biome: Biome,
    mut sample: impl FnMut(f32, f32) -> Option<SiteSample>,
) -> Vec<Root> {
    let mut output = Vec::new();
    if placement.strata == 0
        || !placement.extent.is_finite()
        || placement.extent <= 0.
        || placement.scale <= 0.
    {
        return output;
    }
    let n = i32::from(placement.strata);
    let step = placement.extent / n as f32;
    for j in 0..n {
        for i in 0..n {
            let ix = placement.tile[0].wrapping_mul(n).wrapping_add(i);
            let iz = placement.tile[1].wrapping_mul(n).wrapping_add(j);
            let key = cell_seed(placement.seed, ix, iz);
            let x = (i as f32 + 0.07 + 0.86 * unit(key ^ 1)) * step - placement.extent * 0.5;
            let z = (j as f32 + 0.07 + 0.86 * unit(key ^ 2)) * step - placement.extent * 0.5;
            let Some(site) = sample(x, z) else { continue };
            let Some(choice) = biome.sample(site, x, z, key) else {
                continue;
            };
            if unit(key ^ 3) >= choice.density {
                continue;
            }
            let info = choice.species.info();
            let mut root = Root::new(choice.species, [x, site.ground, z], key);
            root.vigor = (0.32 + 0.52 * site.moisture + 0.27 * site.patch).clamp(0., 1.);
            root.exposure = (0.85 + 0.15 * unit(key ^ 4)) * (1. - 0.12 * site.flow);
            root.height *= choice.scale * placement.scale * (0.73 + 0.38 * unit(key ^ 7));
            root.water_depth = site.depth;
            root.slope = site.slope;
            root.state.maturity = (choice.maturity + 0.1 * (unit(key ^ 7) - 0.5)).clamp(0., 1.);
            if info.submerged() {
                root.height = root.height.min(site.depth.max(0.) * 0.92);
                root.slope = [0.; 2];
            } else if info.floating() {
                root.position[1] += site.depth.max(0.) + 0.031;
                root.slope = [0.; 2];
            }
            if root.height >= 0.025 || (info.floating() && root.height > 0.) {
                output.push(root);
            }
        }
    }
    output
}

/// Three bed rows split into exactly the source profile's species sections.
pub fn bed_plan(id: &str, seed: u32, length: Option<f32>, density: f32) -> Option<Vec<Root>> {
    let b = BIOMES.iter().find(|b| b.id == id && !b.rows.is_empty())?;
    let length = length.unwrap_or(b.length);
    if !length.is_finite() || length <= 0. || density <= 0. {
        return None;
    }
    let mut roots = Vec::new();
    for (row, names) in b.rows.iter().enumerate() {
        let z = (row as f32 - 1.) * b.pitch;
        let width = length / names.len() as f32;
        for (col, species) in names.iter().enumerate() {
            let p = species.info();
            let count = ((width / p.pitch * density).round() as usize)
                .min((width / (p.pitch * 0.76)).floor() as usize);
            for i in 0..count {
                let key = cell_seed(seed ^ (row as u32) << 16 ^ col as u32, i as i32, 0);
                let x = (col as f32 + (i as f32 + 0.42 + 0.16 * unit(key)) / count as f32) * width
                    - length * 0.5;
                let mut r = Root::new(*species, [x, 0., z], key);
                r.state.maturity = b.maturity;
                r.height *= 0.88 + 0.20 * unit(key ^ 15);
                roots.push(r);
            }
        }
    }
    Some(roots)
}
/// A bounded rectangular cultivation sample in local metres. Rows and
/// roots share the same along/across coordinates, with a central walking
/// lane where the parcel is wide enough for two bands.
#[derive(Clone, Debug, Default)]
pub struct FieldRows {
    pub rows: Vec<f32>,
    pub roots: Vec<Root>,
}

/// Repeat the named bed's species sections, or sow grouped arable species
/// from the profile's weighted members. Hosts survey the actual terrain and
/// transform these local rows into their chosen dry parcel.
pub fn field_rows(profile: &BiomeInfo, seed: u32, length: f32, width: f32) -> FieldRows {
    if profile.water || !length.is_finite() || !width.is_finite() || length < 2. || width < 1.5 {
        return FieldRows::default();
    }
    let length = length.min(8.);
    let width = width.min(5.5);
    let pitch = if profile.rows.is_empty() {
        profile.pitch.clamp(0.40, 0.65)
    } else {
        profile.pitch.clamp(0.48, 1.05)
    };
    let span = width - 0.52;
    let lane = if span >= 3. * pitch + 0.74 { 0.74 } else { 0. };
    let mut count = ((span - lane) / pitch).floor() as usize + 1;
    if lane > 0. && !count.is_multiple_of(2) {
        count -= 1;
    }
    let count = count.clamp(2, 10);
    let mut field = FieldRows::default();
    let pattern = FieldPattern {
        seed,
        extent: length.max(width) * 0.5,
        gaps: 0.20,
        ripening: 0.48,
        lodging: 0.12,
        ..FieldPattern::default()
    };
    let planted = length - 0.76;
    for row in 0..count {
        let index = row as f32 - (count as f32 - 1.) * 0.5;
        let across = index * pitch + index.signum() * lane * 0.5;
        field.rows.push(across);
        let key = cell_seed(seed, row as i32, 715);
        let arable = [
            choose(profile.members, unit(key ^ 0x91a)),
            choose(profile.members, unit(key ^ 0x72c)),
        ];
        let species = if profile.rows.is_empty() {
            &arable[..]
        } else {
            profile.rows[(row + seed as usize % profile.rows.len()) % profile.rows.len()]
        };
        let section = planted / species.len() as f32;
        let cap = (144 / count / species.len()).max(1);
        for (group, &species) in species.iter().enumerate() {
            let info = species.info();
            let advance = if profile.rows.is_empty() {
                info.pitch.clamp(0.24, 0.70)
            } else {
                info.pitch.clamp(0.28, 0.78)
            };
            let slots = ((section / advance).round() as usize).clamp(1, cap);
            for i in 0..slots {
                let id = cell_seed(key ^ (group as u32).wrapping_mul(0x791), i as i32, 37);
                let along = -planted * 0.5
                    + section
                        * (group as f32
                            + (i as f32 + 0.41 + 0.18 * unit(id ^ 0x51)) / slots as f32);
                let micro = pattern.sample(along, across);
                if unit(id ^ 21) > 0.82 + 0.16 * micro.density {
                    continue;
                }
                let jitter = (unit(id ^ 0x42) - 0.5) * pitch * 0.13;
                let mut root = Root::new(species, [along, 0., across + jitter], id);
                root.height *= (0.87 + 0.20 * unit(id ^ 15)) * micro.height;
                root.state.maturity =
                    (profile.maturity + micro.maturity_offset * 0.45).clamp(0.25, 0.98);
                root.vigor = 0.65 + 0.30 * micro.fertility;
                root.yaw = micro.bearing + unit(id ^ 32) * 0.65;
                field.roots.push(root);
            }
        }
    }
    field
}

pub fn lagoon_plan(
    id: &str,
    placement: Placement,
    sample: impl FnMut(f32, f32) -> Option<SiteSample>,
) -> Option<Vec<Root>> {
    let b = BIOMES.iter().find(|b| b.id == id && b.water)?;
    let mut sample = sample;
    Some(scatter(placement, Biome::Preset(b), |x, z| {
        sample(x, z).filter(|s| s.depth > 0.)
    }))
}

#[derive(Clone, Copy, Debug)]
pub struct Obstacle {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
}
#[derive(Clone, Debug, Default)]
pub struct ObstacleMask {
    pub obstacles: Vec<Obstacle>,
    pub clearance: f32,
    pub reach: f32,
}
impl ObstacleMask {
    pub fn sample(&self, x: f32, z: f32) -> (f32, f32) {
        let mut scale = 1_f32;
        for o in &self.obstacles {
            let distance = (x - o.x).hypot(z - o.z) - o.radius;
            if distance < self.clearance {
                return (0., 0.);
            }
            if self.reach > 0. && distance < self.reach {
                scale = scale.min((distance / self.reach).clamp(0., 1.));
            }
        }
        (1., scale)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sowing {
    Rows,
    Broadcast,
}
#[derive(Clone, Copy, Debug)]
pub struct FieldPattern {
    pub seed: u32,
    pub extent: f32,
    pub sowing: Sowing,
    pub gaps: f32,
    pub ripening: f32,
    pub lodging: f32,
    pub bearing: f32,
    pub tramlines: f32,
    pub headland: f32,
}
impl Default for FieldPattern {
    fn default() -> Self {
        Self {
            seed: 713,
            extent: 18.,
            sowing: Sowing::Rows,
            gaps: 0.,
            ripening: 0.,
            lodging: 0.,
            bearing: 0.38,
            tramlines: 0.,
            headland: 0.,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct FieldSample {
    pub fertility: f32,
    pub headland: f32,
    pub wheel: f32,
    pub density: f32,
    pub height: f32,
    pub maturity_offset: f32,
    pub lodging: f32,
    pub bearing: f32,
}
impl FieldPattern {
    pub fn preset(name: &str, seed: u32) -> Option<Self> {
        let mut r = Self {
            seed,
            ..Self::default()
        };
        match name {
            "broadcast" => {
                r.sowing = Sowing::Broadcast;
                r.gaps = 0.53;
                r.ripening = 0.91;
                r.lodging = 0.18;
            }
            "tramlines" => {
                r.tramlines = 8.;
                r.headland = 2.1;
                r.gaps = 0.21;
                r.ripening = 0.58;
            }
            "storm" => {
                r.gaps = 0.37;
                r.ripening = 0.72;
                r.lodging = 1.;
                r.bearing = 0.49;
            }
            "uneven" => {
                r.gaps = 0.94;
                r.ripening = 1.;
                r.lodging = 0.24;
            }
            _ => return None,
        }
        Some(r)
    }
    pub fn sample(self, x: f32, z: f32) -> FieldSample {
        let soil = 2. * noise(self.seed ^ 0xaa27, x * 0.28 + 0.219, z * 0.31 - 0.36) - 1.;
        let rough = 2. * noise(self.seed ^ 0x73fa, x * 1.073 + 0.45, z * 1.16 + 0.183) - 1.;
        let patch = soil * 0.76 + rough * 0.24;
        let weakness = ramp(0.105, 0.58, -patch);
        let edge = self.extent - x.abs().max(z.abs());
        let turn = if self.headland > 0. {
            1. - ramp(self.headland - 0.37, self.headland + 0.14, edge)
        } else {
            0.
        };
        let track = if self.tramlines > 0. {
            (x - self.tramlines * (x / self.tramlines).round()).abs()
        } else {
            0.
        };
        let wheel = if self.tramlines > 0. {
            1. - ramp(0.149, 0.251, (track - 0.86).abs())
        } else {
            0.
        };
        let loss = self.gaps * weakness;
        let along = x * self.bearing.cos() + z * self.bearing.sin();
        let across = z * self.bearing.cos() - x * self.bearing.sin();
        let gust = 2. * noise(self.seed ^ 0xc721, along * 0.229, across * 0.515 + 0.39) - 1.;
        let fall = self.lodging * ramp(0.092, 0.473, gust + 0.27 * rough + 0.21 * soil);
        FieldSample {
            fertility: 0.5 + 0.5 * patch,
            headland: turn,
            wheel,
            density: if edge < 0. {
                0.
            } else {
                (1. - wheel) * (1. - 0.89 * turn) * (1. - loss)
            },
            height: (1. - 0.39 * loss) * (1. - 0.58 * turn) * (1. - 0.58 * wheel),
            maturity_offset: -0.32 * self.ripening * patch,
            lodging: fall,
            bearing: self.bearing + 0.38 * rough + 0.58 * soil,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct TrackProfile {
    pub row_spacing: f32,
    pub gauge: f32,
    pub width: f32,
    pub wear: f32,
}
impl TrackProfile {
    pub fn sample(self, x: f32) -> (f32, f32) {
        let local = if self.row_spacing > 0. {
            x - self.row_spacing * (x / self.row_spacing).round()
        } else {
            x
        };
        let distance = (local.abs() - self.gauge * 0.5).abs();
        let track =
            (1. - ramp(self.width * 0.3, self.width * 0.7, distance)) * self.wear.clamp(0., 1.);
        (1. - track, 1. - track * 0.84)
    }
}
