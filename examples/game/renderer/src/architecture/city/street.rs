//! Street-side joinery, roof silhouettes and the wreckage of a fallen bay.
use super::works::FAR;
use super::*;
use distributed_game_world::architecture::trees::{self, Plant};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

/// The light of a flame behind glass.
const FLAME: f32 = 4.;

/// Draw one slab in an intact block. After a blast, merge the untouched
/// cells on each row so the street cannot bridge an excavated triangle.
pub(super) fn pave(
    m: &mut Architecture,
    ctx: &PitRoomContext,
    cuts: &game_sim::mobpit::earth::Excavation,
) -> Option<Range<usize>> {
    use game_sim::{arena::HALF, mobpit::TERRAIN_CELL};
    // A barely perceptible aggregate tint carries the block's fixed chart
    // phase, so repairs and weathered grain do not move on a room handoff.
    // The phase wraps every 32 blocks, as decoded by city.wgsl.
    let color = [
        0.4921875 + ctx.x.rem_euclid(32) as f32 / 2048.,
        0.45703125 + ctx.y.rem_euclid(32) as f32 / 2048.,
        0.415,
    ];
    if cuts.is_empty() {
        let start = m.indices.len();
        m.top(&ring([0., 0.012, 0.], HALF, HALF), color);
        return Some(start..m.indices.len());
    }
    const N: usize = (2. * HALF / TERRAIN_CELL) as usize;
    let edge = |i: usize| i as f32 * TERRAIN_CELL - HALF;
    for j in 0..N {
        let y = edge(j) + 0.5 * TERRAIN_CELL;
        let mut start = 0;
        for i in 0..=N {
            if i == N || cuts.disturbed(edge(i) + 0.5 * TERRAIN_CELL, y) {
                if start < i {
                    let radius = (edge(i) - edge(start)) * 0.5;
                    let x = edge(start) + radius;
                    m.top(&ring([x, 0.012, y], radius, 0.5 * TERRAIN_CELL), color);
                }
                start = i + 1;
            }
        }
    }
    None
}

/// The roof of a house: how high it rises, and its corners at the eaves and at the ridge. All but
/// the hall have one.
pub(super) struct Slopes {
    pub rise: f32,
    /// It ends in two gables, which the first and the third of its sides are.
    pub gable: bool,
    pub foot: [Point; 4],
    pub cap: [Point; 4],
}

impl Slopes {
    pub fn of(b: &Building, district: District) -> Self {
        let (w, d, h) = (b.width, b.depth, b.roof());
        let rise = 1.71 + grid::unit(grid::hash32(b.key ^ 761)) * 1.49;
        let gable = district.gable(b.key);
        Self {
            rise,
            gable,
            foot: ring([0., h + 0.074, 0.], w + 0.183, d + 0.183),
            cap: ring(
                [0., h + rise, 0.],
                if gable { 0.062 } else { w * 0.624 },
                if gable { d + 0.175 } else { 0.066 },
            ),
        }
    }
}

