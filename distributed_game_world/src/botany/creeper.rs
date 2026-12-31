//! Creepers on what is built of pieces. Their shoots feel their way over its faces
//! as it was built, fork, and lie over one another where they grow well. Each joint
//! knows what it clings to, so that it goes when that does.
//!
//! Unlike other plants they are measured as the pieces are, with z up.
use super::{mix, pigment, shade, unit, LeafShape, Mesh, Organ, PlantTexture, Rgb, Vec3};
use crate::masonry::{Form, Hold, Material, Touch};
use std::{collections::HashMap, f32::consts::TAU};

/// From joint to joint (m).
const STEP: f32 = 0.11;
/// From how far out of a face it feels for the next place on it, and how far that
/// may lie behind it. It bridges what is less.
const REACH: f32 = 0.34;
const BEHIND: f32 = 0.30;
/// From one to the next (m).
const APART: f32 = 5.;
/// How long what is counted as one place is, for how crowded that gets.
const CROWD: f32 = 0.16;

/// Where a shoot holds on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub at: Vec3,
    pub out: Vec3,
    /// The piece and its voxel that it hangs on.
    pub seat: u16,
    pub cell: u8,
    /// The joint that it grew from. None at the foot.
    from: Option<u32>,
    /// How many hang on it, with itself.
    bears: u32,
    /// How thick the leaves lie over the wall here (m).
    deep: f32,
}

