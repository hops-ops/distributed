//! Trees and ferns. The wood is modelled down to the boughs; each bough carries
//! flat sprays, and a renderer cuts the twigs and leaves out of a spray in its
//! shader, so a leafy branch costs a dozen triangles.
use super::{
    add, blend, objects::curved_limb, tint, Color, Mesh, Placement, Point, Random, Region, Surface,
};
use std::f32::consts::{PI, TAU};

/// What grows. A renderer knows by it how to cut a spray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Plant {
    /// The beeches and oaks of an old wood.
    Ancient,
    Elm,
    Oak,
    Birch,
    Acacia,
    /// The low tree of an orchard.
    Fig,
    Pine,
    Spruce,
    Fern,
}

impl Plant {
    /// A tree as it grows in a region.
    pub fn of(region: Region, rng: &mut Random) -> Self {
        if region == Region::Highlands || (region == Region::Forest && rng.sample() < 0.3) {
            return if rng.sample() < 0.68 {
                Self::Spruce
            } else {
                Self::Pine
            };
        }
        let roll = rng.sample();
        match region {
            Region::Steppe => Self::Acacia,
            Region::Forest if roll < 0.72 => Self::Oak,
            Region::Forest => Self::Birch,
            _ if roll > 0.78 => Self::Birch,
            _ => Self::Elm,
        }
    }

    /// Whether the leaves stay through the winter.
    pub fn evergreen(self) -> bool {
        matches!(self, Self::Pine | Self::Spruce)
    }
}

/// Rows along a spray and across it.
const ROWS: usize = 5;
const COLUMNS: usize = 3;
/// So many vertices has a spray. They follow one another in the mesh.
pub const SHEET: usize = ROWS * COLUMNS;
/// Length and half the width of a spray, in the units that its leaves are
/// measured in. An old tree has sprays of about that many metres, and a young
/// one smaller sprays with smaller leaves.
pub const SPRAY: [f32; 2] = [3.2, 1.2];
/// So many patterns of twigs has each kind.
const PATTERNS: usize = 64;

/// Where each vertex lies on its spray: across it from its stem, plus 8 times
/// the number of the spray, and along it from its foot. Every kind of plant has
/// 64 numbers, in the order of `Plant`. For wood the second value is negative:
/// one less than the height above the root turned upside down. The fronds of
/// ferns are a unit long and two units wide.
pub fn spray_uv(mesh: &Mesh) -> Vec<f32> {
    let mut uv = vec![0.; 2 * mesh.materials.len()];
    for place in &mesh.placements {
        let plant = place.plant.unwrap_or(Plant::Ancient);
        let start = place.vertices.start;
        let mut leaf = 0;
        for vertex in place.vertices.clone() {
            let (spray, i) = (leaf / (ROWS * COLUMNS), leaf % (ROWS * COLUMNS));
            let number = plant as usize * PATTERNS + (start / 7 + spray) % PATTERNS;
            let at = if mesh.materials[vertex] == Surface::Foliage {
                leaf += 1;
                let across = 2. * (i % COLUMNS) as f32 / (COLUMNS - 1) as f32 - 1.;
                let along = (i / COLUMNS) as f32 / (ROWS - 1) as f32;
                let [long, wide] = if plant == Plant::Fern { [1.; 2] } else { SPRAY };
                [8. * number as f32 + wide * across, long * along]
            } else {
                let height = mesh.positions[3 * vertex + 1] - place.elevation;
                [8. * number as f32, -1. - height.max(0.)]
            };
            uv[2 * vertex..2 * vertex + 2].copy_from_slice(&at);
        }
    }
    uv
}

