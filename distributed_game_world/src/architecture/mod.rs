//! Reusable seeded temple architecture and faceted scene objects.
//! The geometry has vertex colours and local metre coordinates. Geometry
//! callers own collision footprints and choose where each recipe is placed.
use std::f32::consts::TAU;

mod deck;
pub mod foundry;
pub mod geology;
mod objects;
pub mod old_growth;
mod rock;
mod structures;
pub use crate::settlement::{
    plan, plan_settlement, ObjectKind, ObjectSite, Recipe, Region, SiteSurvey,
};
pub use deck::PavedDeck;
pub use objects::outcrop;
pub use rock::rock_cut;
pub use structures::{gateway, portal_ring, BuildingStyle, RoofForm};

impl Recipe {
    /// Emit a single asset in local coordinates. Hearths are returned as
    /// sockets in the mesh; flames and lighting belong to the renderer.
    pub fn emit(self, mesh: &mut Mesh, origin: Point, radius: f32, region: Region, seed: u32) {
        self.emit_facing(mesh, origin, radius, region, seed, None);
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
            Self::Boulder => geology::boulder(mesh, origin, radius, palette.rock, seed),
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
        mesh.placements.push(Placement {
            vertices: start..mesh.positions.len() / 3,
            center: [origin[0], origin[2]],
            radius,
            elevation: origin[1],
            crown,
        });
    }
}

pub type Point = [f32; 3];
pub type Color = [f32; 3];

pub const GOLD: Color = [0.93, 0.58, 0.19];
pub const BRONZE: Color = [0.38, 0.23, 0.075];
pub const TEAL: Color = [0.13, 0.68, 0.58];
pub const DEEP_TEAL: Color = [0.07, 0.29, 0.26];
const BARK: Color = [0.42, 0.25, 0.14];

pub fn tint(color: Color, amount: f32) -> Color {
    color.map(|v| (v * amount).min(1.))
}

pub fn blend(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t)
}

pub fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn scaled(a: Point, s: f32) -> Point {
    a.map(|v| v * s)
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: Point) -> Point {
    scaled(a, 1. / a.iter().map(|v| v * v).sum::<f32>().sqrt())
}

pub struct Random(u32);

impl Random {
    /// Stable generator for a single asset.
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }
    pub fn sample(&mut self) -> f32 {
        self.0 = crate::variation(self.0.wrapping_add(0x9e37_79b9));
        (self.0 >> 8) as f32 / 16_777_216.
    }

    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + self.sample() * (max - min)
    }
}

pub struct Palette {
    pub stone: Color,
    pub rock: Color,
    pub leaves: Color,
    pub moss: Color,
}

impl Palette {
    pub fn for_region(region: Region) -> Self {
        let (stone, rock, leaves, moss) = match region {
            Region::Highlands => (
                [0.67, 0.70, 0.67],
                [0.43, 0.47, 0.47],
                [0.33, 0.69, 0.43],
                [0.45, 0.61, 0.25],
            ),
            Region::Steppe => (
                [0.86, 0.70, 0.47],
                [0.64, 0.50, 0.36],
                [0.49, 0.72, 0.26],
                [0.55, 0.63, 0.24],
            ),
            Region::Forest => (
                [0.70, 0.68, 0.48],
                [0.46, 0.49, 0.40],
                [0.29, 0.76, 0.36],
                [0.37, 0.65, 0.20],
            ),
            Region::Meadow => (
                [0.83, 0.72, 0.54],
                [0.54, 0.53, 0.43],
                [0.39, 0.82, 0.29],
                [0.48, 0.75, 0.22],
            ),
        };
        Self {
            stone,
            rock,
            leaves,
            moss,
        }
    }
}

/// Base of a luminous volume and its usable aperture, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireBowl {
    pub origin: Point,
    pub radius: f32,
}

/// Leaf retention through a winter. This is determined when the tree is
/// generated, including mixed stands in a single forest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crown {
    Deciduous,
    Evergreen,
}

/// A complete asset can be faded or highlighted inside a batched mesh.
/// Vertex indices refer to triples, not individual components.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub vertices: std::ops::Range<usize>,
    pub center: [f32; 2],
    pub radius: f32,
    /// Local height of the footing, independent of the room waterline.
    pub elevation: f32,
    pub crown: Option<Crown>,
}