impl Shop<'_> {
    pub(super) fn tree(&mut self, p: CitySolid, grade: u8) {
        let (x, z) = ((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5);
        let base = self.point([x, 0.03, z]);
        let start = self.trees.positions.len();
        let seed = grid::hash32(self.b.key ^ 586);
        trees::tree(self.trees, Plant::Elm, base, 0.317, seed);
        // Prune the crown away from the wall. Root and stem keep the same
        // position as the collision footprint at pavement level.
        let street = self.point([x, 0.03, z - 1.]);
        let out = [street[0] - base[0], street[2] - base[2]];
        for v in self.trees.positions[start..].as_chunks_mut::<3>().0 {
            let high = ((v[1] - 1.75) * 0.28).clamp(0., 1.);
            let q = [v[0] - base[0], v[2] - base[2]].map(|q| q * (1. - 0.48 * high));
            let away = q[0] * out[0] + q[1] * out[1];
            let push = (0.74 * high).max(-0.55 - away);
            v[0] = base[0] + q[0] + push * out[0];
            v[2] = base[2] + q[1] + push * out[1];
        }
        if self.state.near() {
            // A cast-iron grate around the trunk.
            self.block([x, 0.016, z], [0.988, 0.036, 0.95], of::IRON);
            for i in -4..=4 {
                let bar = [0.044, 0.019, 0.89];
                self.block([x + i as f32 * 0.103, 0.052, z], bar, of::IRON);
            }
        }
        if grade > 0 {
            self.block([x, 1.11, z], [0.39, 0.12, 0.36], of::painted(0));
        }
    }

    pub(super) fn stockpile(&mut self, p: CitySolid) {
        let (x, z) = ((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5);
        if self.b.trade == Trade::Inn {
            for (u, v, k) in [(x - 0.17, z, 0.302), (x + 0.31, z + 0.107, 0.159)] {
                let h = k * 3.;
                let at = [u, 0.012, v];
                let staves = [[0., 0.84], [0.37, 1.], [0.69, 1.], [1., 0.84]];
                self.turn(at, &staves.map(|[a, r]| [h * a, k * r]), 16, of::WOOD);
                for (a, r) in [(0.08, 0.93), (0.44, 1.02), (0.87, 0.94)] {
                    let hoop = [a, a + 0.056].map(|a| [h * a, r * k]);
                    self.turn(at, &hoop, 16, of::IRON);
                }
            }
            return;
        }
        for (y, w) in [(0.022, 0.931), (0.483, 0.802)] {
            self.block([x, y, z], [w, 0.446, 0.621], of::WOOD);
            for x in [x - w * 0.5 + 0.05, x + w * 0.5 - 0.05] {
                self.block([x, y, z], [0.083, 0.457, 0.679], of::BOARD);
            }
            for h in [y + 0.046, y + 0.378] {
                self.block([x, h, z - 0.32], [w, 0.063, 0.056], of::BOARD);
            }
            self.beam(
                [x - w * 0.42, y + 0.082, z - 0.331],
                [x + w * 0.42, y + 0.4, z - 0.331],
                0.047,
                of::BOARD,
            );
        }
    }

    pub(super) fn door(&mut self, front: bool, z: f32, top: f32, hall: bool) {
        let [of, cap] = if hall {
            [of::ASHLAR, of::STONE]
        } else {
            [of::painted(self.paint); 2]
        };
        for side in [-1., 1.] {
            let u = side * (DOOR + 0.082);
            self.block([u, 0., z + 0.08], [0.177, 2.7, 0.52], of);
            self.block([u, 0., z + 0.06], [0.25, 0.32, 0.59], of::GRANITE);
            self.block([u, 2.36, z + 0.057], [0.27, 0.21, 0.59], cap);
            if !self.state.skyline() {
                self.lantern([u, 1.82, z - 0.267], 0.87);
                let lamp = self.lamp([u, 1.94, z - 0.267], [0.09, 0.12], FLAME);
                self.works.flame(lamp, 1.1);
            }
            if self.state.near() {
                self.room_lamp([u, 1.83, z + 0.43], 0.79);
            }
        }
        self.block([0., 2.57, z + 0.04], [2. * DOOR + 0.55, 0.21, 0.62], of);
        // The head of the frame, down to the leaves.
        let frame = of::painted(if hall { 2 } else { self.paint });
        self.block([0., 2.456, z + 0.14], [2. * DOOR, 0.12, 0.2], frame);
        self.block([0., 2.775, z - 0.073], [2. * DOOR + 0.71, 0.066, 0.46], cap);
        if !front {
            return;
        }
        if hall {
            let h = (top + 2.78) * 0.5;
            // A gilt compass on a painted board, repeated in the runner. Each of its
            // points has a ridge.
            let paint = of::painted(3);
            self.block([0., h - 0.945, z], [1.96, 1.89, 0.2], paint);
            for (wide, out, of) in [(0.1, 0.32, paint), (0.024, 0.23, of::BRASS)] {
                let (half, low) = (0.98 - 0.5 * wide, h - 0.945);
                let half = if of == paint { half } else { 0.88 };
                for sign in [-1., 1.] {
                    self.block([sign * half, low, z], [wide, 1.89, out], of);
                    let rail = h + sign * (half - 0.035) - 0.5 * wide;
                    self.block([0., rail, z], [2. * half, wide, out], of);
                }
            }
            for i in 0..8 {
                let ridge = i as f32 * FRAC_PI_4;
                let long = if i % 2 == 0 { 0.74 } else { 0.47 };
                for side in [-1., 1.] {
                    let valley = ridge + side * 0.5 * FRAC_PI_4;
                    let ends = [(0., 0., 0.17), (long, ridge, 0.104), (0.2, valley, 0.104)];
                    let corners = ends.map(|(r, t, out): (f32, f32, f32)| {
                        let q = [r * t.cos(), r * t.sin(), 0.];
                        (self.point([q[0], h + q[1], z - out]), q)
                    });
                    let (s, c) = (ridge + side * FRAC_PI_2).sin_cos();
                    let normal = self.way([0.54 * c, 0.54 * s, -0.84]);
                    self.works
                        .face(of::BRASS, &corners, normal, (2, [50.; 2]), (self.tone, 0.));
                }
            }
        } else {
            // A swinging double-sided trade sign with two short chains.
            let x = -DOOR - 0.065;
            self.block([x, 2.837, z - 0.94], [0.065, 0.078, 1.98], of::IRON);
            for dz in [-1.24, -1.79] {
                self.block([x, 2.583, z + dz], [0.035, 0.263, 0.035], of::IRON);
            }
            self.block([x, 1.915, z - 1.515], [0.071, 0.709, 0.87], of::BOARD);
            for dir in [-1., 1.] {
                let (a, b) = (z - 1.515 - dir * 0.38, z - 1.515 + dir * 0.38);
                let u = x + dir * 0.039;
                let first = self.m.materials.len();
                self.panel(
                    [[u, 1.96, a], [u, 2.57, a], [u, 2.57, b], [u, 1.96, b]],
                    self.dye,
                    Surface::Fabric,
                );
                let role = match self.b.trade {
                    Trade::Books => 25,
                    Trade::Cloth => 26,
                    _ => 27,
                };
                self.tag(first, role, 0);
            }
        }
    }

    /// An awning of strips sewn together, with a valance that hangs from its bar.
    pub(super) fn canopy(&mut self, a: f32, b: f32, z: f32) {
        let count = ((b - a) / 0.22).round();
        let strip = (b - a - 0.07) / count;
        let front = z - 1.053;
        let slope = [[2.863, z], [2.427, front]];
        for i in 0..count as u8 {
            let l = a + 0.035 + strip * f32::from(i);
            let r = l + strip;
            let of = of::cloth(if i % 2 == 0 { self.stripe } else { 2 });
            let hem = [[2.427, front], [2.29, front]];
            for ([[h, v], [low, w]], normal) in [(slope, [0., 0.92, -0.39]), (hem, [0., 0., -1.])] {
                let corners = [[l, h, v], [r, h, v], [r, low, w], [l, low, w]];
                let shape = corners.map(|[u, h, v]| (self.point([u, h, v]), [u, h + v - z, 0.]));
                for side in [1., -1.] {
                    let normal = self.way(normal.map(|n: f32| n * side));
                    self.works
                        .face(of, &shape, normal, (2, [50.; 2]), (self.tone, 0.));
                }
            }
        }
        if self.state.near() {
            self.bar(
                [[a, 2.42], [b, 2.42]],
                0.03,
                [front - 0.002, front + 0.03],
                of::IRON,
            );
            for u in [a + 0.05, b - 0.05] {
                self.beam([u, 2.073, z], [u, 2.414, front], 0.03, of::IRON);
            }
        }
    }

    pub(super) fn goods(&mut self, a: f32, b: f32, z: f32) {
        // Wall-mounted flower boxes stay within a player's stand-off distance.
        let x = (a + b) * 0.5;
        let length = (b - a) * 0.66;
        let h = 0.739;
        self.block([x, h - 0.2, z - 0.133], [length, 0.199, 0.245], of::WOOD);
        self.block(
            [x, h - 0.04, z - 0.147],
            [length + 0.05, 0.051, 0.263],
            of::BOARD,
        );
        // Geraniums: round leaves with a notch where their stalk is, and over them
        // heads of small flowers. In winter ivy takes their place.
        let mut key = self.b.key;
        let mut draw = || {
            key = grid::hash32(key.wrapping_add(1));
            grid::unit(key)
        };
        let blossoms = [[0.56, 0.016, 0.022], [0.62, 0.11, 0.24], [0.66, 0.60, 0.55]];
        let blossom = blossoms[self.b.key as usize % 3];
        let v = z - 0.15;
        let earth = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
            .map(|[i, j]| [x + 0.49 * length * i, h + 0.013, v + 0.1 * j]);
        self.panel(earth, [0.030, 0.021, 0.014], Surface::Rock);
        // Each plant is a cushion of leaves.
        let plants = (length / 0.2) as u32;
        for i in 0..plants * 17 {
            let head = i % 17 < 2;
            let plant = x + length * ((i / 17) as f32 + 0.5 - 0.5 * plants as f32) / plants as f32;
            let (s, c) = (TAU * draw()).sin_cos();
            let out = if head { 0.5 } else { 1. } * draw().sqrt();
            let up = 0.05 + 0.15 * (1. - out * out).sqrt() + if head { 0.09 } else { 0. };
            let u = plant + 0.14 * out * s;
            let at = [u, h + up * (0.75 + 0.5 * draw()), v - 0.15 * out * c];
            if !head {
                let leaf = if self.state.winter {
                    [0.040, 0.075, 0.030]
                } else {
                    [0.085, 0.185, 0.045]
                };
                let green = tint(leaf, 0.45 + 0.75 * up / 0.2 + 0.3 * draw());
                let way = [1.1 * out * s, 1., -1.1 * out * c - 0.25];
                let disc = round(at, way, 0.030 + 0.020 * draw(), 0.35);
                self.panel(disc, green, Surface::Foliage);
                continue;
            }
            if self.state.winter {
                continue;
            }
            let turn = TAU * draw();
            let foot = [u, h, v];
            let wide = |p: Point, k: f32| [p[0] + k, p[1], p[2]];
            let stalk = [
                wide(foot, -0.003),
                wide(at, -0.003),
                wide(at, 0.003),
                wide(foot, 0.003),
            ];
            self.panel(stalk, [0.12, 0.17, 0.06], Surface::Foliage);
            for k in 0..8 {
                let high = 1. - 1.3 * (k as f32 + 0.5) / 8.;
                let (s, c) = (k as f32 * 2.4 + turn).sin_cos();
                let level = (1. - high * high).sqrt();
                let way = [level * s, high, level * c];
                let at = std::array::from_fn(|k| at[k] + 0.036 * way[k]);
                let dye = tint(blossom, 0.75 + 0.5 * draw());
                self.panel(round(at, way, 0.025, 0.7), dye, Surface::Fabric);
            }
        }
    }

    /// What its roof is laid with, and a piece of it.
    pub(super) fn cover(&self) -> (Of, Of) {
        if self.district.slate(self.b.key) {
            (of::SLATES, of::SLATE)
        } else {
            (of::TILES, of::TILE)
        }
    }

    pub(super) fn crown(&mut self) {
        let b = self.b;
        let (w, d, h) = (b.width, b.depth, b.roof());
        // The eaves, with a gutter all around them.
        let eaves = [2. * w + 0.34, 0.13, 2. * d + 0.34];
        self.block([0., h - 0.06, 0.], eaves, of::painted(self.paint));
        let sides = if self.state.skyline() { 0 } else { 4 };
        for side in 0..sides {
            self.turned(side, |s| {
                let [long, z] = if side % 2 == 0 { [w, d] } else { [d, w] };
                // Half a pipe, mitred at the corners, and the bead along its lip.
                let row = |i: i32| {
                    let (y, out) = (PI * i as f32 / 5.).sin_cos();
                    (0.17 + 0.07 * (1. - out), h + 0.05 - 0.07 * y, [0., -y, out])
                };
                for i in 0..5 {
                    let ((a, low, n), (b, top, m)) = (row(i), row(i + 1));
                    let at = |k: f32, out: f32, y: f32| {
                        let p = [k * (long + out), y, -z - out];
                        (s.point(p), [p[0], p[1], 0.])
                    };
                    let corners = [
                        at(-1., a, low),
                        at(1., a, low),
                        at(1., b, top),
                        at(-1., b, top),
                    ];
                    let normals = [n, n, m, m].map(|n| s.way(n));
                    let tone = s.tone;
                    s.works
                        .bent(of::IRON, &corners, &normals, (2, [FAR; 2]), (tone, 0.));
                }
                let bead = [2. * (long + 0.32), 0.022, 0.022];
                s.mount([0., h + 0.039, -z - 0.31], bead, of::IRON);
            });
        }
        if b.trade == Trade::Hall {
            for (r, y, of) in [
                (4., 0.09, of::COPPER),
                (3.17, 0.97, of::BRASS),
                (2.86, 1.27, of::COPPER),
            ] {
                self.block([0., h + y, 0.], [r * 2., 1., r * 2.], of);
            }
            let foot = [0., h + 2.27, 0.];
            let dome = [
                [0., 2.81],
                [0.9, 2.68],
                [1.7, 2.43],
                [2.3, 2.12],
                [2.8, 1.75],
                [3.2, 1.3],
                [3.6, 0.65],
            ];
            self.turn(foot, &dome, 32, of::COPPER);
            self.turn(
                foot,
                &[[3.55, 0.65], [4.31, 0.41], [6.89, 0.05]],
                16,
                of::BRASS,
            );
            for i in 0..8 {
                let (s, c) = (TAU * i as f32 / 8.).sin_cos();
                for ends in dome.windows(2) {
                    let [p, q] = [ends[0], ends[1]].map(|[y, r]| [r * s, foot[1] + y, r * c]);
                    self.beam(p, q, 0.09, of::BRASS);
                }
            }
            return;
        }
        let (cover, ridge) = self.cover();
        let Slopes {
            rise,
            gable,
            foot,
            cap,
        } = Slopes::of(&b, self.district);
        for i in 0..4 {
            let j = (i + 1) % 4;
            let corners = [foot[i], cap[i], cap[j], foot[j]];
            // Along the eaves, and up the slope from them.
            let way = |a: Point, b: Point| -> Point { std::array::from_fn(|k| b[k] - a[k]) };
            let long = |v: Point| v.iter().map(|v| v * v).sum::<f32>().sqrt();
            let eaves = way(foot[i], foot[j]);
            let wide = long(eaves);
            let out = way(foot[i], cap[i]);
            let on = |p: Point| {
                let v = way(foot[i], p);
                let u = (0..3).map(|k| v[k] * eaves[k]).sum::<f32>() / wide;
                [u - 0.5 * wide, (long(v).powi(2) - u * u).max(0.).sqrt(), 0.]
            };
            let slope = on(cap[i])[1];
            let normal = {
                let n: Point = std::array::from_fn(|k| {
                    let (a, b) = ((k + 1) % 3, (k + 2) % 3);
                    eaves[a] * out[b] - eaves[b] * out[a]
                });
                let far = long(n) * if n[1] < 0. { -1. } else { 1. };
                n.map(|v| v / far)
            };
            let steep = gable && i % 2 == 0;
            let of = if steep {
                of::RENDER.with(self.coat)
            } else {
                cover
            };
            // A gable stands on the eaves, so it faces the way they do.
            let normal = if steep {
                let away = 0.5 * (foot[i][2] + foot[j][2]);
                [0., 0., away.signum()]
            } else {
                normal
            };
            let shape = corners.map(|p| (self.point(p), [on(p)[0], on(p)[1] - 0.5 * slope, 0.]));
            let normal = self.way(normal);
            self.works.face(
                of,
                &shape,
                normal,
                (2, [0.5 * wide, 0.5 * slope]),
                (self.tone, 0.),
            );
            if steep {
                for k in [i, j] {
                    self.beam(foot[k], cap[k], 0.17, of::OAK);
                }
                let middle = [(foot[i][0] + foot[j][0]) * 0.5, h + 0.1, foot[i][2]];
                self.beam(middle, cap[i], 0.15, of::OAK);
            }
        }
        // A single ridge avoids overlapping coplanar caps at a distance.
        let (long, half) = if gable {
            (2. * d + 0.39, true)
        } else {
            (1.26 * w, false)
        };
        let size = if half {
            [0.24, 0.07, long + 0.03]
        } else {
            [long + 0.03, 0.07, 0.24]
        };
        self.piece([0., h + rise - 0.03, 0.], size, ridge, |axis, far| {
            axis != 1 || far
        });
        self.roof_detail(h, rise, gable);
        let (x, z) = (0.56 * w, 0.53 * d);
        self.block([x, h + 0.09, z], [0.683, rise + 0.31, 0.573], of::BRICKWORK);
        self.block([x, h + rise + 0.4, z], [0.789, 0.142, 0.68], of::STONE);
        for side in [-1., 1.] {
            let pot = [[0., 0.11], [0.293, 0.095], [0.31, 0.125], [0.355, 0.125]];
            let sides = if self.state.near() { 8 } else { 5 };
            self.turn(
                [x + side * 0.157, h + rise + 0.54, z],
                &pot,
                sides,
                of::TILE,
            );
        }
    }
}

/// A leaf or a flower that looks along `way`. Its first corner is this much of its
/// radius from its middle.
fn round(at: Point, way: Point, r: f32, notch: f32) -> [Point; 7] {
    let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
    let [x, y, z] = way.map(|v| v / long);
    // Two ways across it, with no case where one is missing.
    let k = 1. / (1. + y.abs());
    let sign = y.signum();
    let (a, b) = (
        [1. - x * x * k, -sign * x, -x * z * k],
        [-x * z * k, -sign * z, 1. - z * z * k],
    );
    std::array::from_fn(|i| {
        let (s, c) = (i as f32 * TAU / 7.).sin_cos();
        let r = if i == 0 { r * notch } else { r };
        std::array::from_fn(|k| at[k] + r * (c * a[k] + s * b[k]))
    })
}

/// Where the lamps of the street are that still stand.
pub(crate) fn lights(damage: &Damage) -> impl Iterator<Item = Point> + '_ {
    use game_sim::mobpit::street::{Fitting, FITTINGS};
    let still = |&(i, (kind, ..)): &(usize, (Fitting, f32, f32, f32, f32))| {
        matches!(kind, Fitting::Light) && damage.fallen(i).is_none()
    };
    let fittings = FITTINGS.into_iter().enumerate().filter(still);
    fittings.map(|(_, (_, x, z, ..))| [x - 0.87 * x.signum(), 3.27, z])
}

