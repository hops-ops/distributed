//! What comes up by itself in the joints and on the ledges of old walls. Each plant
//! knows what it is rooted on, so that it goes when that does.
use super::{
    creeper::{old, shady, wander},
    mix, pigment, shade, unit, Detail, LeafShape, Mesh, Organ, PlantTexture, Season, Vec3,
};
use crate::masonry::{Hold, Touch};
use std::f32::consts::TAU;

/// Between two places where one may come up (m).
const APART: f32 = 0.22;
/// How much wider than the cushion its skirt is.
const SKIRT: f32 = 1.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Grass,
    Moss,
    Stonecrop,
    Spleenwort,
    /// What hangs in green bushes on old walls.
    Pellitory,
}

pub struct Weed {
    kind: Kind,
    seed: u32,
    pub on: Hold,
    /// Where it grows to.
    way: Vec3,
    /// How many times as wide as others it is.
    wide: f32,
}

/// Fewer where somebody looks after the place: `kept` is 0 for a ruin.
pub fn weeds(touch: &Touch, ground: impl Fn(f32, f32) -> f32, kept: f32, key: u32) -> Vec<Weed> {
    let [lo, hi] = touch.ends();
    let mut all = Vec::new();
    let mut try_at = |from: Vec3, way: Vec3, seed: u32| {
        let roll = |k: u32| unit(seed ^ k.wrapping_mul(0x9e37_79b9));
        let Some(mut on) = touch.meet(from, way, 40.) else {
            return;
        };
        let top = on.out[2] > 0.7;
        if !top {
            // In a wall they need a joint, the one below that stone.
            let seat = &touch.plan.seats[usize::from(on.seat)];
            let frame = &touch.plan.frames[usize::from(seat.frame)];
            let mut at = frame.find(on.at);
            at[2] = f32::from(seat.ends()[0][2]) * 1e-3 + 0.012;
            let at = frame.place(at);
            let before = std::array::from_fn(|k| at[k] + 0.1 * on.out[k]);
            match touch.meet(before, on.out.map(|v| -v), 0.2) {
                Some(there) if there.seat == on.seat => on = there,
                _ => return,
            }
        }
        if !old(touch, &on) || !top && on.out[2] < -0.1 {
            return;
        }
        let [x, y, z] = on.at;
        // They stand together where there is some earth and water.
        let good = wander(on.at.map(|v| v / 1.1), key ^ 0x77);
        let bare = kept + if top { 0.33 } else { 0.55 };
        if z < ground(x, y) + 0.2 || roll(1) > 4.5 * (good - bare) {
            return;
        }
        // On top moss makes mats, with grass between them.
        let mat = top && wander(on.at.map(|v| v / 0.8), key ^ 0x35) > 0.55;
        // Grass is on top, where it is light, and ferns are where it is not.
        let kind = match roll(5) + if top { 0. } else { 1. + 0.25 * shady(&on) } {
            _ if mat && roll(6) < 0.85 => Kind::Moss,
            p if p < 0.72 => Kind::Grass,
            p if p < 0.84 => Kind::Stonecrop,
            p if p < 0.92 => Kind::Moss,
            p if p < 1.12 => Kind::Pellitory,
            p if p < 1.30 => Kind::Grass,
            p if p < 1.45 => Kind::Stonecrop,
            p if p < 1.70 => Kind::Moss,
            _ => Kind::Spleenwort,
        };
        // Moss lies on its stone, the others turn up to the light.
        let up = if kind == Kind::Moss { 0. } else { 0.7 };
        let way = [on.out[0], on.out[1], on.out[2] + up];
        let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
        // As far as there is stone below.
        let lies = |far: f32| {
            [[far, 0.], [0., far], [-far, 0.], [0., -far]]
                .into_iter()
                .all(|[u, v]| {
                    let from = [x + u, y + v, z + 0.1];
                    touch.meet(from, [0., 0., -1.], 0.13).is_some()
                })
        };
        let wide = [2.8, 1.8]
            .into_iter()
            .find(|wide| mat && kind == Kind::Moss && lies(0.07 * wide));
        all.push(Weed {
            kind,
            seed,
            on,
            way: way.map(|v| v / long),
            wide: wide.unwrap_or(1.),
        });
    };
    let count = |k: usize| ((hi[k] - lo[k]) / APART) as u32;
    // From above, and from all four sides.
    for i in 0..count(0) {
        for j in 0..count(1) {
            let seed = crate::variation(key ^ i << 16 ^ j);
            let x = lo[0] + APART * (i as f32 + unit(seed ^ 8));
            let y = lo[1] + APART * (j as f32 + unit(seed ^ 9));
            try_at([x, y, hi[2] + 0.1], [0., 0., -1.], seed);
        }
    }
    for side in 0..4_usize {
        let (along, across) = (side % 2, 1 - side % 2);
        let mut way = [0.; 3];
        way[across] = if side < 2 { 1. } else { -1. };
        for i in 0..count(along) {
            for j in 0..count(2) {
                let seed = crate::variation(key ^ 0x5000_0000 ^ (side as u32) << 26 ^ i << 13 ^ j);
                let mut from = [0., 0., lo[2] + APART * (j as f32 + unit(seed ^ 8))];
                from[along] = lo[along] + APART * (i as f32 + unit(seed ^ 9));
                from[across] = if side < 2 { lo } else { hi }[across] - 0.1 * way[across];
                try_at(from, way, seed);
            }
        }
    }
    all
}

