//! Procedural plants and habitats in metres, with no renderer or external assets.
//!
//! The catalog, placement conventions and botanical forms follow WeedsJS
//! 0.24.1 (MIT), revision ceb06436d4314594aeea9d988ae9eb51196e37cc.
//! Geometry is generated from local roots in Rust. Hosts supply terrain and
//! water samples, collision masks, weather, and their own GPU implementation.

mod catalog;
mod contact;
mod creeper;
mod mesh;
mod planting;
mod succession;
mod support;
mod weeds;

pub use catalog::{Species, BIOMES, CATALOG, SURFACES};
pub use contact::{Actor, Contact, ContactController};
pub use creeper::{creep, creeper_mesh, feet, Joint};
pub use mesh::{
    figs, get_plant_data, get_plant_map, kelp_mesh, reef_crust, trellis_crop_mesh, LeafShape, Mesh,
    Organ, PlantMap, PlantTexture,
};
pub use planting::{
    bed_plan, cell_seed, field_rows, garden_seed_species, habitat, habitats, lagoon_plan, scatter,
    seeded_garden_species, Biome, FieldPattern, FieldRows, HabitatSample, Obstacle, ObstacleMask,
    Placement, SiteSample, Sowing, TrackProfile,
};
pub use succession::{forest_succession, Succession};
pub use support::{
    climber_mesh, hedge_mesh, hop_plan, train_climber, trained_climber_mesh, vine_plan, Colony,
    ColonyCell, ColonyEdit, HedgeShape, SupportPath, SurfacePoint, TrellisPlan,
};
pub use weeds::{weeds, weeds_mesh, Weed};

pub type Vec3 = [f32; 3];
pub type Rgb = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipe {
    Grass,
    Straw,
    Wheat,
    Barley,
    Oats,
    Millet,
    Maize,
    Reed,
    Cattail,
    Iris,
    Poppy,
    Daisy,
    Sunflower,
    Cornflower,
    Dandelion,
    Umbel,
    Spike,
    Clove,
    Pea,
    FourPetal,
    FivePetal,
    Teasel,
    Rosette,
    Cabbage,
    Root,
    Allium,
    Broadleaf,
    Butterbur,
    Fern,
    StrapFern,
    Fiddlehead,
    Horsetail,
    Fruit,
    Rose,
    Vine,
    Hedge,
    Pad,
    Pondweed,
    Arrowhead,
    Ribbon,
    FeatherAlga,
    ScrollAlga,
    CactusAlga,
    ForkAlga,
    ReefRose,
    Sponge,
    Anemone,
    SeaFan,
    TableCoral,
    BrainCoral,
    SeaStar,
    SeaCucumber,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Harvest {
    None,
    Pick,
    Lift,
    Head,
    Cut,
}

#[derive(Clone, Copy, Debug)]
pub struct SpeciesInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub scientific_name: &'static str,
    pub name_scope: &'static str,
    pub group: &'static str,
    pub recipe: Recipe,
    pub height: f32,
    pub pitch: f32,
    pub clearance: f32,
    pub flex: f32,
    pub detail_distance: f32,
    pub mid_distance: f32,
    pub macro_distance: f32,
    pub stand_distance: f32,
    pub green: u32,
    pub gold: u32,
    pub accent: u32,
    pub variants: u8,
    pub flags: u16,
    pub animal: bool,
    pub material_map: &'static str,
    pub harvest: Harvest,
    pub cut_height: f32,
    pub stand: bool,
    pub leaf_load: f32,
    pub fruit_gloss: f32,
}

impl SpeciesInfo {
    pub const SUBMERGED: u16 = 1;
    pub const FLOATING: u16 = 1 << 1;
    pub const SPRING: u16 = 1 << 2;
    pub const ANNUAL: u16 = 1 << 3;
    pub const DORMANT: u16 = 1 << 4;
    pub const EVERGREEN: u16 = 1 << 5;
    pub const BASAL: u16 = 1 << 6;
    pub const BLOOMS: u16 = 1 << 7;
    pub const CEREAL: u16 = 1 << 8;
    pub const WOODY: u16 = 1 << 9;
    pub const BOTTOM: u16 = 1 << 10;
    pub const PADS: u16 = 1 << 11;
    pub const LILY: u16 = 1 << 12;
    pub const KITCHEN: u16 = 1 << 13;
    pub const GREENS: u16 = 1 << 14;
    pub const GARDEN_LEAF: u16 = 1 << 15;

    pub fn has(&self, trait_flag: u16) -> bool {
        self.flags & trait_flag != 0
    }
    pub fn submerged(&self) -> bool {
        self.has(Self::SUBMERGED)
    }
    pub fn floating(&self) -> bool {
        self.has(Self::FLOATING)
    }
    pub fn aquatic(&self) -> bool {
        self.submerged()
            || self.floating()
            || matches!(self.group, "pond" | "shallows" | "floating" | "water")
    }
    pub fn present(&self, season: Season) -> bool {
        if season == Season::Peak {
            return true;
        }
        if self.has(Self::SPRING) {
            return season == Season::Spring;
        }
        season != Season::Winter || !self.has(Self::ANNUAL | Self::FLOATING | Self::DORMANT)
    }