/// Suspend lamps and festival bunting between opposite street fronts.
/// Find the actual walls, since some lots face a perpendicular street.
pub(super) fn garlands(
    m: &mut Architecture,
    works: &mut Works,
    buildings: &[Building],
    state: &State,
) {
    for cross in [false, true] {
        for lane in [-8., 8.] {
            let axes = |[x, z]: [f32; 2]| if cross { [z, x] } else { [x, z] };
            let mut ends = [-20_f32, 20.];
            for b in buildings {
                let [x, z] = axes(b.center);
                let (w, d) = if (b.turn % 2 == 1) ^ cross {
                    (b.depth, b.width)
                } else {
                    (b.width, b.depth)
                };
                if (z - lane).abs() < d {
                    if x < 0. {
                        ends[0] = ends[0].max(x + w);
                    } else {
                        ends[1] = ends[1].min(x - w);
                    }
                }
            }
            if ends[0] < -18. || ends[1] > 18. {
                continue;
            }
            let point = |t: f32| {
                let [x, z] = axes([ends[0] + (ends[1] - ends[0]) * t, lane]);
                [x, 5.9 - 5.6 * t * (1. - t), z]
            };
            // A cable loosens only when one of its attachment points goes.
            if !state.damage.bytes().is_empty()
                && [0., 1.].iter().any(|&t| {
                    let [x, y, z] = point(t);
                    !buildings.iter().any(|&b| {
                        let [u, v] = b.local(x, z);
                        if u.abs() > b.width + 0.01 || v.abs() > b.depth + 0.01 {
                            return false;
                        }
                        let mut anchored = false;
                        b.parts(|part, p| {
                            if matches!(part, Part::Wall { .. })
                                && p.base <= y
                                && y <= p.top
                                && u >= p.x0 - 0.01
                                && u <= p.x1 + 0.01
                                && v >= p.y0 - 0.01
                                && v <= p.y1 + 0.01
                                && state.damage.stands(p.member)
                            {
                                anchored = true;
                            }
                        });
                        anchored
                    })
                })
            {
                continue;
            }
            for i in 0..16 {
                let t = i as f32 / 16.;
                let p = point(t);
                let q = point(t + 0.0625);
                m.limb_as(p, q, [0.024; 2], INK, 4, Surface::Timber);
                if i % 4 == 2 {
                    // A paper lantern: hoops of bamboo between two rings.
                    let [x, h, z] = p;
                    let (rows, sides) = if state.near() { (8, 14) } else { (4, 6) };
                    let ball = |k| {
                        let t = k as f32 / rows as f32;
                        [0.36 * t, 0.07 + 0.13 * (4. * t * (1. - t)).sqrt()]
                    };
                    let ball: Vec<_> = (0..=rows).map(ball).collect();
                    works.turned([x, h - 0.46, z], &ball, sides, of::PAPER);
                    let rings = if state.near() { 2 } else { 0 };
                    for low in [h - 0.485, h - 0.105].into_iter().take(rings) {
                        works.turned([x, low, z], &[[0., 0.075], [0.03, 0.075]], 6, of::IRON);
                    }
                    let lamp = Lamp {
                        at: [x, h - 0.28, z],
                        out: [0.; 2],
                        half: [0.18, 0.17],
                        power: 2. * FLAME,
                    };
                    works.flame(lamp, 1.5);
                } else {
                    let mut low = point(t + 0.028);
                    low[1] -= 0.42;
                    m.face_as(&[p, low, point(t + 0.048)], DYES[i % 6], Surface::Fabric);
                }
            }
        }
    }
}
