//! Trees and ferns. The wood is modelled down to the boughs. Each bough ends in a
//! tuft of sprays, and a renderer cuts the twigs and leaves out of a spray in its
//! shader, so a leafy branch costs a dozen triangles.
use super::{
    add, blend, cross, objects::curved_limb, scaled, tint, unit, Color, Mesh, Placement, Point,
    Random, Region, Surface,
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
    /// It climbs the others.
    Ivy,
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
        matches!(self, Self::Pine | Self::Spruce | Self::Ivy)
    }
}

/// Rows along a spray and across it.
const ROWS: usize = 4;
pub const COLUMNS: usize = 3;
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

/// A leafy sheet from `root`. The shape gives how far along each of the axes it
/// lies, from its foot (0 to 1) and its stem (-1 to 1).
fn sheet(
    mesh: &mut Mesh,
    root: Point,
    axes: [Point; 3],
    [shade, sun]: [Color; 2],
    shape: impl Fn(f32, f32) -> Point,
) {
    let first = mesh.materials.len() as u32;
    for row in 0..ROWS {
        let t = row as f32 / (ROWS - 1) as f32;
        for column in 0..COLUMNS {
            let u = 2. * column as f32 / (COLUMNS - 1) as f32 - 1.;
            let at = axes.into_iter().zip(shape(t, u));
            let at = at.fold(root, |at, (axis, far)| add(at, scaled(axis, far)));
            mesh.positions.extend(at);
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

/// Out towards `turn`, up, and across.
fn level(turn: f32) -> [Point; 3] {
    let (s, c) = turn.sin_cos();
    [[c, 0., s], [0., 1., 0.], [-s, 0., c]]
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
        sheet(mesh, origin, level(a), green, |t, u| {
            let out = long * (0.24 * t + 0.6 * t * t);
            let up = long * (steep * t - droop * t * t);
            [out, up - 0.035 * long * u * u, 0.21 * long * u]
        });
    }
    place(mesh, start, origin, 0., Plant::Fern);
}

/// Clumps of ferns in the moss of an old stem, from `low` up to `high`, on the side that
/// stays damp. After the gardens on the trees of Ravine,
/// <https://github.com/diffusionstudio/procedural-webgpu-vegitation>.
fn polypody(
    mesh: &mut Mesh,
    bark: impl Fn(f32, f32, f32) -> Point,
    [low, high]: [f32; 2],
    rng: &mut Random,
) {
    let damp = rng.range(0., TAU);
    let clumps = 3 + (rng.sample() * 3.) as usize;
    for i in 0..clumps {
        let up = low + (high - low) * (i as f32 + rng.sample()) / clumps as f32;
        let a = damp + rng.range(-1.1, 1.1);
        let light = rng.range(0.85, 1.2);
        let size = rng.range(0.45, 0.8);
        for k in 0..5 + (rng.sample() * 5.) as usize {
            let aside = rng.range(-0.22, 0.22);
            let foot = bark(up + rng.range(-0.10, 0.10), a + aside, -0.02);
            let long = size * rng.range(0.6, 1.1);
            let steep = rng.range(0.25, 0.95);
            let green = [[0.042, 0.070, 0.024], [0.140, 0.195, 0.066]];
            let green = green.map(|c| tint(c, light * rng.range(0.9, 1.1)));
            // They spread like a hand and hang down under their own weight.
            let turn = a + 0.55 * (k as f32 % 5. - 2.) + rng.range(-0.25, 0.25);
            sheet(mesh, foot, level(turn), green, |t, u| {
                let hang = long * (steep * t - 1.15 * t * t);
                let out = long * (0.62 * t + 0.16 * t * t);
                [out, hang - 0.05 * long * u * u, 0.20 * long * u]
            });
        }
    }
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

/// Ivy on the stem of a tree up to `top`, and hanging from its `limbs` down to `head`.
/// The bark so high, in that direction and so far off it is `bark`, and `girth` its
/// radius. The heights are over the root, but those of the limbs.
fn ivy(
    mesh: &mut Mesh,
    bark: impl Fn(f32, f32, f32) -> Point,
    girth: impl Fn(f32) -> f32,
    limbs: &[Point],
    [top, head]: [f32; 2],
    rng: &mut Random,
) {
    const STEM: Color = [0.25, 0.205, 0.155];
    const AXES: [Point; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let green = [[0.040, 0.078, 0.027], [0.112, 0.190, 0.056]];
    let leaves = |rng: &mut Random| {
        let light = rng.range(0.8, 1.2);
        green.map(|c| tint(c, light))
    };
    let turn = rng.range(0., TAU);
    for i in 0..5 {
        let a = turn + TAU * (i as f32 + rng.range(-0.3, 0.3)) / 5.;
        let top = top * rng.range(0.25, 1.);
        let wind = rng.range(-0.25, 0.25);
        let way = |up: f32| a + wind * up + 0.16 * (2.3 * up + a).sin();
        // Old stems are as thick as an arm.
        let thick = rng.range(0.012, 0.034);
        let at = |k: usize| {
            bark(
                top * k as f32 / 7. - 0.1,
                way(top * k as f32 / 7.),
                0.4 * thick,
            )
        };
        let widths = std::array::from_fn::<_, 8, _>(|k| thick * (1. - 0.12 * k as f32));
        curved_limb(mesh, &std::array::from_fn::<_, 8, _>(at), &widths, 4, STEM);
        let mut up = rng.range(0., 0.5);
        while up < top {
            // A wider one would cut through the stem.
            let half = 0.75 * girth(up) * rng.range(0.8, 1.1);
            let long = half * SPRAY[0] / SPRAY[1];
            let off = rng.range(0.035, 0.08);
            let lean = rng.range(-0.3, 0.3);
            sheet(mesh, [0.; 3], AXES, leaves(rng), |t, u| {
                // Its leaves hang down, over the next one.
                let high = up + long * (1. - t);
                let aside = (half * u + lean * (high - up)) / girth(high);
                bark(high, way(up) + aside, off + 0.04 * t * (1. + u * u))
            });
            up += (long * rng.range(0.5, 0.75)).max(0.4);
        }
    }
    if limbs.is_empty() {
        return;
    }
    let pick = |rng: &mut Random| limbs[(rng.sample() * limbs.len() as f32) as usize % limbs.len()];
    // Lianas swing from limb to limb.
    for _ in 0..2 {
        let (a, b) = (pick(rng), pick(rng));
        let sag = rng.range(0.6, 2.2).min(a[1].min(b[1]) - head);
        if a == b || sag < 0.2 {
            continue;
        }
        let at = |k: usize| {
            let t = k as f32 / 8.;
            add(blend(a, b, t), [0., -4. * sag * t * (1. - t), 0.])
        };
        let thick = rng.range(0.018, 0.036);
        curved_limb(
            mesh,
            &std::array::from_fn::<_, 9, _>(at),
            &[thick; 9],
            4,
            STEM,
        );
    }
    for _ in 0..3 {
        let from = pick(rng);
        let long = (from[1] - head) * rng.range(0.35, 0.9);
        let sway = [rng.range(-0.12, 0.12), rng.range(-0.12, 0.12)];
        let at = |down: f32| {
            let aside = (3. * down / long).sin() * down.min(1.);
            add(from, [sway[0] * aside, -down, sway[1] * aside])
        };
        let points = [0., 0.33, 0.66, 1.].map(|t| at(t * long));
        curved_limb(mesh, &points, &[0.013, 0.010, 0.007, 0.003], 3, STEM);
        let mut down = rng.range(0.1, 0.5);
        let mut turn = rng.range(0., TAU);
        while down < long - 0.3 {
            let size = (long - down).min(rng.range(0.6, 0.85));
            let half = size * SPRAY[1] / SPRAY[0];
            sheet(mesh, at(down), level(turn), leaves(rng), |t, u| {
                [0.14 * size * (2. * t - t * t), -size * t, half * u]
            });
            down += 0.55 * size;
            turn += 2.4;
        }
    }
}

/// How a tree is built. Lengths are shares of its height.
struct Habit {
    /// Metres, for the thinnest and for the thickest stem.
    tall: [f32; 2],
    /// Where the lowest limb leaves the stem, and where the leaves begin.
    fork: f32,
    foot: f32,
    /// Half the width of the crown, and how high up in it that is.
    reach: f32,
    waist: f32,
    limbs: usize,
    /// The crown is made of so many tufts, with so many sprays in each.
    tufts: [usize; 2],
    /// The radius of a tuft as a share of `reach`.
    tuft: f32,
    /// How far tufts gather around the ends of the limbs, with sky between them,
    /// from the even spread of 0.
    billow: f32,
    /// How far a spray bends down.
    droop: f32,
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
            fork: 0.24,
            foot: 0.24,
            reach: 0.42,
            waist: 0.42,
            limbs: 6,
            tufts: [26, 7],
            tuft: 0.35,
            billow: 0.45,
            droop: 0.5,
            bole: 0.40,
            bark: [0.33, 0.275, 0.21],
            leaves: [[0.100, 0.155, 0.064], [0.310, 0.440, 0.185]],
        };
        match self {
            Self::Ancient => Habit {
                tall: [11.5, 14.],
                fork: 0.33,
                foot: 0.36,
                reach: 0.52,
                waist: 0.30,
                limbs: 7,
                tuft: 0.30,
                billow: 0.3,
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
                fork: 0.22,
                foot: 0.23,
                reach: 0.50,
                waist: 0.36,
                tuft: 0.30,
                billow: 0.5,
                droop: 0.3,
                bole: 0.42,
                bark: [0.30, 0.26, 0.205],
                leaves: [[0.088, 0.133, 0.060], [0.280, 0.390, 0.175]],
                ..elm
            },
            Self::Birch => Habit {
                tall: [8., 11.5],
                fork: 0.25,
                foot: 0.22,
                reach: 0.25,
                waist: 0.36,
                limbs: 7,
                tufts: [26, 7],
                tuft: 0.44,
                billow: 0.15,
                droop: 2.2,
                bole: 0.29,
                bark: [0.62, 0.60, 0.54],
                leaves: [[0.165, 0.205, 0.130], [0.400, 0.480, 0.310]],
            },
            Self::Acacia => Habit {
                tall: [5.2, 7.2],
                fork: 0.36,
                foot: 0.66,
                reach: 0.62,
                waist: 0.45,
                limbs: 5,
                tufts: [20, 8],
                tuft: 0.30,
                billow: 0.35,
                droop: 0.,
                bole: 0.34,
                bark: [0.34, 0.27, 0.195],
                leaves: [[0.150, 0.185, 0.080], [0.330, 0.385, 0.160]],
            },
            Self::Fig => Habit {
                tall: [4.4, 5.6],
                fork: 0.40,
                foot: 0.44,
                reach: 0.48,
                waist: 0.40,
                tufts: [16, 8],
                tuft: 0.42,
                billow: 0.2,
                bole: 0.38,
                bark: [0.36, 0.34, 0.30],
                leaves: [[0.110, 0.165, 0.060], [0.255, 0.360, 0.125]],
                ..elm
            },
            Self::Pine => Habit {
                tall: [8., 12.],
                fork: 0.42,
                foot: 0.42,
                reach: 0.36,
                waist: 0.35,
                tufts: [24, 7],
                tuft: 0.32,
                billow: 0.55,
                droop: 0.,
                bole: 0.33,
                bark: [0.35, 0.280, 0.230],
                leaves: [[0.062, 0.092, 0.066], [0.158, 0.214, 0.146]],
                ..elm
            },
            Self::Spruce => Habit {
                tall: [8.5, 13.],
                reach: 0.20,
                bole: 0.34,
                bark: [0.32, 0.280, 0.245],
                leaves: [[0.078, 0.125, 0.080], [0.190, 0.285, 0.175]],
                ..elm
            },
            Self::Elm | Self::Fern | Self::Ivy => elm,
        }
    }

    /// The habit of one tree in its own colours, which way it is turned, and how tall it is.
    fn grow(self, r: f32, rng: &mut Random) -> (Habit, f32, f32) {
        let mut habit = self.habit(rng);
        habit.bark = tint(habit.bark, rng.range(0.85, 1.12));
        let light = rng.range(0.86, 1.14);
        habit.leaves = habit.leaves.map(|c| tint(c, light));
        let turn = rng.range(0., TAU);
        let stout = if self == Self::Ancient {
            rng.sample()
        } else {
            ((r - 0.45) / 0.4).clamp(0., 1.)
        };
        let [low, high] = habit.tall;
        let tall = (low + stout * (high - low)) * rng.range(0.94, 1.06);
        (habit, turn, tall)
    }

    /// How tall the `tree` is that grows from this seed, and the colour of its outer leaves.
    pub fn stature(self, r: f32, seed: u32) -> (f32, Color) {
        let (habit, _, tall) = self.grow(r, &mut Random::new(seed));
        (tall, habit.leaves[1])
    }
}

/// Grow a tree from its root collar at `origin`. Everything below head height
/// stays within `r` of it.
pub fn tree(mesh: &mut Mesh, plant: Plant, origin: Point, r: f32, seed: u32) {
    let start = mesh.materials.len();
    let mut rng = Random::new(seed);
    let (habit, turn, tall) = plant.grow(r, &mut rng);
    let Habit { bark, leaves, .. } = habit;
    let polar = |a: f32, out: f32, up: f32| [a.cos() * out, up, a.sin() * out];
    let lean = tall * rng.range(0.008, 0.04);
    let bow = rng.range(-0.02, 0.02) * tall;
    // Where a limb leaves the stem, that turns the other way.
    let crook = if plant.evergreen() { 0. } else { 0.05 * tall };
    let axis = |t: f32| {
        let bent = crook * (t - habit.fork).max(0.) * (13. * t + turn).sin();
        let side = polar(turn + 1.6, bow * (PI * t.max(0.)).sin() + bent, 0.);
        add(add(origin, side), polar(turn, lean * t, tall * t))
    };
    // Whoever walks below keeps the lowest leaves out of the way.
    let head = if plant == Plant::Ancient { 2.25 } else { 1.95 };

    let taper = |t: f32| {
        let wide = habit.bole * r * (1. - t.max(0.)).powf(0.8);
        // Each limb takes its share of the stem, until that is a twig itself.
        let k = ((t - habit.fork) / (0.55 * (1. - habit.fork))).clamp(0., 1.);
        let left = if plant.evergreen() {
            1.
        } else {
            1. - 0.86 * k * (2. - k)
        };
        wide * left
    };
    let girth = |up: f32| taper(up / tall) + 0.005;
    // The foot runs out into roots: which way each goes, how far, and half its width. It
    // has numbers of its own, so that the tree is the same without them.
    const ROOTS: usize = 5;
    let mut own = Random::new(seed ^ 0x2f8b_33d1);
    let roots = std::array::from_fn::<_, ROOTS, _>(|i| {
        let way = turn + TAU * (i as f32 + own.range(-0.3, 0.3)) / ROOTS as f32;
        (way, own.range(0.35, 1.), own.range(0.24, 0.42))
    });
    let low = |up: f32| (-up.max(0.) / 0.3).exp();
    // 1 on the crest of a root, and 0 far from all.
    let ridge = |up: f32, a: f32| {
        let one = |(way, long, half): (f32, f32, f32)| {
            let off = ((a - way + PI).rem_euclid(TAU) - PI) / (half * (1.7 - 0.7 * low(up)));
            long * (-off * off).exp()
        };
        roots.map(one).into_iter().fold(0., f32::max)
    };
    let bark_at = |up: f32, a: f32, off: f32| {
        let out = girth(up) + r * low(up) * (0.12 + 0.48 * ridge(up, a)) + off;
        add(axis(up / tall), polar(a, out, 0.))
    };
    // Four sides to a root: one along its crest, and one in the hollow beside it.
    const SIDES: usize = 4 * ROOTS;
    let ways = std::array::from_fn::<_, SIDES, _>(|j| {
        let (from, next) = (roots[j / 4].0, roots[(j / 4 + 1) % ROOTS].0);
        from + (next - from).rem_euclid(TAU) * (j % 4) as f32 / 4.
    });
    let stem = [0.2, 0.33, 0.46, 0.58, 0.70, 0.82, 0.95].map(|t| t * tall);
    let foot = [-0.35, 0., 0.12, 0.28, 0.55, 0.95];
    let stem = stem.into_iter().filter(|&up| up > 1.2);
    let ups: Vec<f32> = foot.into_iter().chain(stem).collect();
    let first = mesh.materials.len();
    let middle: Vec<Point> = ups.iter().map(|up| axis(up / tall)).collect();
    let widths: Vec<f32> = ups.iter().map(|&up| girth(up)).collect();
    curved_limb(mesh, &middle, &widths, SIDES, bark);
    for (i, up) in ups.iter().enumerate() {
        for (j, a) in ways.into_iter().enumerate() {
            let at = 3 * (first + i * SIDES + j);
            mesh.positions[at..at + 3].copy_from_slice(&bark_at(*up, a, 0.));
            // Little light gets between the roots.
            let hollow = 0.5 * low(*up) * (1. - ridge(*up, a));
            let light = 0.95 + 0.6 * (up / tall).max(0.);
            mesh.colors[at..at + 3].copy_from_slice(&tint(bark, light * (1. - hollow)));
        }
    }

    let mut limbs = Vec::new();
    if plant.evergreen() {
        // Below the living boughs the dead ones stay on for years.
        for i in 0..14 {
            let up = 2.25 + 0.12 * i as f32 * rng.range(0.8, 1.2);
            let foot = axis(up / tall);
            let a = turn + 2.4 * i as f32;
            let long = rng.range(0.2, 1.1);
            let sag = long * rng.range(0.05, 0.3);
            let turned = a + rng.range(-0.3, 0.3);
            let bend = add(foot, polar(a, 0.45 * long, -0.25 * sag));
            let end = add(foot, polar(turned, long, -sag));
            let widths = [0.022, 0.012, 0.003];
            curved_limb(mesh, &[foot, bend, end], &widths, 3, tint(bark, 1.15));
            // Most have kept a twig, some two.
            for side in [-1., 1.].into_iter().skip(i % 2) {
                let twig = add(bend, polar(a + 0.8 * side, 0.4 * long, 0.1 * sag * side));
                curved_limb(mesh, &[bend, twig], &[0.008, 0.002], 3, tint(bark, 1.15));
            }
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
                sheet(mesh, foot, level(a), leaves, |t, u| {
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
            sheet(mesh, axis(0.93), level(a), leaves, |t, u| {
                [0.16 * t * (1. - t), 0.1 * tall * t, 0.17 * u]
            });
        }
    } else {
        let wide = tall * habit.reach;
        // Great limbs rise steeply, then level out under the light.
        let mut forks = Vec::new();
        let mut ends = vec![axis(0.88)];
        for i in 0..habit.limbs {
            let k = i as f32 / habit.limbs as f32;
            let a = turn + 2.4 * i as f32;
            let foot = axis(habit.fork + 0.4 * (1. - habit.fork) * k);
            let up = tall * (habit.foot + (1. - habit.foot) * (0.35 + 0.45 * k));
            let out = wide * 0.62 * (1. - 0.3 * k);
            let at = |t: f32| {
                let high = (up - foot[1] + origin[1]) * (1. - (1. - t) * (1. - t));
                add(foot, polar(a + 0.35 * t * t, out * t, high))
            };
            let thick = 0.56 * habit.bole * r * (1. - 0.45 * k);
            let points = [0., 0.2, 0.45, 0.72, 1.].map(at);
            let radii = [1., 0.78, 0.55, 0.33, 0.14].map(|w| w * thick);
            curved_limb(mesh, &points, &radii, 6, bark);
            ends.push(points[4]);
            limbs.extend(&points[2..4]);
            forks.extend(points.into_iter().zip(radii).skip(1));
        }
        forks.extend([0.5, 0.58, 0.7, 0.82, 0.88, 0.95].map(|t| (axis(t), taper(t))));

        // Tufts of twigs fill the outline of the crown. The bough of each one
        // leaves the nearest limb below it.
        let heart = axis(habit.foot + (1. - habit.foot) * habit.waist);
        let [tufts, sprays] = habit.tufts;
        for i in 0..tufts {
            let size = wide * habit.tuft * rng.range(0.72, 1.28);
            let k = (i as f32 + rng.sample()) / tufts as f32;
            let (low, high) = (
                (tall * habit.foot).max(head) + 0.6 * size,
                tall - 0.7 * size,
            );
            let far = if k < habit.waist {
                1. - k / habit.waist
            } else {
                (k - habit.waist) / (1. - habit.waist)
            };
            let a = turn + 2.4 * i as f32 + rng.range(-0.3, 0.3);
            // No crown is round: it bulges to some sides.
            let bulge = 1. + 0.13 * (2. * a + tall).sin() + 0.10 * (3. * a + 5. * k).sin();
            let out = (wide * bulge * (1. - far * far).sqrt() - 0.9 * size).max(0.);
            let trunk = axis((low + (high - low) * k) / tall);
            let at = add(trunk, polar(a, out * rng.range(0.75, 1.1), 0.));
            let far = |p: &Point| (0..3).map(|i| (p[i] - at[i]).powi(2)).sum::<f32>();
            let end = ends.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
            let at = blend(at, *end.expect("a stem has a top"), habit.billow);

            let gap = |p: Point| {
                let [x, y, z] = add(at, scaled(p, -1.));
                let long = (x * x + y * y + z * z).sqrt();
                long + 2. * (0.4 * long - y).max(0.)
            };
            let (from, thick) = *forks
                .iter()
                .min_by(|a, b| gap(a.0).total_cmp(&gap(b.0)))
                .expect("a stem has forks");
            let middle = add(blend(from, at, 0.5), [0., 0.08 * size, 0.]);
            let thick = (0.6 * thick).min(0.05 * size);
            let widths = [thick, 0.6 * thick, 0.008];
            curved_limb(mesh, &[from, middle, at], &widths, 3, bark);

            let front = unit(add(at, scaled(heart, -1.)));
            let side = unit(cross(front, [0.31, 0.95, 0.05]));
            let light = rng.range(0.85, 1.12);
            for j in 0..sprays {
                let k = 1. - 1.45 * (j as f32 + rng.sample()) / sprays as f32;
                let (s, c) = (2.4 * j as f32 + rng.range(-0.4, 0.4)).sin_cos();
                let ring = (1. - k * k).max(0.).sqrt();
                let along = [
                    scaled(front, k),
                    scaled(side, ring * c),
                    scaled(cross(front, side), ring * s),
                ];
                let along = along.into_iter().fold([0.; 3], add);
                // It bends down and to any side, which turns its face outward.
                let bend = [0., -habit.droop, 0.];
                let bend = bend.map(|v| v + rng.range(-0.6, 0.6));
                let across = unit(cross(along, bend));
                let axes = [along, cross(across, along), across];
                let long = 1.25 * size * rng.range(0.8, 1.2);
                let half = long * SPRAY[1] / SPRAY[0];
                let leaves = leaves.map(|c| tint(c, light * rng.range(0.9, 1.1)));
                sheet(mesh, at, axes, leaves, |t, u| {
                    let down = (0.5 + 0.2 * habit.droop) * t * t - 0.12 * u * u;
                    [long * (t - 0.2 * t * t), long * down, half * u]
                });
            }
        }
    }
    // The lowest twigs level out above it, but never into one plane.
    const EASE: f32 = 0.6;
    for i in start..mesh.materials.len() {
        let y = &mut mesh.positions[3 * i + 1];
        let over = *y - origin[1] - head;
        if mesh.materials[i] == Surface::Foliage && over < EASE {
            *y += EASE * (over / EASE - 1.).exp() - over;
        }
    }
    darken(mesh, start);
    place(mesh, start, origin, r, plant);

    // It has numbers of its own, so that the tree is the same without it.
    let mut rng = Random::new(seed ^ 0x51c6_8e2b);
    let often = match plant {
        Plant::Ancient => 0.5,
        Plant::Oak | Plant::Elm => 0.25,
        _ => 0.,
    };
    if rng.sample() < often {
        let start = mesh.materials.len();
        let top = tall * habit.fork * rng.range(0.6, 1.25);
        let head = origin[1] + head + 0.3;
        ivy(mesh, bark_at, girth, &limbs, [top, head], &mut rng);
        place(mesh, start, origin, r, Plant::Ivy);
    }
    if plant == Plant::Ancient && rng.sample() < 0.7 {
        let start = mesh.materials.len();
        // What hangs stays out of the way of a head.
        let low = head + 0.9;
        polypody(
            mesh,
            bark_at,
            [low, (tall * habit.fork).max(low + 1.)],
            &mut rng,
        );
        place(mesh, start, origin, r, Plant::Fern);
    }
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
        // The stem shows through the leaves.
        let light = if leafy(mesh, i) { light } else { light.sqrt() };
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
            let end = |place: &Placement| place.vertices.end as u32;
            let first = end(&mesh.placements[0]);
            let faces = mesh.indices.as_chunks::<3>().0.iter();
            let own = faces.filter(|face| face[0] < first).count();
            assert!(own < 3500, "{own}");
            let worn = mesh.indices.len() / 3 - own;
            assert!(worn < 1700, "{plant:?} {seed}: {worn}");
            let (head, wide) = if old {
                (2.2, 6. ..10.)
            } else {
                (1.9, 1.2..6.2)
            };
            let (mut reach, mut sectors) = (0_f32, 0_u8);
            let own = mesh.placements[0].vertices.end;
            for (i, p) in mesh.positions.as_chunks::<3>().0[..own].iter().enumerate() {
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
    fn ivy_clings_to_the_stem_and_hangs_out_of_reach() {
        let mut grown = 0;
        for seed in 0..60 {
            let (origin, r) = ([3., 0.4, -2.], 1.1);
            let mut mesh = Mesh::default();
            tree(&mut mesh, Plant::Ancient, origin, r, seed);
            let stem = &mesh.placements[0];
            let climbers = |p: &&Placement| p.plant == Some(Plant::Ivy);
            let Some(ivy) = mesh.placements.iter().find(climbers) else {
                continue;
            };
            grown += 1;
            assert_eq!(
                [stem.center, [stem.radius; 2]],
                [ivy.center, [ivy.radius; 2]]
            );
            let uv = spray_uv(&mesh);
            let (mut low, mut climbs) = (f32::MAX, false);
            for i in ivy.vertices.clone() {
                let [x, y, z] = [0, 1, 2].map(|k| mesh.positions[3 * i + k] - origin[k]);
                let kind = (uv[2 * i] / 8. + 0.5) as usize / PATTERNS;
                assert!(y.is_finite() && kind == Plant::Ivy as usize);
                // Nobody walks through what hangs.
                assert!(y > 2.25 || x.hypot(z) < 1.1 * r, "{seed}: {x} {y} {z}");
                low = low.min(y);
                climbs |= y > 2.;
            }
            assert!(low < 0.3 && climbs, "{seed}: {low}");
        }
        assert!((20..=40).contains(&grown), "{grown} of 60");
    }

    #[test]
    fn ferns_root_in_old_wood_over_every_head_and_go_down_with_their_tree() {
        let mut grown = 0;
        for seed in 0..40 {
            let (origin, r) = ([3., 0.4, -2.], 1.1);
            let mut mesh = Mesh::default();
            tree(&mut mesh, Plant::Ancient, origin, r, seed);
            let stem = mesh.placements[0].clone();
            let gardens = |p: &&Placement| p.plant == Some(Plant::Fern);
            let Some(ferns) = mesh.placements.iter().find(gardens) else {
                continue;
            };
            grown += 1;
            // Fire and axe look at the root and girth of what they hit.
            assert_eq!(
                [ferns.center, [ferns.radius; 2]],
                [stem.center, [stem.radius; 2]]
            );
            let at = |i: usize| [0, 1, 2].map(|k| mesh.positions[3 * i + k]);
            let wood = |i: &usize| mesh.materials[*i] != Surface::Foliage;
            let bark: Vec<_> = stem.vertices.clone().filter(wood).map(at).collect();
            for foot in ferns
                .vertices
                .clone()
                .step_by(SHEET)
                .map(|i| at(i + COLUMNS / 2))
            {
                assert!(foot[1] > origin[1] + 2.25, "{seed}: {foot:?}");
                let far = |p: &Point| (0..3).map(|k| (p[k] - foot[k]).powi(2)).sum::<f32>();
                let gap = bark.iter().map(far).fold(f32::MAX, f32::min).sqrt();
                assert!(gap < 1.6, "{seed}: {foot:?} {gap}");
            }
            // Nobody walks through a frond.
            for i in ferns.vertices.clone() {
                assert!(at(i)[1] > origin[1] + 2.25, "{seed}: {:?}", at(i));
            }
        }
        assert!((20..=36).contains(&grown), "{grown} of 40");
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
        tree(&mut mesh, Plant::Birch, [0.; 3], 1., 3);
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