/// Those of them that still have something to stand on.
pub fn weeds_mesh<'a>(
    some: impl IntoIterator<Item = &'a Weed>,
    season: Season,
    detail: Detail,
) -> Mesh {
    let mut mesh = Mesh::default();
    for weed in some {
        let mut plant = tuft(weed, season, detail);
        // Meshes have y up.
        let [x, y, up] = weed.way;
        let way = [x, up, y];
        let side = if up.abs() < 0.99 {
            [y, 0., -x]
        } else {
            [1., 0., 0.]
        };
        let long = side.iter().map(|v| v * v).sum::<f32>().sqrt();
        let side = side.map(|v| v / long);
        let back: Vec3 = std::array::from_fn(|k| {
            let (a, b) = ((k + 1) % 3, (k + 2) % 3);
            side[a] * way[b] - side[b] * way[a]
        });
        let at = [weed.on.at[0], weed.on.at[2], weed.on.at[1]];
        for p in plant.positions.as_chunks_mut::<3>().0 {
            let [u, v, w] = *p;
            *p = std::array::from_fn(|k| at[k] + u * side[k] + v * way[k] + w * back[k]);
        }
        mesh.append(plant);
    }
    mesh
}

/// How one grows: a cushion of leaves. Lengths are in metres.
struct Habit {
    leaves: u32,
    long: f32,
    /// Half as wide as a leaf.
    half: f32,
    /// How far the cushion spreads, and how high it stands without its leaves.
    spread: f32,
    high: f32,
    /// How far the outer ones lean out.
    lean: f32,
    /// A blade without one.
    shape: Option<LeafShape>,
    young: u32,
    old: u32,
}

