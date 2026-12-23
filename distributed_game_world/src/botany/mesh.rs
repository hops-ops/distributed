//! Native procedural geometry. Leaves use folded ribbons, fans and pinnae;
//! blossoms attach to shared stems; reef bodies use capped radial sections.
use super::{
    mix, pigment, ramp, shade, unit, Detail, Harvest, Recipe, Rgb, Root, Season, Species,
    SpeciesInfo, Strand, Vec3,
};
use std::f32::consts::TAU;

mod marine;
mod organs;
pub use marine::reef_crust;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Organ {
    Stem,
    Leaf,
    Head,
    Flower,
    Fruit,
    Awn,
    Husk,
    Kernel,
    Cob,
    UpperLeaf,
    Root,
    Tuber,
    Tissue,
}

/// Material map selected per vertex. Every face uses one map; its numeric value
/// is stable for renderer-side texture arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PlantTexture {
    Leaf = 0,
    Tissue = 1,
    Pad = 2,
    Reef = 3,
    Surface = 4,
    Stem = 5,
    Fruit = 6,
    Fern = 7,
}

/// Double-sided triangle geometry, with world-local metre positions. The
/// two wind attributes hold a phase and metre compliance; negative compliance
/// indicates underwater motion. Organ tags identify harvestable components.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub wind: Vec<f32>,
    pub indices: Vec<u32>,
    pub organs: Vec<Organ>,
    /// Local organ UV pairs in the unit square, independent of root placement.
    pub texcoords: Vec<f32>,
    pub maps: Vec<PlantTexture>,
    /// Original and UV-split vertex indices whose face normals are combined.
    /// Every split points directly to its original, never another copy.
    pub seams: Vec<[u32; 2]>,
}
impl Mesh {
    pub(crate) fn point(
        &mut self,
        p: Vec3,
        c: Rgb,
        phase: f32,
        flex: f32,
        organ: Organ,
        material: (PlantTexture, [f32; 2]),
    ) -> u32 {
        let index = (self.positions.len() / 3) as u32;
        self.positions.extend(p);
        self.colors.extend(c);
        self.wind.extend([phase, flex]);
        self.organs.push(organ);
        self.maps.push(material.0);
        self.texcoords.extend(material.1.map(|v| v.clamp(0., 1.)));
        index
    }
    // Keep boundary positions, pigment and wind attributes identical even
    // if the texture chart needs separate vertices at the same point.
    fn uv_copy(&mut self, original: u32, uv: [f32; 2]) -> u32 {
        let i = original as usize;
        let [phase, flex] = self.wind.as_chunks::<2>().0[i];
        let copy = self.point(
            self.positions.as_chunks::<3>().0[i],
            self.colors.as_chunks::<3>().0[i],
            phase,
            flex,
            self.organs[i],
            (self.maps[i], uv),
        );
        self.seams.push([original, copy]);
        copy
    }
    // Each cap triangle's pole has the midpoint U of its two ring
    // vertices. This keeps even the last wedge inside one texture sector.
    fn pole(&mut self, original: u32, sector: u32, sides: u32) -> u32 {
        if sector == 0 {
            original
        } else {
            self.uv_copy(
                original,
                [
                    (sector as f32 + 0.5) / sides as f32,
                    self.texcoords[original as usize * 2 + 1],
                ],
            )
        }
    }
    pub(crate) fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }
    pub(crate) fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }
    pub fn append(&mut self, other: Mesh) {
        let start = (self.positions.len() / 3) as u32;
        self.positions.extend(other.positions);
        self.colors.extend(other.colors);
        self.wind.extend(other.wind);
        self.organs.extend(other.organs);
        self.texcoords.extend(other.texcoords);
        self.maps.extend(other.maps);
        self.seams
            .extend(other.seams.into_iter().map(|[a, b]| [a + start, b + start]));
        self.indices
            .extend(other.indices.into_iter().map(|i| i + start));
    }
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
    pub fn grow(roots: &[Root]) -> Self {
        Self::grow_detail(roots, Detail::Mid)
    }
    pub fn grow_detail(roots: &[Root], detail: Detail) -> Self {
        Self::grow_detail_with_wind(roots, detail, |_, _| {})
    }

    /// Let a host annotate a root's emitted wind chart without changing its
    /// visibility, topology or detail selection.
    pub fn grow_detail_with_wind(
        roots: &[Root],
        detail: Detail,
        mut annotate: impl FnMut(&Root, &mut [f32]),
    ) -> Self {
        let mut mesh = Self::default();
        for root in roots {
            // Use detailed botanical silhouettes selectively across a field.
            // Short secondary clumps fill the ground cheaply and merge into
            // the substrate at the more distant tiers.
            let rank = unit(root.seed ^ 181);
            let fine = unit(root.seed ^ 927);
            let recipe = root.species.info().recipe;
            if root.species == Species::Fig && root.height > 2. {
                let start = mesh.wind.len();
                generate(&mut mesh, root, detail);
                annotate(root, &mut mesh.wind[start..]);
                continue;
            }
            if root.strand.is_some() {
                // The narrow fringe has a fixed small placement budget. Keep
                // larger clumps and driftwood readable across the water.
                if detail >= Detail::Mid || rank > 0.48 {
                    let start = mesh.wind.len();
                    let level = match detail {
                        Detail::Near | Detail::Macro => Detail::Mid,
                        Detail::Mid => Detail::Far,
                        Detail::Far | Detail::Stand => Detail::Stand,
                    };
                    generate(&mut mesh, root, level);
                    annotate(root, &mut mesh.wind[start..]);
                }
                continue;
            }
            let dense = matches!(recipe, Recipe::Grass | Recipe::StrapFern | Recipe::Rosette);
            let ornamental = matches!(
                recipe,
                Recipe::Poppy
                    | Recipe::Daisy
                    | Recipe::Cornflower
                    | Recipe::FivePetal
                    | Recipe::FourPetal
                    | Recipe::Iris
                    | Recipe::Pad
                    | Recipe::Rose
            );
            let costly = matches!(
                recipe,
                Recipe::Fruit
                    | Recipe::Rose
                    | Recipe::Hedge
                    | Recipe::Vine
                    | Recipe::Fern
                    | Recipe::Umbel
                    | Recipe::Spike
            );
            let (visible, level) = if root.undergrowth {
                match detail {
                    Detail::Stand => (rank > 0.97, Detail::Stand),
                    Detail::Far => (rank > 0.94, Detail::Stand),
                    Detail::Mid => (rank > 0.19, Detail::Stand),
                    Detail::Near => (
                        true,
                        if recipe == Recipe::Fern || fine > 0.13 {
                            Detail::Far
                        } else {
                            Detail::Mid
                        },
                    ),
                    Detail::Macro => (true, Detail::Macro),
                }
            } else {
                match detail {
                    Detail::Stand => (rank > 0.72, Detail::Stand),
                    Detail::Far => (rank > if costly { 0.72 } else { 0.49 }, Detail::Stand),
                    Detail::Mid => (
                        rank > if costly { 0.19 } else { 0.12 },
                        if costly {
                            Detail::Stand
                        } else if dense || (ornamental && fine < 0.17) {
                            Detail::Mid
                        } else {
                            Detail::Far
                        },
                    ),
                    Detail::Near => (
                        true,
                        if costly {
                            if fine < 0.05 {
                                Detail::Mid
                            } else if fine < 0.47 {
                                Detail::Far
                            } else {
                                Detail::Stand
                            }
                        } else if matches!(recipe, Recipe::Butterbur | Recipe::Broadleaf)
                            && fine < 0.18
                            || dense && fine < 0.27
                            || ornamental && fine < 0.065
                        {
                            Detail::Near
                        } else if dense || fine < 0.48 {
                            Detail::Mid
                        } else {
                            Detail::Far
                        },
                    ),
                    Detail::Macro => (true, Detail::Macro),
                }
            };
            if visible {
                let start = mesh.wind.len();
                generate(&mut mesh, root, level);
                annotate(root, &mut mesh.wind[start..]);
            }
        }
        mesh
    }
    /// Unit normals derived from the same shared faces as the render mesh.
    pub fn normals(&self) -> Vec<f32> {
        let mut n = vec![[0.; 3]; self.positions.len() / 3];
        let p = |i: u32| {
            self.positions[i as usize * 3..i as usize * 3 + 3]
                .try_into()
                .unwrap()
        };
        for tri in self.indices.as_chunks::<3>().0 {
            let f = cross(sub(p(tri[1]), p(tri[0])), sub(p(tri[2]), p(tri[0])));
            for &i in tri {
                n[i as usize] = add(n[i as usize], f);
            }
        }
        // Accumulate all incident faces on the original before copying the
        // sum onto the split vertices. The chart is thus smooth at its
        // seam and at the caps, with the same normals as the shared mesh.
        for &[original, split] in &self.seams {
            n[original as usize] = add(n[original as usize], n[split as usize]);
        }
        for &[original, split] in &self.seams {
            n[split as usize] = n[original as usize];
        }
        for normal in &mut n {
            *normal = normalize(*normal);
        }
        n.into_flattened()
    }
}
pub fn get_plant_data(root: &Root, detail: Detail) -> Mesh {
    let mut mesh = Mesh::default();
    generate(&mut mesh, root, detail);
    mesh
}

/// Cultivated vines use real metre-scale stems, leaves and produce along
/// their installed support. The guide begins at the surveyed bed crown.
pub fn trellis_crop_mesh(root: &Root, path: &super::SupportPath, detail: Detail) -> Mesh {
    let mut mesh = Mesh::default();
    let mut vine = *root;
    vine.yaw = 0.;
    vine.height = 1.;
    if !vine.visible()
        || !matches!(
            vine.species,
            Species::Bean | Species::Tomato | Species::Cucumber
        )
    {
        return mesh;
    }
    let info = vine.species.info();
    let lift = |color| pigment(color).map(|v| v * 0.26 + v.sqrt() * 0.74);
    let char = vine.state.char.clamp(0., 1.);
    let soot = pigment(0x2c2520);
    let green = mix(lift(info.green), soot, char * 0.84);
    let gold = mix(lift(info.gold), soot, char * 0.84);
    let color = mix(green, gold, ramp(0.70, 1., vine.state.maturity) * 0.32);
    let points = path
        .sample(0.20)
        .into_iter()
        .map(|p| sub(p, vine.position))
        .collect::<Vec<_>>();
    let mut painter = Painter {
        mesh: &mut mesh,
        root: &vine,
        detail,
        h: 1.,
        stretch: 1.,
        leaf: color,
        tip: shade(color, 1.10),
        accent: lift(info.accent),
        phase: vine.position[0] * 0.72 + vine.position[2] * 0.61,
        flexibility: 0.022,
    };
    painter.trained_crop(&points);
    mesh
}