/// A leafy sheet from `root` towards `turn`. The shape gives how far along,
/// up and across it lies, from its foot (0 to 1) and its stem (-1 to 1).
fn sheet(
    mesh: &mut Mesh,
    root: Point,
    turn: f32,
    [shade, sun]: [Color; 2],
    shape: impl Fn(f32, f32) -> Point,
) {
    let (s, c) = turn.sin_cos();
    let first = mesh.materials.len() as u32;
    for row in 0..ROWS {
        let t = row as f32 / (ROWS - 1) as f32;
        for column in 0..COLUMNS {
            let u = 2. * column as f32 / (COLUMNS - 1) as f32 - 1.;
            let [along, height, across] = shape(t, u);
            let offset = [c * along - s * across, height, s * along + c * across];
            mesh.positions.extend(add(root, offset));
            mesh.colors.extend(blend(shade, sun, t));
            mesh.materials.push(Surface::Foliage);
        }
    }
    let across = COLUMNS as u32;
    for row in 0..ROWS as u32 - 1 {
        for column in 0..across - 1 {
            let a = first + row * across + column;
            mesh.indices
                .extend([a, a + 1, a + across + 1, a, a + across + 1, a + across]);
        }
    }
}

/// Points on the stems of all sprays, where fruit can hang.
pub fn twigs(mesh: &Mesh) -> Vec<Point> {
    let leaves = (0..mesh.materials.len()).filter(|&i| mesh.materials[i] == Surface::Foliage);
    leaves
        .skip(2 * COLUMNS + COLUMNS / 2)
        .step_by(SHEET)
        .map(|i| [0, 1, 2].map(|axis| mesh.positions[3 * i + axis]))
        .collect()
}

/// A fern at `origin`: a ring of fronds about `long` metres long that rise and
/// arch over.
pub fn fern(mesh: &mut Mesh, origin: Point, long: f32, seed: u32) {
    let start = mesh.materials.len();
    let mut rng = Random::new(seed);
    let turn = rng.range(0., TAU);
    let count = 6 + (rng.sample() * 5.) as u32;
    let light = rng.range(0.8, 1.2);
    let green = [[0.055, 0.105, 0.028], [0.19, 0.30, 0.072]].map(|c| tint(c, light));
    for i in 0..count {
        let a = turn + TAU * (i as f32 + rng.range(-0.3, 0.3)) / count as f32;
        let long = long * rng.range(0.75, 1.1);
        let steep = rng.range(0.75, 1.05);
        let droop = rng.range(0.55, 0.8);
        sheet(mesh, origin, a, green, |t, u| {
            let out = long * (0.24 * t + 0.6 * t * t);
            let up = long * (steep * t - droop * t * t);
            [out, up - 0.035 * long * u * u, 0.21 * long * u]
        });
    }
    place(mesh, start, origin, 0., Plant::Fern);
}

fn place(mesh: &mut Mesh, start: usize, origin: Point, radius: f32, plant: Plant) {
    mesh.placements.push(Placement {
        vertices: start..mesh.materials.len(),
        center: [origin[0], origin[2]],
        radius,
        elevation: origin[1],
        plant: Some(plant),
    });
}

/// How a tree is built. Lengths are shares of its height.
struct Habit {
    /// Metres, for the thinnest and for the thickest stem.
    tall: [f32; 2],
    /// Where the lowest limb leaves the stem.
    fork: f32,
    limbs: usize,
    /// How far the lowest limb goes.
    reach: f32,
    /// How high the lowest limb ends, and the highest.
    ends: [f32; 2],
    /// Length of a spray, and how far it may be turned about its stem.
    spray: f32,
    tumble: f32,
    /// Half the width of the stem, as a share of the radius of its site.
    bole: f32,
    bark: Color,
    /// Leaves in the shade of the crown and at its edge.
    leaves: [Color; 2],
}