impl Kind {
    fn habit(self) -> Habit {
        let grass = Habit {
            leaves: 34,
            long: 0.36,
            half: 0.0032,
            spread: 0.09,
            high: 0.,
            lean: 0.9,
            shape: None,
            young: 0x6a8a38,
            old: 0xdcc48c,
        };
        match self {
            Self::Grass => grass,
            // A renderer draws its shoots.
            Self::Moss => Habit {
                leaves: 0,
                spread: 0.08,
                high: 0.025,
                young: 0x8c9c3a,
                old: 0x5d6b2a,
                ..grass
            },
            Self::Stonecrop => Habit {
                leaves: 70,
                long: 0.045,
                half: 0.0055,
                spread: 0.11,
                high: 0.03,
                lean: 1.,
                young: 0x98ab5c,
                old: 0x9a7a4c,
                ..grass
            },
            Self::Spleenwort => Habit {
                leaves: 20,
                long: 0.17,
                half: 0.0115,
                spread: 0.03,
                lean: 1.7,
                shape: Some(LeafShape::Frond),
                young: 0x5f8a34,
                old: 0x6b6430,
                ..grass
            },
            Self::Pellitory => Habit {
                leaves: 60,
                long: 0.055,
                half: 0.014,
                spread: 0.16,
                high: 0.15,
                lean: 1.6,
                shape: Some(LeafShape::Oval),
                young: 0x6f9440,
                old: 0x47662c,
            },
        }
    }
}