/// Places where one would come up beside a building of stone, the best ones first: in
/// the shade, in corners, and where no door or window is.
pub fn feet(touch: &Touch, ground: impl Fn(f32, f32) -> f32, key: u32) -> Vec<Hold> {
    let [lo, hi] = touch.ends();
    let mut found = Vec::new();
    for side in 0..4_usize {
        let (along, across) = (side % 2, 1 - side % 2);
        let mut way = [0.; 3];
        way[across] = if side < 2 { 1. } else { -1. };
        let feel = |u: f32, up: f32| {
            let mut from = [0.; 3];
            from[along] = u;
            from[across] = if side < 2 {
                lo[across] - 0.5
            } else {
                hi[across] + 0.5
            };
            from[2] = ground(from[0], from[1]) + up;
            touch.meet(from, way, 4.).filter(|h| old(touch, h))
        };
        let count = ((hi[along] - lo[along]) / 0.7) as u32;
        for i in 0..count {
            let seed = crate::variation(key ^ (side as u32) << 16 ^ i);
            let u = lo[along] + 0.7 * (i as f32 + unit(seed));
            let Some(foot) = feel(u, 0.35) else { continue };
            // A wall without holes, as high as a door and as wide.
            let level = |du: f32, up: f32| {
                feel(u + du, up).is_some_and(|h| (h.at[across] - foot.at[across]).abs() < 0.8)
            };
            if ![(-0.6, 0.9), (0.6, 0.9), (0., 1.9), (-0.9, 1.5), (0.9, 1.5)]
                .into_iter()
                .all(|(du, up)| level(du, up))
            {
                continue;
            }
            let beside = [-1., 1.].map(|sign| {
                let mut side = [0.; 3];
                side[along] = sign;
                let from = std::array::from_fn(|k| foot.at[k] + 0.4 * foot.out[k]);
                touch.meet(from, side, 1.8).is_some()
            });
            let corner = f32::from(u8::from(beside[0] != beside[1]));
            let high = f32::from(u8::from(level(0., 3.)));
            let good = shady(&foot) + 0.5 * corner + high + 0.8 * unit(seed ^ 0x51);
            found.push((good, foot));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut feet: Vec<Hold> = Vec::new();
    for (_, foot) in found {
        let apart = |other: &Hold| {
            let way = add(foot.at, scaled(other.at, -1.));
            dot(way, way) > APART * APART
        };
        if feet.iter().all(apart) {
            feet.push(foot);
        }
    }
    feet
}

/// Whether plants hold on to it: rough stone or concrete that nobody looks after, and
/// not in a room.
pub(super) fn old(touch: &Touch, on: &Hold) -> bool {
    let before = std::array::from_fn(|k| on.at[k] + 0.1 * on.out[k]);
    rough(touch, on) && !touch.plan.shelters(before)
}

fn rough(touch: &Touch, on: &Hold) -> bool {
    matches!(
        touch.plan.seats[usize::from(on.seat)].material,
        Material::Limestone | Material::Sandstone | Material::Granite | Material::Concrete
    )
}

/// Whether it stays where it is for long enough: no log, barrel or pot does.
fn stays(touch: &Touch, on: &Hold) -> bool {
    let form = touch.plan.seats[usize::from(on.seat)].form;
    rough(touch, on) || !matches!(form, Form::Round { .. } | Form::Stave { .. })
}

/// 1 where the sun never comes, which is on the side of +y.
pub(super) fn shady(on: &Hold) -> f32 {
    0.5 - 0.5 * on.out[1]
}

/// Let one grow from its foot until it has about so many joints: shoot after shoot,
/// each from somewhere on those before it, on to where it is not crowded yet.
pub fn creep(
    touch: &Touch,
    foot: &Hold,
    ground: impl Fn(f32, f32) -> f32,
    key: u32,
    joints: usize,
) -> Vec<Joint> {
    let mut rolls = key;
    let mut roll = move || {
        rolls = rolls.wrapping_add(0x9e37_79b9);
        unit(rolls)
    };
    let mut all: Vec<Joint> = Vec::with_capacity(joints + joints / 4);
    let mut crowd: HashMap<[i32; 3], u8> = HashMap::new();
    // A few stems come up together.
    let side = cross([0., 0., 1.], foot.out);
    for i in 0..3 {
        let off = 0.16 * (i as f32 - 1.) + 0.1 * (roll() - 0.5);
        let from: Vec3 = std::array::from_fn(|k| foot.at[k] + off * side[k] + REACH * foot.out[k]);
        let from = [from[0], from[1], ground(from[0], from[1]) - 0.04];
        let hold = touch.meet(from, scaled(foot.out, -1.), 2. * REACH);
        all.extend(hold.map(|hold| Joint::on(&hold, None)));
    }
    let stems = all.len();
    for shoot in 0..joints {
        if all.len() >= joints || stems == 0 {
            break;
        }
        let from = if shoot < stems {
            shoot
        } else {
            (roll() * all.len() as f32) as usize
        };
        let mut here = all[from];
        let mut last = from as u32;
        let aside = if shoot < stems { 0.4 } else { 2.2 } * (roll() - 0.5);
        let up = flat([0., 0., 1.], here.out).unwrap_or(side);
        let mut way = unit_of(add(up, scaled(cross(here.out, up), aside)));
        // 1 as long as it climbs, -1 when it went over the top.
        let mut rises = 1.;
        let long = 12 + (36. * roll()) as usize;
        for step in 0..long {
            let turn = 0.9 * (roll() - 0.5);
            let bent = add(way, scaled(cross(here.out, way), turn));
            let bent = add(bent, [0., 0., 0.13 * rises]);
            // If one way ends, it tries another one.
            let next = [0., 1., -1.].into_iter().find_map(|aside| {
                let way = add(bent, scaled(cross(here.out, bent), aside));
                feel(touch, &here, flat(way, here.out)?).filter(|(hold, _)| stays(touch, hold))
            });
            let Some((hold, on)) = next else { break };
            let [x, y, z] = hold.at;
            if on[2] < 0. && z < ground(x, y) + 0.03 {
                break;
            }
            // It grows better in some places than in others.
            let good = if all.len() * 5 > joints * 4 {
                // At last single shoots run out over the bare stone around.
                0.
            } else {
                wander(scaled(hold.at, 1. / 0.8), key)
            };
            let there = crowd.entry(hold.at.map(crowded)).or_default();
            if step > 1 && f32::from(*there) > 1.5 + 5. * good {
                break;
            }
            *there += 1;
            if on[2] < -0.5 && here.out[2] > 0.6 {
                rises = -1.;
            }
            way = on;
            here = Joint::on(&hold, Some(last));
            last = all.len() as u32;
            all.push(here);
        }
    }
    thicken(&mut all, &crowd);
    hang(&mut all, touch, &mut roll);
    for i in (0..all.len()).rev() {
        if let Some(from) = all[i].from {
            all[from as usize].bears += all[i].bears;
        }
    }
    all
}

/// The next place that a shoot takes hold of, and which way it goes on from there.
fn feel(touch: &Touch, here: &Joint, way: Vec3) -> Option<(Hold, Vec3)> {
    let off = |by: f32, on: f32| -> Vec3 {
        std::array::from_fn(|k| here.at[k] + by * here.out[k] + on * way[k])
    };
    // Something stands out in front of it.
    if let Some(hold) = touch.meet(off(REACH, 0.), way, STEP + 0.05) {
        let on = flat(add(here.out, [0., 0., 0.5]), hold.out)?;
        return Some((hold, on));
    }
    let back = scaled(here.out, -1.);
    if let Some(hold) = touch.meet(off(REACH, STEP), back, REACH + BEHIND) {
        if dot(hold.out, here.out) > -0.2 {
            return Some((hold, flat(way, hold.out)?));
        }
    }
    // Around a corner, but not into a doorway.
    let hold = touch.meet(off(-0.05, STEP), scaled(way, -1.), STEP + 0.05)?;
    let from = std::array::from_fn(|k| hold.at[k] + 0.05 * hold.out[k]);
    if hold.out[2] < 0.6 && touch.meet(from, hold.out, 2.).is_some() {
        return None;
    }
    Some((hold, flat(back, hold.out)?))
}

fn crowded(v: f32) -> i32 {
    (v / CROWD).floor() as i32
}

/// The leaves lie the thicker the more shoots there are around.
fn thicken(all: &mut [Joint], crowd: &HashMap<[i32; 3], u8>) {
    for joint in all {
        let place = joint.at.map(crowded);
        let mut sum = 0.;
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let beside = [place[0] + x, place[1] + y, place[2] + z];
                    sum += f32::from(crowd.get(&beside).copied().unwrap_or(0));
                }
            }
        }
        joint.deep = 0.012 * (sum - 2.).clamp(1., 18.);
    }
}