impl Plant {
    fn habit(self, rng: &mut Random) -> Habit {
        let elm = Habit {
            tall: [6.4, 9.6],
            fork: 0.31,
            limbs: 5,
            reach: 0.23,
            ends: [0.60, 0.90],
            spray: 0.185,
            tumble: 0.9,
            bole: 0.40,
            bark: [0.17, 0.135, 0.10],
            leaves: [[0.085, 0.125, 0.036], [0.165, 0.235, 0.058]],
        };
        match self {
            Self::Ancient => Habit {
                tall: [11.5, 14.],
                fork: 0.385,
                limbs: 6,
                reach: 0.33,
                ends: [0.63, 0.87],
                spray: 0.235,
                tumble: 0.4,
                bole: 0.44,
                // Beech, oak and the odd one that turns early.
                leaves: match (rng.sample() * 8.) as u32 {
                    0..=3 => [[0.095, 0.165, 0.040], [0.24, 0.34, 0.080]],
                    4..=6 => [[0.075, 0.14, 0.044], [0.185, 0.29, 0.085]],
                    _ => [[0.19, 0.20, 0.050], [0.43, 0.38, 0.10]],
                },
                ..elm
            },
            Self::Oak => Habit {
                tall: [7., 10.],
                fork: 0.29,
                reach: 0.23,
                ends: [0.50, 0.86],
                bole: 0.42,
                bark: [0.15, 0.125, 0.095],
                leaves: [[0.070, 0.105, 0.034], [0.150, 0.205, 0.058]],
                ..elm
            },
            Self::Birch => Habit {
                tall: [8., 11.5],
                fork: 0.27,
                limbs: 6,
                reach: 0.13,
                ends: [0.48, 0.95],
                spray: 0.15,
                bole: 0.29,
                bark: [0.62, 0.60, 0.54],
                leaves: [[0.105, 0.150, 0.038], [0.205, 0.275, 0.066]],
                ..elm
            },
            Self::Acacia => Habit {
                tall: [5.2, 7.2],
                fork: 0.40,
                reach: 0.33,
                ends: [0.84, 0.93],
                spray: 0.23,
                tumble: 0.25,
                bole: 0.34,
                bark: [0.19, 0.145, 0.10],
                leaves: [[0.105, 0.130, 0.048], [0.215, 0.250, 0.088]],
                ..elm
            },
            Self::Fig => Habit {
                tall: [4.4, 5.6],
                fork: 0.42,
                limbs: 6,
                reach: 0.28,
                ends: [0.74, 0.94],
                spray: 0.22,
                tumble: 0.5,
                bole: 0.38,
                bark: [0.215, 0.200, 0.175],
                leaves: [[0.080, 0.122, 0.036], [0.165, 0.240, 0.062]],
            },
            Self::Pine => Habit {
                tall: [8., 12.],
                fork: 0.44,
                limbs: 6,
                reach: 0.17,
                ends: [0.60, 0.95],
                spray: 0.14,
                tumble: 0.8,
                bole: 0.33,
                bark: [0.21, 0.130, 0.085],
                leaves: [[0.074, 0.098, 0.046], [0.178, 0.226, 0.096]],
            },
            Self::Spruce => Habit {
                tall: [8.5, 13.],
                fork: 0.,
                limbs: 0,
                reach: 0.20,
                bole: 0.34,
                bark: [0.155, 0.115, 0.088],
                leaves: [[0.066, 0.096, 0.040], [0.172, 0.236, 0.086]],
                ..elm
            },
            Self::Elm | Self::Fern => elm,
        }
    }
}

