//! Surface colonies and trained, clipped vegetation. The host can attach
//! guides to arbitrary structures without a scene graph.
use super::{
    cell_seed, get_plant_data, pigment, ramp, shade, unit, Detail, Mesh, Organ, PlantTexture, Root,
    Species, Vec3, SURFACES,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    f32::consts::TAU,
};

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: Vec3, s: f32) -> Vec3 {
    a.map(|v| v * s)
}
fn len(a: Vec3) -> f32 {
    a.iter().map(|v| v * v).sum::<f32>().sqrt()
}
fn norm(a: Vec3) -> Vec3 {
    let l = len(a);
    if l > 1e-6 {
        mul(a, 1. / l)
    } else {
        [0., 1., 0.]
    }
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SupportPath {
    pub points: Vec<Vec3>,
}
impl SupportPath {
    /// Sample at constant spacing by accumulated arc length, retaining both
    /// endpoints and ignoring duplicate guide vertices.
    pub fn sample(&self, spacing: f32) -> Vec<Vec3> {
        if self.points.is_empty() || !spacing.is_finite() || spacing <= 0. {
            return Vec::new();
        }
        let mut out = vec![self.points[0]];
        let mut carry = 0.;
        for pair in self.points.windows(2) {
            let delta = sub(pair[1], pair[0]);
            let length = len(delta);
            if length < 1e-6 {
                continue;
            }
            let mut t = spacing - carry;
            while t < length {
                out.push(add(pair[0], mul(delta, t / length)));
                t += spacing;
            }
            carry = (length - (t - spacing)).clamp(0., spacing);
        }
        if out.last() != self.points.last() {
            out.push(*self.points.last().unwrap());
        }
        out
    }
}
/// Rooted climber nodes follow support guides and optional obstacle openings.
/// The seed independently chooses leaflet placement along each node.
pub fn train_climber(
    species: Species,
    path: &SupportPath,
    seed: u32,
    growth: f32,
    mut opening: impl FnMut(Vec3) -> bool,
) -> Vec<Root> {
    if species.info().group != "climber" && species != Species::Hops && species != Species::Vineyard
    {
        return vec![];
    }
    let spacing = match species {
        Species::Ivy => 0.078,
        Species::VirginiaCreeper => 0.121,
        Species::BostonIvy => 0.097,
        Species::Honeysuckle => 0.112,
        Species::Clematis => 0.146,
        Species::ClimbingRose => 0.108,
        _ => 0.167,
    };
    let samples = path.sample(spacing);
    let count = ((samples.len() as f32) * growth.clamp(0., 1.)).ceil() as usize;
    samples
        .into_iter()
        .take(count)
        .enumerate()
        .filter_map(|(i, p)| {
            if opening(p) {
                return None;
            }
            let mut root = Root::new(species, p, cell_seed(seed, i as i32, 0));
            root.height = 0.22 + 0.14 * unit(root.seed ^ 7);
            root.state.maturity = 0.54;
            Some(root)
        })
        .collect()
}
fn stick(mesh: &mut Mesh, a: Vec3, b: Vec3, r: f32, color: [f32; 3], map: PlantTexture) {
    let direction = norm(sub(b, a));
    let side = mul(
        norm(cross(
            direction,
            if direction[1].abs() > 0.8 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            },
        )),
        r,
    );
    let second = mul(norm(cross(direction, side)), r);
    for v in [side, second] {
        let i = mesh.point(
            add(a, v),
            shade(color, 0.66),
            0.,
            0.,
            Organ::Stem,
            (map, [0., 0.]),
        );
        let j = mesh.point(
            sub(a, v),
            shade(color, 0.8),
            0.,
            0.,
            Organ::Stem,
            (map, [1., 0.]),
        );
        let k = mesh.point(
            sub(b, mul(v, 0.7)),
            color,
            0.,
            0.,
            Organ::Stem,
            (map, [1., 1.]),
        );
        let l = mesh.point(
            add(b, mul(v, 0.7)),
            shade(color, 0.9),
            0.,
            0.,
            Organ::Stem,
            (map, [0., 1.]),
        );
        mesh.quad(i, j, k, l);
    }
}
pub fn climber_mesh(
    species: Species,
    path: &SupportPath,
    seed: u32,
    growth: f32,
    detail: Detail,
    mut opening: impl FnMut(Vec3) -> bool,
) -> Mesh {
    let roots = train_climber(species, path, seed, growth, &mut opening);
    let mut mesh = Mesh::grow_detail(&roots, detail);
    add_cordon(&mut mesh, &roots);
    mesh
}