/// Authored surface role, independent of the region's vertex pigments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Surface {
    #[default]
    Masonry = 0,
    Rock = 1,
    Timber = 2,
    /// Region-specific cladding, including glazed architectural inlays.
    Roof = 3,
    Metal = 4,
    Foliage = 5,
    Fabric = 6,
    /// Crystals and small colored glass details.
    Crystal = 7,
    /// Exposed geological cross sections along open trenches.
    Cut = 8,
    /// Walkable flagstones and their mortar bed.
    Paving = 9,
    /// Glazed inlays set into the paving.
    PavingInlay = 10,
}

#[derive(Default)]
pub struct Mesh {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    /// One role for each position triple. All vertices of a face share a role.
    pub materials: Vec<Surface>,
    pub indices: Vec<u32>,
    pub hearths: Vec<FireBowl>,
    pub placements: Vec<Placement>,
    /// Glass vertices of each glazed window, excluding its timberwork.
    /// A renderer can project the whole opening as one view into a room.
    pub windows: Vec<std::ops::Range<usize>>,
}

impl Mesh {
    /// Assign a uniform surface to all vertices emitted by a compound shape.
    pub fn with_surface(&mut self, surface: Surface, emit: impl FnOnce(&mut Self)) {
        let start = self.materials.len();
        emit(self);
        self.materials[start..].fill(surface);
    }

    /// Isolate each face to retain the chiseled edges under per-vertex lighting.
    /// Faces should be convex and counterclockwise as seen from the outside.
    pub fn face(&mut self, points: &[Point], color: Color) {
        self.face_as(points, color, Surface::Masonry);
    }

    pub fn face_as(&mut self, points: &[Point], color: Color, surface: Surface) {
        if points.len() < 3 {
            return;
        }
        let start = (self.positions.len() / 3) as u32;
        for &point in points {
            self.positions.extend(point);
            self.colors.extend(color);
            self.materials.push(surface);
        }
        for i in 1..points.len() as u32 - 1 {
            self.indices.extend([start, start + i, start + i + 1]);
        }
    }

    /// Ring points increase clockwise when viewed from above (+x toward +z).
    /// Side faces are wound outward. Adjacent ring radii make bevels and trim.
    pub fn join(&mut self, lower: &[Point], upper: &[Point], color: Color) {
        self.join_as(lower, upper, color, Surface::Masonry);
    }

    pub fn join_as(&mut self, lower: &[Point], upper: &[Point], color: Color, surface: Surface) {
        assert_eq!(lower.len(), upper.len(), "loft rings must match");
        for i in 0..lower.len() {
            let j = (i + 1) % lower.len();
            self.face_as(&[lower[i], upper[i], upper[j], lower[j]], color, surface);
        }
    }

    pub fn top(&mut self, ring: &[Point], color: Color) {
        self.top_as(ring, color, Surface::Masonry);
    }

    pub fn top_as(&mut self, ring: &[Point], color: Color, surface: Surface) {
        let points: Vec<_> = ring.iter().rev().copied().collect();
        self.face_as(&points, color, surface);
    }

    /// Axially symmetric masonry, including fluted shafts with alternating radii.
    pub fn lathe(
        &mut self,
        origin: Point,
        profile: &[(f32, f32, Color)],
        sides: usize,
        angle: f32,
        flute: f32,
    ) {
        self.lathe_as(origin, profile, sides, angle, flute, Surface::Masonry);
    }

    pub fn lathe_as(
        &mut self,
        origin: Point,
        profile: &[(f32, f32, Color)],
        sides: usize,
        angle: f32,
        flute: f32,
        surface: Surface,
    ) {
        self.lathe_profile(
            origin,
            profile.iter().map(|&(y, r, c)| (y, r, c, surface)),
            sides,
            angle,
            flute,
        );
    }

    /// Each profile entry describes the pigment and role of the join from the
    /// previous ring. The final entry also defines the top cap.
    pub fn lathe_tagged(
        &mut self,
        origin: Point,
        profile: &[(f32, f32, Color, Surface)],
        sides: usize,
        angle: f32,
        flute: f32,
    ) {
        self.lathe_profile(origin, profile.iter().copied(), sides, angle, flute);
    }