/// Grow a tree from its root collar at `origin`. Everything below head height
/// stays within `r` of it.
pub fn tree(mesh: &mut Mesh, plant: Plant, origin: Point, r: f32, seed: u32) {
    let start = mesh.materials.len();
    let mut rng = Random::new(seed);
    let habit = plant.habit(&mut rng);
    let bark = tint(habit.bark, rng.range(0.85, 1.12));
    let light = rng.range(0.86, 1.14);
    let leaves = habit.leaves.map(|c| tint(c, light));
    let turn = rng.range(0., TAU);
    let polar = |a: f32, out: f32, up: f32| [a.cos() * out, up, a.sin() * out];
    let stout = if plant == Plant::Ancient {
        rng.sample()
    } else {
        ((r - 0.45) / 0.4).clamp(0., 1.)
    };
    let tall = (habit.tall[0] + stout * (habit.tall[1] - habit.tall[0])) * rng.range(0.94, 1.06);
    let lean = tall * rng.range(0.008, 0.04);
    let bow = rng.range(-0.02, 0.02) * tall;
    let axis = |t: f32| {
        let side = polar(turn + 1.6, bow * (PI * t.max(0.)).sin(), 0.);
        add(add(origin, side), polar(turn, lean * t, tall * t))
    };

    // The bole flares into buttresses that run out between the roots.
    const SIDES: usize = 13;
    let heights = [
        -0.35 / tall,
        0.12 / tall,
        0.5 / tall,
        1.1 / tall,
        0.2,
        0.33,
        0.46,
        0.74,
        1.,
    ];
    let taper = |t: f32| habit.bole * r * (1. - t.max(0.)).powf(0.8);
    let first = mesh.materials.len();
    let widths = heights.map(|t| taper(t) + 0.012);
    curved_limb(mesh, &heights.map(axis), &widths, SIDES, bark);
    for (ring, flare) in [0.42, 0.34, 0.17, 0.05].into_iter().enumerate() {
        for side in 0..SIDES {
            let i = 3 * (first + ring * SIDES + side);
            let [x, _, z] = axis(heights[ring]);
            let a = (mesh.positions[i + 2] - z).atan2(mesh.positions[i] - x);
            let buttress = 0.5 + 0.5 * (5. * a + turn).cos();
            let out = flare * r * (0.25 + 0.75 * buttress * buttress);
            mesh.positions[i] += out * a.cos();
            mesh.positions[i + 2] += out * a.sin();
        }
    }

    if plant.evergreen() {
        // Below the living boughs the dead ones stay on for years.
        for i in 0..7 {
            let up = 2.3 + 0.22 * i as f32 * rng.range(0.8, 1.2);
            let foot = axis(up / tall);
            let a = turn + 2.4 * i as f32;
            let long = rng.range(0.3, 1.1);
            let end = add(foot, polar(a, long, long * rng.range(-0.15, 0.2)));
            curved_limb(mesh, &[foot, end], &[0.022, 0.005], 3, tint(bark, 0.9));
        }
    }
    if plant == Plant::Spruce {
        // Whorls of boughs: the old ones hang and lift their ends, the young
        // ones rise. Each one is bent down on both sides of its stem.
        let mut up = 3.3;
        while up < tall - 0.25 {
            let k = up / tall;
            let long = tall * habit.reach * (1. - k).powf(0.78) + 0.16;
            let count = if k < 0.7 { 6 } else { 4 };
            let whorl = turn + up * 7.1;
            for i in 0..count {
                let a = whorl + TAU * (i as f32 + rng.range(-0.28, 0.28)) / count as f32;
                let long = long * rng.range(0.68, 1.16);
                let foot = axis(k + rng.range(-0.012, 0.012));
                let rise = 0.95 * k - 0.42 + rng.range(-0.12, 0.12);
                let fold = 0.85 - 0.5 * k;
                let leaves = leaves.map(|c| tint(c, rng.range(0.85, 1.15)));
                sheet(mesh, foot, a, leaves, |t, u| {
                    let wide = long * 0.40 * u;
                    let hang = (rise - 0.18) * t + 0.30 * t * t * t;
                    [long * t, long * hang - fold * wide.abs(), 0.9 * wide]
                });
            }
            up += (0.30 + 0.24 * (1. - k)) * rng.range(0.85, 1.15);
        }
        // The leader: three narrow sprays that stand up.
        for i in 0..3 {
            let a = turn + TAU * i as f32 / 3.;
            sheet(mesh, axis(0.93), a, leaves, |t, u| {
                [0.16 * t * (1. - t), 0.1 * tall * t, 0.17 * u]
            });
        }
    } else {
        let mut bough = |mesh: &mut Mesh, foot: Point, a: f32, long: f32, thick: f32| {
            let rise = rng.range(0.02, 0.3) + 0.35 * habit.tumble * rng.sample();
            let middle = add(foot, polar(a, 0.5 * long, 0.5 * long * rise + 0.1));
            let end = add(foot, polar(a + 0.12, long, long * rise - 0.1));
            let widths = [thick, 0.6 * thick, 0.012];
            curved_limb(mesh, &[foot, middle, end], &widths, 4, bark);
            for (at, side) in [(middle, 0.85), (middle, -0.85), (end, 0.)] {
                let long = tall * habit.spray * rng.range(0.83, 1.17);
                let wide = long * SPRAY[1] / SPRAY[0];
                let rise = rng.range(0.05, 0.35) + 0.6 * habit.tumble * rng.range(-0.5, 1.);
                let (s, c) = (1.4 * habit.tumble * rng.range(-1., 1.)).sin_cos();
                let light = rng.range(0.85, 1.12);
                let leaves = leaves.map(|c| tint(c, light));
                let a = a + side + rng.range(-0.25, 0.25);
                sheet(mesh, at, a, leaves, |t, u| {
                    let height = long * (rise * t - 0.46 * t * t) - 0.22 * wide * u * u;
                    [long * t, height + wide * u * s, wide * u * c]
                });
            }
        };
        // Great limbs rise steeply, then level out under the light.
        for i in 0..habit.limbs {
            let k = i as f32 / habit.limbs as f32;
            let a = turn + TAU * k * 2. + 0.5 * k;
            let foot = axis(habit.fork + 0.4 * (1. - habit.fork) * k);
            let end = tall * (habit.ends[0] + (habit.ends[1] - habit.ends[0]) * k);
            let out = tall * habit.reach * (1. - 0.27 * k);
            let at = |t: f32| {
                let high = (end - foot[1] + origin[1]) * (1. - (1. - t) * (1. - t));
                add(foot, polar(a + 0.35 * t * t, out * t, high))
            };
            let thick = 0.48 * habit.bole * r * (1. - 0.33 * k);
            let points = [0., 0.2, 0.45, 0.72, 1.].map(at);
            let radii = [1., 0.78, 0.55, 0.33, 0.1].map(|w| w * thick);
            curved_limb(mesh, &points, &radii, 6, bark);
            for (j, t) in [0.38, 0.56, 0.74, 0.88, 1.].into_iter().enumerate() {
                let side = [0.95, -0.95, 0.8, -0.8, 0.][j];
                let long = tall * (0.56 - 0.25 * t) * habit.reach;
                bough(mesh, at(t), a + 0.35 * t + side, long, 0.36 * thick);
            }
        }
        for j in 0..7 {
            let t = j as f32 / 6.;
            let long = tall * habit.reach * (0.43 - 0.3 * t);
            let a = turn + 2.4 * j as f32;
            bough(mesh, axis(0.74 + 0.26 * t), a, long, 0.05 * r * (1.2 - t));
        }
    }
    // Whoever walks below keeps the lowest leaves out of the way.
    let head = origin[1] + if plant == Plant::Ancient { 2.25 } else { 1.95 };
    for i in start..mesh.materials.len() {
        if mesh.materials[i] == Surface::Foliage {
            mesh.positions[3 * i + 1] = mesh.positions[3 * i + 1].max(head);
        }
    }
    darken(mesh, start);
    place(mesh, start, origin, r, plant);
}