fn add_cordon(mesh: &mut Mesh, roots: &[Root]) {
    // Main woody cordon follows the guide even when foliage is sparse.
    for pair in roots.windows(2) {
        if len(sub(pair[1].position, pair[0].position)) < 0.38 {
            let herbaceous = matches!(
                pair[0].species,
                Species::Tomato | Species::Bean | Species::Cucumber
            );
            stick(
                mesh,
                pair[0].position,
                pair[1].position,
                if herbaceous { 0.008 } else { 0.012 },
                super::mix(
                    pigment(if herbaceous { 0x52773d } else { 0x64452e }),
                    pigment(0x292019),
                    pair[0].state.char,
                ),
                PlantTexture::Stem,
            );
        }
    }
}

/// Render an already trained support under a hard triangle limit. Always
/// keep the entire woody path, then spread intact leaf clusters along it.
/// Return an empty mesh if even the woody path would exceed the limit.
pub fn trained_climber_mesh(roots: &[Root], detail: Detail, triangles: usize) -> Mesh {
    let mut mesh = Mesh::default();
    if roots.len().saturating_sub(1) > triangles / 4 {
        let links = roots
            .windows(2)
            .filter(|p| len(sub(p[1].position, p[0].position)) < 0.38);
        if links.count() > triangles / 4 {
            return mesh;
        }
    }
    add_cordon(&mut mesh, roots);
    // Visit the start, halfway point, quarter points and so on. A smaller
    // budget thins the full length instead of leaving a long bare tip.
    let slots = roots.len().max(2).next_power_of_two();
    let shift = usize::BITS - slots.ilog2();
    for i in 0..slots {
        let at = i.reverse_bits() >> shift;
        let Some(root) = roots.get(at) else { continue };
        let leaf = get_plant_data(root, detail);
        if mesh.triangle_count() + leaf.triangle_count() > triangles {
            break;
        }
        mesh.append(leaf);
    }
    mesh
}

/// Wall-bound foliage spreads in the plane of the supporting surface. The
/// first path is the basal cordon; each subsequent path begins at a real
/// junction on an existing cordon. Share a single mesh and triangle cap.
pub fn attached_climber_mesh(
    paths: &[Vec<Root>],
    outward: Vec3,
    cap_height: f32,
    detail: Detail,
    triangles: usize,
) -> Mesh {
    let mut mesh = Mesh::default();
    if !cap_height.is_finite()
        || !outward.iter().all(|v| v.is_finite())
        || outward[0].hypot(outward[2]) < 1e-5
    {
        return mesh;
    }
    let links = paths
        .iter()
        .flat_map(|p| p.windows(2))
        .filter(|p| len(sub(p[1].position, p[0].position)) < 0.38)
        .count();
    if links > triangles / 4 {
        return mesh;
    }
    for path in paths {
        add_cordon(&mut mesh, path);
    }
    let candidates: Vec<_> = paths
        .iter()
        .enumerate()
        .flat_map(|(i, path)| path.iter().skip(usize::from(i != 0)))
        .collect();
    let slots = candidates.len().max(2).next_power_of_two();
    let shift = usize::BITS - slots.ilog2();
    let outward = norm([outward[0], 0., outward[2]]);
    let tangent = norm(cross([0., 1., 0.], outward));
    for i in 0..slots {
        let at = i.reverse_bits() >> shift;
        let Some(root) = candidates.get(at) else {
            continue;
        };
        // Where the trained cordon crests the parapet, its leaves settle
        // onto that top surface instead of passing through the masonry.
        let normal = if root.position[1] >= cap_height {
            [0., 1., 0.]
        } else {
            outward
        };
        let foliage = attached_crown(root, normal, tangent, detail);
        if mesh.triangle_count() + foliage.triangle_count() <= triangles {
            mesh.append(foliage);
        } else {
            break;
        }
    }
    mesh
}