    fn lathe_profile(
        &mut self,
        origin: Point,
        profile: impl Iterator<Item = (f32, f32, Color, Surface)>,
        sides: usize,
        angle: f32,
        flute: f32,
    ) {
        if sides < 3 {
            return;
        }
        let mut lower = Vec::new();
        let mut cap = None;
        for (height, radius, color, surface) in profile {
            let upper: Vec<_> = (0..sides)
                .map(|i| {
                    let (s, c) = (angle + TAU * i as f32 / sides as f32).sin_cos();
                    let r = radius * if i % 2 == 0 { 1. } else { 1. - flute };
                    add(origin, [r * c, height, r * s])
                })
                .collect();
            if !lower.is_empty() {
                self.join_as(&lower, &upper, color, surface);
            }
            lower = upper;
            cap = Some((color, surface));
        }
        if let Some((color, surface)) = cap {
            self.top_as(&lower, tint(color, 1.13), surface);
        }
    }

    /// A tapered limb, straight between two branch joints. It is oriented
    /// independently of the trunk axis to expose the angled bark facets.
    pub fn limb(&mut self, a: Point, b: Point, radii: [f32; 2], color: Color, sides: usize) {
        self.limb_as(a, b, radii, color, sides, Surface::Masonry);
    }

    pub fn limb_as(
        &mut self,
        a: Point,
        b: Point,
        radii: [f32; 2],
        color: Color,
        sides: usize,
        surface: Surface,
    ) {
        if a == b || sides < 3 {
            return;
        }
        let direction = unit(add(b, scaled(a, -1.)));
        let reference = if direction[1].abs() > 0.9 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        };
        let u = unit(cross(direction, reference));
        let v = cross(u, direction);
        let ring = |origin, radius| {
            (0..sides)
                .map(|i| {
                    let (s, c) = (TAU * i as f32 / sides as f32).sin_cos();
                    add(origin, scaled(add(scaled(u, c), scaled(v, s)), radius))
                })
                .collect::<Vec<_>>()
        };
        let lower = ring(a, radii[0]);
        let upper = ring(b, radii[1]);
        for i in 0..sides {
            let j = (i + 1) % sides;
            let tone = tint(color, 0.80 + 0.29 * (i % 3) as f32 / 2.);
            self.face_as(&[lower[i], upper[i], upper[j], lower[j]], tone, surface);
        }
        self.top_as(&upper, tint(color, 1.16), surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(mesh: &Mesh) {
        assert!(!mesh.positions.is_empty());
        assert_eq!(mesh.positions.len(), mesh.colors.len());
        assert_eq!(mesh.positions.len() / 3, mesh.materials.len());
        assert_eq!(mesh.positions.len() % 3, 0);
        assert_eq!(mesh.indices.len() % 3, 0);
        assert!(mesh
            .indices
            .iter()
            .all(|&i| (i as usize) < mesh.positions.len() / 3));
        assert!(mesh.positions.iter().all(|p| p.is_finite()));
        assert!(mesh.colors.iter().all(|p| (0.0..=1.0).contains(p)));
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            assert_eq!(mesh.materials[a as usize], mesh.materials[b as usize]);
            assert_eq!(mesh.materials[a as usize], mesh.materials[c as usize]);
        }
        assert!(mesh.indices.len() < 21_000);
    }

    #[test]
    fn alpine_foliage_clears_head_height_and_tapers_to_the_leader() {
        for seed in 0..64 {
            let mut mesh = Mesh::default();
            Recipe::Tree.emit(&mut mesh, [0.; 3], 1., Region::Highlands, seed);
            validate(&mesh);
            let positions = mesh.positions.as_chunks::<3>().0;
            let leader = positions
                .iter()
                .zip(&mesh.materials)
                .filter(|(_, role)| **role == Surface::Timber)
                .map(|(p, _)| p[1])
                .fold(0., f32::max);
            let mut extent = [0_f32; 3];
            let mut sectors = 0_u8;
            for (&[x, y, z], role) in positions.iter().zip(&mesh.materials) {
                if *role != Surface::Foliage {
                    continue;
                }
                assert!(y >= 2., "low branch on tree {seed}");
                let distance = x.hypot(z);
                let tier = if y < leader * 0.65 {
                    0
                } else if y < leader * 0.90 {
                    1
                } else {
                    2
                };
                extent[tier] = extent[tier].max(distance);
                if tier == 0 && distance > 1. {
                    let angle = z.atan2(x).rem_euclid(TAU);
                    sectors |= 1 << ((angle * 8. / TAU) as u8 % 8);
                }
            }
            assert_eq!(sectors, u8::MAX, "bare side on tree {seed}");
            assert!(
                extent[0] > extent[1] && extent[1] > extent[2] && extent[2] > 0.,
                "tree {seed} has a broken crown {extent:?}"
            );
        }
    }