/// Some shoots let go where it is thick, and hang down in front of it.
fn hang(all: &mut Vec<Joint>, touch: &Touch, roll: &mut impl FnMut() -> f32) {
    for i in 0..all.len() {
        let from = all[i];
        if from.deep < 0.08 || roll() > 0.07 {
            continue;
        }
        let out = if from.out[2] > 0.6 {
            continue;
        } else {
            from.out
        };
        let mut at = add(from.at, scaled(out, from.deep));
        let mut last = i as u32;
        let count = 3 + (9. * roll() * roll()) as u32;
        for k in 0..count {
            let lift = (0.05 - 0.02 * k as f32).max(-0.02);
            let sway = 0.03 * (roll() - 0.5);
            let side = cross([0., 0., 1.], out);
            // Not into what stands below.
            if touch.meet(at, [0., 0., -1.], 0.15).is_some() {
                break;
            }
            at = std::array::from_fn(|k| at[k] + lift * out[k] + sway * side[k]);
            at[2] -= 0.075;
            // Not in front of a window.
            if touch.meet(at, scaled(out, -1.), from.deep + 0.45).is_none() {
                break;
            }
            all.push(Joint {
                at,
                out,
                from: Some(last),
                bears: 1,
                deep: 0.,
                ..from
            });
            last = all.len() as u32 - 1;
        }
    }
}

impl Joint {
    fn on(hold: &Hold, from: Option<u32>) -> Self {
        Self {
            at: hold.at,
            out: hold.out,
            seat: hold.seat,
            cell: hold.cell,
            from,
            bears: 1,
            deep: 0.,
        }
    }

    /// Half of how thick its stem is (m).
    fn stout(&self) -> f32 {
        0.0018 * (self.bears as f32).powf(0.42)
    }
}

/// Some joints of a creeper with their leaves, and the stems between them. `there` tells
/// which of them still have something to hold on to. From `far` away the leaves are
/// fewer and larger, and in winter most are not `leafy`.
pub fn creeper_mesh(
    all: &[Joint],
    some: impl IntoIterator<Item = u32>,
    leafy: bool,
    far: bool,
    there: impl Fn(&Joint) -> bool,
) -> Mesh {
    let mut mesh = Mesh::default();
    let green = pigment(0x37592b);
    let bark = pigment(0x6b5d4c);
    for i in some {
        let joint = &all[i as usize];
        if !there(joint) {
            continue;
        }
        let from = joint.from.map(|f| &all[f as usize]).filter(|f| there(f));
        let stout = joint.stout();
        if let Some(from) = from {
            // Leaves hide a thin stem, and from afar a few of them do.
            if stout > 0.006 || joint.deep < if far { 0.05 } else { 0.10 } {
                let color = mix(shade(green, 0.9), bark, (stout / 0.005).min(1.));
                let round = stout > 0.012 && !far;
                stem(&mut mesh, [from, joint], round, color);
            }
        }
        // The old wood at the foot is bare.
        let bare = ((stout - 0.012) / 0.012).clamp(0., 1.);
        let young = 1. / (1. + 0.35 * joint.bears as f32);
        let (count, wide) = match (joint.deep > 0.05, far) {
            (true, false) => (6, 1.),
            (true, true) => (3, 1.75),
            (false, false) => (2, 1.),
            (false, true) => (1, 1.4),
        };
        for k in 0..if leafy { count } else { 0 } {
            let seed = crate::variation(i ^ k << 24 ^ 0x3a91_77c1);
            if unit(seed ^ 1) > 0.8 * bare {
                // Where they lie thick on a wall, large ones without light fill the gaps.
                let below = k == 0 && joint.deep > 0.09 && joint.out[2] < 0.6;
                let wide = if below { 1.5 } else { wide };
                leaf(&mut mesh, joint, seed, below, [young, wide], green);
            }
        }
    }
    mesh
}