/// Cold-water kelp is a long leathery blade field on flexible stipes. The
/// holdfast sits at the supplied submerged terrain point and every frond
/// stays within the sampled water column. The seeded stand is independent
/// of the 180 terrestrial and marine catalog specimens.
pub fn kelp_mesh(position: Vec3, height: f32, water_depth: f32, seed: u32, detail: Detail) -> Mesh {
    let mut mesh = Mesh::default();
    if !height.is_finite() || !water_depth.is_finite() || water_depth <= 0.1 || height <= 0. {
        return mesh;
    }
    let mut root = Root::new(Species::SeaFeather, position, seed);
    root.height = height.min(water_depth * 0.85);
    root.water_depth = water_depth;
    let color = pigment(0x6a7941).map(f32::sqrt);
    let mut painter = Painter {
        mesh: &mut mesh,
        root: &root,
        detail,
        h: root.height,
        stretch: 1.,
        leaf: color,
        tip: pigment(0xa4a64e).map(f32::sqrt),
        accent: color,
        phase: position[0] * 0.72 + position[2] * 0.61,
        flexibility: 0.20,
    };
    painter.kelp();
    mesh
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: Vec3, b: f32) -> Vec3 {
    a.map(|x| x * b)
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalize(a: Vec3) -> Vec3 {
    let l = (a.iter().map(|v| v * v).sum::<f32>()).sqrt();
    if l > 1e-7 {
        mul(a, l.recip())
    } else {
        [0., 1., 0.]
    }
}
fn ray(angle: f32) -> Vec3 {
    [angle.cos(), 0., angle.sin()]
}
fn radial(center: Vec3, angle: f32, r: f32, y: f32) -> Vec3 {
    add(center, [r * angle.cos(), y, r * angle.sin()])
}

fn disk_uv(angle: f32, fraction: f32) -> [f32; 2] {
    [
        0.5 + 0.5 * fraction * angle.cos(),
        0.5 + 0.5 * fraction * angle.sin(),
    ]
}

fn disk_project(p: Vec3, center: Vec3, radius: f32) -> [f32; 2] {
    [
        0.5 + 0.5 * (p[0] - center[0]) / radius,
        0.5 + 0.5 * (p[2] - center[2]) / radius,
    ]
}

fn curve(a: Vec3, b: Vec3, bow: Vec3, t: f32) -> Vec3 {
    add(add(mul(a, 1. - t), mul(b, t)), mul(bow, 4. * t * (1. - t)))
}

struct Painter<'a> {
    mesh: &'a mut Mesh,
    root: &'a Root,
    detail: Detail,
    h: f32,
    stretch: f32,
    leaf: Rgb,
    tip: Rgb,
    accent: Rgb,
    phase: f32,
    flexibility: f32,
}
impl Painter<'_> {
    fn count(&self, levels: [usize; 5]) -> usize {
        self.detail.pick(levels)
    }
    fn rnd(&self, salt: u32) -> f32 {
        unit(self.root.seed ^ salt.wrapping_mul(0x9e3779b9) ^ ((self.root.variant as u32) << 24))
    }
    fn point(&mut self, p: Vec3, c: Rgb, organ: Organ, uv: [f32; 2]) -> u32 {
        let (s, c_y) = self.root.yaw.sin_cos();
        let x = (p[0] * c_y - p[2] * s) * self.root.height * self.stretch;
        let z = (p[0] * s + p[2] * c_y) * self.root.height * self.stretch;
        let mut y = p[1] * self.h;
        let info = self.root.species.info();
        if info.submerged() && self.root.water_depth > 0. {
            y = y.min(self.root.water_depth * 0.94);
        }
        let pos = add(
            self.root.position,
            [x, y + self.root.slope[0] * x + self.root.slope[1] * z, z],
        );
        let flexible = if info.submerged() || info.floating() {
            -self.flexibility
        } else {
            self.flexibility
        };
        // Orchard leaves and figs share the flex of their supporting twig.
        // The trunk stays grounded and compliance rises gently through the crown.
        let compliance = if self.root.species == Species::Fig && self.root.height > 2. {
            0.045 + 0.39 * ramp(0.35, 0.94, p[1])
        } else {
            1.
        };
        let flex = y.max(0.) * flexible * compliance;
        let map = match organ {
            Organ::Leaf | Organ::UpperLeaf => match info.recipe {
                Recipe::Pad | Recipe::Butterbur => PlantTexture::Pad,
                Recipe::Fern
                | Recipe::StrapFern
                | Recipe::Grass
                | Recipe::Reed
                | Recipe::Straw
                | Recipe::Cattail
                | Recipe::Ribbon
                | Recipe::FeatherAlga => PlantTexture::Fern,
                _ => PlantTexture::Leaf,
            },
            Organ::Stem | Organ::Awn => PlantTexture::Stem,
            Organ::Fruit | Organ::Root | Organ::Tuber | Organ::Cob | Organ::Kernel => {
                PlantTexture::Fruit
            }
            Organ::Tissue if info.animal => PlantTexture::Reef,
            _ => PlantTexture::Tissue,
        };
        self.mesh.point(pos, c, self.phase, flex, organ, (map, uv))
    }
    fn stem(&mut self, a: Vec3, b: Vec3, width: f32, color: Rgb, organ: Organ) {
        let direction = normalize(sub(b, a));
        // Larger aquatic tissues are solid tapered branches at the ordinary
        // viewing tiers. Thin peripheral filaments retain their lighter
        // crossed-ribbon representation in crowded reef stands.
        let solid_tissue = organ == Organ::Tissue && self.root.height > 0.38 && width > 0.022;
        let sides = if solid_tissue {
            self.count([2, 3, 4, 5, 7])
        } else {
            self.count([1, 1, 2, 2, 5])
        };
        let u = normalize(cross(
            direction,
            if direction[1].abs() > 0.8 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            },
        ));
        let v = cross(direction, u);
        for side in 0..sides {
            let (s, c) = (side as f32 * TAU / if sides <= 2 { 4. } else { sides as f32 }).sin_cos();
            if sides == 1 || sides == 2 {
                let offset = mul(add(mul(u, c), mul(v, s)), width);
                let i = self.point(sub(a, offset), shade(color, 0.85), organ, [0., 0.]);
                let j = self.point(add(a, offset), shade(color, 0.89), organ, [1., 0.]);
                let k = self.point(add(b, mul(offset, 0.55)), color, organ, [1., 1.]);
                let l = self.point(
                    sub(b, mul(offset, 0.55)),
                    shade(color, 0.92),
                    organ,
                    [0., 1.],
                );
                self.mesh.quad(i, j, k, l);
            } else {
                // Closed tube sides for the inspectable tiers.
                let (ns, nc) = ((side + 1) as f32 * TAU / sides as f32).sin_cos();
                let offset = mul(add(mul(u, c), mul(v, s)), width);
                let next = mul(add(mul(u, nc), mul(v, ns)), width);
                let u0 = side as f32 / sides as f32;
                let u1 = (side + 1) as f32 / sides as f32;
                let i = self.point(add(a, offset), shade(color, 0.79), organ, [u0, 0.]);
                let j = self.point(add(a, next), shade(color, 0.85), organ, [u1, 0.]);
                let k = self.point(add(b, mul(next, 0.65)), color, organ, [u1, 1.]);
                let l = self.point(
                    add(b, mul(offset, 0.65)),
                    shade(color, 0.91),
                    organ,
                    [u0, 1.],
                );
                self.mesh.quad(i, j, k, l);
                if solid_tissue && self.detail >= Detail::Mid {
                    let cap = self.point(b, shade(color, 1.08), organ, [(u0 + u1) * 0.5, 1.]);
                    self.mesh.tri(k, l, cap);
                }
            }
        }
    }
    /// Benthic branches share a tapered ring at each end, so the coloured
    /// tissue reads as living rounded growth even at the low reef tiers.
    fn coral_limb(&mut self, a: Vec3, b: Vec3, radii: [f32; 2], color: Rgb, terminal: bool) {
        let direction = normalize(sub(b, a));
        let u = normalize(cross(
            direction,
            if direction[1].abs() > 0.8 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            },
        ));
        let v = cross(direction, u);
        let sides = self.count([3, 4, 5, 6, 8]) as u32;
        let start = self.mesh.positions.len() as u32 / 3;
        for (row, center) in [a, b].into_iter().enumerate() {
            let first = self.mesh.positions.len() as u32 / 3;
            for j in 0..sides {
                let t = j as f32 / sides as f32;
                let (s, c) = (t * TAU).sin_cos();
                let position = add(center, mul(add(mul(u, c), mul(v, s)), radii[row]));
                self.point(
                    position,
                    shade(color, 0.91 + 0.12 * c + 0.11 * row as f32),
                    Organ::Tissue,
                    [t, row as f32],
                );
            }
            self.mesh.uv_copy(first, [1., row as f32]);
        }
        let stride = sides + 1;
        for j in 0..sides {
            let i = start + j;
            self.mesh.quad(i, i + 1, i + 1 + stride, i + stride);
        }
        if terminal {
            let tip = add(b, mul(direction, radii[1] * 0.54));
            let at = self.point(tip, shade(color, 1.12), Organ::Tissue, [0.5, 1.]);
            for j in 0..sides {
                self.mesh
                    .tri(start + stride + j, start + stride + j + 1, at);
            }
        }
    }

    /// A shallow, scalloped coral plate with a real rim and under-surface.
    /// Branches connect to this skin, instead of forming transparent fans.
    fn coral_plate(&mut self, center: Vec3, radius: f32, color: Rgb, key: u32) {
        let sides = self.count([6, 10, 12, 16, 22]) as u32;
        let middle = self.point(
            add(center, [0., 0.025, 0.]),
            shade(color, 1.03),
            Organ::Tissue,
            [0.5, 0.5],
        );
        let bottom = self.point(
            add(center, [0., -0.046, 0.]),
            shade(color, 0.69),
            Organ::Tissue,
            [0.5, 0.5],
        );
        let first = self.mesh.positions.len() as u32 / 3;
        for i in 0..sides {
            let a = i as f32 * TAU / sides as f32;
            let wobble = 0.83
                + 0.17 * (a * 5. + self.rnd(key) * TAU).sin().abs()
                + 0.10 * self.rnd(key + i + 11);
            let r = radius * wobble;
            let y = 0.042 * (a * 3. + self.rnd(key + 17) * TAU).sin();
            let p = radial(center, a, r, y);
            let uv = disk_uv(a, 1.);
            self.point(
                p,
                shade(color, 0.92 + 0.19 * self.rnd(key + i + 29)),
                Organ::Tissue,
                uv,
            );
            self.point(
                add(p, [0., -0.038, 0.]),
                shade(color, 0.75),
                Organ::Tissue,
                uv,
            );
        }
        for i in 0..sides {
            let a = first + i * 2;
            let b = first + ((i + 1) % sides) * 2;
            self.mesh.tri(middle, a, b);
            self.mesh.quad(a, a + 1, b + 1, b);
            if self.detail > Detail::Stand {
                self.mesh.tri(bottom, b + 1, a + 1);
            }
        }
    }

    // Shared curved axis for stems and all organs attached along them.
    fn stem_anchor(&self, from: Vec3, end: Vec3, bow: Vec3, t: f32) -> Vec3 {
        let segments = self.count([2, 2, 3, 4, 6]) as f32;
        let along = t * segments;
        let p = curve(from, end, bow, along.floor() / segments);
        let q = curve(from, end, bow, along.ceil() / segments);
        add(mul(p, 1. - along.fract()), mul(q, along.fract()))
    }
    fn stem_curve(&mut self, from: Vec3, end: Vec3, bow: Vec3, width: f32, color: Rgb) {
        let segments = self.count([2, 2, 3, 4, 6]);
        let direction = normalize(sub(end, from));
        let u = normalize(cross(
            direction,
            if direction[1].abs() > 0.85 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            },
        ));
        let v = cross(direction, u);
        let sides = if self.detail >= Detail::Near { 2 } else { 1 };
        for side in 0..sides {
            let offset = if side == 0 { u } else { v };
            let mut prior = None;
            for i in 0..=segments {
                let t = i as f32 / segments as f32;
                let center = curve(from, end, bow, t);
                let w = width * (1. - 0.66 * t);
                let l = self.point(
                    add(center, mul(offset, w)),
                    shade(color, 0.78 + 0.22 * t),
                    Organ::Stem,
                    [0., t],
                );
                let r = self.point(
                    sub(center, mul(offset, w)),
                    shade(color, 0.95 + 0.16 * t),
                    Organ::Stem,
                    [1., t],
                );
                if let Some((pl, pr)) = prior {
                    self.mesh.quad(pl, pr, r, l);
                }
                prior = Some((l, r));
            }
        }
    }
    // A small petiole tapers into a rounded elliptical blade with a pointed
    // tip. The folded centre leaf ridge catches light from both directions.
    fn leaf(&mut self, a: Vec3, angle: f32, span: f32, rise: f32, width: f32, color: Rgb) {
        if !self.species_leaf(a, angle, span, rise, width, color) {
            self.basic_leaf(a, angle, span, rise, width, color);
        }
    }
    fn basic_leaf(&mut self, a: Vec3, angle: f32, span: f32, rise: f32, width: f32, color: Rgb) {
        let shoulder = radial(a, angle, span * 0.43, rise * 0.68 + width * 0.18);
        let tip = radial(a, angle + 0.055, span, rise - width * 0.09);
        let side = mul(ray(angle + TAU * 0.25), width);
        let root = self.point(a, shade(color, 0.81), Organ::Leaf, [0.5, 0.]);
        let l = self.point(
            add(shoulder, side),
            shade(color, 0.91),
            Organ::Leaf,
            [0., 0.43],
        );
        let r = self.point(sub(shoulder, side), color, Organ::Leaf, [1., 0.43]);
        let t = self.point(tip, shade(color, 1.12), Organ::Leaf, [0.5, 1.]);
        if self.detail >= Detail::Mid && width > span.abs() * 0.14 {
            // Narrow outer shoulders avoid the old square-cut leaf tips.
            let edge = radial(a, angle, span * 0.74, rise * 0.99);
            let ltip = self.point(
                add(edge, mul(side, 0.57)),
                shade(color, 1.02),
                Organ::Leaf,
                [0.215, 0.74],
            );
            let rtip = self.point(
                sub(edge, mul(side, 0.57)),
                shade(color, 1.10),
                Organ::Leaf,
                [0.785, 0.74],
            );
            if self.detail >= Detail::Near {
                let ridge = self.point(
                    add(shoulder, [0., width * 0.34, 0.]),
                    shade(color, 1.15),
                    Organ::Leaf,
                    [0.5, 0.43],
                );
                self.mesh.tri(root, l, ridge);
                self.mesh.tri(root, ridge, r);
                self.mesh.quad(ridge, l, ltip, t);
                self.mesh.quad(ridge, t, rtip, r);
            } else {
                self.mesh.quad(root, l, ltip, t);
                self.mesh.quad(root, t, rtip, r);
            }
        } else if self.detail >= Detail::Near {
            let ridge = self.point(
                add(shoulder, [0., width * 0.29, 0.]),
                shade(color, 1.13),
                Organ::Leaf,
                [0.5, 0.43],
            );
            self.mesh.tri(root, l, ridge);
            self.mesh.tri(root, ridge, r);
            self.mesh.tri(t, ridge, l);
            self.mesh.tri(t, r, ridge);
        } else {
            self.mesh.tri(root, l, r);
            self.mesh.tri(l, t, r);
        }
    }
    /// Low-cost grass blade with an upright spring and a bowed, narrow tip.
    /// The upper segment trails the initial rise instead of ending as a
    /// triangular spear. Each ring is shared by adjacent faces.
    fn blade(&mut self, a: Vec3, angle: f32, shape: [f32; 3], color: Rgb, curved: bool) {
        let [span, height, width] = shape;
        let pasture = self.root.species.info().recipe == Recipe::Grass;
        let arch = ramp(0.62, 1.45, span / height.max(0.001));
        let root = self.point(a, shade(color, 0.81), Organ::Leaf, [0.5, 0.]);
        let bend = radial(
            a,
            angle,
            span * 0.24,
            height * if pasture { 0.59 } else { 0.69 },
        );
        let side = mul(ray(angle + TAU * 0.25), width);
        let l = self.point(add(bend, side), shade(color, 0.88), Organ::Leaf, [0., 0.48]);
        let r = self.point(sub(bend, side), color, Organ::Leaf, [1., 0.48]);
        self.mesh.tri(root, l, r);
        let tip = self.point(
            radial(
                a,
                angle + if pasture { 0.10 * arch } else { 0. },
                span,
                height * if pasture { 1. - 0.48 * arch } else { 1. },
            ),
            if pasture {
                mix(color, self.tip, 0.31)
            } else {
                shade(color, 1.11)
            },
            Organ::Leaf,
            [0.5, 1.],
        );
        if curved {
            let shoulder = radial(
                a,
                angle + 0.11,
                span * 0.64,
                height * if pasture { 0.91 + 0.10 * arch } else { 1.08 },
            );
            let sl = self.point(
                add(shoulder, mul(side, 0.47)),
                shade(color, 1.05),
                Organ::Leaf,
                [0.265, 0.79],
            );
            let sr = self.point(
                sub(shoulder, mul(side, 0.47)),
                shade(color, 1.12),
                Organ::Leaf,
                [0.735, 0.79],
            );
            self.mesh.quad(l, sl, sr, r);
            self.mesh.tri(sl, tip, sr);
        } else if self.detail >= Detail::Far && span > height * 1.05 {
            let shoulder = radial(
                a,
                angle + 0.07,
                span * 0.64,
                height * if pasture { 1. } else { 1.12 },
            );
            let crest = self.point(
                add(shoulder, mul(side, 0.5)),
                shade(color, 1.06),
                Organ::Leaf,
                [0.25, 0.77],
            );
            self.mesh.tri(l, crest, r);
            self.mesh.tri(crest, tip, r);
        } else {
            self.mesh.tri(l, tip, r);
        }
    }
    fn ribbon(&mut self, a: Vec3, angle: f32, length: f32, lean: f32, width: f32, color: Rgb) {
        let segments = self.count([1, 2, 2, 4, 6]);
        let mut previous = None;
        for j in 0..=segments {
            let t = j as f32 / segments as f32;
            let center = radial(
                a,
                angle,
                length * lean * t.powf(1.6),
                length * (1.2 * t - 0.2 * t * t),
            );
            let w =
                width * (0.27 + 0.73 * (std::f32::consts::PI * t).sin()) * (1. - 0.85 * t.powi(3));
            let side = mul(ray(angle + TAU * 0.25 + 0.37 * t), w);
            let col = shade(color, 0.48 + 0.73 * t);
            let l = self.point(add(center, side), shade(col, 0.82), Organ::Leaf, [0., t]);
            let r = self.point(sub(center, side), col, Organ::Leaf, [1., t]);
            if let Some((pl, pr)) = previous {
                self.mesh.quad(pl, pr, r, l);
            }
            previous = Some((l, r));
        }
    }
    fn sphere(&mut self, center: Vec3, radii: Vec3, color: Rgb, organ: Organ) {
        let sides = self.count([4, 5, 6, 7, 10]) as u32;
        let stride = sides + 1;
        let rings = self.count([1, 1, 1, 2, 4]) as u32;
        let bottom = self.point(
            add(center, [0., -radii[1], 0.]),
            shade(color, 0.5),
            organ,
            [0.5 / sides as f32, 0.],
        );
        let top = self.point(
            add(center, [0., radii[1], 0.]),
            shade(color, 1.19),
            organ,
            [0.5 / sides as f32, 1.],
        );
        let first = (self.mesh.positions.len() / 3) as u32;
        for j in 0..rings {
            let v = (j + 1) as f32 / (rings + 1) as f32;
            let lat = std::f32::consts::PI * (v - 0.5);
            let (sl, cl) = lat.sin_cos();
            for i in 0..sides {
                let angle = i as f32 * TAU / sides as f32;
                self.point(
                    add(
                        center,
                        [
                            radii[0] * cl * angle.cos(),
                            radii[1] * sl,
                            radii[2] * cl * angle.sin(),
                        ],
                    ),
                    shade(color, 0.8 + 0.18 * sl + 0.12 * angle.sin()),
                    organ,
                    [i as f32 / sides as f32, v],
                );
            }
            self.mesh.uv_copy(first + j * stride, [1., v]);
        }
        for i in 0..sides {
            let j = i + 1;
            let lower_pole = self.mesh.pole(bottom, i, sides);
            self.mesh.tri(lower_pole, first + i, first + j);
            for r in 1..rings {
                let base = first + (r - 1) * stride;
                self.mesh
                    .quad(base + i, base + i + stride, base + j + stride, base + j);
            }
            let upper = first + (rings - 1) * stride;
            let upper_pole = self.mesh.pole(top, i, sides);
            self.mesh.tri(upper_pole, upper + j, upper + i);
        }
    }
    /// Petal with cupped rim and distinct yellow or dark disc. Broader
    /// poppy petals and slender ray-florets have different silhouettes.
    fn bloom(&mut self, p: Vec3, radius: f32, petals: usize, wide: f32, color: Rgb, core: Rgb) {
        let petals = petals.min(self.count([4, 5, 8, 12, 18]));
        let center = self.point(p, shade(color, 0.69), Organ::Flower, [0.5, 0.5]);
        for j in 0..petals {
            let a = j as f32 * TAU / petals as f32;
            let r = radius * (0.91 + 0.13 * self.rnd(j as u32 + 77));
            let shoulder = radial(p, a, r * 0.60, r * 0.10);
            let side = mul(ray(a + TAU * 0.25), r * wide);
            let l = self.point(
                add(shoulder, side),
                shade(color, 0.91),
                Organ::Flower,
                disk_project(add(shoulder, side), p, radius * 1.05),
            );
            let q = self.point(
                sub(shoulder, side),
                shade(color, 1.04),
                Organ::Flower,
                disk_project(sub(shoulder, side), p, radius * 1.05),
            );
            if self.detail >= Detail::Mid {
                let rim = radial(p, a, r * 0.92, r * 0.35);
                let left = self.point(
                    add(rim, mul(side, 0.65)),
                    color,
                    Organ::Flower,
                    disk_project(add(rim, mul(side, 0.65)), p, radius * 1.05),
                );
                let right = self.point(
                    sub(rim, mul(side, 0.65)),
                    shade(color, 1.15),
                    Organ::Flower,
                    disk_project(sub(rim, mul(side, 0.65)), p, radius * 1.05),
                );
                self.mesh.tri(center, l, q);
                self.mesh.quad(l, left, right, q);
                if self.detail >= Detail::Near {
                    let tip = self.point(
                        radial(p, a, r, r * 0.43),
                        shade(color, 1.18),
                        Organ::Flower,
                        disk_uv(a, r / (radius * 1.05)),
                    );
                    self.mesh.tri(left, tip, right);
                }
            } else {
                let tip = self.point(
                    radial(p, a, r * 0.97, r * 0.31),
                    shade(color, 1.17),
                    Organ::Flower,
                    disk_uv(a, r * 0.97 / (radius * 1.05)),
                );
                self.mesh.tri(center, l, q);
                self.mesh.tri(l, tip, q);
            }
        }
        let center = self.point(
            add(p, [0., radius * 0.23, 0.]),
            shade(core, 1.15),
            Organ::Head,
            [0.5, 0.5],
        );
        let n = self.count([3, 4, 5, 7, 9]);
        let first = (self.mesh.positions.len() / 3) as u32;
        for i in 0..n {
            self.point(
                radial(p, i as f32 * TAU / n as f32, radius * 0.26, radius * 0.13),
                core,
                Organ::Head,
                disk_uv(i as f32 * TAU / n as f32, 1.),
            );
        }
        for i in 0..n {
            self.mesh
                .tri(center, first + ((i + 1) % n) as u32, first + i as u32);
        }
    }
    fn fan(&mut self, p: Vec3, angle: f32, shape: [f32; 2], lobes: usize, c: Rgb, organ: Organ) {
        let [r, aspect] = shape;
        let n = self.count([5, 6, 8, 12, 18]);
        let center = self.point(
            add(p, [0., r * 0.09, 0.]),
            shade(c, 0.66),
            organ,
            [0.5, 0.5],
        );
        let first = (self.mesh.positions.len() / 3) as u32;
        for i in 0..n {
            let t = i as f32 * TAU / n as f32;
            let ripple = if lobes > 0 {
                0.84 + 0.16 * (t * lobes as f32).cos()
            } else {
                1.
            };
            let xy = add(
                mul(ray(angle), t.cos() * r * aspect * ripple),
                mul(ray(angle + TAU * 0.25), t.sin() * r * ripple),
            );
            self.point(
                add(
                    p,
                    [
                        xy[0],
                        -r * 0.15 * t.cos().powi(2) + r * 0.06 * (t * 3.).sin(),
                        xy[2],
                    ],
                ),
                shade(c, 0.85 + 0.24 * t.sin().abs()),
                organ,
                disk_uv(t, ripple),
            );
        }
        for i in 0..n {
            self.mesh
                .tri(center, first + ((i + 1) % n) as u32, first + i as u32);
        }
    }
    /// Rounded Petasites foliage, with a shallow basal sinus and radial
    /// ribs. Preserve its distinctive broad blade even at field detail.
    fn butterbur_leaf(&mut self, p: Vec3, angle: f32, radius: f32, color: Rgb) {
        let n = self.count([8, 10, 12, 16, 22]);
        let center = self.point(
            add(p, [0., radius * 0.08, 0.]),
            shade(color, 0.77),
            Organ::Leaf,
            [0.5, 0.5],
        );
        let first = (self.mesh.positions.len() / 3) as u32;
        for i in 0..n {
            let t = i as f32 * TAU / n as f32;
            let sinus = 1. - 0.25 * ramp(0.68, 1., -t.cos());
            let edge = (0.92 + 0.055 * (t * 7.).cos() + 0.025 * (t * 3.).sin()) * sinus;
            let offset = add(
                mul(ray(angle), t.cos() * radius * edge * 1.04),
                mul(ray(angle + TAU * 0.25), t.sin() * radius * edge),
            );
            self.point(
                add(
                    add(p, offset),
                    [0., radius * (0.04 * (t * 5.).sin() - 0.10), 0.],
                ),
                shade(color, 0.84 + 0.22 * (t * 3.).sin().abs()),
                Organ::Leaf,
                disk_uv(t, edge),
            );
        }
        for i in 0..n {
            self.mesh
                .tri(center, first + ((i + 1) % n) as u32, first + i as u32);
        }
    }

    fn tuft(&mut self, wide: f32, tall: f32, spread: f32) {
        let narrow = matches!(
            self.root.species.info().recipe,
            Recipe::Grass
                | Recipe::Reed
                | Recipe::Straw
                | Recipe::Cattail
                | Recipe::Wheat
                | Recipe::Barley
                | Recipe::Oats
                | Recipe::Millet
        );
        let n = if self.root.undergrowth {
            self.count([4, 5, 7, 9, 12])
        } else {
            self.count([4, 6, 9, 12, 17])
        };
        for j in 0..n {
            let rank = j as f32 / n as f32;
            let a = j as f32 * 2.399 + 0.4 * (self.rnd(j as u32 + 5) - 0.5);
            let h = tall * (0.64 + 0.40 * self.rnd(j as u32 + 10));
            let c = mix(self.leaf, self.tip, 0.23 * self.rnd(j as u32 + 19));
            // A stand is a cluster of individual close crowns, with the
            // longest arching blades on the outside instead of all
            // intersecting at one perfectly sharp root.
            let base = radial(
                [0., -0.035, 0.],
                a,
                spread * 0.045 * self.rnd(j as u32 + 41),
                0.,
            );
            let span = spread * (0.22 + rank * 1.05);
            let rise = h * (1. - 0.76 * rank) + 0.025;
            let w = wide * (0.83 + 0.35 * self.rnd(j as u32 + 33)) * (1. - rank * 0.12);
            if narrow {
                self.blade(
                    base,
                    a,
                    [span, rise, w],
                    c,
                    self.detail >= Detail::Near || (self.detail >= Detail::Mid && j % 3 == 0),
                );
            } else {
                self.leaf(base, a, span, rise, w, c);
            }
        }
    }
    fn spike(&mut self, p: Vec3, h: f32, w: f32, color: Rgb, flowers: bool) {
        if flowers && self.detail <= Detail::Mid {
            // Joined whorls of tiny flowers along one stalk, with a narrow
            // tapered crown. Shared rings avoid detached gem-like buds.
            let sides = self.count([3, 4, 5, 7, 8]) as u32;
            let stride = sides + 1;
            let base = self.point(
                p,
                shade(color, 0.78),
                Organ::Flower,
                [0.5 / sides as f32, 0.],
            );
            let first = (self.mesh.positions.len() / 3) as u32;
            for (ring, (height, width)) in [(0.16, 0.81), (0.36, 1.), (0.74, 0.76)]
                .into_iter()
                .enumerate()
            {
                for j in 0..sides {
                    let a = TAU * (j as f32 + 0.37 * ring as f32) / sides as f32;
                    self.point(
                        radial(p, a, w * width, h * height),
                        shade(color, 0.89 + 0.27 * height + 0.11 * a.cos()),
                        Organ::Flower,
                        [j as f32 / sides as f32, height],
                    );
                }
                self.mesh
                    .uv_copy(first + ring as u32 * stride, [1., height]);
            }
            let tip = self.point(
                add(p, [0., h, 0.]),
                shade(color, 1.19),
                Organ::Flower,
                [0.5 / sides as f32, 1.],
            );
            for i in 0..sides {
                let j = i + 1;
                let lower_pole = self.mesh.pole(base, i, sides);
                self.mesh.tri(lower_pole, first + i, first + j);
                for ring in 0..2 {
                    let k = first + ring * stride;
                    self.mesh.quad(k + i, k + j, k + j + stride, k + i + stride);
                }
                let end = first + 2 * stride;
                let upper_pole = self.mesh.pole(tip, i, sides);
                self.mesh.tri(upper_pole, end + j, end + i);
            }
            return;
        }
        let n = self.count([1, 2, 3, 5, 8]);
        for j in 0..n {
            let t = (j as f32 + 0.6) / n as f32;
            let r = w * (1. - 0.57 * t);
            let at = add(p, [0., h * t, 0.]);
            if flowers && self.detail >= Detail::Near {
                self.bloom(at, r, 4, 0.42, color, shade(color, 0.59));
            } else {
                self.sphere(
                    at,
                    [r, h / n as f32 * 0.52, r],
                    color,
                    if flowers { Organ::Flower } else { Organ::Head },
                );
            }
        }
    }
    fn fern(&mut self) {
        let species = self.root.species;
        let n = self.count([2, 3, 4, 5, 7]);
        let pinnae = self.count([2, 3, 4, 7, 10]);
        let spread = if species == Species::Bracken {
            1.23
        } else if species == Species::RoyalFern {
            0.91
        } else {
            0.69
        };
        for frond in 0..n {
            let a = frond as f32 * 2.399;
            let r = spread * (0.6 + 0.42 * self.rnd(frond as u32 + 101));
            let rise = 0.96 - frond as f32 / n as f32 * 0.42;
            let at = |t: f32| radial([0., 0., 0.], a, t * r, rise * (2. * t - t * t));
            let segments = self.count([1, 2, 2, 3, 4]);
            for j in 0..segments {
                self.stem(
                    at(j as f32 / segments as f32),
                    at((j + 1) as f32 / segments as f32),
                    0.01,
                    self.leaf,
                    Organ::Stem,
                );
            }
            for j in 0..pinnae {
                let t = (j as f32 + 1.) / (pinnae as f32 + 1.);
                let p = at(t);
                let w = 0.24 * (1. - 0.78 * t);
                let col = mix(self.leaf, self.tip, t * 0.42);
                for sign in [-1., 1.] {
                    if self.detail >= Detail::Near {
                        self.leaf(p, a + sign * 1.03, w, 0.055, w * 0.24, col);
                    } else {
                        let l = self.point(p, shade(col, 0.7), Organ::Leaf, [0.5, 0.]);
                        let r = self.point(
                            at((t + 0.75 / (pinnae + 1) as f32).min(1.)),
                            col,
                            Organ::Leaf,
                            [1., 0.45],
                        );
                        let tip = self.point(
                            radial(p, a + sign * 1.03, w, 0.031),
                            shade(col, 1.16),
                            Organ::Leaf,
                            [0.5, 1.],
                        );
                        self.mesh.tri(l, r, tip);
                    }
                }
            }
        }
    }
    fn cattail_head(&mut self, p: Vec3, color: Rgb, angle: f32) {
        let n = self.count([4, 5, 6, 7, 10]) as u32;
        let stride = n + 1;
        let base = self.point(
            add(p, [0., -0.028, 0.]),
            shade(color, 0.72),
            Organ::Head,
            [0.5 / n as f32, 0.],
        );
        let first = (self.mesh.positions.len() / 3) as u32;
        for (ring, (h, r)) in [(0., 0.034), (0.135, 0.037)].into_iter().enumerate() {
            let v = (h + 0.028) / 0.19;
            for j in 0..n {
                let a = angle + j as f32 * TAU / n as f32;
                self.point(
                    radial(p, a, r, h),
                    shade(color, 0.87 + 0.20 * a.cos().abs()),
                    Organ::Head,
                    [j as f32 / n as f32, v],
                );
            }
            self.mesh.uv_copy(first + ring as u32 * stride, [1., v]);
        }
        let top = self.point(
            add(p, [0., 0.162, 0.]),
            shade(color, 1.19),
            Organ::Head,
            [0.5 / n as f32, 1.],
        );
        for j in 0..n {
            let k = j + 1;
            let lower_pole = self.mesh.pole(base, j, n);
            self.mesh.tri(lower_pole, first + j, first + k);
            self.mesh
                .quad(first + j, first + j + stride, first + k + stride, first + k);
            let upper_pole = self.mesh.pole(top, j, n);
            self.mesh
                .tri(upper_pole, first + k + stride, first + j + stride);
        }
    }
    // Fine tillers and folded low mats. The blade count matches the ordinary
    // tuft at every tier; species differ in proportions and leaf habit.
    fn pasture(&mut self) {
        let (width, stature, spread) = match self.root.species {
            Species::Lawn => (0.047, 0.90, 1.52),
            Species::Painterly => (0.031, 0.87, 1.13),
            _ => (0.023, 1.00, 0.86),
        };
        let n = if self.root.undergrowth {
            self.count([4, 5, 7, 9, 12])
        } else {
            self.count([4, 6, 9, 12, 17])
        };
        for j in 0..n {
            let rank = j as f32 / n as f32;
            let key = j as u32;
            let angle = j as f32 * 2.399 + (self.rnd(key + 0x31) - 0.5) * 0.87;
            let base = radial(
                [0., -0.027, 0.],
                angle + 0.53,
                spread * (0.03 + 0.12 * self.rnd(key + 0x57)),
                0.,
            );
            let span = spread * (0.15 + 1.01 * rank) * (0.75 + 0.43 * self.rnd(key + 0x59));
            let rise = stature * (1. - 0.64 * rank) * (0.72 + 0.37 * self.rnd(key + 0x12));
            let width = width * (0.76 + 0.44 * self.rnd(key + 0x68));
            let color = mix(
                self.leaf,
                self.tip,
                0.06 + 0.42 * self.rnd(key + 0x83).powi(2),
            );
            self.blade(
                base,
                angle,
                [span, rise, width],
                color,
                self.detail >= Detail::Near || (self.detail >= Detail::Mid && j % 3 == 0),
            );
        }
    }
    fn grass(&mut self, recipe: Recipe) {
        match recipe {
            Recipe::Grass => self.pasture(),
            Recipe::Straw
            | Recipe::Reed
            | Recipe::Wheat
            | Recipe::Barley
            | Recipe::Oats
            | Recipe::Millet
            | Recipe::Cattail => {
                let reed = matches!(recipe, Recipe::Reed | Recipe::Cattail);
                self.tuft(
                    if reed { 0.045 } else { 0.032 },
                    if reed { 0.84 } else { 0.46 },
                    0.44,
                );
                let n = self.count([1, 1, 2, 2, 4]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    let top = radial([0., 0., 0.], a, 0.16, 0.64 + 0.27 * self.rnd(j as u32 + 38));
                    self.stem_curve(
                        [0., 0., 0.],
                        top,
                        radial([0., 0., 0.], a + 0.2, -0.055, 0.045),
                        0.007,
                        self.leaf,
                    );
                    let head = if recipe == Recipe::Cattail {
                        pigment(0x814220)
                    } else {
                        self.tip
                    };
                    let r = if recipe == Recipe::Cattail {
                        0.055
                    } else {
                        0.035
                    };
                    if recipe == Recipe::Cattail {
                        self.cattail_head(top, head, a);
                    } else if recipe == Recipe::Oats || recipe == Recipe::Straw {
                        let buds = self.count([1, 2, 2, 3, 8]);
                        for k in 0..buds {
                            let t = k as f32 / buds as f32;
                            let p = radial(top, a + k as f32 * 2.399, 0.11 * (1. - t), 0.12 * t);
                            self.stem(top, p, 0.004, head, Organ::Awn);
                            self.sphere(p, [0.023, 0.045, 0.023], head, Organ::Kernel);
                        }
                    } else if matches!(recipe, Recipe::Wheat | Recipe::Barley | Recipe::Millet) {
                        self.cereal_head(top, a, recipe, head);
                    } else if recipe == Recipe::Reed
                        && self.root.species != Species::Reeds
                        && self.detail >= Detail::Near
                    {
                        self.spike(top, 0.13, r, head, false);
                    } else {
                        self.sphere(
                            add(top, [0., 0.043, 0.]),
                            [r, if recipe == Recipe::Millet { 0.13 } else { 0.16 }, r],
                            head,
                            Organ::Head,
                        );
                    }
                }
            }
            Recipe::Maize => {
                self.stem([0., 0., 0.], [0., 0.92, 0.], 0.025, self.leaf, Organ::Stem);
                for j in 0..self.count([3, 4, 6, 8, 11]) {
                    let t = j as f32 / 10.;
                    self.leaf(
                        [0., 0.1 + 0.73 * t, 0.],
                        j as f32 * 2.5,
                        0.43,
                        0.13 - t * 0.17,
                        0.078,
                        self.leaf,
                    );
                }
                self.maize_cob([0., 0.54, 0.]);
                self.spike([0., 0.82, 0.], 0.21, 0.037, self.tip, false);
            }
            _ => unreachable!(),
        }
    }
    fn flowers(&mut self, recipe: Recipe) {
        if recipe == Recipe::Pea {
            self.pulse();
            return;
        }
        if recipe == Recipe::Rose && self.root.species != Species::Dahlia {
            self.fruit_or_shrub(recipe);
            return;
        }
        let basal = self.root.species.info().has(SpeciesInfo::BASAL);
        let n = self.count([3, 4, 5, 7, 9]);
        for j in 0..n {
            let a = j as f32 * 2.399;
            self.leaf(
                [0., 0., 0.],
                a,
                if basal { 0.62 } else { 0.42 },
                if basal { 0.19 } else { 0.31 },
                if matches!(recipe, Recipe::Dandelion | Recipe::Clove) {
                    0.095
                } else {
                    0.065
                },
                self.leaf,
            );
        }
        if self.root.state.growth < 0.18 {
            return;
        }
        let bloom = self.root.state.bloom(0.5);
        let seeded = self.root.state.seed_head();
        let stalks = match recipe {
            Recipe::Sunflower | Recipe::Iris => 1,
            Recipe::Umbel | Recipe::Spike | Recipe::Teasel => self.count([1, 1, 1, 2, 3]),
            _ => self.count([1, 1, 2, 3, 4]),
        };
        for j in 0..stalks {
            let a = j as f32 * 2.399;
            let h = 0.62 + 0.34 * self.rnd(j as u32 + 241);
            let top = radial([0., 0., 0.], a, if stalks > 1 { 0.19 } else { 0.06 }, h);
            let start = radial([0., 0., 0.], a, 0.035, 0.);
            let bow = radial([0., 0., 0.], a + 0.44, -0.068, 0.10);
            self.stem_curve(
                start,
                top,
                bow,
                if recipe == Recipe::Sunflower {
                    0.017
                } else {
                    0.008
                },
                self.leaf,
            );
            if !basal {
                self.leaf(
                    self.stem_anchor(start, top, bow, 0.35),
                    a + 1.17,
                    0.26,
                    0.13,
                    0.055,
                    self.leaf,
                );
                self.leaf(
                    self.stem_anchor(start, top, bow, 0.54),
                    a - 1.25,
                    0.22,
                    0.09,
                    0.047,
                    self.tip,
                );
                if self.detail >= Detail::Near {
                    self.leaf(
                        self.stem_anchor(start, top, bow, 0.69),
                        a + 1.35,
                        0.16,
                        0.07,
                        0.035,
                        self.tip,
                    );
                }
            }
            if bloom < 0.08 && seeded > 0.15 {
                if recipe == Recipe::Dandelion {
                    let n = self.count([3, 5, 6, 12, 20]);
                    self.sphere(top, [0.055; 3], pigment(0xb5a58c), Organ::Head);
                    for k in 0..n {
                        let a = k as f32 * TAU / n as f32;
                        let p = radial(top, a, 0.14, 0.05 * (a * 3.).cos());
                        self.stem(top, p, 0.003, pigment(0xeeeecc), Organ::Awn);
                        self.fan(p, a, [0.034, 1.], 0, [0.95, 0.91, 0.79], Organ::Awn);
                    }
                } else {
                    self.sphere(top, [0.055, 0.085, 0.055], self.tip, Organ::Fruit);
                }
                continue;
            }
            let radius = (0.4 + 0.6 * bloom).max(0.35);
            match recipe {
                Recipe::Poppy => {
                    self.bloom(top, 0.20 * radius, 4, 0.58, self.accent, pigment(0x251b32))
                }
                Recipe::Daisy => {
                    self.bloom(top, 0.18 * radius, 12, 0.20, self.accent, pigment(0xeeb51f))
                }
                Recipe::Sunflower => {
                    self.bloom(top, 0.29 * radius, 15, 0.23, self.accent, pigment(0x634025))
                }
                Recipe::Cornflower => self.bloom(
                    top,
                    0.15 * radius,
                    9,
                    0.26,
                    self.accent,
                    shade(self.accent, 0.46),
                ),
                Recipe::Dandelion => {
                    self.bloom(top, 0.16 * radius, 14, 0.25, self.accent, pigment(0xf8bb23))
                }
                Recipe::Clove => {
                    let r = if self.root.species == Species::GreatBurnet {
                        0.055
                    } else {
                        0.09
                    };
                    self.sphere(
                        top,
                        [
                            r,
                            r * if self.root.species == Species::GreatBurnet {
                                1.48
                            } else {
                                1.
                            },
                            r,
                        ],
                        self.accent,
                        Organ::Flower,
                    );
                    if self.detail >= Detail::Near {
                        for k in 0..3 {
                            let a = k as f32 * TAU / 3.;
                            self.bloom(
                                radial(top, a, r * 0.65, r * 0.34),
                                r * 0.37,
                                4,
                                0.39,
                                shade(self.accent, 1.14),
                                self.accent,
                            );
                        }
                    }
                }
                Recipe::Umbel => {
                    let n = self.count([3, 4, 5, 7, 10]);
                    for k in 0..n {
                        let a = k as f32 * TAU / n as f32;
                        let p = radial(top, a, 0.19, 0.065 + 0.03 * self.rnd(k as u32 + 197));
                        self.stem(top, p, 0.007, self.leaf, Organ::Stem);
                        self.bloom(p, 0.061, 5, 0.43, self.accent, pigment(0xefca4d));
                    }
                }
                Recipe::Spike | Recipe::Teasel => {
                    self.spike(
                        add(top, [0., -0.13, 0.]),
                        0.27,
                        if recipe == Recipe::Teasel {
                            0.074
                        } else {
                            0.077
                        },
                        self.accent,
                        true,
                    );
                    if recipe == Recipe::Teasel && self.detail >= Detail::Near {
                        for k in 0..6 {
                            self.leaf(
                                add(top, [0., -0.1, 0.]),
                                k as f32 * TAU / 6.,
                                0.14,
                                0.09,
                                0.013,
                                self.leaf,
                            );
                        }
                    }
                }
                Recipe::Iris => {
                    self.bloom(top, 0.23 * radius, 3, 0.53, self.accent, pigment(0xf59128));
                    self.bloom(
                        add(top, [0., 0.043, 0.]),
                        0.13,
                        3,
                        0.42,
                        shade(self.accent, 1.15),
                        self.accent,
                    );
                }
                Recipe::Rose => {
                    self.bloom(
                        top,
                        0.19 * radius,
                        8,
                        0.46,
                        self.accent,
                        shade(self.accent, 0.56),
                    );
                    if self.detail >= Detail::Mid {
                        self.bloom(
                            add(top, [0., 0.055, 0.]),
                            0.123 * radius,
                            5,
                            0.52,
                            shade(self.accent, 1.12),
                            self.accent,
                        );
                    }
                }
                Recipe::Pea => {
                    self.bloom(
                        top,
                        0.13 * radius,
                        3,
                        0.62,
                        self.accent,
                        shade(self.accent, 0.62),
                    );
                    if seeded > 0.4 {
                        self.sphere(
                            add(top, [0.07, -0.12, 0.]),
                            [0.036, 0.13, 0.035],
                            self.tip,
                            Organ::Fruit,
                        );
                    }
                }
                Recipe::FourPetal => {
                    self.bloom(top, 0.12 * radius, 4, 0.47, self.accent, pigment(0xf7d763))
                }
                _ => self.bloom(top, 0.15 * radius, 5, 0.41, self.accent, pigment(0xffd64d)),
            }
        }
    }
    fn foliage(&mut self, recipe: Recipe) {
        match recipe {
            Recipe::Fern => self.fern(),
            Recipe::Fiddlehead => {
                let n = self.count([2, 2, 3, 4, 6]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    let joints = self.count([3, 4, 6, 10, 14]);
                    let mut from = [0., 0., 0.];
                    for k in 1..=joints {
                        let t = k as f32 / joints as f32;
                        let theta = TAU * t;
                        let p = radial(
                            [0., 0., 0.],
                            a,
                            0.22 + 0.14 * theta.sin(),
                            0.71 * (1. - (-6. * t).exp()) + 0.10 * theta.cos(),
                        );
                        self.stem(from, p, 0.019, self.tip, Organ::Stem);
                        from = p;
                    }
                }
            }
            Recipe::Horsetail => {
                let stalks = self.count([1, 2, 2, 3, 4]);
                for j in 0..stalks {
                    let a = j as f32 * 2.399;
                    let center = radial([0., 0., 0.], a, 0.16, 0.);
                    self.stem(
                        center,
                        add(center, [0., 0.96, 0.]),
                        0.025,
                        self.leaf,
                        Organ::Stem,
                    );
                    for row in 0..self.count([2, 3, 4, 6, 8]) {
                        let h = (row as f32 + 1.) * 0.105;
                        let n = self.count([3, 4, 5, 8, 11]);
                        for k in 0..n {
                            self.leaf(
                                add(center, [0., h, 0.]),
                                k as f32 * TAU / n as f32,
                                0.28 * (1. - h * 0.56),
                                0.14,
                                0.012,
                                self.tip,
                            );
                        }
                    }
                }
            }
            Recipe::Butterbur => {
                let n = self.count([2, 3, 4, 5, 7]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    let top = radial(
                        [0., 0., 0.],
                        a,
                        0.30,
                        0.47 + 0.39 * self.rnd(j as u32 + 331),
                    );
                    self.stem([0., 0., 0.], top, 0.019, self.leaf, Organ::Stem);
                    self.butterbur_leaf(top, a, 0.46, self.leaf);
                }
            }
            Recipe::StrapFern => self.tuft(0.13, 0.97, 0.72),
            Recipe::Rosette => {
                let wide = if self.root.species == Species::Stonecrop {
                    0.22
                } else {
                    0.17
                };
                self.tuft(wide, 0.52, 0.95);
                if self.root.species == Species::Plantain {
                    self.spike([0., 0.72, 0.], 0.26, 0.04, self.tip, false);
                }
            }
            Recipe::Cabbage => self.brassica(),
            Recipe::Root | Recipe::Allium => {
                self.root_foliage(recipe);
                if self.root.state.underground && self.root.state.fruit > 0. {
                    self.storage_roots();
                }
            }
            Recipe::Broadleaf => {
                self.stem([0., 0., 0.], [0., 1., 0.], 0.024, self.leaf, Organ::Stem);
                for j in 0..self.count([3, 4, 5, 8, 11]) {
                    let t = j as f32 / 10.;
                    self.leaf(
                        [0., 0.1 + 0.75 * t, 0.],
                        j as f32 * 2.399,
                        0.51 * (1. - t * 0.45),
                        0.16,
                        0.18 * (1. - t * 0.35),
                        self.leaf,
                    );
                }
            }
            Recipe::Fruit | Recipe::Vine | Recipe::Hedge => self.fruit_or_shrub(recipe),
            _ => unreachable!(),
        }
    }
    fn fruit_or_shrub(&mut self, recipe: Recipe) {
        let species = self.root.species;
        if species == Species::Fig && self.root.height > 2. {
            self.fig_tree();
            return;
        }
        let ornamental = recipe == Recipe::Rose;
        let woody = self.root.species.info().has(SpeciesInfo::WOODY)
            || recipe == Recipe::Hedge
            || ornamental;
        let winter = self.root.state.season == Season::Winter && !self.root.state.cultivated;
        let leaves = !winter || self.root.species.info().has(SpeciesInfo::EVERGREEN);
        let n = self.count([2, 3, 3, 4, 6]);
        let stem_color = if woody {
            mix(pigment(0x90754a), self.leaf, 0.32)
        } else {
            self.leaf
        };
        // A low leafy crown occupies the base of each bush. The younger
        // twigs rise from several points, bowing outward toward the light.
        if leaves {
            for j in 0..self.count([2, 3, 4, 5, 7]) {
                let a = j as f32 * 2.399;
                self.leaf(
                    [0., 0., 0.],
                    a,
                    0.31 + 0.10 * self.rnd(j as u32 + 31),
                    0.21,
                    0.086,
                    self.leaf,
                );
            }
        }
        for j in 0..n {
            let a = j as f32 * 2.399;
            let start = radial([0., 0., 0.], a, 0.035, 0.);
            let (reach, rise) = match species {
                Species::Tomato | Species::BellPepper => (0.18, 0.78),
                Species::Pumpkin | Species::Strawberry | Species::TrailingPelargonium => {
                    (0.82, 0.30)
                }
                Species::Cucumber | Species::Vineyard | Species::Hops => (0.31, 0.82),
                Species::Blueberry | Species::Gooseberry | Species::Fig => (0.44, 0.64),
                _ => (0.40, 0.63),
            };
            let end = radial(
                [0., 0., 0.],
                a,
                reach * (0.68 + 0.64 * self.rnd(j as u32 + 62)),
                rise * (0.72 + 0.38 * self.rnd(j as u32 + 12)),
            );
            let bow = radial([0., 0., 0.], a + 0.36, -0.12, 0.11);
            self.stem_curve(
                start,
                end,
                bow,
                if woody { 0.012 } else { 0.009 },
                stem_color,
            );
            if leaves {
                let count = self.count([3, 4, 4, 6, 8]);
                for k in 0..count {
                    let t = 0.28 + 0.72 * k as f32 / (count - 1).max(1) as f32;
                    let pos = self.stem_anchor(start, end, bow, t);
                    let side = if k % 2 == 0 { 1. } else { -1. };
                    let len = (0.27 + 0.11 * self.rnd((j * 13 + k) as u32 + 13)) * (1. - 0.18 * t);
                    let leave_angle = a + side * (0.83 + 0.63 * self.rnd((j * 8 + k) as u32 + 41));
                    let leaf_root = if self.detail >= Detail::Near {
                        let attachment = radial(pos, leave_angle, len * 0.19, 0.012);
                        self.stem(pos, attachment, 0.0038, stem_color, Organ::Stem);
                        attachment
                    } else {
                        pos
                    };
                    self.leaf(
                        leaf_root,
                        leave_angle,
                        len,
                        0.038 + 0.04 * self.rnd(k as u32 + 18),
                        len * 0.27,
                        mix(self.leaf, self.tip, 0.4 * t),
                    );
                }
                // Smaller paired terminal leaves form full crowns rather than
                // leaving a solitary floating square at the end of a cane.
                self.leaf(end, a - 0.78, 0.19, 0.075, 0.059, self.tip);
                self.leaf(end, a + 0.78, 0.19, 0.074, 0.055, self.tip);
            }
            if ornamental && !winter && self.root.state.bloom(0.53) > 0.08 {
                let r = if species == Species::ShrubRose {
                    0.13
                } else {
                    0.16
                };
                self.bloom(end, r, 7, 0.46, self.accent, shade(self.accent, 0.63));
                if self.detail >= Detail::Mid && species == Species::ShrubRose {
                    self.bloom(
                        add(end, [0., 0.026, 0.]),
                        r * 0.59,
                        5,
                        0.45,
                        shade(self.accent, 1.10),
                        self.accent,
                    );
                }
            } else if self.root.state.fruit > self.rnd(j as u32 + 89)
                && !winter
                && recipe != Recipe::Hedge
            {
                let fruit_pos = self.stem_anchor(start, end, bow, 0.89);
                if self.root.state.maturity < 0.42 {
                    self.bloom(end, 0.082, 5, 0.45, self.accent, pigment(0xf1d046));
                } else if self.root.species.info().harvest == Harvest::Pick
                    || recipe == Recipe::Vine
                    || species == Species::RedCurrant
                {
                    let ripe = mix(
                        self.leaf,
                        self.accent,
                        ramp(0.42, 0.82, self.root.state.maturity),
                    );
                    let bunch = match species {
                        Species::Tomato
                        | Species::Gooseberry
                        | Species::Blueberry
                        | Species::RedCurrant
                        | Species::Vineyard => self.count([1, 1, 2, 3, 5]),
                        Species::Pumpkin if j > 1 => 0,
                        _ => 1,
                    };
                    for cluster in 0..bunch {
                        let mut at = radial(
                            fruit_pos,
                            a + cluster as f32 * 2.4,
                            0.072 + 0.024 * cluster as f32,
                            -0.062 - cluster as f32 * 0.053,
                        );
                        if species == Species::Pumpkin {
                            at[1] = 0.23;
                        } else if species == Species::Strawberry {
                            at[1] = at[1].max(0.21);
                        } else if species == Species::Cucumber {
                            at[1] -= 0.13;
                        }
                        self.stem(fruit_pos, at, 0.003, stem_color, Organ::Stem);
                        self.edible_fruit(at, ripe);
                    }
                }
            }
        }
    }
    fn water(&mut self, recipe: Recipe) {
        match recipe {
            Recipe::Pad | Recipe::Arrowhead => {
                let species = self.root.species;
                let lily = matches!(species, Species::WhiteWaterLily | Species::YellowPondLily);
                let n = self.count([2, 3, 4, 5, 7]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    let center = radial(
                        [0., 0., 0.],
                        a,
                        (if lily { 0.57 } else { 0.43 }) * (0.55 + 0.65 * self.rnd(j as u32 + 48)),
                        if recipe == Recipe::Arrowhead {
                            0.46
                        } else {
                            0.045
                        },
                    );
                    if recipe == Recipe::Arrowhead {
                        self.stem([0., 0., 0.], center, 0.016, self.leaf, Organ::Stem);
                        self.leaf(center, a, 0.27, 0.24, 0.16, self.leaf);
                        self.leaf(center, a + 2.1, 0.14, -0.09, 0.08, self.leaf);
                        self.leaf(center, a - 2.1, 0.14, -0.09, 0.08, self.leaf);
                    } else {
                        let rings = self.count([6, 7, 8, 12, 18]);
                        let r = (if lily { 0.62 } else { 0.33 })
                            * (0.69 + 0.46 * self.rnd(j as u32 + 86));
                        let root =
                            self.point(center, shade(self.leaf, 0.92), Organ::Leaf, [0.5, 0.5]);
                        let first = (self.mesh.positions.len() / 3) as u32;
                        for i in 0..=rings {
                            let t = a + 0.21 + (TAU - 0.42) * i as f32 / rings as f32;
                            self.point(
                                radial(
                                    center,
                                    t,
                                    r * (0.94 + 0.06 * (t * 5. + a).sin()),
                                    0.018 + 0.021 * (t * 3.).cos(),
                                ),
                                shade(self.leaf, 1.06 + 0.14 * t.sin().abs()),
                                Organ::Leaf,
                                disk_uv(t - a, 0.94 + 0.06 * (t * 5. + a).sin()),
                            );
                        }
                        for i in 0..rings as u32 {
                            self.mesh.tri(root, first + i + 1, first + i);
                        }
                    }
                }
                if self.root.species.info().has(SpeciesInfo::BLOOMS)
                    && self.root.state.bloom(0.5) > 0.03
                {
                    let h = if lily { 0.18 } else { 0.28 };
                    let p = [0., h, 0.];
                    self.stem([0., 0., 0.], p, 0.025, self.leaf, Organ::Stem);
                    self.bloom(
                        p,
                        if lily { 0.39 } else { 0.17 },
                        if lily { 12 } else { 5 },
                        0.28,
                        self.accent,
                        pigment(0xffca26),
                    );
                    if lily && self.detail >= Detail::Mid {
                        self.bloom(
                            add(p, [0., 0.16, 0.]),
                            0.30,
                            8,
                            0.34,
                            shade(self.accent, 1.11),
                            pigment(0xffd041),
                        );
                    }
                }
            }
            Recipe::Pondweed => {
                // Potamogeton natans spreads elliptical leaves along
                // trailing stems just beneath the surface.
                let n = self.count([3, 4, 5, 7, 10]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    let start = radial(
                        [0., 0., 0.],
                        a,
                        0.31 + 0.50 * self.rnd(j as u32 + 28),
                        0.014,
                    );
                    self.stem_curve([0., 0., 0.], start, [0., -0.06, 0.], 0.008, self.leaf);
                    self.leaf(
                        start,
                        a,
                        0.29 + 0.16 * self.rnd(j as u32 + 7),
                        0.012,
                        0.12,
                        self.tip,
                    );
                    if self.detail >= Detail::Mid {
                        self.leaf(
                            radial(start, a, -0.10, 0.),
                            a + 1.28,
                            0.23,
                            0.008,
                            0.089,
                            self.leaf,
                        );
                    }
                }
            }
            Recipe::Ribbon => {
                let n = self.count([4, 7, 9, 13, 18]);
                for j in 0..n {
                    let a = j as f32 * 2.399 + (self.rnd(j as u32 + 0x37) - 0.5) * 0.45;
                    let root = radial(
                        [0., -0.012, 0.],
                        a,
                        0.03 + 0.08 * self.rnd(j as u32 + 0x48),
                        0.,
                    );
                    self.ribbon(
                        root,
                        a,
                        0.52 + 0.45 * self.rnd(j as u32 + 18),
                        0.42 + 0.42 * self.rnd(j as u32 + 1),
                        0.028,
                        self.leaf,
                    );
                }
            }
            Recipe::FeatherAlga => {
                let n = self.count([2, 3, 4, 5, 7]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    let h = 0.68 + 0.29 * self.rnd(j as u32 + 12);
                    let end = radial([0., 0., 0.], a, 0.43, h);
                    self.stem([0., 0., 0.], end, 0.022, self.leaf, Organ::Tissue);
                    for k in 0..self.count([2, 3, 4, 6, 9]) {
                        let t = (k as f32 + 1.) / 10.;
                        for side in [-1., 1.] {
                            self.leaf(
                                mul(end, t),
                                a + side * 1.12,
                                0.19 * (1. - t * 0.6),
                                0.19,
                                0.045,
                                self.tip,
                            );
                        }
                    }
                }
            }
            Recipe::ScrollAlga | Recipe::ReefRose => {
                let n = self.count([3, 4, 5, 7, 9]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    let center = radial(
                        [0., 0., 0.],
                        a,
                        if recipe == Recipe::ReefRose {
                            0.46
                        } else {
                            0.36
                        },
                        0.2 + 0.32 * self.rnd(j as u32 + 64),
                    );
                    self.coral_limb(
                        [0., 0., 0.],
                        center,
                        [0.041, 0.017],
                        shade(self.leaf, 0.79),
                        false,
                    );
                    let size = 0.44 + 0.13 * self.rnd(j as u32 + 81);
                    self.algal_fan(center, a, size, recipe == Recipe::ReefRose, self.leaf);
                    if self.detail >= Detail::Mid {
                        self.algal_fan(
                            add(center, [0., 0.025, 0.]),
                            a + 0.23,
                            size * 0.73,
                            recipe == Recipe::ReefRose,
                            self.tip,
                        );
                    }
                }
            }
            Recipe::CactusAlga => {
                let n = self.count([2, 3, 4, 5, 7]);
                for j in 0..n {
                    let a = j as f32 * 2.399;
                    for k in 0..self.count([2, 2, 3, 4, 5]) {
                        let t = (k as f32 + 1.) * 0.22;
                        let p = radial([0., 0., 0.], a, t * 0.33, t);
                        self.sphere(
                            p,
                            [0.14 * (1. - t * 0.35), 0.15, 0.07],
                            mix(self.leaf, self.tip, t * 0.52),
                            Organ::Tissue,
                        );
                    }
                }
            }
            Recipe::TableCoral => {
                // Two unequal, overlapping tables on a low branching
                // buttress. Even the distant silhouette has both plates.
                let base = [0.025, 0.14, -0.018];
                self.coral_limb(
                    [0., 0., 0.],
                    base,
                    [0.10, 0.065],
                    shade(self.leaf, 0.81),
                    false,
                );
                let axis = self.rnd(0x57) * TAU;
                for (i, (reach, rise, radius)) in [(0.14, 0.55, 0.40), (0.30, 0.31, 0.29)]
                    .into_iter()
                    .enumerate()
                {
                    let a = axis + i as f32 * 2.5;
                    let center = radial(base, a, reach, rise);
                    let joint = radial(base, a + 0.44, reach * 0.47, rise * 0.47);
                    if self.detail > Detail::Stand {
                        self.coral_limb(base, joint, [0.055, 0.040], self.leaf, false);
                        self.coral_limb(
                            joint,
                            center,
                            [0.040, 0.019],
                            shade(self.leaf, 1.03),
                            false,
                        );
                        let supports = self.count([0, 2, 3, 4, 5]);
                        for j in 0..supports {
                            let az = a + j as f32 * TAU / supports as f32;
                            let p = radial(center, az, radius * 0.65, -0.031);
                            self.coral_limb(
                                joint,
                                p,
                                [0.022, 0.008],
                                shade(self.leaf, 1.05),
                                false,
                            );
                        }
                    } else {
                        self.coral_limb(base, center, [0.051, 0.018], self.leaf, false);
                    }
                    self.coral_plate(
                        center,
                        radius,
                        mix(self.leaf, self.tip, 0.20 + 0.18 * i as f32),
                        i as u32 + 0x61,
                    );
                }
            }
            Recipe::SeaFan => {
                let joint = [0.0, 0.19, 0.];
                self.coral_limb(
                    [0., 0., 0.],
                    joint,
                    [0.071, 0.035],
                    shade(self.leaf, 0.83),
                    false,
                );
                let n = self.count([4, 5, 7, 9, 12]);
                let mut previous = None;
                for i in 0..n {
                    let key = i as u32;
                    let a = (i as f32 / (n - 1) as f32 - 0.5) * 2.31;
                    let drift = (self.rnd(key + 0x21) - 0.5) * 0.044;
                    let knee = [a.sin() * 0.31, 0.45 + 0.19 * a.cos(), drift];
                    let tip = [
                        a.sin() * (0.52 + 0.07 * self.rnd(key + 0x23)),
                        0.74 + 0.18 * a.cos() + 0.04 * self.rnd(key + 0x25),
                        drift * 0.84,
                    ];
                    if self.detail == Detail::Stand {
                        self.coral_limb(joint, tip, [0.024, 0.0045], self.leaf, true);
                        let tie = add(mul(joint, 0.40), mul(tip, 0.60));
                        for side in [-1., 1.] {
                            let end = add(tie, [side * 0.095, 0.11, 0.]);
                            self.fan_twig(tie, end, 0.006, self.tip);
                        }
                        if let Some(prior) = previous {
                            self.fan_twig(prior, tie, 0.006, self.tip);
                        }
                        previous = Some(tie);
                        continue;
                    }
                    self.coral_limb(joint, knee, [0.031, 0.018], self.leaf, false);
                    self.coral_limb(knee, tip, [0.018, 0.0045], self.tip, true);
                    let count = self.count([1, 2, 3, 4, 5]);
                    let heading = normalize(sub(tip, knee));
                    let across = normalize([-heading[1], heading[0], 0.]);
                    for j in 0..count {
                        let t = 0.18 + 0.66 * j as f32 / count as f32;
                        let from = add(mul(knee, 1. - t), mul(tip, t));
                        for side in [-1., 1.] {
                            let reach = (0.088 + 0.080 * self.rnd(key * 11 + j as u32 + 0x92))
                                * (1. - 0.31 * t);
                            let end =
                                add(add(from, mul(across, side * reach)), mul(heading, 0.081));
                            self.fan_twig(
                                from,
                                end,
                                0.007 * (1. - 0.47 * t),
                                mix(self.leaf, self.tip, 0.44 + 0.42 * t),
                            );
                            if self.detail >= Detail::Mid {
                                let joint = add(mul(from, 0.36), mul(end, 0.64));
                                let tip =
                                    add(add(joint, mul(heading, 0.059)), mul(across, side * 0.025));
                                self.fan_twig(joint, tip, 0.0038, shade(self.tip, 1.04));
                            }
                        }
                    }
                    if let Some(prior) = previous {
                        self.fan_twig(prior, knee, 0.006, mix(self.leaf, self.tip, 0.38));
                    }
                    previous = Some(knee);
                }
            }
            Recipe::ForkAlga => {
                let species = self.root.species;
                let (reach, stalk, width) = match species {
                    Species::AntlerAlga => (0.22, 0.51, 0.045),
                    Species::BlueFork => (0.32, 0.41, 0.037),
                    Species::RedOgo => (0.34, 0.47, 0.023),
                    _ => (0.28, 0.43, 0.032),
                };
                let n = self.count([2, 4, 5, 7, 10]);
                for i in 0..n {
                    let key = i as u32;
                    let a = i as f32 * 2.399 + (self.rnd(key + 0x27) - 0.5) * 0.49;
                    let base = radial(
                        [0., -0.006, 0.],
                        a,
                        0.019 + 0.031 * self.rnd(key + 0x39),
                        0.,
                    );
                    let knee = radial(
                        base,
                        a,
                        reach * (0.70 + 0.43 * self.rnd(key + 0x48)),
                        stalk * (0.66 + 0.45 * self.rnd(key + 0x63)),
                    );
                    let size = width * (0.81 + 0.39 * self.rnd(key + 0x71));
                    self.coral_limb(base, knee, [size, size * 0.55], self.leaf, false);
                    for (k, side) in [-1., 1.].into_iter().enumerate() {
                        let fork_key = key * 11 + k as u32;
                        let az = a + side * (0.40 + 0.62 * self.rnd(fork_key + 0x94));
                        let tip = radial(
                            knee,
                            az,
                            0.14 + 0.22 * self.rnd(fork_key + 0x82),
                            0.20 + 0.22 * self.rnd(fork_key + 0x83),
                        );
                        self.coral_limb(
                            knee,
                            tip,
                            [size * 0.57, size * 0.14],
                            mix(self.leaf, self.tip, 0.52),
                            true,
                        );
                        if self.detail >= Detail::Mid
                            || (self.detail >= Detail::Far && species == Species::RedOgo)
                        {
                            let from = add(mul(knee, 0.42), mul(tip, 0.58));
                            let end = radial(
                                from,
                                az - side * 0.96,
                                0.095 + 0.07 * self.rnd(fork_key + 0xa7),
                                0.10 + 0.08 * self.rnd(fork_key + 0x81),
                            );
                            self.coral_limb(
                                from,
                                end,
                                [size * 0.27, size * 0.065],
                                shade(self.tip, 1.09),
                                true,
                            );
                        }
                    }
                }
            }
            Recipe::Sponge => self.cushion_sponge(),
            Recipe::Anemone => self.anemone(),
            Recipe::BrainCoral => self.brain_coral(),
            Recipe::SeaStar => {
                let center = self.point([0., 0.72, 0.], self.tip, Organ::Tissue, [0.5, 0.5]);
                let n = 5;
                for j in 0..n {
                    let a = j as f32 * TAU / 5.;
                    let tip = radial([0., 0., 0.], a, 2.9, 0.07);
                    let left = radial([0., 0., 0.], a - 0.49, 0.81, 0.03);
                    let right = radial([0., 0., 0.], a + 0.49, 0.81, 0.03);
                    let mid = radial([0., 0., 0.], a, 1.33, 0.54);
                    let l = self.point(
                        left,
                        self.leaf,
                        Organ::Tissue,
                        disk_project(left, [0.; 3], 2.9),
                    );
                    let r = self.point(
                        right,
                        shade(self.leaf, 0.7),
                        Organ::Tissue,
                        disk_project(right, [0.; 3], 2.9),
                    );
                    let m = self.point(
                        mid,
                        self.tip,
                        Organ::Tissue,
                        disk_project(mid, [0.; 3], 2.9),
                    );
                    let t = self.point(
                        tip,
                        shade(self.leaf, 0.9),
                        Organ::Tissue,
                        disk_project(tip, [0.; 3], 2.9),
                    );
                    self.mesh.tri(center, l, m);
                    self.mesh.tri(center, m, r);
                    self.mesh.tri(m, l, t);
                    self.mesh.tri(m, t, r);
                    if self.detail >= Detail::Mid {
                        self.sphere(
                            mid,
                            [0.13, 0.23, 0.13],
                            shade(self.leaf, 0.49),
                            Organ::Tissue,
                        );
                    }
                }
            }
            Recipe::SeaCucumber => {
                self.sphere([0., 0.28, 0.], [1.62, 0.58, 0.59], self.leaf, Organ::Tissue);
                for j in 0..self.count([4, 5, 8, 12, 18]) {
                    let t = (j as f32 + 0.5) / self.count([4, 5, 8, 12, 18]) as f32;
                    let a = j as f32 * 2.399;
                    let center = [
                        (2. * t - 1.) * 1.40,
                        0.37 + 0.42 * a.sin().abs(),
                        0.4 * a.cos(),
                    ];
                    self.sphere(center, [0.10, 0.17, 0.11], self.tip, Organ::Tissue);
                }
            }
            _ => unreachable!(),
        }
    }
}
fn pebble_mesh(mesh: &mut Mesh, root: &Root, radius: f32, detail: Detail) {
    let sides = detail.pick([5, 6, 7, 8, 9]);
    let color = mix(
        pigment(0x626a61),
        pigment(0xa9af96),
        unit(root.seed ^ 0x883),
    );
    let point = |mesh: &mut Mesh, x: f32, y: f32, z: f32, c: Rgb| {
        mesh.point(
            add(
                root.position,
                [x, y + root.slope[0] * x + root.slope[1] * z, z],
            ),
            c,
            0.,
            0.,
            Organ::Tissue,
            (
                PlantTexture::Surface,
                [0.5 + 0.5 * x / radius, 0.5 + 0.5 * z / radius],
            ),
        )
    };
    let tip = point(
        mesh,
        -radius * 0.19,
        radius * 0.42,
        radius * 0.12,
        shade(color, 1.16),
    );
    let first = mesh.positions.len() as u32 / 3;
    for i in 0..sides {
        let a = root.yaw + TAU * i as f32 / sides as f32;
        let r = radius * (0.76 + 0.24 * unit(root.seed ^ i as u32));
        point(
            mesh,
            r * a.cos(),
            -0.018,
            r * a.sin() * 0.74,
            shade(color, 0.74),
        );
        point(
            mesh,
            r * a.cos() * 0.74,
            radius * (0.19 + 0.10 * unit(root.seed ^ i as u32 ^ 0x414)),
            r * a.sin() * 0.57,
            shade(color, 0.91 + 0.17 * a.cos()),
        );
    }
    for i in 0..sides as u32 {
        let a = first + 2 * i;
        let b = first + 2 * ((i + 1) % sides as u32);
        mesh.quad(a, b, b + 1, a + 1);
        mesh.tri(tip, a + 1, b + 1);
    }
}
fn driftwood_mesh(mesh: &mut Mesh, root: &Root, detail: Detail) {
    let bark = mix(
        pigment(0x6b503a),
        pigment(0xa79b79),
        unit(root.seed ^ 0xa433),
    );
    let pale = pigment(0xc7b391);
    let mut painter = Painter {
        mesh,
        root,
        detail,
        h: root.height,
        stretch: 1.,
        leaf: bark,
        tip: pale,
        accent: pale,
        phase: 0.,
        flexibility: 0.,
    };
    // Half-buried tapered pieces, bleached cracks and a broken side fork.
    for (a, b, width, color) in [
        ([-0.48, 0.025, -0.05], [-0.12, 0.06, 0.02], 0.09, bark),
        ([-0.12, 0.06, 0.02], [0.22, 0.07, -0.008], 0.067, bark),
        ([0.22, 0.07, -0.008], [0.48, 0.09, 0.04], 0.046, pale),
        ([-0.12, 0.06, 0.02], [0.08, 0.14, 0.27], 0.055, bark),
        ([0.08, 0.14, 0.27], [0.19, 0.15, 0.37], 0.031, pale),
    ] {
        painter.stem(a, b, width, color, Organ::Tissue);
    }
}