    #[test]
    fn every_recipe_is_seeded_finite_and_has_a_bounded_foundation() {
        let recipes = [
            Recipe::Column,
            Recipe::Boulder,
            Recipe::Tree,
            Recipe::Crystal,
            Recipe::Altar,
            Recipe::Pagoda,
            Recipe::Watchtower,
            Recipe::Sunspire,
            Recipe::Pavilion,
            Recipe::RuinedArch,
            Recipe::House,
            Recipe::Market,
            Recipe::Colonnade,
            Recipe::Guildhall,
        ];
        for region in [
            Region::Highlands,
            Region::Steppe,
            Region::Forest,
            Region::Meadow,
        ] {
            for recipe in recipes {
                let emit = || {
                    let mut mesh = Mesh::default();
                    recipe.emit(&mut mesh, [0., 0., 0.], 1.4, region, 81);
                    mesh
                };
                let mesh = emit();
                validate(&mesh);
                let repeated = emit();
                assert_eq!(mesh.positions, repeated.positions);
                assert_eq!(mesh.colors, repeated.colors);
                assert_eq!(mesh.materials, repeated.materials);
                assert_eq!(mesh.indices, repeated.indices);
                assert_eq!(mesh.hearths, repeated.hearths);
                assert_eq!(mesh.hearths.len(), usize::from(recipe == Recipe::Altar));
                for &[x, y, z] in mesh.positions.as_chunks::<3>().0 {
                    if y < 0.5 {
                        assert!(x.hypot(z) <= 1.47, "{recipe:?}: {x}, {y}, {z}");
                    }
                }
            }
        }
    }