fn tuft(weed: &Weed, season: Season, detail: Detail) -> Mesh {
    let roll = |k: u32| unit(weed.seed ^ k.wrapping_mul(0x2545_f491));
    let habit = weed.kind.habit();
    let mut mesh = Mesh::default();
    // From afar there are fewer, and each stands for more.
    let far = detail <= Detail::Far;
    let some = habit.leaves.div_ceil(if far { 4 } else { 1 });
    let half = habit.half * if far { 2.8 } else { 1. };
    let size = 0.55 + 0.9 * roll(1) * roll(2);
    let [spread, high] =
        [habit.spread * weed.wide, habit.high * weed.wide.sqrt()].map(|v| v * size.sqrt());
    // The cushion, and around it a skirt that a renderer cuts ragged.
    let rises = |t: f32| high * (1. - 1.4 * t * t).max(0.08);
    // Stone holds little water, so that much of the grass is dry.
    let dry = match (weed.kind, season) {
        (Kind::Grass, Season::Winter) => 1.2,
        (Kind::Grass, Season::Summer | Season::Autumn) => 0.75,
        (_, Season::Winter | Season::Autumn) => 0.55,
        _ => 0.3,
    };
    let dry = (dry + 0.7 * (roll(3) - 0.5)).clamp(0., 1.);
    let blooms = weed.kind == Kind::Stonecrop && season == Season::Summer && roll(4) < 0.5;
    // A cushion looks closed: below its leaves are others.
    let bulge = |turn: f32| 1. + 0.25 * (3. * turn + TAU * roll(7)).sin();
    if high > 0. {
        let sides = match far {
            true => 5,
            false if weed.wide > 1. => 11,
            false => 7,
        };
        let first = mesh.maps.len() as u32;
        // The skin of moss keeps about a quarter of its light.
        let moss = shade(mix(pigment(habit.young), pigment(habit.old), dry), 3.2);
        let mut point = |t: f32, turn: f32| {
            let out = SKIRT * t * spread * bulge(turn);
            let (s, c) = turn.sin_cos();
            mesh.point(
                [out * c, rises(t), out * s],
                shade(moss, 1.1 - 0.35 * t),
                0.,
                0.,
                Organ::Tissue,
                (PlantTexture::Leaf, [0.5 + 0.5 * t * c, 0.5 + 0.5 * t * s]),
            );
        };
        point(0., 0.);
        for i in 0..2 * sides {
            point(
                [0.55, 1.][(i / sides) as usize],
                TAU * i as f32 / sides as f32,
            );
        }
        for i in 0..sides {
            let [a, b] = [i, (i + 1) % sides].map(|k| first + 1 + k);
            mesh.tri(first, b, a);
            mesh.quad(a, b, b + sides, a + sides);
        }
        mesh.leaf(first as usize, LeafShape::Moss, 32. * roll(8));
    }
    for i in 1..=some {
        let roll = |k: u32| roll(i * 8 + k);
        // They stand all over the cushion, the outer ones lower.
        let t = ((i as f32 - 0.5) / some as f32).sqrt();
        let turn = 2.4 * i as f32 + roll(0);
        let (s, c) = turn.sin_cos();
        let foot = [t * spread * bulge(turn), rises(t / SKIRT)];
        let long = habit.long * size * (1.1 - 0.4 * t) * (0.6 + 0.5 * roll(1));
        let lean = habit.lean * (0.15 + 0.5 * t + 0.35 * roll(2));
        let old = (1.5 * dry * roll(4) + 0.4 * dry).min(1.);
        let mut color = mix(pigment(habit.young), pigment(habit.old), old);
        if blooms && roll(6) < 0.35 {
            color = shade(pigment(0xffe040), 1.5);
        }
        // Little light gets into it.
        let light = if habit.high > 0. {
            0.55 + 0.45 * (1. - t) + 0.2 * roll(7)
        } else {
            1.
        };
        let phase = TAU * roll(5);
        let first = mesh.maps.len();
        let straight = far || habit.long < 0.1;
        let rows: &[f32] = if straight { &[0., 1.] } else { &[0., 0.6, 1.] };
        for &t in rows {
            // It bends further over the higher it gets.
            let out = foot[0] + long * lean * t * (0.35 + 0.65 * t);
            let up = foot[1] + long * t * (1. - 0.35 * lean * t);
            let tip = habit.shape.is_none() && t == 1.;
            for side in if tip { &[0.][..] } else { &[-1., 1.] } {
                let wide = half * side;
                mesh.point(
                    [out * c - wide * s, up, out * s + wide * c],
                    shade(color, light * (0.6 + 0.55 * t)),
                    phase,
                    0.25 * long * t * t,
                    Organ::Leaf,
                    (PlantTexture::Leaf, [0.5 + 0.5 * side, t]),
                );
            }
        }
        let rows = rows.len() - 1;
        if let Some(shape) = habit.shape {
            mesh.strip(first, [rows, 1], shape, 32. * roll(6));
        } else {
            let end = (first + 2 * rows) as u32;
            if rows > 1 {
                mesh.quad(end - 4, end - 3, end - 1, end - 2);
            }
            mesh.tri(end - 2, end - 1, end);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::masonry::{Building, Frame};

    #[test]
    fn they_stand_on_old_stone() {
        for what in [
            Building::Castle,
            Building::Wall,
            Building::Cottage,
            Building::Workshop,
        ] {
            let plan = what.plan(3, Frame::level([0.; 3]));
            let touch = Touch::new(&plan);
            let all = weeds(&touch, |_, _| what.depth(), 0., 5);
            assert!(!all.is_empty(), "{what:?}");
            for weed in &all {
                assert!(weed.on.at[2] > what.depth() && weed.on.out[2] >= -0.1);
                let before = std::array::from_fn(|k| weed.on.at[k] + 0.1 * weed.on.out[k]);
                assert!(!plan.shelters(before), "{what:?}");
                let [x, y, z] = weed.on.at;
                let mesh = weeds_mesh([weed], Season::Summer, Detail::Near);
                for p in mesh.positions.as_chunks::<3>().0 {
                    let far = (p[0] - x).hypot(p[1] - z).hypot(p[2] - y);
                    assert!(far < 0.8, "{:?} {far}", weed.kind);
                }
            }
            // Mats of moss lie on stone all over.
            let mut mats = all.iter().filter(|weed| weed.wide > 1.).peekable();
            // Only these have wide tops of stone.
            if matches!(what, Building::Castle | Building::Wall) {
                assert!(mats.peek().is_some(), "{what:?}");
            }
            assert!(mats.all(|weed| weed.kind == Kind::Moss && weed.on.out[2] > 0.7));
            let count = |detail| weeds_mesh(&all, Season::Summer, detail).triangle_count();
            assert!(2 * count(Detail::Far) < count(Detail::Near));
        }
    }
}