fn generate(mesh: &mut Mesh, root: &Root, detail: Detail) {
    if root.strand == Some(Strand::Driftwood) {
        driftwood_mesh(mesh, root, detail);
        return;
    }
    if let Some(radius) = root.pebble {
        pebble_mesh(mesh, root, radius, detail);
        return;
    }
    if !root.visible() {
        return;
    }
    if let Some((profile, radius)) = root.surface {
        let start = mesh.positions.len();
        super::support::surface_patch(mesh, root, profile, radius, detail);
        for point in mesh.positions[start..].as_chunks_mut::<3>().0 {
            point[1] += root.slope[0] * (point[0] - root.position[0])
                + root.slope[1] * (point[2] - root.position[2]);
        }
        return;
    }
    let info = root.species.info();
    let growth = root.state.growth.clamp(0., 1.);
    let cut = (root.state.cut_height / root.height).clamp(0., 1.);
    let grazable = matches!(
        info.recipe,
        Recipe::Grass | Recipe::Straw | Recipe::Rosette | Recipe::Clove | Recipe::Dandelion
    ) || info.has(SpeciesInfo::BASAL);
    let established_tree = root.species == Species::Fig && root.height > 2.;
    let stage = if established_tree {
        // Growth represents replacement foliage on the established trunk
        // and permanent branches.
        1.
    } else if grazable {
        cut + (1. - cut) * growth
    } else {
        growth
    };
    if stage < 0.001 || (info.harvest == Harvest::Cut && root.state.fruit <= 0.) {
        return;
    }
    let height = root.height
        * stage
        * (1. - 0.09 * root.state.drought.clamp(0., 1.))
        * if info.harvest == Harvest::Cut {
            root.state.fruit
        } else {
            1.
        };
    let ripening = if info.recipe == Recipe::Grass {
        // A mature perennial pasture is still green at the base. Seasonal
        // senescence, drought and the distal straw tips carry the gold.
        ramp(0.63, 1., root.state.maturity) * 0.30
    } else if info.has(SpeciesInfo::CEREAL)
        || matches!(
            info.recipe,
            Recipe::Straw | Recipe::Reed | Recipe::Oats | Recipe::Wheat
        )
    {
        ramp(0.22, 0.91, root.state.maturity)
    } else {
        ramp(0.66, 1., root.state.maturity) * 0.36
    };
    let dry = (root.state.season.drying()
        * if info.has(SpeciesInfo::EVERGREEN) {
            0.4
        } else if root.state.cultivated {
            // Tended beds retain edible foliage through cold weather,
            // while their surrounding wild stand fully senesces.
            0.58
        } else {
            0.9
        })
    .max(root.state.drought.clamp(0., 1.) * 0.86);
    let age = ripening.max(dry).clamp(0., 1.);
    let lift = |rgb| pigment(rgb).map(|v| v * 0.26 + v.sqrt() * 0.74);
    let green = lift(info.green);
    let gold = lift(info.gold);
    let wet = 1. - 0.18 * root.state.wetness.clamp(0., 1.);
    let char = root.state.char.clamp(0., 1.);
    let soot = pigment(0x2c2520);
    let color = mix(
        shade(mix(green, gold, age), wet * (0.85 + root.vigor * 0.28)),
        soot,
        char * 0.84,
    );
    let accent = mix(lift(info.accent), soot, char * 0.48);
    let phase =
        root.position[0] * 0.723 + root.position[2] * 0.613 + unit(root.seed ^ 0x92ab) * 0.2;
    let mut painter = Painter {
        mesh,
        root,
        detail,
        h: height,
        stretch: (0.43 + 0.57 * ramp(0., 0.8, stage)) * if root.undergrowth { 1.64 } else { 1. },
        leaf: color,
        tip: mix(
            shade(mix(green, gold, (age + 0.30).min(1.)), wet * 1.14),
            soot,
            char * 0.70,
        ),
        accent,
        phase,
        flexibility: info.flex * root.exposure,
    };
    match info.recipe {
        Recipe::Grass
        | Recipe::Straw
        | Recipe::Wheat
        | Recipe::Barley
        | Recipe::Oats
        | Recipe::Millet
        | Recipe::Maize
        | Recipe::Reed
        | Recipe::Cattail => painter.grass(info.recipe),
        Recipe::Poppy
        | Recipe::Daisy
        | Recipe::Sunflower
        | Recipe::Cornflower
        | Recipe::Dandelion
        | Recipe::Umbel
        | Recipe::Spike
        | Recipe::Clove
        | Recipe::Pea
        | Recipe::FourPetal
        | Recipe::FivePetal
        | Recipe::Teasel
        | Recipe::Iris
        | Recipe::Rose => painter.flowers(info.recipe),
        Recipe::Rosette
        | Recipe::Cabbage
        | Recipe::Root
        | Recipe::Allium
        | Recipe::Broadleaf
        | Recipe::Butterbur
        | Recipe::Fern
        | Recipe::StrapFern
        | Recipe::Fiddlehead
        | Recipe::Horsetail
        | Recipe::Fruit
        | Recipe::Vine
        | Recipe::Hedge => painter.foliage(info.recipe),
        _ => painter.water(info.recipe),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlantMap {
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<u8>,
    pub channels: [&'static str; 4],
    pub repeat: bool,
}
/// Procedural material maps with the same semantic channels as the source
/// materials, in linear RGBA8. Hosts can build their own GPU textures.
pub fn get_plant_map(name: &str, size: u16, seed: u32) -> Option<PlantMap> {
    let (channels, repeat) = match name {
        "surface" => (["rosettes", "crust plates", "slope U", "slope V"], true),
        "climber" => (
            [
                "palmate veins",
                "leaflet veins",
                "leaf pigment",
                "tissue grain",
            ],
            false,
        ),
        "boxHedge" | "yewHedge" => (["leaf depth", "new growth", "fold", "leaf edge"], true),
        "produce" => (
            [
                "leaf veins",
                "leaf relief",
                "fruit streaks",
                "cuticle pores",
            ],
            false,
        ),
        "rootSkin" => (["scars", "grain", "eyes", "eye rim"], false),
        "gardenLeaf" => (["midrib", "puckering", "branch veins", "margin"], false),
        "strap" => (
            ["veins", "rib relief", "underside sori", "leaf edge"],
            false,
        ),
        "palmate" => (["veins", "rib relief", "mottling", "leaf edge"], false),
        "pad" => (["flecks", "radial veins", "petal folds", "leaf rim"], false),
        "reefSkin" => (["pore", "pore rim", "fine grain", "mottling"], true),
        "tissue" => (
            ["floret relief", "leaf veins", "petal folds", "pollen"],
            false,
        ),
        "vine" => (["leaf ribs", "tissue grain", "reserved", "bark"], true),
        _ => return None,
    };
    let size = size.clamp(4, 512);
    let mut rgba = Vec::with_capacity(size as usize * size as usize * 4);
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / (size - 1) as f32;
            let v = y as f32 / (size - 1) as f32;
            let key = seed ^ (x as u32) << 16 ^ y as u32;
            let grain = unit(key);
            let midrib = (1. - (u - 0.5).abs() * 38.).max(0.);
            let veins = (1. - ((v * 12. + (u - 0.5).abs() * 7.).fract() - 0.5).abs() * 7.).max(0.);
            let pores =
                (((u * 21.).fract() - 0.5).powi(2) + ((v * 21.).fract() - 0.5).powi(2)).sqrt();
            let rad = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            let radial = ((v - 0.5).atan2(u - 0.5) * 7.).sin().abs();
            let channels = match name {
                "reefSkin" | "rootSkin" | "surface" => [
                    (1. - pores * 4.).max(0.),
                    ramp(0.10, 0.29, pores) * (1. - ramp(0.29, 0.51, pores)),
                    grain,
                    0.5 + 0.5 * (u * 19. + v * 20.).sin(),
                ],
                "pad" | "palmate" => [
                    grain * grain,
                    1. - ramp(0., 0.17, radial),
                    0.5 + 0.5 * (rad * 28.).cos(),
                    ramp(0.36, 0.5, rad),
                ],
                "boxHedge" | "yewHedge" => [1. - pores.min(1.), grain, veins, radial],
                _ => [
                    midrib.max(veins * 0.59),
                    0.5 + 0.5 * (v * 25. + u * 9.).sin(),
                    veins,
                    grain * 0.7 + 0.3 * radial,
                ],
            };
            rgba.extend(channels.map(|c| (c.clamp(0., 1.) * 255.) as u8));
        }
    }
    Some(PlantMap {
        width: size,
        height: size,
        rgba,
        channels,
        repeat,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coral_tube_has_welded_tapered_tissue_and_algae_reaches_the_bed() {
        for detail in [
            Detail::Stand,
            Detail::Far,
            Detail::Mid,
            Detail::Near,
            Detail::Macro,
        ] {
            let mesh = painted(Species::BlueFork, detail, |painter| {
                painter.coral_limb(
                    [0., 0., 0.],
                    [0., 0.7, 0.],
                    [0.07, 0.013],
                    painter.leaf,
                    true,
                );
            });
            let sides = detail.pick([3, 4, 5, 6, 8]);
            assert_eq!(mesh.triangle_count(), sides * 3);
            assert_eq!(mesh.seams.len(), 2);
            assert!(mesh.normals().iter().all(|v| v.is_finite()));
            let points = mesh.positions.as_chunks::<3>().0;
            let diameter = |ring: &[[f32; 3]]| {
                ring.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max)
                    - ring.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min)
            };
            assert!(diameter(&points[..sides]) > 4. * diameter(&points[sides + 1..2 * sides + 1]));
            assert!(mesh.organs.iter().all(|&organ| organ == Organ::Tissue));
            let plate = painted(Species::TableCoral, detail, |painter| {
                painter.coral_plate([0., 0.6, 0.], 0.46, painter.leaf, 723);
            });
            assert_eq!(
                plate.triangle_count(),
                if detail == Detail::Stand {
                    18
                } else {
                    4 * detail.pick([6, 10, 12, 16, 22])
                }
            );
            for [a, b] in plate.positions.as_chunks::<3>().0[2..].as_chunks::<2>().0 {
                assert_eq!([a[0], a[2]], [b[0], b[2]]);
                assert!(a[1] > b[1] + 0.02);
            }
            for species in [Species::ScrollAlga, Species::ReefRose] {
                let mut root = Root::new(species, [0., -2., 0.], 1927);
                root.water_depth = 1.52;
                let mesh = get_plant_data(&root, detail);
                let points = mesh.positions.as_chunks::<3>().0;
                assert!(points.iter().any(|p| p[1] < -1.99));
                assert!(points.iter().all(|p| p[1] < -0.48));
            }
        }
    }

    #[test]
    fn pasture_blades_are_narrow_bowed_and_keep_the_tuft_face_budget() {
        for species in [Species::Meadow, Species::Painterly, Species::Lawn] {
            for undergrowth in [false, true] {
                let mut root = Root::new(species, [0.; 3], 17911);
                root.undergrowth = undergrowth;
                let counts = if undergrowth {
                    [4, 5, 7, 9, 12]
                } else {
                    [4, 6, 9, 12, 17]
                };
                for (i, detail) in [
                    Detail::Stand,
                    Detail::Far,
                    Detail::Mid,
                    Detail::Near,
                    Detail::Macro,
                ]
                .into_iter()
                .enumerate()
                {
                    let mesh = get_plant_data(&root, detail);
                    assert!(mesh.triangle_count() <= counts[i] * [2, 3, 4, 4, 4][i]);
                }
                let mesh = get_plant_data(&root, Detail::Near);
                let vertices = mesh.positions.as_chunks::<3>().0;
                let (blades, remainder) = vertices.as_chunks::<6>();
                assert!(remainder.is_empty());
                let mut arched = 0;
                for &[_, l, r, tip, sl, sr] in blades {
                    // Even undergrowth spreads as thin ribbons, never large
                    // spearheads wider than their individual crown height.
                    let width = (l[0] - r[0]).hypot(l[2] - r[2]);
                    let stretch = if undergrowth { 1.64 } else { 1. };
                    assert!(width < root.height * stretch * 0.12);
                    arched += usize::from(tip[1] < (sl[1] + sr[1]) * 0.5);
                }
                assert!(arched >= blades.len() / 3);
                root.state.maturity = 1.;
                let summer = get_plant_data(&root, Detail::Near);
                root.state.season = Season::Winter;
                let winter = get_plant_data(&root, Detail::Near);
                // Maturity alone must not turn a perennial base into straw.
                let base = summer.colors.as_chunks::<3>().0[0];
                assert!(base[1] > base[0]);
                assert_eq!(summer.positions, winter.positions);
                assert_ne!(summer.colors, winter.colors);
            }
        }
    }

    fn painted(species: Species, detail: Detail, emit: impl FnOnce(&mut Painter<'_>)) -> Mesh {
        let mut mesh = Mesh::default();
        let mut root = Root::new(species, [1., 0.2, -3.], 713);
        root.slope = [0.15, -0.25];
        emit(&mut Painter {
            mesh: &mut mesh,
            root: &root,
            detail,
            h: 0.8,
            stretch: 1.,
            leaf: [0.3, 0.5, 0.2],
            tip: [0.4, 0.6, 0.3],
            accent: [0.7, 0.4, 0.2],
            phase: 0.37,
            flexibility: 0.24,
        });
        mesh
    }

    fn check_chart(
        mesh: &Mesh,
        sides: u32,
        rings: u32,
        first: u32,
        bottom: u32,
        top: u32,
        reverse_quads: bool,
    ) {
        let stride = sides + 1;
        assert_eq!(mesh.triangle_count(), (2 * sides * rings) as usize);
        assert_eq!(mesh.seams.len(), (rings + 2 * (sides - 1)) as usize);
        let positions = mesh.positions.as_chunks::<3>().0;
        let colors = mesh.colors.as_chunks::<3>().0;
        let wind = mesh.wind.as_chunks::<2>().0;
        let uv = mesh.texcoords.as_chunks::<2>().0;
        let mut original: Vec<u32> = (0..positions.len() as u32).collect();
        for &[a, b] in &mesh.seams {
            let (a, b) = (a as usize, b as usize);
            assert_eq!(positions[a], positions[b]);
            assert_eq!(colors[a], colors[b]);
            assert_eq!(wind[a], wind[b]);
            assert_eq!(mesh.maps[a], mesh.maps[b]);
            assert_eq!(mesh.organs[a], mesh.organs[b]);
            assert_eq!(uv[a][1], uv[b][1]);
            assert_ne!(uv[a][0], uv[b][0]);
            original[b] = a as u32;
        }
        for row in 0..rings {
            let first = (first + row * stride) as usize;
            assert_eq!(uv[first][0], 0.);
            assert_eq!(uv[first + sides as usize][0], 1.);
            assert_eq!(positions[first], positions[first + sides as usize]);
        }
        for face in mesh.indices.as_chunks::<3>().0 {
            let u = face.map(|i| uv[i as usize][0]);
            let span =
                u.into_iter().fold(f32::MIN, f32::max) - u.into_iter().fold(f32::MAX, f32::min);
            assert!(span <= 1. / sides as f32 + 1e-6);
        }

        // Recover the original shared rings. Their indexed triangles must
        // match the pre-unwrap topology in order, including cap winding.
        let mut old = Vec::new();
        for i in 0..sides {
            let j = (i + 1) % sides;
            old.extend([bottom, first + i, first + j]);
            for row in 0..rings - 1 {
                let a = first + row * stride;
                let (b, c, d, e) = (a + i, a + j, a + i + stride, a + j + stride);
                if reverse_quads {
                    old.extend([b, d, e, b, e, c]);
                } else {
                    old.extend([b, c, e, b, e, d]);
                }
            }
            let last = first + (rings - 1) * stride;
            old.extend([top, last + j, last + i]);
        }
        let mut welded = mesh.clone();
        welded
            .indices
            .iter_mut()
            .for_each(|i| *i = original[*i as usize]);
        assert_eq!(welded.indices, old);
        welded.seams.clear();
        let expected = welded.normals();
        let actual = mesh.normals();
        let normals = actual.as_chunks::<3>().0;
        for (i, &a) in original.iter().enumerate() {
            assert_eq!(normals[i], normals[a as usize]);
            for (v, w) in normals[i]
                .iter()
                .zip(expected.as_chunks::<3>().0[a as usize])
            {
                assert!((v - w).abs() < 2e-6);
            }
        }
    }

    #[test]
    fn curved_organs_have_no_long_wrap_edges_and_keep_welded_normals() {
        let center = [0.13, 0.5, 0.04];
        let color = [0.4, 0.28, 0.6];
        for (detail, sides, rings) in [
            (Detail::Stand, 4, 1),
            (Detail::Far, 5, 1),
            (Detail::Mid, 6, 1),
            (Detail::Near, 7, 2),
            (Detail::Macro, 10, 4),
        ] {
            for (species, organ) in [
                (Species::Tomato, Organ::Fruit),
                (Species::BrainCoral, Organ::Tissue),
            ] {
                let mesh = painted(species, detail, |p| {
                    p.sphere(center, [0.17, 0.24, 0.19], color, organ);
                });
                check_chart(&mesh, sides, rings, 2, 0, 1, true);
            }
            let mesh = painted(Species::Cattail, detail, |p| {
                p.cattail_head(center, color, 1.23)
            });
            check_chart(&mesh, sides, 2, 1, 0, 1 + 2 * (sides + 1), true);
        }
        for (detail, sides) in [(Detail::Stand, 3), (Detail::Far, 4), (Detail::Mid, 5)] {
            let mesh = painted(Species::Lavender, detail, |p| {
                p.spike(center, 0.22, 0.09, color, true)
            });
            check_chart(&mesh, sides, 3, 1, 0, 1 + 3 * (sides + 1), false);
        }

        let head = painted(Species::Cattail, Detail::Near, |p| {
            p.cattail_head(center, color, 1.23)
        });
        let fruit = painted(Species::Tomato, Detail::Macro, |p| {
            p.sphere(center, [0.17, 0.24, 0.19], color, Organ::Fruit);
        });
        let mut combined = head.clone();
        combined.append(fruit.clone());
        let offset = head.maps.len() as u32;
        for (&[a, b], &[c, d]) in combined.seams[head.seams.len()..].iter().zip(&fruit.seams) {
            assert_eq!([a, b], [c + offset, d + offset]);
        }
        assert_eq!(
            combined.normals(),
            [head.normals(), fruit.normals()].concat()
        );
    }
}