    #[test]
    fn civil_facades_fit_collision_circles_even_with_authored_styles() {
        for radius in [0.65, 0.78, 1.4, 3.5] {
            for roof in [
                RoofForm::Gabled,
                RoofForm::Hipped,
                RoofForm::Terraced,
                RoofForm::Dome,
                RoofForm::Spire,
            ] {
                let style = BuildingStyle {
                    height: 9.,
                    storeys: 4,
                    frontage: 2.4,
                    window_bays: 6,
                    roof,
                    roof_rise: 0.50,
                    columns: 6,
                    wall: [f32::NAN, 0.6, 0.4],
                    roof_color: [0.1, 0.2, 0.5],
                    trim: [0.18, 0.08, 0.05],
                    window_color: [0.98, 0.60, 0.21],
                };
                let mut mesh = Mesh::default();
                style.emit(&mut mesh, [0.; 3], radius, 1.2, 71);
                validate(&mesh);
                assert!(mesh.materials.contains(&Surface::Crystal));
                assert_eq!(mesh.placements.len(), 1);
                for &[x, y, z] in mesh.positions.as_chunks::<3>().0 {
                    if y <= 2.4 {
                        assert!(
                            x.hypot(z) <= radius + 1e-5,
                            "authored low geometry exceeds {radius}: {x}, {y}, {z}"
                        );
                    }
                }
            }
            for recipe in [
                Recipe::House,
                Recipe::Market,
                Recipe::Colonnade,
                Recipe::Guildhall,
            ] {
                for region in [
                    Region::Highlands,
                    Region::Steppe,
                    Region::Forest,
                    Region::Meadow,
                ] {
                    let mut mesh = Mesh::default();
                    recipe.emit(&mut mesh, [0.; 3], radius, region, 11);
                    for &[x, y, z] in mesh.positions.as_chunks::<3>().0 {
                        if y <= 2.4 {
                            assert!(
                                x.hypot(z) <= radius + 1e-5,
                                "{recipe:?} exceeds {radius}: {x}, {y}, {z}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn ordinary_dwelling_frontages_and_market_stands_have_human_scale() {
        for (radius, min_width) in [(2.25, 2.90), (3.20, 4.15)] {
            let mut house = Mesh::default();
            Recipe::House.emit_facing(&mut house, [0.; 3], radius, Region::Meadow, 73, Some(0.));
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for &[x, y, _] in house.positions.as_chunks::<3>().0 {
                if (y - 2.4).abs() < 0.01 {
                    lo = lo.min(x);
                    hi = hi.max(x);
                }
            }
            assert!(hi - lo >= min_width, "facade: {} m", hi - lo);
        }
        let mut stall = Mesh::default();
        Recipe::Market.emit(&mut stall, [0.; 3], 1.2, Region::Meadow, 73);
        validate(&stall);
        assert!(stall.materials.contains(&Surface::Fabric));
        assert!(stall.materials.contains(&Surface::Timber));
        assert!(!stall.materials.contains(&Surface::Crystal));
    }

    #[test]
    fn representative_assets_distinguish_authored_surface_roles() {
        use Surface::*;
        for (recipe, expected) in [
            (Recipe::Column, &[Masonry, Roof, Metal, Foliage][..]),
            (Recipe::Boulder, &[Rock]),
            (Recipe::Tree, &[Timber, Foliage]),
            (Recipe::Crystal, &[Masonry, Metal, Crystal]),
            (Recipe::Altar, &[Masonry, Timber, Roof, Metal, Rock]),
            (
                Recipe::Pagoda,
                &[Masonry, Timber, Roof, Metal, Foliage, Fabric, Crystal],
            ),
            (
                Recipe::RuinedArch,
                &[Masonry, Timber, Roof, Metal, Foliage, Fabric],
            ),
        ] {
            let mut mesh = Mesh::default();
            recipe.emit(&mut mesh, [0., 0., 0.], 1.4, Region::Forest, 81);
            validate(&mesh);
            for role in expected {
                assert!(mesh.materials.contains(role), "{recipe:?}: {role:?}");
            }
            assert!(
                mesh.materials.iter().all(|role| expected.contains(role)),
                "{recipe:?}"
            );
        }
    }

    #[test]
    fn deck_roles_cover_the_walkable_stone_and_ornamental_bands() {
        let deck = PavedDeck {
            origin: [0., 0.],
            length: 2.,
            width: 1.25,
            direction: 0,
            bottom: -2.5,
            low: 0.,
            high: 0.,
        };
        let emit = || {
            let mut mesh = Mesh::default();
            deck.pave(
                &mut mesh,
                Palette::for_region(Region::Meadow).stone,
                &mut Random::new(7),
            );
            mesh
        };
        let mesh = emit();
        validate(&mesh);
        assert_eq!(mesh.materials, emit().materials);
        for surface in [Surface::Masonry, Surface::Metal, Surface::Roof] {
            assert!(mesh.materials.contains(&surface));
        }
    }

    #[test]
    fn skyline_recipes_have_distinct_silhouettes() {
        let peak = |recipe: Recipe, region| {
            let mut mesh = Mesh::default();
            recipe.emit(&mut mesh, [0., 0., 0.], 1.6, region, 9);
            mesh.positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[1])
                .fold(0., f32::max)
        };
        assert!(peak(Recipe::Pagoda, Region::Forest) > 5.9);
        assert!(peak(Recipe::Watchtower, Region::Highlands) > 5.6);
        assert!(peak(Recipe::Sunspire, Region::Steppe) > 4.9);
        assert!(peak(Recipe::Pavilion, Region::Meadow) < 4.2);
        assert!(peak(Recipe::Tree, Region::Highlands) > peak(Recipe::Tree, Region::Steppe));
    }

    #[test]
    fn gateway_never_closes_its_clear_span() {
        let mut mesh = Mesh::default();
        gateway(&mut mesh, [0., 0., 0.], 0., 2.5, 0.4, Region::Meadow);
        validate(&mesh);
        assert!(mesh.materials.contains(&Surface::Metal));
        assert!(mesh.materials.contains(&Surface::Masonry));
        for &[x, y, z] in mesh.positions.as_chunks::<3>().0 {
            assert!(z.abs() <= 0.203);
            assert!(x.abs() >= 2.5 - 1e-5 || y >= 3.9 - 1e-5);
        }
    }
}
