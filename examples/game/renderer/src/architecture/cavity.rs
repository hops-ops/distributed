//! The inside of a cave: one skin of rock around the air in it, the dripstone,
//! the crystals and the mushrooms that light it. The skin lies on the ground
//! of the rules wherever that can be walked on and is free elsewhere.
use super::grotto::roof_top;
use game_sim::{
    grid,
    mobpit::{cavern::Cave, PitRoomLayout, RoomTerrain},
};
use std::f32::consts::TAU;

type V3 = [f32; 3];

/// Size of a cell of the field that the skin is drawn from.
const CELL: f32 = 0.5;
/// Cells along a room.
const ACROSS: usize = 80;
/// The skin takes the place of the ground this far from the middle.
#[cfg(target_arch = "wasm32")]
pub(crate) const EDGE: f32 = 17.;
/// Half the width of the vault over a doorway.
const VAULT: f32 = 3.1;
/// Where the shaft of light falls, beside the largest crystal.
pub(crate) const SHAFT: [f32; 2] = [0.9, -0.7];

/// A mesh with two free rows for its shader.
#[derive(Default)]
pub(crate) struct Skin {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    pub colors: Vec<f32>,
    pub uv: Vec<f32>,
    pub uv1: Vec<f32>,
}

impl Skin {
    fn vertex(&mut self, p: V3, color: V3, uv: [f32; 2], uv1: [f32; 2]) -> u32 {
        self.positions.extend(p);
        self.colors.extend(color);
        self.uv.extend(uv);
        self.uv1.extend(uv1);
        (self.positions.len() / 3 - 1) as u32
    }

    /// Rings of `sides` points each, joined to a tube.
    fn tube(&mut self, first: u32, sides: u32, rings: u32) {
        for ring in 0..rings - 1 {
            for i in 0..sides {
                let [a, b] = [i, (i + 1) % sides].map(|i| first + ring * sides + i);
                self.indices
                    .extend([a, b, a + sides, b, b + sides, a + sides]);
            }
        }
    }
}

/// Crystals grown from one spot, away from the rock.
#[derive(Clone, Copy)]
struct Cluster {
    at: V3,
    size: f32,
    out: V3,
    key: u32,
}

struct Lamp {
    at: V3,
    color: V3,
    /// Whether rock in between is looked for.
    casts: bool,
}

pub(crate) struct Cavity {
    pub rock: Skin,
    pub gems: Skin,
    pub caps: Skin,
}

fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] + b[k])
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] - b[k])
}
fn mul(a: V3, s: f32) -> V3 {
    a.map(|v| v * s)
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| {
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        a[i] * b[j] - a[j] * b[i]
    })
}
fn unit(a: V3) -> V3 {
    mul(a, 1. / dot(a, a).sqrt().max(1e-6))
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn roll(key: u32, k: u32) -> f32 {
    grid::unit(grid::hash32(key ^ k.wrapping_mul(0x9e37_79b9)))
}

/// Smooth noise from 0 to 1 over a lattice of one metre.
fn noise(p: V3) -> f32 {
    let i = p.map(f32::floor);
    let w: V3 = std::array::from_fn(|k| {
        let f = p[k] - i[k];
        f * f * (3. - 2. * f)
    });
    let at = |c: usize| {
        let [x, y, z] = [0, 1, 2].map(|k| (i[k] as i32 + (c >> k & 1) as i32) as u32);
        let key =
            x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ z.wrapping_mul(0xcb1a_b31f);
        grid::unit(grid::hash32(key))
    };
    let along = |c: usize| mix(at(c), at(c + 1), w[0]);
    let level = |c: usize| mix(along(c), along(c + 2), w[1]);
    mix(level(0), level(4), w[2])
}

/// What color the crystal has around a place, as in grotto/light.wgsl: blue,
/// pink and amber, each toward its own side.
fn tint([x, _, z]: V3) -> V3 {
    let (x, z) = (x, z + 3.);
    let far = 3. + x.hypot(z);
    let hues = [
        ([-1., 0.], [0.20, 0.80, 0.97]),
        ([0.5, 0.866], [0.95, 0.34, 0.86]),
        ([0.5, -0.866], [1.0, 0.52, 0.20]),
    ];
    let weights = hues.map(|([a, b], _): ([f32; 2], V3)| (4. * (a * x + b * z) / far).exp());
    let total: f32 = weights.iter().sum();
    std::array::from_fn(|k| (0..3).map(|i| hues[i].1[k] * weights[i]).sum::<f32>() / total)
}

/// Height of the rock over a place, down to the ground beside the vaults that
/// lead out through the doorways.
fn vault(cave: &Cave, x: f32, y: f32, ground: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let (deep, across) = (ax.max(ay), ax.min(ay));
    let mut hall = cave.ceiling(x, y);
    if !cave.neon() {
        // The shaft that the light comes down.
        let d = (x - SHAFT[0]).hypot(y - SHAFT[1]) / 1.7;
        hall += 4. * (-d * d).exp();
    }
    let hall = hall.min(roof_top(cave, x, y) - 1.);
    let round = (9.6 - across * across).max(0.).sqrt();
    let lane = cave.ledge(x, y) + 3.7 + round + 0.5 * cave.noise(x, y, 22, 4)
        - 9. * (across - VAULT).max(0.);
    mix(hall, lane.max(ground - 1.), smooth(15.4, 16.6, deep))
}

/// How far a place is from rock, less than zero in it.
struct Field {
    low: V3,
    n: [usize; 3],
    value: Vec<f32>,
}

impl Field {
    fn new(cave: &Cave, terrain: &RoomTerrain) -> Self {
        let place = |i: usize| (i as f32 - ACROSS as f32 / 2.) * CELL;
        const ROW: usize = ACROSS + 1;
        let ground: Vec<f32> = (0..ROW * ROW)
            .map(|i| {
                let (x, y) = (place(i % ROW), place(i / ROW));
                // The steps are masonry, and lie on what is left of a slope.
                let stairs = cave.stairs.iter().any(|stair| {
                    let (u, v) = if stair.along_x { (x, y) } else { (y, x) };
                    u.abs() <= Cave::FLIGHT && v * stair.side >= Cave::STAIR[0]
                });
                let ground = terrain.surface(x, y).map_or(0., |p| p.0);
                ground - if stairs { 0.3 } else { 0.02 }
            })
            .collect();
        let roof: Vec<f32> = (0..ROW * ROW)
            .map(|i| vault(cave, place(i % ROW), place(i / ROW), ground[i]))
            .collect();
        // Steepness at a column, from which heights become distances.
        let steep = |of: &[f32], i: usize| {
            let (x, y) = (i % ROW, i / ROW);
            let [e, w] = [(x + 1).min(ACROSS), x.saturating_sub(1)].map(|x| of[x + y * ROW]);
            let [n, s] = [(y + 1).min(ACROSS), y.saturating_sub(1)].map(|y| of[x + y * ROW]);
            ((e - w).hypot(n - s) / (2. * CELL)).min(12.)
        };
        let lowest = ground.iter().copied().fold(f32::MAX, f32::min) - 1.;
        let highest = roof.iter().copied().fold(f32::MIN, f32::max) + 1.;
        let n = [ROW, ((highest - lowest) / CELL).ceil() as usize + 1, ROW];
        let low = [place(0), lowest, place(0)];
        let mut value = vec![0.; n[0] * n[1] * n[2]];
        for column in 0..ROW * ROW {
            let (x, z) = (column % ROW, column / ROW);
            let slopes = [steep(&ground, column), steep(&roof, column)];
            let [down, up] = slopes.map(|s| 1. / (1. + s * s).sqrt());
            // Whatever can be walked on stays as the rules have it.
            let free = smooth(0.85, 1.6, slopes[0]);
            for y in 0..n[1] {
                let p = [place(x), lowest + y as f32 * CELL, place(z)];
                let mut floor = (p[1] - ground[column]) * down;
                let mut over = (roof[column] - p[1]) * up;
                if floor.min(over).abs() < 1.6 {
                    let rough = 0.70
                        - 0.80 * noise([p[0] * 0.55, p[1] * 0.42, p[2] * 0.55])
                        - 0.42 * noise(mul(p, 1.15));
                    floor += rough * free;
                    over += rough;
                }
                value[x + n[0] * (y + n[1] * z)] = floor.min(over);
            }
        }
        Self { low, n, value }
    }

    /// A knob of rock.
    fn stud(&mut self, at: V3, r: f32) {
        let span: [std::ops::RangeInclusive<usize>; 3] = std::array::from_fn(|k| {
            let near = |far: f32| ((at[k] + far - self.low[k]) / CELL).max(0.) as usize;
            near(-r - 1.)..=near(r + 1.).min(self.n[k] - 1)
        });
        let [xs, ys, zs] = span;
        for z in zs {
            for y in ys.clone() {
                for x in xs.clone() {
                    let p = add(self.low, mul([x, y, z].map(|v| v as f32), CELL));
                    let gap = dot(sub(p, at), sub(p, at)).sqrt() - r;
                    let value = &mut self.value[x + self.n[0] * (y + self.n[1] * z)];
                    *value = value.min(gap);
                }
            }
        }
    }

    fn at(&self, p: V3) -> f32 {
        let q: V3 = std::array::from_fn(|k| {
            ((p[k] - self.low[k]) / CELL).clamp(0., (self.n[k] - 1) as f32 - 1e-3)
        });
        let i = q.map(|v| v as usize);
        let f: V3 = std::array::from_fn(|k| q[k] - i[k] as f32);
        let step = [1, self.n[0], self.n[0] * self.n[1]];
        let start = i[0] * step[0] + i[1] * step[1] + i[2] * step[2];
        let along = |o: usize| mix(self.value[start + o], self.value[start + o + 1], f[0]);
        let level = |o: usize| mix(along(o), along(o + step[1]), f[1]);
        mix(level(0), level(step[2]), f[2])
    }

    /// The surface, one vertex to each cell that it passes through.
    fn skin(&self) -> (Vec<V3>, Vec<u32>) {
        let step = [1, self.n[0], self.n[0] * self.n[1]];
        let mut points = Vec::new();
        let mut indices = Vec::new();
        let mut of = vec![u32::MAX; self.value.len()];
        // The outermost cells stay out, where the doorways open.
        for z in 1..self.n[2] - 2 {
            for y in 0..self.n[1] - 1 {
                for x in 1..self.n[0] - 2 {
                    let start = x + step[1] * y + step[2] * z;
                    let corner =
                        |c: usize| start + (c & 1) + (c >> 1 & 1) * step[1] + (c >> 2) * step[2];
                    let v: [f32; 8] = std::array::from_fn(|c| self.value[corner(c)]);
                    let air = v.iter().filter(|v| **v > 0.).count();
                    if air == 0 || air == 8 {
                        continue;
                    }
                    let (mut sum, mut count) = ([0.; 3], 0.);
                    for a in 0..8usize {
                        for k in 0..3 {
                            let b = a | 1 << k;
                            if b == a || (v[a] > 0.) == (v[b] > 0.) {
                                continue;
                            }
                            let mut p = [a & 1, a >> 1 & 1, a >> 2].map(|v| v as f32);
                            p[k] += v[a] / (v[a] - v[b]);
                            sum = add(sum, p);
                            count += 1.;
                        }
                    }
                    let cell = [x, y, z].map(|v| v as f32);
                    of[start] = points.len() as u32;
                    points.push(add(self.low, mul(add(cell, mul(sum, 1. / count)), CELL)));
                }
            }
        }
        for z in 1..self.n[2] - 2 {
            for y in 1..self.n[1] - 1 {
                for x in 1..self.n[0] - 2 {
                    let start = x + step[1] * y + step[2] * z;
                    for k in 0..3 {
                        let (a, b) = (self.value[start] > 0., self.value[start + step[k]] > 0.);
                        if a == b {
                            continue;
                        }
                        // The four cells around this edge of the lattice.
                        let (u, v) = (step[(k + 1) % 3], step[(k + 2) % 3]);
                        let ring = [start, start - u, start - u - v, start - v].map(|i| of[i]);
                        if ring.contains(&u32::MAX) {
                            continue;
                        }
                        let [p, q, r, s] = ring;
                        // Faces look into the air.
                        indices.extend(if b {
                            [p, q, r, p, r, s]
                        } else {
                            [p, r, q, p, s, r]
                        });
                    }
                }
            }
        }
        (points, indices)
    }
}

/// A tapering column that grew drop by drop, `long` metres up or down.
fn dripstone(rock: &mut Skin, foot: V3, long: f32, r: f32, down: bool, key: u32) {
    let (sides, rings) = if long < 2. { (7, 7) } else { (9, 10) };
    let first = (rock.positions.len() / 3) as u32;
    let sign = if down { -1. } else { 1. };
    let bend = [1, 2].map(|k| (roll(key, k) - 0.5) * 0.16 * long);
    let phase = [3, 4, 5].map(|k| roll(key, k) * TAU);
    for ring in 0..rings {
        // Closer rings toward the tip.
        let t = 1. - (1. - ring as f32 / (rings - 1) as f32).powf(1.35);
        let left = (1. - t) * long;
        let wide = r
            * ((1. - t) + 0.30 * (1. - t).powi(5) + 0.03)
            * (1. + 0.10 * (left * 3.1 + phase[0]).sin() + 0.05 * (left * 8.3 + phase[1]).sin());
        for side in 0..sides {
            let a = side as f32 / sides as f32 * TAU;
            let wide = wide * (1. + 0.10 * (3. * a + phase[2] + 0.8 * left).sin());
            let (s, c) = a.sin_cos();
            // Rings turn the same way round for both, seen from outside.
            let p = [
                foot[0] + bend[0] * t * t + wide * c,
                foot[1] + sign * t * long,
                foot[2] + bend[1] * t * t - sign * wide * s,
            ];
            rock.vertex(p, [0.; 3], [0.; 2], [0.; 2]);
        }
    }
    rock.tube(first, sides, rings);
}

/// Seven six-sided crystals. Each vertex carries the foot, the axis, the width
/// and the length of its own, from which the shader knows all of its faces.
fn grow(gems: &mut Skin, cluster: &Cluster) {
    let Cluster { at, size, out, key } = *cluster;
    let east = unit(cross(out, [0.31, 0.17, 0.93]));
    let north = cross(out, east);
    let turn = roll(key, 90) * TAU;
    for j in 0..7u32 {
        let r = |k: u32| roll(key, 7 * k + j);
        let around = turn + j as f32 * 0.92 + r(1) * 0.6;
        let (lean, tall, wide) = if j == 0 {
            (0.06, 2.35, 0.36)
        } else {
            (0.32 + r(2) * 0.42, 0.75 + r(3), 0.15 + r(4) * 0.13)
        };
        let (tall, wide) = (tall * size, wide * size);
        let (s, c) = around.sin_cos();
        let away = add(mul(east, c), mul(north, s));
        let (s, c) = lean.sin_cos();
        let axis = add(mul(out, c), mul(away, s));
        let side = add(mul(away, c), mul(out, -s));
        let third = cross(axis, side);
        let corner = |i: u32, up: f32| {
            let (s, c) = ((i as f32 + 0.5) * TAU / 6.).sin_cos();
            let out = wide / 0.866_025;
            let flat = add(mul(side, c * out), mul(third, s * out));
            add(at, add(flat, mul(axis, up)))
        };
        let shoulder = tall - 1.74 * wide;
        let tip = add(at, mul(axis, tall));
        for i in 0..6 {
            let (a, b) = (corner(i, -0.5 * size), corner(i + 1, -0.5 * size));
            let (c, d) = (corner(i + 1, shoulder), corner(i, shoulder));
            for face in [vec![a, b, c, d], vec![d, c, tip]] {
                let points: Vec<u32> = face
                    .iter()
                    .map(|&p| {
                        gems.vertex(p, at, [wide, tall.copysign(axis[1])], [axis[0], axis[2]])
                    })
                    .collect();
                for k in 1..points.len() - 1 {
                    gems.indices.extend([points[0], points[k], points[k + 1]]);
                }
            }
        }
    }
}

/// A bell on a bent stem, `size` metres in half its width.
fn mushroom(caps: &mut Skin, foot: V3, size: f32, glow: V3, key: u32) {
    const SIDES: u32 = 16;
    let bell = |r: f32| ((1. - r * r).max(0.).sqrt() - 0.30 * r * r) / 1.35;
    // Radius, height, and how far up the cap: zero on the stem.
    let mut rings: Vec<[f32; 3]> = [-0.4, 0.2, 1., 2.6]
        .map(|y: f32| [0.13 + 0.10 * (-2.2 * y.max(0.)).exp(), y, 0.])
        .into();
    rings.extend([0.13, 0.5, 0.85, 0.96].map(|r| [r, 2.47 + bell(r), 1.]));
    rings.extend([1., 0.99, 0.93, 0.80, 0.60, 0.35, 0.03].map(|r: f32| {
        let up = bell(r);
        [r, 2.55 + up, 1. + (up + 0.4).clamp(0., 1.)]
    }));
    let first = (caps.positions.len() / 3) as u32;
    let lean = [1, 2].map(|k| (roll(key, k) - 0.5) * 0.12);
    for &[r, y, cap] in &rings {
        for i in 0..SIDES {
            let (s, c) = (i as f32 / SIDES as f32 * TAU).sin_cos();
            let p = [lean[0] * y * y + r * c, y, lean[1] * y * y - r * s];
            caps.vertex(add(foot, mul(p, size)), glow, [cap, roll(key, 3)], [0.; 2]);
        }
    }
    caps.tube(first, SIDES, rings.len() as u32);
}

/// Where crystals grow: on the footings that the rules keep clear for them, in
/// the corners of the ledge, along the stairs, and down from the roof.
fn clusters(cave: &Cave, layout: &PitRoomLayout, field: &Field, seed: u32) -> Vec<Cluster> {
    let ground = |x: f32, y: f32, from: f32| {
        let mut h = from;
        while field.at([x, h, y]) > 0. && h > from - 30. {
            h -= 0.1;
        }
        h
    };
    let mut all = Vec::new();
    const UP: V3 = [0., 1., 0.];
    let plant = |all: &mut Vec<Cluster>, at: V3, size: f32, out: V3| {
        let key = grid::hash32(seed ^ 0x6e3 ^ (all.len() as u32).wrapping_mul(0x9e37_79b9));
        all.push(Cluster { at, size, out, key });
    };
    if !cave.neon() {
        for (i, o) in layout.obstacles.iter().enumerate() {
            let at = [o.x, ground(o.x, o.y, cave.floor + 2.5), o.y];
            match o.look {
                3 => plant(&mut all, at, 2.1, UP),
                1 if grows(i) => plant(&mut all, at, 1.75 * o.r, UP),
                _ => {}
            }
        }
        for (x, y) in [(14.3, 14.5), (-14.5, 14.3), (-14.3, -14.5), (14.5, -14.3)] {
            let ledge = cave.ledge(x, y);
            plant(&mut all, [x, ground(x, y, ledge + 2.), y], 0.8, UP);
        }
        // Out of the walls and the roof, wherever a ray from the middle ends.
        for i in 0..44u32 {
            let (s, c) = (i as f32 * 2.399_963 + 1.).sin_cos();
            let rise = -0.12 + 1.05 * roll(seed, 300 + i);
            let ray = unit([c, rise, s]);
            let mut at = [0., cave.floor + 3., 0.];
            while field.at(at) > 0. && at[0].abs().max(at[2].abs()) < 17. {
                at = add(at, mul(ray, 0.1));
            }
            let slope = |k: usize| {
                let mut step = [0.; 3];
                step[k] = 0.4;
                field.at(add(at, step)) - field.at(sub(at, step))
            };
            let normal = unit([slope(0), slope(1), slope(2)]);
            let ledge = at[1] - cave.ledge(at[0], at[2]);
            // Clear of the ways out, and of the heads of those on the ledge.
            let lane = at[0].abs().min(at[2].abs()) < 3.4 && ledge > -1.5;
            let near = |o: &Cluster| dot(sub(o.at, at), sub(o.at, at)) < 9.;
            if normal[1] > 0.6 || lane || (-0.5..2.6).contains(&ledge) || all.iter().any(near) {
                continue;
            }
            let size = 0.75 + 0.95 * roll(seed, 400 + i).powi(2);
            plant(
                &mut all,
                at,
                size,
                unit(add(
                    normal,
                    [0., if normal[1] < -0.3 { 0. } else { 1.1 }, 0.],
                )),
            );
        }
    }
    // Small ones along the open edge of the stairs light the way out.
    for stair in &cave.stairs {
        for i in 0..9 {
            let u = Cave::FLIGHT - (i as f32 + 0.7) * Cave::FLIGHT / 4.5;
            let (u, v) = (u * stair.start, (Cave::STAIR[0] + 0.2) * stair.side);
            let (x, y) = if stair.along_x { (u, v) } else { (v, u) };
            plant(&mut all, [x, cave.step(stair, u) + 0.02, y], 0.2, UP);
        }
    }
    all
}

/// Whether crystal grows on a footing of the cave and not dripstone.
fn grows(obstacle: usize) -> bool {
    !obstacle.is_multiple_of(3)
}

/// Mushrooms in rings on the floor and the ledge, clear of the steps.
fn mushrooms(
    cave: &Cave,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    seed: u32,
) -> Vec<(V3, f32, V3)> {
    let mut all = Vec::new();
    for ring in 0..26u32 {
        let key = grid::hash32(seed ^ 0x1f5 ^ ring.wrapping_mul(0x9e37_79b9));
        let [x, y] = [1, 2].map(|k| (2. * roll(key, k) - 1.) * 14.6);
        let hue = roll(key, 3);
        let glow = std::array::from_fn(|k| mix([0.05, 0.85, 0.60][k], [0.20, 0.34, 1.0][k], hue));
        for i in 0..3 + (roll(key, 4) * 4.) as u32 {
            let r = |k: u32| roll(key, 10 * i + 20 + k);
            let (x, y) = (x + (r(0) - 0.5) * 2.4, y + (r(1) - 0.5) * 2.4);
            let Some((ground, slope)) = terrain.surface(x, y) else {
                continue;
            };
            let on_way = x.abs().min(y.abs()) < 2.6 && x.abs().max(y.abs()) > 10.;
            let blocked = layout
                .obstacles
                .iter()
                .any(|o| (o.x - x).hypot(o.y - y) < o.r + 0.2);
            let on_stairs = cave.stairs.iter().any(|stair| {
                let v = if stair.along_x { y } else { x };
                (Cave::STAIR[0] - 0.6..Cave::STAIR[1] + 0.8).contains(&(v * stair.side))
            });
            if on_way || blocked || on_stairs || slope[0].hypot(slope[1]) > 0.35 {
                continue;
            }
            all.push(([x, ground - 0.02, y], 0.09 + 0.17 * r(2).powi(2), glow));
        }
    }
    all
}

pub(crate) fn cavity(
    cave: &Cave,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    seed: u32,
) -> Cavity {
    let mut field = Field::new(cave, terrain);
    let clusters = clusters(cave, layout, &field, seed);
    for grown in clusters.iter().filter(|c| c.size > 0.5) {
        let root = mul(grown.out, -0.62 * grown.size);
        field.stud(add(grown.at, root), 0.95 * grown.size);
    }
    let mut rock = Skin::default();
    let (points, indices) = field.skin();
    for p in points {
        rock.vertex(p, [0.; 3], [0.; 2], [0.; 2]);
    }
    rock.indices = indices;

    // Dripstone hangs all over the roof, out of reach of the living.
    const APART: f32 = 2.1;
    let half = (15. / APART) as i32;
    for j in -half..=half {
        for i in -half..=half {
            let key = grid::mix(seed, 0x3a7, i, j);
            let [x, y] =
                [(i, 1), (j, 2)].map(|(v, k)| (v as f32 + 0.7 * (roll(key, k) - 0.5)) * APART);
            let Some((ground, _)) = terrain.surface(x, y) else {
                continue;
            };
            let mut roof = ground + 3.;
            while field.at([x, roof, y]) > 0. && roof < ground + 30. {
                roof += 0.1;
            }
            let id = roll(key, 3);
            let long = ((0.13 + 0.50 * id * id) * (roof - ground)).min(roof - ground - 4.6);
            let lit = (x - SHAFT[0]).hypot(y - SHAFT[1]) < 2.2 && !cave.neon();
            if long < 0.6 || lit || roll(key, 4) < 0.12 {
                continue;
            }
            let r = long * (0.09 + 0.05 * roll(key, 5)) + 0.12;
            dripstone(&mut rock, [x, roof + 0.35, y], long + 0.35, r, true, key);
        }
    }
    for (i, o) in layout.obstacles.iter().enumerate() {
        if o.look != 1 || grows(i) && !cave.neon() {
            continue;
        }
        let key = grid::hash32(seed ^ 0x77 ^ (i as u32).wrapping_mul(0x9e37_79b9));
        let foot = [
            o.x,
            terrain.surface(o.x, o.y).map_or(cave.floor, |p| p.0) - 0.25,
            o.y,
        ];
        dripstone(
            &mut rock,
            foot,
            2.2 + 1.5 * roll(key, 9),
            o.r * 1.05,
            false,
            key,
        );
        for k in 0..3 {
            let (s, c) = (roll(key, 20 + k) * TAU).sin_cos();
            let at = add(foot, [c * o.r * 0.62, 0., s * o.r * 0.62]);
            let [long, wide] = [
                0.6 + 0.9 * roll(key, 30 + k),
                0.24 + 0.14 * roll(key, 40 + k),
            ];
            dripstone(&mut rock, at, long, o.r * wide, false, key ^ k);
        }
    }

    let mut lamps = Vec::new();
    let mut gems = Skin::default();
    for cluster in &clusters {
        grow(&mut gems, cluster);
        lamps.push(Lamp {
            at: add(cluster.at, mul(cluster.out, 0.9 * cluster.size)),
            color: mul(tint(cluster.at), 5.2 * cluster.size.powf(1.6)),
            casts: cluster.size > 1.,
        });
    }
    let mut caps = Skin::default();
    for (i, (foot, size, glow)) in mushrooms(cave, layout, terrain, seed)
        .into_iter()
        .enumerate()
    {
        mushroom(&mut caps, foot, size, glow, grid::hash32(seed ^ i as u32));
        lamps.push(Lamp {
            at: add(foot, [0., 2.2 * size, 0.]),
            color: mul(glow, 3. * size),
            casts: false,
        });
    }
    // The fire bowls on the ledge.
    for o in layout.obstacles.iter().filter(|o| o.look == 0) {
        lamps.push(Lamp {
            at: [o.x, cave.ledge(o.x, o.y) + 1.9, o.y],
            color: [9., 3.6, 1.1],
            casts: false,
        });
    }
    light(&mut rock, &field, &lamps);
    Cavity { rock, gems, caps }
}

/// Bakes what reaches each vertex from every lamp, and how open it lies.
fn light(rock: &mut Skin, field: &Field, lamps: &[Lamp]) {
    let points = rock.positions.as_chunks::<3>().0;
    let mut normals = vec![[0.; 3]; points.len()];
    for face in rock.indices.as_chunks::<3>().0 {
        let [a, b, c] = face.map(|i| points[i as usize]);
        let (u, v) = (sub(b, a), sub(c, a));
        let n = cross(u, v);
        for &i in face {
            normals[i as usize] = add(normals[i as usize], n);
        }
    }
    let colors = rock.colors.as_chunks_mut::<3>().0;
    for ((&p, n), color) in points.iter().zip(normals).zip(colors) {
        let n = unit(n);
        let open = [0.5, 1.1, 2.4]
            .map(|h: f32| (field.at(add(p, mul(n, h))) / h).clamp(0., 1.))
            .iter()
            .sum::<f32>()
            / 3.;
        let mut sum = [0.; 3];
        for lamp in lamps {
            let to = sub(lamp.at, p);
            let square = dot(to, to);
            let brightest = lamp.color[0].max(lamp.color[1]).max(lamp.color[2]);
            if brightest < 0.012 * square {
                continue;
            }
            let far = square.sqrt().max(1e-3);
            let facing = 0.25 + 0.75 * (dot(n, to) / far).max(0.);
            let mut clear = 1.;
            if lamp.casts {
                for i in 1..8 {
                    let at = add(add(p, mul(n, 0.3)), mul(to, i as f32 / 8.));
                    clear = f32::min(clear, 0.25 + smooth(-0.5, 0.3, field.at(at)));
                }
            }
            let power = facing * clear.min(1.) / (0.7 + square);
            sum = add(sum, mul(lamp.color, power));
        }
        *color = mul(sum, 0.25 + 0.75 * open);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, upland::upland, PitRoomContext, DEFAULT_SEED};

    fn built(x: i32, y: i32) -> (Cavity, RoomTerrain, PitRoomLayout) {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        };
        let terrain = game_sim::mobpit::terrain(&ctx);
        let layout = pit_room(&ctx);
        let upland = upland(DEFAULT_SEED, (x, y));
        let made = cavity(upland.cave().unwrap(), &layout, &terrain, 7);
        (made, terrain, layout)
    }

    #[test]
    fn the_skin_lies_on_the_ground_that_is_walked_on() {
        for (x, y) in [(9, -1), (10, -2)] {
            let (made, terrain, _) = built(x, y);
            let mut near = 0;
            for &[x, h, z] in made.rock.positions.as_chunks::<3>().0 {
                let Some((ground, slope)) = terrain.surface(x, z) else {
                    continue;
                };
                // Level all around, and not dripstone.
                let level = [[0.6, 0.], [-0.6, 0.], [0., 0.6], [0., -0.6]]
                    .iter()
                    .all(|[a, b]| {
                        terrain
                            .surface(x + a, z + b)
                            .is_some_and(|(g, _)| (g - ground).abs() < 0.3)
                    });
                if level && slope[0].hypot(slope[1]) < 0.4 && (h - ground).abs() < 0.6 {
                    near += usize::from((h - ground).abs() < 0.12);
                }
            }
            assert!(near > 1500, "{near}");
            let faces = made.rock.indices.len() / 3;
            assert!((20_000..85_000).contains(&faces), "{faces}");
            assert!(made.rock.colors.iter().all(|c| c.is_finite()));
            assert!(made.rock.positions.iter().all(|c| c.is_finite()));
        }
    }

    #[test]
    fn a_crystal_cave_has_crystal_and_both_have_lit_stairs() {
        let (crystal, ..) = built(9, -1);
        let (neon, ..) = built(10, -2);
        assert!(crystal.gems.indices.len() > neon.gems.indices.len());
        assert!(!neon.gems.indices.is_empty());
        assert!(crystal.caps.indices.len() > 3000);
    }
}