/// Little light gets to the inside of a crown and to its lower side.
fn darken(mesh: &mut Mesh, start: usize) {
    let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
    let leafy = |mesh: &Mesh, i: usize| mesh.materials[i] == Surface::Foliage;
    for i in (start..mesh.materials.len()).filter(|&i| leafy(mesh, i)) {
        for axis in 0..3 {
            low[axis] = low[axis].min(mesh.positions[3 * i + axis]);
            high[axis] = high[axis].max(mesh.positions[3 * i + axis]);
        }
    }
    for i in start..mesh.materials.len() {
        let q: Point = std::array::from_fn(|k| {
            let half = 0.5 * (high[k] - low[k]);
            (mesh.positions[3 * i + k] - low[k]) / half - 1.
        });
        if q[1] < -1. {
            continue;
        }
        let out = q.iter().map(|v| v * v).sum::<f32>().min(1.);
        let light = (0.42 + 0.50 * out + 0.16 * q[1]).clamp(0.3, 1.);
        for v in &mut mesh.colors[3 * i..3 * i + 3] {
            *v *= light;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREES: [Plant; 8] = [
        Plant::Ancient,
        Plant::Elm,
        Plant::Oak,
        Plant::Birch,
        Plant::Acacia,
        Plant::Fig,
        Plant::Pine,
        Plant::Spruce,
    ];

    #[test]
    fn crowns_spread_above_a_head_and_feet_keep_to_their_site() {
        for (seed, plant) in (0..160).zip(TREES.into_iter().cycle()) {
            let old = plant == Plant::Ancient;
            let r = if old { 0.95 } else { 0.45 } + 0.4 * (seed as f32 / 160.);
            let origin = [3., 0.4, -2.];
            let mut mesh = Mesh::default();
            tree(&mut mesh, plant, origin, r, seed);
            let uv = spray_uv(&mesh);
            assert_eq!(uv.len(), 2 * mesh.materials.len());
            assert!(mesh.indices.len() / 3 < 3200, "{}", mesh.indices.len() / 3);
            let (head, wide) = if old {
                (2.2, 6. ..10.)
            } else {
                (1.9, 1.2..5.6)
            };
            let (mut reach, mut sectors) = (0_f32, 0_u8);
            for (i, p) in mesh.positions.as_chunks::<3>().0.iter().enumerate() {
                assert!(p.iter().all(|v| v.is_finite()));
                let q = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
                let out = q[0].hypot(q[2]);
                let leaf = mesh.materials[i] == Surface::Foliage;
                assert_eq!(leaf, uv[2 * i + 1] >= 0.);
                let kind = (uv[2 * i] / 8. + 0.5) as usize / PATTERNS;
                assert_eq!(kind, plant as usize);
                reach = reach.max(out);
                assert!(
                    q[1] > head || (!leaf && out <= 1.1 * r),
                    "{plant:?} {seed}: {q:?} {r}"
                );
                if leaf && out > 0.8 {
                    sectors |= 1 << ((q[2].atan2(q[0]).rem_euclid(TAU) * 8. / TAU) as u8 % 8);
                }
            }
            assert!(wide.contains(&reach), "{plant:?} {seed}: {reach}");
            assert_eq!(sectors, u8::MAX, "bare side on {plant:?} {seed}");
        }
    }

    #[test]
    fn figs_hang_in_the_crown_as_many_as_there_is_fruit() {
        use crate::botany::{figs, Detail, Root, Species};
        for seed in 0..12 {
            let origin = [3., 0.4, -2.];
            let mut mesh = Mesh::default();
            tree(&mut mesh, Plant::Fig, origin, 0.49, seed);
            let twigs = twigs(&mesh);
            let mut root = Root::new(Species::Fig, origin, seed);
            root.height = 3.3;
            let mut hang = |fruit| {
                root.state.fruit = fruit;
                figs(&root, &twigs, Detail::Near).positions
            };
            assert!(hang(0.).is_empty());
            let (some, all) = (hang(0.4), hang(1.));
            assert!(!some.is_empty() && some.len() < all.len());
            for p in all.as_chunks::<3>().0 {
                let near = |q: &Point| (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f32>();
                let gap = twigs.iter().map(near).fold(f32::MAX, f32::min).sqrt();
                assert!(gap < 0.45 && p[1] > origin[1] + 1.4, "{seed}: {p:?} {gap}");
            }
        }
    }

    #[test]
    fn a_fern_arches_over_its_root_and_counts_its_fronds_apart_from_the_leaves() {
        let mut mesh = Mesh::default();
        tree(&mut mesh, Plant::Ancient, [0.; 3], 1., 3);
        let trunk = mesh.materials.len();
        fern(&mut mesh, [5., 1., 0.], 1.2, 9);
        let uv = spray_uv(&mesh);
        for (i, p) in mesh.positions.as_chunks::<3>().0.iter().enumerate() {
            let first = (8 * PATTERNS * Plant::Fern as usize) as f32 - 4.;
            assert_eq!(uv[2 * i] > first, i >= trunk);
            if i >= trunk {
                assert!((0. ..=1.).contains(&uv[2 * i + 1]));
                assert!((p[0] - 5.).hypot(p[2]) < 1.5 && (0.9..1.9).contains(&p[1]));
            }
        }
    }
}