fn attached_crown(root: &Root, normal: Vec3, tangent: Vec3, detail: Detail) -> Mesh {
    let mut mesh = Mesh::default();
    let growth = root.state.growth.clamp(0., 1.);
    if growth <= 0.01 {
        return mesh;
    }
    let species = root.species;
    let info = species.info();
    let tone = |p| pigment(p).map(|c| c * 0.26 + c.sqrt() * 0.74);
    let color = super::mix(
        shade(
            tone(info.green),
            (0.83 + root.vigor * 0.24) * (1. - root.state.wetness * 0.17),
        ),
        tone(0x30251c),
        root.state.char * 0.81,
    );
    let phase = unit(root.seed ^ 0x63ae) * TAU;
    let up = cross(normal, tangent);
    let count = detail.pick([1, 2, 2, 3, 4]);
    // A pleated, palmately lobed leaf sits slightly above the stone. The
    // petiole and all lobes share the same seeded node and flex chart.
    let lamina = |mesh: &mut Mesh, p: Vec3, forward: Vec3, span: f32, width: f32, lobed: bool| {
        let side = cross(normal, forward);
        let ridge = mesh.point(
            add(add(p, mul(forward, span * 0.43)), mul(normal, span * 0.09)),
            shade(color, 1.10),
            phase,
            0.023,
            Organ::Leaf,
            (PlantTexture::Leaf, [0.5, 0.43]),
        );
        let contour: &[(f32, f32)] = if lobed {
            &[
                (0., 0.),
                (0.18, -0.71),
                (0.47, -1.),
                (0.50, -0.39),
                (1., 0.),
                (0.48, 0.41),
                (0.42, 1.),
                (0.17, 0.68),
            ]
        } else {
            &[(0., 0.), (0.32, -1.), (1., 0.), (0.38, 1.)]
        };
        let first = mesh.positions.len() as u32 / 3;
        for &(t, w) in contour {
            let p = add(add(p, mul(forward, span * t)), mul(side, width * w));
            let p = add(p, mul(normal, span * t * (0.04 + 0.07 * (1. - w.abs()))));
            mesh.point(
                p,
                shade(color, 0.87 + 0.22 * t + 0.05 * w),
                phase,
                0.023 * t,
                Organ::Leaf,
                (PlantTexture::Leaf, [0.5 + w * 0.5, t]),
            );
        }
        for i in 0..contour.len() as u32 {
            mesh.tri(ridge, first + i, first + (i + 1) % contour.len() as u32);
        }
    };
    for i in 0..count {
        let key = root.seed ^ (i as u32).wrapping_mul(0x81b5_294d);
        if unit(key ^ 8) > growth {
            continue;
        }
        let angle = phase + i as f32 * 2.399;
        let forward = add(mul(tangent, angle.cos()), mul(up, angle.sin()));
        let base = add(
            add(root.position, mul(forward, 0.025 + 0.025 * unit(key ^ 29))),
            mul(normal, 0.028),
        );
        stick(
            &mut mesh,
            root.position,
            base,
            0.0032,
            color,
            PlantTexture::Stem,
        );
        let span = root.height * (0.42 + 0.18 * unit(key ^ 33)) * (0.72 + 0.28 * growth);
        if species == Species::VirginiaCreeper {
            let side = cross(normal, forward);
            for offset in [-0.92_f32, 0., 0.92] {
                let axis = add(mul(forward, offset.cos()), mul(side, offset.sin()));
                lamina(
                    &mut mesh,
                    base,
                    axis,
                    span * (1. - offset.abs() * 0.23),
                    span * 0.22,
                    false,
                );
            }
        } else {
            lamina(
                &mut mesh,
                base,
                forward,
                span,
                span * if species == Species::Ivy { 0.52 } else { 0.59 },
                true,
            );
        }
    }
    mesh
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HedgeShape {
    Box,
    Round,
    Cone,
    Ball,
}
/// A clipped row along a path: a dark body with round ends, and from nearby
/// the leaves on it.
pub fn hedge_mesh(
    species: Species,
    path: &SupportPath,
    height: f32,
    width: f32,
    shape: HedgeShape,
    seed: u32,
    detail: Detail,
) -> Mesh {
    /// Corners of a round end.
    const TURN: usize = 4;
    let mut mesh = Mesh::default();
    let row = path.sample(width * 0.44);
    if species.info().group != "hedge" || height <= 0. || width <= 0. || row.is_empty() {
        return mesh;
    }
    // Rings of the body, and leaves on each square metre.
    let (levels, dense) = match detail {
        Detail::Stand => (2, 0.),
        Detail::Far => (3, 0.),
        Detail::Mid => (4, 110.),
        Detail::Near => (6, 330.),
        Detail::Macro => (8, 420.),
    };
    let half = |t: f32| {
        let part = match shape {
            HedgeShape::Box => 1. - (t - 0.8).max(0.) * 1.1,
            HedgeShape::Round => (1. - (t - 0.4).max(0.).powi(2) * 1.8).max(0.25),
            HedgeShape::Cone => (1. - t).max(0.04),
            HedgeShape::Ball => (std::f32::consts::PI * t).sin().max(0.04),
        };
        0.5 * width * part
    };
    // Its outline: along one side, around the end, back along the other side and
    // around the beginning. Each corner looks away from a point of the path.
    let last = row.len() - 1;
    let ways = |i: usize| {
        let [x, _, z] = sub(row[(i + 1).min(last)], row[i.saturating_sub(1)]);
        let on = if x.hypot(z) > 1e-6 {
            norm([x, 0., z])
        } else {
            [1., 0., 0.]
        };
        (on, cross(on, [0., 1., 0.]))
    };
    let end = |i: usize, sign: f32| {
        let (on, side) = ways(i);
        (1..TURN).map(move |k| {
            let (sin, cos) = (k as f32 / TURN as f32 * 0.5 * TAU).sin_cos();
            (i, mul(add(mul(side, cos), mul(on, sin)), sign))
        })
    };
    let outline: Vec<(usize, Vec3)> = (0..=last)
        .map(|i| (i, ways(i).1))
        .chain(end(last, 1.))
        .chain((0..=last).rev().map(|i| (i, mul(ways(i).1, -1.))))
        .chain(end(0, -1.))
        .collect();
    let around = outline.len();
    let place = |(i, out): (usize, Vec3), t: f32| {
        let [x, y, z] = add(row[i], mul(out, half(t)));
        [x, y + height * t, z]
    };
    let green = pigment(species.info().green);
    let point = |mesh: &mut Mesh, p: Vec3, t: f32, light: f32, uv: [f32; 2]| {
        let leaf = (PlantTexture::Leaf, uv);
        mesh.point(
            p,
            shade(green, light),
            0.,
            0.018 * height * t,
            Organ::Leaf,
            leaf,
        )
    };
    for j in 0..=levels {
        let t = j as f32 / levels as f32;
        for (i, &at) in outline.iter().enumerate() {
            let rough = 0.05 * width * (unit(cell_seed(seed, i as i32, j)) - 0.5);
            let p = add(place(at, t), mul(at.1, rough));
            // It is dark between the leaves, if there are any.
            let light = (0.8 + 0.4 * t) * if dense > 0. { 0.7 } else { 1. };
            point(&mut mesh, p, t, light, [i as f32 / around as f32, t]);
        }
    }
    let corner = |j: i32, i: usize| (j as usize * around + i % around) as u32;
    for (j, i) in (0..levels).flat_map(|j| (0..around).map(move |i| (j, i))) {
        let [a, b] = [i, i + 1].map(|i| corner(j, i));
        mesh.quad(a, b, corner(j + 1, i + 1), corner(j + 1, i));
    }
    // Its top, from one side across to the other.
    let back = |i: usize| 2 * last + TURN - i;
    for i in 0..last {
        let [a, b, c, d] = [i, i + 1, back(i + 1), back(i)].map(|i| corner(levels, i));
        mesh.quad(a, b, c, d);
    }
    for first in [last, back(0)] {
        for i in first + 1..first + TURN {
            let [a, b, c] = [first, i, i + 1].map(|i| corner(levels, i));
            mesh.tri(a, b, c);
        }
    }
    let long: f32 = row.windows(2).map(|p| len(sub(p[1], p[0]))).sum();
    let (sides, top) = ((2. * long + 0.5 * TAU * width) * height, long * width);
    for n in 0..((sides + top) * dense) as i32 {
        let roll = |k: i32| unit(cell_seed(seed ^ 0x1eaf, n, k));
        let between = |a: Vec3, b: Vec3| add(a, mul(sub(b, a), roll(1)));
        let (p, out, t) = if roll(0) * (sides + top) < sides {
            let i = (roll(2) * around as f32) as usize % around;
            let (t, [a, b]) = (roll(3), [i, (i + 1) % around].map(|i| outline[i]));
            (between(place(a, t), place(b, t)), a.1, t)
        } else {
            let i = (roll(2) * last as f32) as usize;
            let across = mul(ways(i).1, half(1.) * (2. * roll(3) - 1.));
            let p = add(between(row[i], row[(i + 1).min(last)]), across);
            (add(p, [0., height, 0.]), [0., 1., 0.], 1.)
        };
        // It looks out of the hedge, more or less, and is turned at random.
        let stray = [4, 5, 6].map(|k| 1.3 * (roll(k) - 0.5));
        let out = norm(add(out, stray));
        let u = norm(cross(out, [roll(7) - 0.5, roll(8) - 0.5, roll(9) - 0.5]));
        let size = 0.5 * (0.045 + 0.035 * roll(10));
        let (u, v) = (mul(u, size), mul(cross(out, u), size));
        let light = (0.9 + 0.4 * t) * (0.8 + 0.6 * roll(11));
        let [a, b, c, d] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[x, y]| {
            let at = add(p, add(mul(u, x), mul(v, y)));
            point(&mut mesh, at, t, light, [0.5 + 0.5 * x, 0.5 + 0.5 * y])
        });
        mesh.quad(a, b, c, d);
    }
    mesh
}
#[derive(Clone, Debug, Default)]
pub struct TrellisPlan {
    pub supports: Vec<SupportPath>,
    pub roots: Vec<Root>,
}
pub fn hop_plan(length: f32, rows: u16, row_spacing: f32, height: f32, seed: u32) -> TrellisPlan {
    let mut plan = TrellisPlan::default();
    if length <= 0. || row_spacing <= 0. || height <= 0. {
        return plan;
    }
    for row in 0..rows {
        let z = (row as f32 - (rows as f32 - 1.) * 0.5) * row_spacing;
        let count = (length / 1.05).ceil() as usize;
        plan.supports.push(SupportPath {
            points: vec![[-length * 0.5, height, z], [length * 0.5, height, z]],
        });
        for i in 0..count {
            let key = cell_seed(seed, row as i32, i as i32);
            let x = ((i as f32 + 0.5) / count as f32 - 0.5) * length;
            if i == 0 || i == count - 1 || i % 5 == 0 {
                plan.supports.push(SupportPath {
                    points: vec![[x, 0., z], [x, height, z]],
                });
            }
            let guide = SupportPath {
                points: vec![[x, 0., z], [x + 0.16, height, z]],
            };
            plan.roots
                .extend(train_climber(Species::Hops, &guide, key, 1., |_| false));
            plan.supports.push(guide);
        }
    }
    plan
}
pub fn vine_plan(length: f32, rows: u16, row_spacing: f32, seed: u32, lyre: bool) -> TrellisPlan {
    let mut plan = TrellisPlan::default();
    if length <= 0. || row_spacing <= 0. {
        return plan;
    }
    for row in 0..rows {
        let z = (row as f32 - (rows as f32 - 1.) * 0.5) * row_spacing;
        let count = (length / 1.13).ceil() as usize;
        for side in if lyre { vec![-0.28, 0.28] } else { vec![0.] } {
            let height = 1.32;
            plan.supports.push(SupportPath {
                points: vec![
                    [-length * 0.5, height, z + side],
                    [length * 0.5, height, z + side],
                ],
            });
            for i in 0..count {
                let x = ((i as f32 + 0.5) / count as f32 - 0.5) * length;
                let mut root = Root::new(
                    Species::Vineyard,
                    [x, 0., z + side],
                    cell_seed(seed, row as i32, i as i32),
                );
                root.state.maturity = 0.82;
                plan.roots.push(root);
                if i % 5 == 0 {
                    plan.supports.push(SupportPath {
                        points: vec![[x, 0., z], [x, height, z + side]],
                    });
                }
            }
        }
    }
    plan
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePoint {
    pub position: Vec3,
    pub normal: Vec3,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColonyCell {
    pub cover: f32,
    pub moisture: f32,
    pub wear: f32,
    pub species: u8,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColonyEdit {
    Paint { species: u8, amount: f32 },
    Wear(f32),
    Scrape(f32),
    Moisture(f32),
}
/// A welded graph of sampled surface points. Growth crosses a triangle UV
/// seam only when the actual world-space points coincide.
#[derive(Clone, Debug, Default)]
pub struct Colony {
    pub points: Vec<SurfacePoint>,
    pub cells: Vec<ColonyCell>,
    pub neighbors: Vec<Vec<usize>>,
}
impl Colony {
    pub fn from_mesh(vertices: &[SurfacePoint], indices: &[u32]) -> Self {
        let mut map = BTreeMap::new();
        let mut points = Vec::new();
        let mut remap = Vec::with_capacity(vertices.len());
        for p in vertices {
            let key = p.position.map(|v| (v * 10000.).round() as i32);
            let i = *map.entry(key).or_insert_with(|| {
                let i = points.len();
                points.push(*p);
                i
            });
            remap.push(i);
        }
        let mut graph = vec![BTreeSet::new(); points.len()];
        for t in indices.as_chunks::<3>().0 {
            if t.iter().any(|&i| i as usize >= remap.len()) {
                continue;
            }
            let [a, b, c] = [
                remap[t[0] as usize],
                remap[t[1] as usize],
                remap[t[2] as usize],
            ];
            for (u, v) in [(a, b), (b, c), (c, a)] {
                if u != v {
                    graph[u].insert(v);
                    graph[v].insert(u);
                }
            }
        }
        let cells = vec![
            ColonyCell {
                moisture: 0.7,
                ..ColonyCell::default()
            };
            points.len()
        ];
        Self {
            points,
            cells,
            neighbors: graph.into_iter().map(|s| s.into_iter().collect()).collect(),
        }
    }
    pub fn edit(&mut self, center: Vec3, radius: f32, edit: ColonyEdit) {
        if radius <= 0. || !radius.is_finite() {
            return;
        }
        for (p, cell) in self.points.iter().zip(&mut self.cells) {
            let weight = 1. - ramp(radius * 0.25, radius, len(sub(p.position, center)));
            if weight <= 0. {
                continue;
            }
            match edit {
                ColonyEdit::Paint { species, amount } => {
                    if usize::from(species) < SURFACES.len() {
                        cell.species = species;
                        cell.cover = (cell.cover + amount * weight).clamp(0., 1.);
                    }
                }
                ColonyEdit::Wear(amount) => {
                    cell.wear = (cell.wear + amount * weight).clamp(0., 1.);
                    cell.cover *= 1. - 0.36 * weight * amount.clamp(0., 1.);
                }
                ColonyEdit::Scrape(amount) => {
                    cell.cover = (cell.cover - amount * weight).clamp(0., 1.)
                }
                ColonyEdit::Moisture(amount) => {
                    cell.moisture = (cell.moisture + amount * weight).clamp(0., 1.)
                }
            }
        }
    }
    pub fn advance(&mut self, seconds: f32, humidity: f32) {
        if seconds <= 0. || !seconds.is_finite() {
            return;
        }
        let before = self.cells.clone();
        for (i, (cell, neighbors)) in self.cells.iter_mut().zip(&self.neighbors).enumerate() {
            cell.moisture +=
                (humidity.clamp(0., 1.) - cell.moisture) * (1. - (-seconds * 0.09).exp());
            let source = neighbors
                .iter()
                .filter_map(|&j| before.get(j))
                .max_by(|a, b| a.cover.total_cmp(&b.cover));
            let spread = source.map_or(0., |s| s.cover);
            if before[i].cover < 0.04 {
                if let Some(s) = source {
                    cell.species = s.species;
                }
            }
            let profile = &SURFACES[usize::from(cell.species).min(SURFACES.len() - 1)];
            let favorable = ramp(profile.thirst * 0.66, profile.thirst + 0.18, cell.moisture)
                * (1. - cell.wear);
            let grow =
                (cell.cover * 0.18 + spread * 0.52) * favorable * profile.speed * (1. - cell.cover);
            let die = (1. - favorable) * cell.cover * 0.14;
            cell.cover = (cell.cover + (grow - die) * seconds.min(2.)).clamp(0., 1.);
            cell.wear *= (-seconds * 0.025).exp();
        }
    }
    pub fn mesh(&self, detail: Detail, seed: u32) -> Mesh {
        let mut mesh = Mesh::default();
        for (i, (p, cell)) in self.points.iter().zip(&self.cells).enumerate() {
            if cell.cover < 0.07 {
                continue;
            }
            let profile = usize::from(cell.species).min(SURFACES.len() - 1) as u8;
            let normal = norm(p.normal);
            let u = norm(cross(
                normal,
                if normal[1].abs() > 0.8 {
                    [1., 0., 0.]
                } else {
                    [0., 1., 0.]
                },
            ));
            let v = norm(cross(normal, u));
            // Keep local tangent cells within the scale of their sampled
            // surface graph. A mature mat joins its neighbors while a new
            // spore settlement stays small.
            let distance = self.neighbors[i]
                .iter()
                .map(|&j| len(sub(self.points[j].position, p.position)))
                .filter(|&d| d > 0.001)
                .fold(f32::INFINITY, f32::min);
            let radius = if distance.is_finite() {
                distance * 0.64
            } else {
                0.035
            };
            let key = cell_seed(seed, i as i32, 0);
            let Some(mut root) = Root::surface_cover(profile, [0.; 3], radius, key) else {
                continue;
            };
            root.vigor = cell.cover * (1. - cell.wear);
            root.state.growth = cell.cover;
            let thirst = SURFACES[usize::from(profile)].thirst;
            root.state.drought = 1. - ramp(thirst * 0.50, thirst + 0.13, cell.moisture);
            let mut patch = Mesh::default();
            surface_patch(&mut patch, &root, profile, radius, detail);
            // `surface_patch` makes a local horizontal mat. Lift it into the
            // actual tangent frame of this point rather than stretching it
            // through the stone or using gravity-aligned shoots on a wall.
            for q in patch.positions.as_chunks_mut::<3>().0 {
                *q = add(
                    p.position,
                    add(add(mul(u, q[0]), mul(normal, q[1] - 0.011)), mul(v, q[2])),
                );
            }
            mesh.append(patch);
        }
        mesh
    }
}

// Low colonies use separate radial plates, feather fans and branching
// shoots, sharing their pigment and growth semantics with the mesh graph.
pub(crate) fn surface_patch(
    mesh: &mut Mesh,
    root: &Root,
    profile: u8,
    radius: f32,
    detail: Detail,
) {
    let Some(p) = SURFACES.get(usize::from(profile)) else {
        return;
    };
    let growth = root.state.growth.clamp(0., 1.);
    if growth <= 0. {
        return;
    }
    let color = super::mix(pigment(p.low), pigment(p.high), root.vigor);
    let color = super::mix(color, pigment(p.dry), root.state.drought.clamp(0., 1.));
    let color = super::mix(
        color,
        pigment(0x312720),
        root.state.char.clamp(0., 1.) * 0.86,
    );
    let r = radius * growth.sqrt();
    let base = add(root.position, [0., 0.015, 0.]);
    let center = mesh.point(
        add(base, [0., p.height * 0.4, 0.]),
        color,
        0.,
        0.,
        Organ::Tissue,
        (PlantTexture::Surface, [0.5, 0.5]),
    );
    let count = match detail {
        Detail::Stand => 4,
        Detail::Far => 5,
        Detail::Mid => 7,
        Detail::Near => 9,
        Detail::Macro => 13,
    };
    let first = (mesh.positions.len() / 3) as u32;
    for j in 0..count {
        let a = j as f32 * TAU / count as f32;
        let fraction = 0.72 + 0.31 * unit(root.seed ^ j as u32);
        let reach = r * fraction;
        let v = add(base, [a.cos() * reach, 0.001, a.sin() * reach]);
        mesh.point(
            v,
            shade(color, 0.54 + 0.30 * unit(root.seed ^ j as u32 ^ 0xdfe)),
            0.,
            0.,
            Organ::Tissue,
            (
                PlantTexture::Surface,
                [
                    0.5 + 0.5 * a.cos() * fraction,
                    0.5 + 0.5 * a.sin() * fraction,
                ],
            ),
        );
    }
    for j in 0..count {
        mesh.tri(center, first + j as u32, first + ((j + 1) % count) as u32);
    }
    if detail < Detail::Mid {
        return;
    }
    let n = if detail >= Detail::Near { 7 } else { 4 };
    for j in 0..n {
        let a = j as f32 * 2.399;
        let reach = r * (0.2 + 0.52 * unit(root.seed ^ j as u32 ^ 317));
        let at = add(base, [a.cos() * reach, 0.008, a.sin() * reach]);
        match profile {
            3 | 4 => {
                // Broken golden or silver crust plates with lighter rims.
                let k = mesh.point(
                    add(at, [0., 0.003, 0.]),
                    shade(color, 1.35),
                    0.,
                    0.,
                    Organ::Tissue,
                    (PlantTexture::Surface, [0.5, 0.5]),
                );
                let first = (mesh.positions.len() / 3) as u32;
                for i in 0..5 {
                    let angle = i as f32 * TAU / 5.;
                    mesh.point(
                        add(at, [r * 0.19 * angle.cos(), 0., r * 0.19 * angle.sin()]),
                        shade(color, 1.03),
                        0.,
                        0.,
                        Organ::Tissue,
                        (
                            PlantTexture::Surface,
                            [0.5 + 0.5 * angle.cos(), 0.5 + 0.5 * angle.sin()],
                        ),
                    );
                }
                for i in 0..5 {
                    mesh.tri(k, first + i, first + (i + 1) % 5);
                }
            }
            5 => {
                let tip = add(at, [0., p.height * 2.2, 0.]);
                stick(mesh, at, tip, p.height * 0.16, color, PlantTexture::Surface);
                for k in 0..3 {
                    let angle = k as f32 * TAU / 3. + a;
                    stick(
                        mesh,
                        add(at, [0., p.height, 0.]),
                        add(
                            tip,
                            [
                                angle.cos() * p.height,
                                p.height * 0.66,
                                angle.sin() * p.height,
                            ],
                        ),
                        p.height * 0.11,
                        shade(color, 1.14),
                        PlantTexture::Surface,
                    );
                }
            }
            _ => {
                let leaves = if profile == 0 {
                    4
                } else if profile == 1 {
                    5
                } else {
                    7
                };
                let root_idx = mesh.point(
                    at,
                    shade(color, 0.61),
                    0.,
                    0.,
                    Organ::Leaf,
                    (PlantTexture::Surface, [0.5, 0.5]),
                );
                for k in 0..leaves {
                    let angle = k as f32 * TAU / leaves as f32 + a;
                    let reach = p.height * if profile == 1 { 2.3 } else { 1.15 };
                    let tip = mesh.point(
                        add(at, [angle.cos() * reach, p.height, angle.sin() * reach]),
                        shade(color, 1.18),
                        0.,
                        0.,
                        Organ::Leaf,
                        (
                            PlantTexture::Surface,
                            [0.5 + 0.5 * angle.cos(), 0.5 + 0.5 * angle.sin()],
                        ),
                    );
                    let side = mesh.point(
                        add(
                            at,
                            [
                                angle.cos() * reach * 0.35 - angle.sin() * reach * 0.25,
                                p.height * 0.32,
                                angle.sin() * reach * 0.35 + angle.cos() * reach * 0.25,
                            ],
                        ),
                        color,
                        0.,
                        0.,
                        Organ::Leaf,
                        (
                            PlantTexture::Surface,
                            [
                                0.5 + 0.5 * (angle.cos() * 0.35 - angle.sin() * 0.25),
                                0.5 + 0.5 * (angle.sin() * 0.35 + angle.cos() * 0.25),
                            ],
                        ),
                    );
                    mesh.tri(root_idx, side, tip);
                }
            }
        }
    }
}