/// Two directions on a face: level, and up from there.
fn sides(out: Vec3) -> [Vec3; 2] {
    let side = if out[2].abs() > 0.6 {
        [1., 0., 0.]
    } else {
        unit_of(cross([0., 0., 1.], out))
    };
    [side, cross(out, side)]
}

/// One that hangs from a joint, its tip down and its face to the light.
fn leaf(
    mesh: &mut Mesh,
    joint: &Joint,
    seed: u32,
    below: bool,
    [young, wide]: [f32; 2],
    green: Rgb,
) {
    let roll = |k: u32| unit(seed ^ k.wrapping_mul(0x517c_c1b7));
    let out = joint.out;
    let level = out[2] > 0.6;
    let [side, up] = sides(out);
    let high = if below { 0. } else { roll(2) };
    let around = TAU * roll(3);
    let far = 0.02 + 0.07 * roll(4);
    let base: Vec3 = std::array::from_fn(|k| {
        joint.at[k]
            + (0.012 + joint.deep * (0.15 + 0.85 * high)) * out[k]
            + far * (around.cos() * side[k] + around.sin() * up[k])
    });
    let turn = if level {
        around
    } else {
        // Down, and to that side of the shoot that it stands on.
        -0.25 * TAU + 0.75 * around.cos() + 0.7 * (roll(5) - 0.5)
    };
    let (s, c) = turn.sin_cos();
    let along: Vec3 = std::array::from_fn(|k| c * side[k] + s * up[k]);
    // Its upper end stands out from the wall, unless others press it down.
    let [lean, tilt] = if below {
        [0.; 2]
    } else {
        [0.25 + 0.5 * roll(6), 0.9 * (roll(7) - 0.5)]
    };
    let along = unit_of(add(
        along,
        scaled(out, if level { 1.2 * lean - 0.3 } else { lean }),
    ));
    let across = unit_of(add(cross(along, out), scaled(out, tilt)));
    let half = 0.5 * wide * (0.080 + 0.065 * roll(8)) * (1. - 0.45 * young);
    let face = cross(across, along);
    // Little light gets to the lower ones.
    let dark = match joint.deep {
        _ if below => 0.22,
        deep if deep > 0.05 => 0.42 + 0.58 * high,
        _ => 0.9,
    };
    let fresh = 0.8 * young + 0.7 * (roll(9) * high).powi(2);
    let color = mix(green, pigment(0x86a540), fresh.min(1.));
    let color = shade(color, dark * (0.85 + 0.3 * roll(10)));
    let phase = TAU * roll(11);
    let first = mesh.maps.len();
    // Foot, both sides and tip. It is folded along the middle.
    for ([x, y], drop) in [
        ([0., -1.], 0.),
        ([1., 0.], 0.22),
        ([-1., 0.], 0.22),
        ([0., 1.], 0.2),
    ] {
        let p: Vec3 = std::array::from_fn(|k| {
            base[k] + half * (x * across[k] + (y + 1.) * along[k] - drop * face[k])
        });
        mesh.point(
            [p[0], p[2], p[1]],
            color,
            phase,
            0.1 * half * (y + 1.) + 0.1 * joint.deep * half,
            Organ::Leaf,
            // As long as it is wide, on a chart for longer ones.
            (PlantTexture::Leaf, [0.5 + 0.5 * x, (y + 1.) / 3.4]),
        );
    }
    mesh.leaf(first, LeafShape::Ivy, 32. * roll(12));
    let i = first as u32;
    mesh.indices.extend([i, i + 3, i + 1, i, i + 2, i + 3]);
}