    pub fn detail(&self, distance: f32) -> Detail {
        if self.stand && self.stand_distance > 0. && distance >= self.stand_distance {
            Detail::Stand
        } else if distance >= self.mid_distance {
            Detail::Far
        } else if distance >= self.detail_distance {
            Detail::Mid
        } else if self.macro_distance > 0. && distance < self.macro_distance {
            Detail::Macro
        } else {
            Detail::Near
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BiomeInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub height: f32,
    pub moisture: f32,
    pub disturbance: f32,
    pub maturity: f32,
    pub pitch: f32,
    pub length: f32,
    pub water: bool,
    pub members: &'static [(Species, f32)],
    pub rows: &'static [&'static [Species]],
    pub cutaway: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub scientific_name: &'static str,
    pub name_scope: &'static str,
    pub low: u32,
    pub high: u32,
    pub dry: u32,
    pub height: f32,
    pub speed: f32,
    pub thirst: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Detail {
    Stand,
    Far,
    #[default]
    Mid,
    Near,
    Macro,
}
impl Detail {
    fn pick(self, levels: [usize; 5]) -> usize {
        levels[self as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Season {
    #[default]
    Peak,
    Spring,
    Summer,
    Autumn,
    Winter,
}
impl Season {
    pub fn drying(self) -> f32 {
        match self {
            Self::Winter => 1.,
            Self::Autumn => 0.58,
            _ => 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantState {
    pub growth: f32,
    pub maturity: f32,
    pub fruit: f32,
    pub cut_height: f32,
    pub wetness: f32,
    pub drought: f32,
    /// Residual soot and heat damage on a recovering crown.
    pub char: f32,
    pub season: Season,
    /// A tended crop follows its supplied harvest state through the year.
    pub cultivated: bool,
    pub underground: bool,
}
impl Default for PlantState {
    fn default() -> Self {
        Self {
            growth: 1.,
            maturity: 0.46,
            fruit: 1.,
            cut_height: 0.022,
            wetness: 0.,
            drought: 0.,
            char: 0.,
            season: Season::Peak,
            cultivated: false,
            underground: false,
        }
    }
}
impl PlantState {
    /// Bud, bloom and seed stages coexist on an upper and lower canopy.
    pub fn bloom(self, birth: f32) -> f32 {
        let age = self.maturity + (0.5 - birth) * 0.16;
        if self.season == Season::Winter {
            0.
        } else {
            ramp(0.085, 0.37, age) * (1. - ramp(0.65, 0.97, age))
        }
    }
    pub fn seed_head(self) -> f32 {
        ramp(0.56, 0.86, self.maturity) * self.fruit.clamp(0., 1.)
    }
    pub fn mow(&mut self, cut_height: f32) {
        self.cut_height = cut_height.max(0.);
        self.growth = 0.;
    }
    pub fn regrow(&mut self, progress: f32) {
        self.growth = progress.clamp(0., 1.);
        self.fruit = progress.clamp(0., 1.);
    }
    /// Apply a sampled recovery stage to a fresh crown. Leaves return first,
    /// reproductive organs ripen later and soot remains until new tissue
    /// replaces the damaged stems.
    pub fn recover(&mut self, progress: f32, char: f32) {
        let progress = progress.clamp(0., 1.);
        self.char = char.clamp(0., 1.) * (1. - progress * 0.74);
        self.growth *= progress;
        self.maturity *= ramp(0.12, 0.96, progress);
        self.fruit *= ramp(0.40, 0.99, progress);
    }
}

/// Compact, salt-adapted cover and stranded timber sampled on flooded banks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strand {
    Fringe,
    Driftwood,
}

/// A persistent placement. Geometry detail, masks and harvest state are separate
/// from the identity so streaming or mowing cannot move a neighbouring plant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Root {
    pub species: Species,
    pub position: Vec3,
    pub height: f32,
    pub seed: u32,
    pub variant: u8,
    pub yaw: f32,
    pub vigor: f32,
    pub exposure: f32,
    pub slope: [f32; 2],
    pub water_depth: f32,
    pub state: PlantState,
    /// Optional moss or lichen colony profile and patch radius in metres.
    pub surface: Option<(u8, f32)>,
    /// Compact secondary clumps have their own field detail budget.
    pub undergrowth: bool,
    /// Small non-colliding shale fragments attached to the sampled soil.
    pub pebble: Option<f32>,
    pub strand: Option<Strand>,
}
impl Root {
    pub fn new(species: Species, position: Vec3, seed: u32) -> Self {
        let info = species.info();
        Self {
            species,
            position,
            height: info.height,
            seed,
            variant: (seed % info.variants as u32) as u8,
            yaw: unit(seed ^ 0x73ac) * std::f32::consts::TAU,
            vigor: 0.65,
            exposure: 1.,
            slope: [0., 0.],
            water_depth: 0.,
            state: PlantState {
                maturity: if info.group == "crop" {
                    0.59
                } else if info.harvest != Harvest::None {
                    0.79
                } else {
                    0.46
                },
                cut_height: info.cut_height,
                ..PlantState::default()
            },
            surface: None,
            undergrowth: false,
            pebble: None,
            strand: None,
        }
    }
    pub fn surface_cover(profile: u8, position: Vec3, radius: f32, seed: u32) -> Option<Self> {
        let info = SURFACES.get(usize::from(profile))?;
        if !radius.is_finite() || radius <= 0. {
            return None;
        }
        let mut root = Self::new(Species::Stonecrop, position, seed);
        root.height = info.height;
        root.surface = Some((profile, radius));
        Some(root)
    }
    pub fn shale(position: Vec3, radius: f32, seed: u32) -> Option<Self> {
        if !radius.is_finite() || radius <= 0. {
            return None;
        }
        let mut root = Self::new(Species::Stonecrop, position, seed);
        root.height = radius * 0.36;
        root.pebble = Some(radius);
        root.undergrowth = true;
        Some(root)
    }
    pub fn driftwood(position: Vec3, length: f32, seed: u32) -> Option<Self> {
        if !length.is_finite() || length <= 0. {
            return None;
        }
        let mut root = Self::new(Species::DryStems, position, seed);
        root.height = length;
        root.strand = Some(Strand::Driftwood);
        Some(root)
    }
    pub fn pick(&mut self, fraction: f32) {
        match self.species.info().harvest {
            Harvest::Pick | Harvest::Head | Harvest::Lift | Harvest::Cut => {
                self.state.fruit = (self.state.fruit - fraction.max(0.)).clamp(0., 1.)
            }
            Harvest::None => {}
        }
    }
    pub fn visible(&self) -> bool {
        let i = self.species.info();
        self.height.is_finite()
            && self.height > 0.
            && self.position.iter().all(|v| v.is_finite())
            && (self.state.cultivated || i.present(self.state.season))
            && (i.harvest != Harvest::Lift || self.state.fruit > 0.)
            && (!self.state.underground || i.harvest == Harvest::Lift)
    }
}

pub(crate) fn unit(key: u32) -> f32 {
    (crate::variation(key) >> 8) as f32 / 16_777_216.
}
pub(crate) fn ramp(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
pub(crate) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
pub(crate) fn shade(c: Rgb, a: f32) -> Rgb {
    c.map(|v| v * a)
}
/// Color data follows the upstream sRGB palette. Convert to linear before
/// lighting, with a small diffuse lift in the painterly field geometry.
pub fn pigment(hex: u32) -> Rgb {
    [16, 8, 0].map(|shift| {
        let c = ((hex >> shift) & 255) as f32 / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid(mesh: &Mesh) {
        assert_eq!(mesh.positions.len(), mesh.colors.len());
        assert_eq!(mesh.positions.len() / 3, mesh.wind.len() / 2);
        assert_eq!(mesh.positions.len() / 3, mesh.organs.len());
        assert_eq!(mesh.positions.len() / 3, mesh.maps.len());
        assert_eq!(mesh.positions.len() / 3 * 2, mesh.texcoords.len());
        for (uv, &map) in mesh.texcoords.as_chunks::<2>().0.iter().zip(&mesh.maps) {
            // A strip is moved by twice the number and the shape of its leaf.
            let [number, shape] = uv.map(|v| (v / 2. + 0.25).floor());
            assert!(number < 32. && shape <= LeafShape::Ivy as u8 as f32);
            assert!(number == 0. || shape > 0.);
            assert!(shape == 0. || map == PlantTexture::Leaf);
            assert!([uv[0] - 2. * number, uv[1] - 2. * shape]
                .iter()
                .all(|v| (0. ..=1.).contains(v)));
        }
        assert_eq!(mesh.indices.len() % 3, 0);
        assert!(mesh
            .indices
            .iter()
            .all(|&i| (i as usize) < mesh.positions.len() / 3));
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            assert_eq!(mesh.maps[a as usize], mesh.maps[b as usize]);
            assert_eq!(mesh.maps[b as usize], mesh.maps[c as usize]);
        }
        assert!(mesh
            .positions
            .iter()
            .chain(&mesh.colors)
            .chain(&mesh.wind)
            .all(|v| v.is_finite()));
        assert!(mesh.normals().iter().all(|v| v.is_finite()));
    }
    #[test]
    fn complete_catalog_and_all_geometry_tiers_are_seeded_and_finite() {
        assert_eq!(Species::ALL.len(), 180);
        assert_eq!(habitats().count(), 42);
        assert_eq!(SURFACES.len(), 6);
        for species in Species::ALL {
            let info = species.info();
            assert_eq!(Species::from_id(info.id), Some(species));
            assert!(!info.scientific_name.is_empty());
            let root = Root::new(species, [0., 0., 0.], 713);
            let mut previous = 0;
            for detail in [
                Detail::Stand,
                Detail::Far,
                Detail::Mid,
                Detail::Near,
                Detail::Macro,
            ] {
                let mesh = get_plant_data(&root, detail);
                valid(&mesh);
                let tris = mesh.triangle_count();
                assert!(tris > 0, "{} {:?}", info.id, detail);
                assert_eq!(mesh, get_plant_data(&root, detail));
                // A richer tier may substitute topology instead of appending,
                // but it may not remove a specimen's recognizable canopy.
                assert!(tris >= previous / 2, "{} {:?}", info.id, detail);
                previous = tris;
            }
            let altered = Root::new(species, [0., 0., 0.], 714);
            assert_ne!(
                get_plant_data(&root, Detail::Near).positions,
                get_plant_data(&altered, Detail::Near).positions,
                "{}",
                info.id
            );
        }
        let animal_count = CATALOG.iter().filter(|i| i.animal).count();
        assert_eq!(animal_count, 7);
        assert_eq!(CATALOG.iter().filter(|i| i.submerged()).count(), 16);
    }
    #[test]
    fn a_flower_is_no_wider_on_a_taller_plant() {
        for (species, widest) in [
            (Species::Poppy, 0.045),
            (Species::OxeyeDaisy, 0.03),
            (Species::Cornflower, 0.025),
            (Species::RedClover, 0.03),
        ] {
            for taller in [1., 2.] {
                let mut root = Root::new(species, [0.; 3], 713);
                root.height *= taller;
                let mesh = get_plant_data(&root, Detail::Near);
                let point = |i: u32| {
                    let at = i as usize * 3;
                    [0, 1, 2].map(|k| mesh.positions[at + k])
                };
                let faces = mesh.indices.as_chunks::<3>().0.iter();
                let longest = faces
                    .filter(|face| mesh.organs[face[0] as usize] == Organ::Flower)
                    .map(|&[a, b, _]| {
                        let [a, b] = [point(a), point(b)];
                        (a[0] - b[0]).hypot(a[2] - b[2])
                    })
                    .fold(0., f32::max);
                assert!(longest > 0. && longest < widest, "{species:?} {longest}");
            }
        }
    }
    #[test]
    fn a_leaf_is_a_strip_that_keeps_its_number_at_every_tier() {
        let root = Root::new(Species::Stonecrop, [0.; 3], 713);
        let mesh = get_plant_data(&root, Detail::Macro);
        valid(&mesh);
        let uv = mesh.texcoords.as_chunks::<2>().0;
        assert!(mesh.maps.iter().all(|&m| m == PlantTexture::Leaf));
        let [number, shape] = uv[0];
        assert_eq!(shape, 2. * LeafShape::Oval as u8 as f32);
        for (i, uv) in uv[..12].iter().enumerate() {
            assert_eq!(uv[0] - number, (i % 2) as f32);
            assert!((uv[1] - shape - (i / 2) as f32 / 5.).abs() < 1e-6);
        }
        // Its upper side faces up.
        assert!(mesh.normals().as_chunks::<3>().0[..6]
            .iter()
            .all(|n| n[1] > 0.));
        let numbers = |detail| {
            let mesh = get_plant_data(&root, detail);
            let mut all = mesh
                .texcoords
                .iter()
                .step_by(2)
                .map(|u| (u / 2. + 0.25) as u32)
                .collect::<Vec<_>>();
            all.dedup();
            all
        };
        let far = numbers(Detail::Far);
        assert!(far.len() > 2);
        assert_eq!(far, numbers(Detail::Macro)[..far.len()]);
        let moved = Root {
            yaw: root.yaw + 1.7,
            position: [13., 7., -9.],
            slope: [0.37, -0.23],
            height: root.height * 1.5,
            ..root
        };
        let moved = get_plant_data(&moved, Detail::Macro);
        assert_eq!(mesh.texcoords, moved.texcoords);
        assert_eq!(mesh.maps, moved.maps);
        assert_ne!(mesh.positions, moved.positions);
    }

    #[test]
    fn aquatic_pads_ribbons_and_reef_use_their_own_charts() {
        let mut root = Root::new(Species::WhiteWaterLily, [0.; 3], 713);
        root.yaw = 0.;
        let pad = get_plant_data(&root, Detail::Near);
        valid(&pad);
        let p = pad.positions.as_chunks::<3>().0;
        let uv = pad.texcoords.as_chunks::<2>().0;
        // It lies flat on the water, with its notch towards the plant, and is as
        // long as it is wide.
        let shape = 2. * LeafShape::Pad as u8 as f32;
        assert!(uv[..16]
            .iter()
            .all(|uv| (0. ..=1.).contains(&(uv[1] - shape))));
        assert!(p[..16]
            .iter()
            .all(|p| (0. ..0.1 * root.height).contains(&p[1])));
        let far = |i: usize, j: usize| (p[i][0] - p[j][0]).hypot(p[i][2] - p[j][2]);
        assert!((far(0, 3) - far(0, 12)).abs() < 1e-5);
        let from_plant = |i: usize| p[i][0].hypot(p[i][2]);
        assert!(from_plant(0) + from_plant(3) < from_plant(12) + from_plant(15));

        let mut root = Root::new(Species::TurtleGrass, [0.; 3], 713);
        root.water_depth = 0.19;
        let ribbon = get_plant_data(&root, Detail::Near);
        valid(&ribbon);
        let uv = ribbon.texcoords.as_chunks::<2>().0;
        assert!(ribbon.maps.iter().all(|&m| m == PlantTexture::Fern));
        for j in 0..=4 {
            let t = j as f32 / 4.;
            assert_eq!(uv[j * 2], [0., t]);
            assert_eq!(uv[j * 2 + 1], [1., t]);
        }
        assert!(ribbon.wind.as_chunks::<2>().0.iter().any(|w| w[1] < 0.));

        let reef = get_plant_data(&Root::new(Species::BrainCoral, [0.; 3], 713), Detail::Near);
        valid(&reef);
        assert!(reef.maps.iter().all(|&m| m == PlantTexture::Reef));
        let mut combined = pad.clone();
        combined.append(ribbon.clone());
        valid(&combined);
        assert_eq!(&combined.texcoords[..pad.texcoords.len()], &pad.texcoords);
        assert_eq!(
            &combined.texcoords[pad.texcoords.len()..],
            &ribbon.texcoords
        );
        assert_eq!(&combined.maps[pad.maps.len()..], &ribbon.maps);
        assert_eq!(
            combined.indices[pad.indices.len()],
            ribbon.indices[0] + pad.maps.len() as u32
        );
    }

    #[test]
    fn floating_pondweed_hugs_the_surface_and_shale_stays_on_its_bank() {
        let mut root = Root::new(Species::Pondweed, [1., 0.4, -3.], 713);
        assert!(root.species.info().floating());
        root.height = 0.26;
        let m = get_plant_data(&root, Detail::Near);
        valid(&m);
        let leaves = m
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(m.organs.iter())
            .filter(|(_, organ)| **organ == Organ::Leaf);
        for (p, _) in leaves {
            assert!((p[1] - root.position[1]).abs() < 0.03);
        }
        let mut shale = Root::shale([2., 1., -1.], 0.16, 713).unwrap();
        shale.slope = [0.35, -0.2];
        let m = get_plant_data(&shale, Detail::Mid);
        valid(&m);
        for p in m.positions.as_chunks::<3>().0 {
            let h = p[1] - 1. - 0.35 * (p[0] - 2.) + 0.2 * (p[2] + 1.);
            assert!((-0.019..0.07).contains(&h));
        }
        assert!(m.wind.as_chunks::<2>().0.iter().all(|uv| uv[1] == 0.));
    }
    #[test]
    fn upstream_signed_cell_hash_matches_sample_fixtures() {
        for (seed, x, z, expected) in [
            (713, -1, 2, 1265571969),
            (713, 1, -2, 272117361),
            (0, -200000000, 0, 3688481745),
            (123, 7, 11, 2059314208),
        ] {
            assert_eq!(cell_seed(seed, x, z), expected);
        }
    }
    #[test]
    fn placement_masks_and_aquatic_layers_preserve_root_identity() {
        let config = Placement {
            tile: [-200000000, 57],
            strata: 34,
            ..Placement::default()
        };
        let source = |x: f32, _| {
            Some(SiteSample {
                depth: if x > 2. { 0.37 } else { -0.50 },
                sea: 0.8,
                patch: 0.72,
                ..SiteSample::default()
            })
        };
        let roots = scatter(config, Biome::Auto, source);
        let masked = scatter(config, Biome::Auto, |x, z| {
            if x.abs() < 1. {
                None
            } else {
                source(x, z)
            }
        });
        assert_eq!(
            masked,
            roots
                .iter()
                .copied()
                .filter(|p| p.position[0].abs() >= 1.)
                .collect::<Vec<_>>()
        );
        let aquatics = roots
            .iter()
            .filter(|p| p.water_depth > 0.)
            .collect::<Vec<_>>();
        assert!(!aquatics.is_empty());
        assert!(aquatics.iter().all(|p| p.species.info().aquatic()));
        assert!(aquatics.iter().any(|p| p.species.info().animal));
        for root in aquatics {
            let mesh = get_plant_data(root, Detail::Near);
            if root.species.info().submerged() {
                assert!(mesh
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .all(|p| p[1] <= root.position[1] + root.water_depth + 0.001));
            }
        }
        assert!(roots
            .iter()
            .filter(|p| p.water_depth < 0.)
            .all(|p| !p.species.info().submerged() && !p.species.info().floating()));
    }
    #[test]
    fn cultivated_parcel_rows_are_bounded_grouped_and_keep_the_walking_lane() {
        for profile in BIOMES.iter().filter(|p| {
            !p.rows.is_empty() || matches!(p.id, "medieval" | "albLentils" | "coverCrop")
        }) {
            let parcel = field_rows(profile, 912, 7., 4.5);
            let same = field_rows(profile, 912, 7., 4.5);
            assert_eq!(parcel.rows, same.rows);
            assert_eq!(parcel.roots, same.roots);
            assert!((2..=10).contains(&parcel.rows.len()));
            assert!((8..=144).contains(&parcel.roots.len()));
            assert!(
                parcel.roots.iter().all(|r| {
                    let [along, _, across] = r.position;
                    along.abs() < 3.5
                        && across.abs() < 2.25
                        && parcel.rows.iter().any(|row| (row - across).abs() < 0.075)
                        && profile.members.iter().any(|(s, _)| *s == r.species)
                }),
                "{}",
                profile.id
            );
            if parcel.rows.len() >= 4 {
                let lane = parcel
                    .rows
                    .windows(2)
                    .map(|p| p[1] - p[0])
                    .fold(0_f32, f32::max);
                let smallest = parcel
                    .rows
                    .windows(2)
                    .map(|p| p[1] - p[0])
                    .fold(f32::INFINITY, f32::min);
                assert!(lane >= smallest + 0.73);
            }
        }
    }

    #[test]
    fn named_biomes_and_beds_have_real_catalog_members() {
        for id in habitats() {
            let b = habitat(id).unwrap();
            let Biome::Preset(profile) = b else {
                panic!("preset");
            };
            assert!(!profile.members.is_empty());
            if !profile.rows.is_empty() {
                let plan = bed_plan(id, 713, None, 1.).unwrap();
                assert!(!plan.is_empty());
                assert!(plan
                    .iter()
                    .all(|p| profile.rows.iter().any(|r| r.contains(&p.species))));
                assert_eq!(plan, bed_plan(id, 713, None, 1.).unwrap());
            }
            let roots = scatter(Placement::default(), b, |_, _| {
                Some(SiteSample {
                    depth: if profile.water { 0.7 } else { -0.5 },
                    patch: 0.90,
                    ..SiteSample::default()
                })
            });
            assert!(!roots.is_empty(), "{id}");
            assert!(
                roots
                    .iter()
                    .all(|p| profile.members.iter().any(|(s, _)| s == &p.species)),
                "{id}"
            );
        }
    }
    #[test]
    fn harvesting_and_seasons_change_organs_without_moving_crowns() {
        let root = Root::new(Species::Tomato, [1., 2., 3.], 713);
        let mut picked = root;
        picked.pick(1.);
        assert_eq!(picked.position, root.position);
        let before = get_plant_data(&root, Detail::Near);
        let after = get_plant_data(&picked, Detail::Near);
        assert!(before.organs.contains(&Organ::Fruit));
        assert!(!after.organs.contains(&Organ::Fruit));
        assert!(after.organs.contains(&Organ::Leaf));
        picked.state.regrow(0.8);
        assert!(get_plant_data(&picked, Detail::Near)
            .organs
            .contains(&Organ::Fruit));
        let mut carrot = Root::new(Species::Carrot, [0.; 3], 713);
        carrot.state.underground = true;
        assert!(get_plant_data(&carrot, Detail::Near)
            .organs
            .contains(&Organ::Root));
        carrot.pick(1.);
        assert_eq!(get_plant_data(&carrot, Detail::Near).triangle_count(), 0);
        let mut meadow = Root::new(Species::Meadow, [0.; 3], 713);
        let tall = get_plant_data(&meadow, Detail::Mid);
        meadow.state.mow(0.07);
        let short = get_plant_data(&meadow, Detail::Mid);
        let top = |m: &Mesh| {
            m.positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[1])
                .fold(0., f32::max)
        };
        assert!(top(&short) < top(&tall) / 2.);
        meadow.state.regrow(1.);
        assert_eq!(
            tall.positions,
            get_plant_data(&meadow, Detail::Mid).positions
        );
        let mut spring = Root::new(Species::GrapeHyacinth, [0.; 3], 713);
        spring.state.season = Season::Summer;
        assert_eq!(get_plant_data(&spring, Detail::Mid).triangle_count(), 0);
        for (species, stays) in [(Species::Nettle, false), (Species::HartsTongue, true)] {
            let mut herb = Root::new(species, [0.; 3], 713);
            herb.state.season = Season::Winter;
            let leaves = get_plant_data(&herb, Detail::Mid).triangle_count();
            assert_eq!(leaves > 0, stays);
        }
    }
    #[test]
    fn mature_fig_holds_real_produce_and_cold_water_kelp_stays_submerged() {
        let mut root = Root::new(Species::Fig, [1., 2., 3.], 713);
        root.height = 3.4;
        let ripe = get_plant_data(&root, Detail::Near);
        valid(&ripe);
        assert!(ripe.organs.contains(&Organ::Fruit));
        assert!(ripe.triangle_count() < 10_000);
        let vertices = ripe.positions.as_chunks::<3>().0;
        let stems: Vec<_> = vertices
            .iter()
            .zip(&ripe.organs)
            .enumerate()
            .filter(|(_, (_, organ))| **organ == Organ::Stem)
            .collect();
        let mut attached = 0;
        let mut leaf_range = [f32::INFINITY, f32::NEG_INFINITY];
        for (i, ((&point, organ), uv)) in vertices
            .iter()
            .zip(&ripe.organs)
            .zip(ripe.texcoords.as_chunks::<2>().0)
            .enumerate()
        {
            if *organ != Organ::Leaf {
                continue;
            }
            leaf_range[0] = leaf_range[0].min(point[1]);
            leaf_range[1] = leaf_range[1].max(point[1]);
            // The foot of its midrib.
            if uv.map(|v| v % 2.) != [0.5, 0.] {
                continue;
            }
            // The leaf starts at its own petiole, and their sway chart
            // shares the same physical tip instead of separating in a gust.
            assert!(stems.iter().any(|(j, (p, _))| {
                let distance = (point[0] - p[0])
                    .hypot(point[2] - p[2])
                    .hypot(point[1] - p[1]);
                distance < 0.023 && (ripe.wind[2 * i + 1] - ripe.wind[2 * j + 1]).abs() < 0.012
            }));
            attached += 1;
        }
        assert!(attached > 140);
        assert!(leaf_range[1] - leaf_range[0] > 0.45);
        root.pick(1.);
        let picked = get_plant_data(&root, Detail::Near);
        assert!(!picked.organs.contains(&Organ::Fruit));
        assert!(picked.organs.contains(&Organ::Leaf));
        let before = picked.positions.clone();
        let seed = root.seed;
        root.state.recover(0.25, 0.85);
        assert_eq!(root.seed, seed);
        assert_ne!(get_plant_data(&root, Detail::Near).positions, before);
        let underwater = kelp_mesh([0., -2.4, 0.], 2., 1.9, 713, Detail::Near);
        valid(&underwater);
        assert!(underwater
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| p[1] < -0.5));
        assert!(underwater.wind.as_chunks::<2>().0.iter().any(|w| w[1] < 0.));
    }
    #[test]
    fn all_surface_forms_produce_mesh_and_colony_grows_across_welded_seam() {
        for (i, s) in SURFACES.iter().enumerate() {
            let root = Root::surface_cover(i as u8, [0.; 3], 0.3, 713).unwrap();
            let near = get_plant_data(&root, Detail::Near);
            valid(&near);
            assert!(near.triangle_count() > 0, "{}", s.id);
        }
        let p = |x, z| SurfacePoint {
            position: [x, 0., z],
            normal: [0., 1., 0.],
        };
        let mut c = Colony::from_mesh(
            &[
                p(0., 0.),
                p(1., 0.),
                p(1., 1.),
                p(1., 0.),
                p(1., 1.),
                p(2., 1.),
            ],
            &[0, 1, 2, 3, 4, 5],
        );
        assert_eq!(c.points.len(), 4);
        c.edit(
            [0., 0., 0.],
            0.45,
            ColonyEdit::Paint {
                species: 1,
                amount: 0.8,
            },
        );
        for _ in 0..12 {
            c.advance(0.5, 0.8);
        }
        assert!(c.cells[3].cover > 0.05);
        let mesh = c.mesh(Detail::Near, 713);
        valid(&mesh);
        c.edit([2., 0., 1.], 0.5, ColonyEdit::Scrape(1.));
        assert_eq!(c.cells[3].cover, 0.);
    }
    #[test]
    fn guided_climbers_and_formal_hedges_respect_supports() {
        let path = SupportPath {
            points: vec![
                [0., 0., 0.],
                [0., 1., 0.],
                [1., 2., 0.],
                [2., 1., 0.],
                [2., 0., 0.],
            ],
        };
        let roots = train_climber(Species::ClimbingRose, &path, 713, 1., |p| p[1] > 1.7);
        assert!(!roots.is_empty());
        assert!(roots.iter().all(|p| p.position[1] <= 1.7));
        let mesh = climber_mesh(Species::Ivy, &path, 713, 0.8, Detail::Mid, |_| false);
        valid(&mesh);
        assert!(mesh.triangle_count() > 0);
        let ivy = train_climber(Species::Ivy, &path, 713, 0.8, |_| false);
        let cordon = (ivy.len() - 1) * 4;
        assert_eq!(
            trained_climber_mesh(&ivy, Detail::Far, cordon - 1),
            Mesh::default()
        );
        let wood = trained_climber_mesh(&ivy, Detail::Far, cordon);
        assert_eq!(wood.triangle_count(), cordon);
        for detail in [Detail::Far, Detail::Stand] {
            let patch = trained_climber_mesh(&ivy, detail, cordon + 700);
            valid(&patch);
            assert!((cordon + 1..=cordon + 700).contains(&patch.triangle_count()));
            assert!(patch.positions.starts_with(&wood.positions));
            assert_eq!(patch, trained_climber_mesh(&ivy, detail, cordon + 700));
        }
        let plan = hop_plan(4., 2, 2.4, 3.5, 713);
        assert!(plan.supports.len() > 4 && plan.roots.len() > 4);
        let vine = vine_plan(4., 1, 2.1, 713, true);
        assert!(
            vine.roots.iter().any(|p| p.position[2] > 0.)
                && vine.roots.iter().any(|p| p.position[2] < 0.)
        );
        let hedge_path = SupportPath {
            points: vec![[0., 0., 0.], [1., 0., 0.]],
        };
        let cone = hedge_mesh(
            Species::YewHedge,
            &hedge_path,
            1.,
            0.5,
            HedgeShape::Cone,
            713,
            Detail::Far,
        );
        let boxy = hedge_mesh(
            Species::YewHedge,
            &hedge_path,
            1.,
            0.5,
            HedgeShape::Box,
            713,
            Detail::Far,
        );
        valid(&cone);
        assert_ne!(cone.positions, boxy.positions);
        // It is closed but for its foot: every edge above that has two sides.
        let mut edges = std::collections::HashMap::new();
        for [a, b, c] in boxy.indices.as_chunks::<3>().0 {
            for [a, b] in [[a, b], [b, c], [c, a]] {
                *edges.entry([a.min(b), a.max(b)]).or_insert(0) += 1;
            }
        }
        let foot = |i: &u32| boxy.positions[*i as usize * 3 + 1] < 1e-6;
        assert!(edges
            .iter()
            .all(|([a, b], &n)| n == if foot(a) && foot(b) { 1 } else { 2 }));
    }
    #[test]
    fn contact_controller_preserves_actor_identity_and_clears_teleports() {
        let a = Actor {
            id: 1,
            position: [0.; 3],
            radius: 0.3,
            height: 1.7,
            up: [0., 1., 0.],
            teleport: false,
        };
        let b = Actor {
            id: 2,
            position: [2., 0., 0.],
            ..a
        };
        let mut controller = ContactController::default();
        controller.advance(0., &[b, a]).unwrap();
        assert_eq!(controller.contacts()[0].actor.id, 1);
        controller
            .advance(
                0.04,
                &[
                    Actor {
                        position: [0.25, 0., 0.],
                        ..a
                    },
                    b,
                ],
            )
            .unwrap();
        assert!(controller.contacts()[0].trail[0] >= 0.25);
        let before = controller.contacts().to_vec();
        assert!(controller.advance(0.04, &[a, a]).is_err());
        assert_eq!(controller.contacts(), before);
        controller
            .advance(
                0.04,
                &[Actor {
                    position: [10., 0., 0.],
                    teleport: true,
                    ..a
                }],
            )
            .unwrap();
        assert_eq!(controller.contacts()[0].trail, [0.; 3]);
        assert!(controller.contacts()[0].influence([10., 0., 0.]) > 0.9);
    }
    #[test]
    fn cultivation_and_material_map_channel_fixtures() {
        for (code, texture) in [
            PlantTexture::Leaf,
            PlantTexture::Tissue,
            PlantTexture::Pad,
            PlantTexture::Reef,
            PlantTexture::Surface,
            PlantTexture::Stem,
            PlantTexture::Fruit,
            PlantTexture::Fern,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(texture as usize, code);
        }
        let field = FieldPattern::preset("tramlines", 713).unwrap();
        assert!(field.sample(0.86, 0.).wheel > 0.98);
        assert!(field.sample(0.86, 0.).density < field.sample(2., 0.).density);
        let mask = ObstacleMask {
            obstacles: vec![Obstacle {
                x: 0.,
                z: 0.,
                radius: 1.,
            }],
            clearance: 0.1,
            reach: 1.,
        };
        assert_eq!(mask.sample(0.9, 0.), (0., 0.));
        assert!(mask.sample(1.4, 0.).1 < 1.);
        for name in [
            "surface",
            "climber",
            "boxHedge",
            "yewHedge",
            "produce",
            "rootSkin",
            "gardenLeaf",
            "strap",
            "palmate",
            "pad",
            "reefSkin",
            "tissue",
            "vine",
        ] {
            let map = get_plant_map(name, 32, 713).unwrap();
            assert_eq!(map.rgba.len(), 32 * 32 * 4);
            assert_eq!(map, get_plant_map(name, 32, 713).unwrap());
            assert_ne!(map.rgba, get_plant_map(name, 32, 714).unwrap().rgba);
        }
    }
}