/// The wood between two joints. What is not `round` has only its front.
fn stem(mesh: &mut Mesh, ends: [&Joint; 2], round: bool, color: Rgb) {
    let thick = ends.map(Joint::stout);
    let way = unit_of(add(ends[1].at, scaled(ends[0].at, -1.)));
    let sides = if round { 6 } else { 2 };
    let first = (mesh.positions.len() / 3) as u32;
    for (end, (joint, r)) in ends.into_iter().zip(thick).enumerate() {
        let across = unit_of(cross(way, joint.out));
        for i in 0..=sides {
            let u = i as f32 / sides as f32;
            let (s, c) = (TAU * u * if round { 1. } else { 0.5 }).sin_cos();
            let p: Vec3 = std::array::from_fn(|k| {
                joint.at[k] + r * (c * across[k] + (0.6 + s) * joint.out[k])
            });
            mesh.point(
                [p[0], p[2], p[1]],
                shade(color, 0.75 + 0.35 * s),
                0.,
                0.,
                Organ::Stem,
                (PlantTexture::Stem, [u, end as f32]),
            );
        }
    }
    let row = sides as u32 + 1;
    for i in 0..sides as u32 {
        let a = first + i;
        mesh.quad(a, a + row, a + row + 1, a + 1);
    }
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] + b[k])
}
fn scaled(a: Vec3, by: f32) -> Vec3 {
    a.map(|v| v * by)
}
fn dot(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|k| a[k] * b[k]).sum()
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[(k + 1) % 3] * b[(k + 2) % 3] - a[(k + 2) % 3] * b[(k + 1) % 3])
}
fn unit_of(a: Vec3) -> Vec3 {
    scaled(a, 1. / dot(a, a).sqrt().max(1e-6))
}
/// The part of a direction that lies in a face, if there is any.
fn flat(way: Vec3, out: Vec3) -> Option<Vec3> {
    let on = add(way, scaled(out, -dot(way, out)));
    (dot(on, on) > 1e-3).then(|| unit_of(on))
}
/// Smooth noise from 0 to 1.
pub(super) fn wander(p: Vec3, key: u32) -> f32 {
    let base = p.map(f32::floor);
    let f: Vec3 = std::array::from_fn(|k| {
        let t = p[k] - base[k];
        t * t * (3. - 2. * t)
    });
    (0..8_u32)
        .map(|corner| {
            let side = |k: usize| corner >> k & 1;
            let weight: f32 = (0..3)
                .map(|k| if side(k) == 1 { f[k] } else { 1. - f[k] })
                .product();
            let hash = (0..3).fold(key, |hash, k| {
                crate::variation(hash ^ (base[k] as i32 + side(k) as i32) as u32)
            });
            weight * unit(hash)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::masonry::{Building, Frame};

    #[test]
    fn one_climbs_old_walls_and_lies_close_to_them() {
        for what in [
            Building::Castle,
            Building::Wall,
            Building::Cottage,
            Building::Workshop,
        ] {
            let plan = what.plan(3, Frame::level([0.; 3]));
            let touch = Touch::new(&plan);
            let low = |_, _| what.depth();
            let feet = feet(&touch, low, 7);
            assert!(!feet.is_empty(), "{what:?}");
            let foot = &feet[0];
            let all = creep(&touch, foot, low, 7, 2500);
            assert!(all.len() > 500, "{what:?} {}", all.len());
            assert!((0.01..0.1).contains(&all[0].stout()), "{}", all[0].stout());
            for (i, joint) in all.iter().enumerate() {
                if let Some(from) = joint.from {
                    let from_ = &all[from as usize];
                    assert!((from as usize) < i && from_.bears > joint.bears);
                }
                let on = &plan.seats[usize::from(joint.seat)];
                let turned = matches!(on.form, Form::Round { .. } | Form::Stave { .. });
                let loose = turned && on.material != Material::Limestone;
                assert!(!loose, "{what:?}: it climbs a thing of {:?}", on.material);
                // Strands hang free, the others have stone behind them.
                if joint.deep > 0. {
                    let before = std::array::from_fn(|k| joint.at[k] + 0.2 * joint.out[k]);
                    let behind = touch.meet(before, joint.out.map(|v| -v), 0.6);
                    assert!(behind.is_some(), "{what:?} {joint:?}");
                }
            }
            let mesh = |far, there: &dyn Fn(&Joint) -> bool| {
                creeper_mesh(&all, 0..all.len() as u32, true, far, there).triangle_count()
            };
            let near = mesh(false, &|_| true);
            assert!(near < 20 * all.len() && mesh(true, &|_| true) < near);
            // It goes with what it clings to.
            assert!(mesh(false, &|joint| joint.seat != foot.seat) < near);
            assert_eq!(mesh(false, &|_| false), 0);
        }
    }
}
